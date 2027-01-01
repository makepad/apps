//! The threads that run a duck: the simulator's, and the link's to a real one. Each publishes whole
//! snapshots and takes commands from a bounded ring; nothing here makes the screen wait.
pub mod emotion;
pub mod live;
pub mod sim;
pub mod tof;
pub mod world;

use crate::types::{DuckSnapshot, DuckSource, Feed, OperatorStop, UiCmd};
use makepad_lock_free::{ring, triple_buffer, Consumer, Producer, Reader, Writer};
use makepad_widgets::makepad_platform::thread::{SignalToUI, SpawnError, ThreadOptions, ThreadSpawner};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

/// Asked for from the screen, seen by the worker in its next step whatever its ring holds.
#[derive(Default)]
pub struct Control {
    pub quit: AtomicBool,
    pub emergency_stop: AtomicBool,
    /// The operator took the stop back. A stop that is asked for later takes this back.
    pub clear_stop: AtomicBool,
    /// The worker's answer to `quit`: its thread has nothing left to do.
    pub ended: AtomicBool,
    /// The robot's microphone is to be open.
    pub listens: AtomicBool,
    /// The robot has something to say, or is saying it.
    pub speaks: AtomicBool,
    /// Counts the times that the robot was told to fall silent. Of what it was given to say only that with
    /// the newest count is still wanted.
    pub hushes: AtomicU32,
    /// What was handed over of a tune for the robot's speaker before this many samples must not sound any
    /// more. It only grows.
    pub sound_from: AtomicU64,
}

/// Sound for the robot's speaker, mono at 24 kHz, and [`Control::hushes`] as it was when that was given.
pub type Speech = (u32, Vec<i16>);

/// The worker's side.
pub struct Ends {
    pub commands: Consumer<UiCmd>,
    pub snapshots: Writer<DuckSnapshot>,
    pub feed: Producer<Feed>,
    pub speech: Consumer<Speech>,
    /// A tune for the robot's speaker, at 24 kHz. Speech sounds over it.
    pub sound: Consumer<i16>,
    /// How many samples were taken out of `sound`.
    pub heard: u64,
    pub control: Arc<Control>,
}

impl Ends {
    pub fn must_quit(&self) -> bool {
        self.control.quit.load(Ordering::Acquire)
    }

    /// Throws away the commands given so far.
    pub fn forget_commands(&mut self) {
        while self.commands.pop().is_some() {}
        self.forget_sound();
    }

    /// Throws away what has not sounded yet of a tune.
    pub fn forget_sound(&mut self) {
        while self.sound.pop().is_some() {
            self.heard += 1;
        }
    }

    /// The next samples of the tune; returns how many. What an older playback left is passed over.
    pub fn take_sound(&mut self, out: &mut [i16]) -> usize {
        let from = self.control.sound_from.load(Ordering::Acquire);
        while self.heard < from && self.sound.pop().is_some() {
            self.heard += 1;
        }
        let count = self.sound.pop_slice(out);
        self.heard += count as u64;
        count
    }

    /// Whether an emergency stop was asked for. What was asked before it no longer counts: an old
    /// command must not undo the stop.
    pub fn take_emergency_stop(&mut self) -> bool {
        let stop = self.control.emergency_stop.swap(false, Ordering::AcqRel);
        if stop {
            self.forget_commands();
        }
        stop
    }

    /// Whether the operator took the stop back. Look for a stop first: one from before this is taken back too.
    pub fn take_clear_stop(&mut self) -> bool {
        self.control.clear_stop.swap(false, Ordering::AcqRel)
    }
}

/// The screen's side of a running duck. Dropping it tells the thread to end, which it does by itself:
/// the screen never waits for it.
pub struct Worker {
    commands: Producer<UiCmd>,
    /// Commands that found the ring full, in their order.
    waiting: Vec<UiCmd>,
    snapshots: Reader<DuckSnapshot>,
    feed: Consumer<Feed>,
    speech: Producer<Speech>,
    sound: Producer<i16>,
    /// The playback that the robot's tune is of, and how many samples were handed over in all.
    playback: u64,
    handed: u64,
    control: Arc<Control>,
}

pub fn channels(source: DuckSource) -> (Worker, Ends) {
    let (commands, taken) = ring(64);
    let (writer, snapshots) = triple_buffer(DuckSnapshot::new(source));
    // Over a second of sound; what does not fit is dropped, as newer follows.
    let (feed, fed) = ring(64);
    let (speech, spoken) = ring(64);
    // Half a second at 24 kHz: whoever plays keeps less than that waiting.
    let (sound, heard) = ring(12_000);
    let control = Arc::new(Control::default());
    let ends = Ends { commands: taken, snapshots: writer, feed, speech: spoken, sound: heard, heard: 0, control: control.clone() };
    (Worker { commands, waiting: Vec::new(), snapshots, feed: fed, speech, sound, playback: 0, handed: 0, control }, ends)
}

impl Worker {
    pub fn spawn(spawner: &ThreadSpawner, name: &str, source: DuckSource, run: impl FnOnce(Ends) + Send + 'static) -> Result<Self, SpawnError> {
        /// Set however the thread ends.
        struct Ended(Arc<Control>);
        impl Drop for Ended {
            fn drop(&mut self) {
                self.0.ended.store(true, Ordering::Release);
                SignalToUI::set_ui_signal();
            }
        }
        let (worker, ends) = channels(source);
        let options = ThreadOptions { name: Some(name.into()), ..Default::default() };
        let ended = Ended(worker.control.clone());
        spawner
            .spawn_worker(options, move || {
                let _ended = ended;
                run(ends);
            })?
            .detach();
        Ok(worker)
    }

    pub fn send(&mut self, command: UiCmd) {
        self.flush();
        if !self.waiting.is_empty() || self.commands.push(command).is_err() {
            // A held stick repeats itself: only its last word is worth keeping.
            let kind = std::mem::discriminant(&command.unscoped());
            self.waiting.retain(|kept| std::mem::discriminant(&kept.unscoped()) != kind || matches!(command, UiCmd::ToggleServo(_)));
            self.waiting.push(command);
        }
    }

    /// Hands over what waited for room; call it every frame.
    pub fn flush(&mut self) {
        let sent = self.waiting.iter().take_while(|command| self.commands.push(**command).is_ok()).count();
        self.waiting.drain(..sent);
    }

    /// Drops what waits for room and would move the duck: it was asked for before the duck was away.
    /// The link itself looks after what is in the ring.
    pub fn forget_motions(&mut self) {
        self.waiting.retain(|kept| !kept.moves());
    }

    /// An emergency stop was asked for which the worker has not seen yet. Afterwards its snapshots tell of it.
    pub fn is_stop_asked(&self) -> bool {
        self.control.emergency_stop.load(Ordering::Acquire)
    }

    /// The operator stopped this duck and has not taken it back, by the newest there is to know. Within a frame the
    /// frame's own snapshot tells that.
    pub fn is_stopped(&mut self) -> bool {
        self.is_stop_asked() || self.latest().operator_stop != OperatorStop::None
    }

    pub fn emergency_stop(&mut self) {
        self.waiting.clear();
        self.hush_speaker();
        self.control.clear_stop.store(false, Ordering::Release);
        self.control.emergency_stop.store(true, Ordering::Release);
    }

    /// The operator takes the stop back, also where the robot was never told of it. It moves nothing: a robot that
    /// did stop stays so until an Init.
    pub fn clear_stop(&mut self) {
        self.control.clear_stop.store(true, Ordering::Release);
    }

    pub fn latest(&mut self) -> &DuckSnapshot {
        self.snapshots.latest()
    }

    pub fn take_feed(&mut self) -> Option<Feed> {
        self.feed.pop()
    }

    /// Gives the robot something to say, mono at 24 kHz and as long as you like, after all it was given before.
    /// Gives it back where it is not taken: without a robot that speaks, or while very much waits. `duck`: the robot as
    /// it is in this frame.
    pub fn speak(&mut self, pcm: Vec<i16>, duck: &DuckSnapshot) -> Result<(), Vec<i16>> {
        if !(duck.connected && duck.has_speaker) {
            return Err(pcm);
        }
        if !pcm.is_empty() {
            self.speech.push((self.control.hushes.load(Ordering::Relaxed), pcm)).map_err(|(_, pcm)| pcm)?;
            self.control.speaks.store(true, Ordering::Release);
        }
        Ok(())
    }

    /// The robot's tune is of this playback from now on. What waits of another one is thrown away,
    /// here and at the link.
    pub fn turn_to(&mut self, playback: u64) {
        if self.playback != playback {
            self.playback = playback;
            self.control.sound_from.store(self.handed, Ordering::Release);
        }
    }

    /// Hands over sound of that playback for the robot's speaker. Returns how much there was room for.
    pub fn play(&mut self, playback: u64, pcm: &[i16]) -> usize {
        self.turn_to(playback);
        let count = self.sound.push_slice(pcm);
        self.handed += count as u64;
        count
    }

    /// The robot falls silent, and forgets what it still had to say.
    pub fn hush_speaker(&mut self) {
        self.control.hushes.fetch_add(1, Ordering::AcqRel);
    }

    /// Whether the robot has something to say or is just saying it.
    pub fn is_speaking(&self) -> bool {
        self.control.speaks.load(Ordering::Acquire)
    }

    /// Opens the robot's microphone, if it has one, or closes it. It holds for every robot of this link.
    pub fn listen(&self, on: bool) {
        self.control.listens.store(on, Ordering::Release);
    }

    /// Tells the thread to end. A link first stops its robot; see [`Self::has_ended`].
    pub fn quit(&self) {
        self.control.quit.store(true, Ordering::Release);
    }

    /// The screen is signalled when this turns true.
    pub fn has_ended(&self) -> bool {
        self.control.ended.load(Ordering::Acquire)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.quit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::SkillRequest;
    use crate::types::{Motion, Stick};

    #[test]
    fn an_emergency_stop_passes_a_full_ring_and_forgets_what_came_before() {
        let (mut worker, mut ends) = channels(DuckSource::Sim);
        let drives: Vec<_> = (0..200).map(|i| UiCmd::Drive(Stick::now([i as f32, 0., 0.], 0))).collect();
        drives.iter().for_each(|drive| worker.send(*drive));
        assert_eq!(worker.waiting, drives[199..], "only the newest drive waits");
        worker.forget_motions();
        assert!(worker.waiting.is_empty());
        let (head, beak) = (UiCmd::Scoped(1, Motion::Head([0.1; 4])), UiCmd::Scoped(1, Motion::Beak(1.)));
        [UiCmd::Head([0.; 4]), beak, head].into_iter().for_each(|command| worker.send(command));
        assert_eq!(worker.waiting, [beak, head], "the newest of each kind, whoever asked");
        worker.send(UiCmd::Init);
        assert!(!ends.take_emergency_stop());
        worker.emergency_stop();
        assert!(worker.is_stopped(), "before its thread has seen it");
        assert!(ends.take_emergency_stop());
        worker.flush();
        assert_eq!(ends.commands.pop(), None);
        assert!(!ends.take_emergency_stop(), "once");
        worker.send(UiCmd::Init);
        assert_eq!(ends.commands.pop(), Some(UiCmd::Init), "later commands count again");
    }

    #[test]
    fn no_movement_that_found_the_ring_full_outlives_the_link() {
        let (mut worker, mut ends) = channels(DuckSource::LiveLink);
        while worker.waiting.is_empty() {
            worker.send(UiCmd::Quack);
        }
        let skill = SkillRequest::StandUp;
        let moves = [UiCmd::Enable, UiCmd::Skill(skill), UiCmd::Head([0.1; 4]), UiCmd::BodyPose([0.; 3]), UiCmd::Beak(1.), UiCmd::Drive(Stick::now([0.1, 0., 0.], 1))];
        let kept = [UiCmd::Flashlight([1; 3]), UiCmd::Init];
        moves.into_iter().chain(kept).for_each(|command| worker.send(command));
        assert_eq!(worker.waiting.len(), 1 + moves.len() + kept.len());
        worker.send(UiCmd::Scoped(1, Motion::Skill(skill)));
        worker.forget_motions();
        ends.forget_commands();
        worker.flush();
        assert_eq!(std::iter::from_fn(|| ends.commands.pop()).collect::<Vec<_>>(), [UiCmd::Quack, kept[0], kept[1]]);
    }

    #[test]
    fn the_screen_sees_the_newest_snapshot() {
        let (mut worker, mut ends) = channels(DuckSource::Sim);
        let mut snapshot = DuckSnapshot::new(DuckSource::Sim);
        for step in 1..=5 {
            snapshot.step = step;
            ends.snapshots.publish(snapshot);
        }
        assert_eq!(worker.latest().step, 5);
        assert_eq!(worker.latest().step, 5);
        drop(worker);
        assert!(ends.must_quit());
    }
}
