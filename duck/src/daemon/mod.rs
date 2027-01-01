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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Asked for from the screen, seen by the worker in its next step whatever its ring holds.
#[derive(Default)]
pub struct Control {
    pub quit: AtomicBool,
    pub emergency_stop: AtomicBool,
    /// The worker's answer to `quit`: its thread has nothing left to do.
    pub ended: AtomicBool,
}

/// The worker's side.
pub struct Ends {
    pub commands: Consumer<UiCmd>,
    pub snapshots: Writer<DuckSnapshot>,
    pub feed: Producer<Feed>,
    /// For the robot's loudspeaker, at 24 kHz.
    pub sound: Consumer<i16>,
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

    /// Throws away what has not sounded yet.
    pub fn forget_sound(&mut self) {
        while self.sound.pop().is_some() {}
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
}

/// The screen's side of a running duck. Dropping it tells the thread to end, which it does by itself:
/// the screen never waits for it.
pub struct Worker {
    commands: Producer<UiCmd>,
    /// Commands that found the ring full, in their order.
    waiting: Vec<UiCmd>,
    snapshots: Reader<DuckSnapshot>,
    feed: Consumer<Feed>,
    sound: Producer<i16>,
    control: Arc<Control>,
}

pub fn channels(source: DuckSource) -> (Worker, Ends) {
    let (commands, taken) = ring(64);
    let (writer, snapshots) = triple_buffer(DuckSnapshot::new(source));
    // A few pictures and sounds; what does not fit is dropped, as newer ones follow.
    let (feed, fed) = ring(16);
    // Half a second at 24 kHz: whoever plays keeps less than that waiting.
    let (sound, heard) = ring(12_000);
    let control = Arc::new(Control::default());
    let ends = Ends { commands: taken, snapshots: writer, feed, sound: heard, control: control.clone() };
    (Worker { commands, waiting: Vec::new(), snapshots, feed: fed, sound, control }, ends)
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

    /// The operator stopped this duck and has not taken it back.
    pub fn is_stopped(&mut self) -> bool {
        self.control.emergency_stop.load(Ordering::Acquire) || self.latest().operator_stop != OperatorStop::None
    }

    pub fn emergency_stop(&mut self) {
        self.waiting.clear();
        self.control.emergency_stop.store(true, Ordering::Release);
    }

    pub fn latest(&mut self) -> &DuckSnapshot {
        self.snapshots.latest()
    }

    pub fn take_feed(&mut self) -> Option<Feed> {
        self.feed.pop()
    }

    /// Hands over sound for the robot's loudspeaker. Returns how much there was room for.
    pub fn play(&mut self, pcm: &[i16]) -> usize {
        self.sound.push_slice(pcm)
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
