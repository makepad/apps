//! The training facility: new behaviors for the duck, written as short scripts and learned on his own
//! physics.
//!
//! A behavior is a [`script`]: what he does, which of its numbers may be learned, and what a good try is
//! worth. The [`trainer`] finds the numbers on a thread of its own. What is shown, kept and performed is
//! always what was tried with exactly these numbers.
//!
//! [`Training`] is the screen's side. It waits for nothing: orders go into a bounded queue, and the
//! newest [`Report`] comes back through a triple buffer.
mod library;
mod motion;
pub mod panel;
mod perform;
mod presets;
mod script;
#[cfg(test)]
mod tests;
mod trainer;

use perform::{Performance, Step};
use script::{Program, ScriptError};
use trainer::{Frame, Proof};

use crate::link::ShortStr;
use crate::types::{DuckSnapshot, DuckSource, FallRecoveryBadge, UiCmd};
use fab_microduck::behavior::DuckMode;
use fab_microduck::control::CONTROL_PERIOD;
use library::Behavior;
use makepad_lock_free::{triple_buffer, Reader, Writer};
use makepad_widgets::makepad_platform::thread::{ThreadOptions, ThreadSpawner};
use makepad_widgets::CxThreadPriority;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::time::Instant;
use trainer::{Learner, Pool};

/// Points of the learning curve. A longer search has every second one dropped.
pub const CURVE: usize = 128;
/// Any seed would do; the same one makes a search come out the same again.
const SEED: u64 = 7;

/// What the trainer's thread is asked for.
enum Order {
    /// Learn from these numbers on, for that revision of the script, on one world or on many.
    Train { revision: u32, program: Arc<Program>, packed: Vec<i16>, varies: bool },
    Pause,
    /// Try these numbers, and show how that goes. It ends a search.
    Show(u32, Arc<Program>, Vec<i16>),
    Save(Behavior),
    Forget(String),
}

/// How the trainer is doing, as of its last generation.
#[derive(Clone, Debug)]
pub struct Report {
    /// Counts the reports.
    number: u64,
    /// The revision of the script that all this is about.
    pub revision: u32,
    pub trains: bool,
    /// Nothing better was found for a long time.
    pub settled: bool,
    pub generation: u32,
    pub episodes: u64,
    pub episodes_per_s: f32,
    /// What the script was worth as it was written, and what it is now.
    pub first: f32,
    pub best: f32,
    /// The best numbers, and what they were seen to do.
    pub packed: Arc<Vec<i16>>,
    pub proof: Option<Arc<Proof>>,
    pub curve: [f32; CURVE],
    pub curve_len: usize,
    library: Arc<Vec<Behavior>>,
    /// Why a file could not be read or written.
    trouble: Option<Arc<str>>,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            number: 0, revision: 0, trains: false, settled: false, generation: 0, episodes: 0, episodes_per_s: 0., first: 0., best: 0., packed: Arc::default(), proof: None,
            curve: [0.; CURVE], curve_len: 0, library: Arc::default(), trouble: None,
        }
    }
}

/// Starts a thread of that name; where none can start, it says why.
type Spawner = Arc<dyn Fn(&str, Box<dyn FnOnce() + Send>) -> Result<(), String> + Send + Sync>;

/// The trainer's thread.
struct Bench {
    dir: PathBuf,
    orders: Receiver<Order>,
    reports: Writer<Report>,
    /// How many threads may help, and who starts them. They start with the first search.
    helpers: usize,
    spawn: Spawner,
    pool: Pool,
    learner: Option<Learner>,
    varies: bool,
    report: Report,
    /// Generations for one point of the curve.
    every: u32,
}

impl Bench {
    fn run(mut self) {
        self.read_library();
        self.publish();
        loop {
            let order = if self.report.trains {
                match self.orders.try_recv() {
                    Ok(order) => Some(order),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return,
                }
            } else {
                match self.orders.recv() {
                    Ok(order) => Some(order),
                    Err(_) => return,
                }
            };
            match order {
                Some(order) => self.obey(order),
                None => self.learn(),
            }
            self.publish();
        }
    }

    fn publish(&mut self) {
        self.report.number += 1;
        self.reports.publish(self.report.clone());
    }

    fn obey(&mut self, order: Order) {
        self.report.trouble = None;
        match order {
            Order::Train { revision, program, packed, varies } => {
                let helpers = std::mem::take(&mut self.helpers);
                if helpers > 0 {
                    let spawn = self.spawn.clone();
                    self.pool = Pool::new(helpers, &mut |name, run| spawn(name, run));
                }
                let goes_on = self.learner.as_ref().is_some_and(|learner| self.report.revision == revision && self.varies == varies && learner.best == packed && !learner.is_settled());
                if !goes_on {
                    self.varies = varies;
                    let learner = Learner::new(program.clone(), &packed, SEED, varies, &mut self.pool);
                    self.report = Report { revision, first: learner.first, best: learner.score, library: self.report.library.clone(), packed: Arc::new(packed), number: self.report.number, ..Report::default() };
                    (self.report.curve[0], self.report.curve_len, self.every) = (learner.score, 1, 1);
                    self.report.proof = Some(Arc::new(Proof::of(&program, &learner.best, &mut self.pool)));
                    self.learner = Some(learner);
                }
                self.report.trains = !self.report.packed.is_empty();
                self.report.settled = self.report.packed.is_empty();
            }
            Order::Pause => self.report.trains = false,
            Order::Show(revision, program, packed) => {
                self.learner = None;
                let proof = Proof::of(&program, &packed, &mut self.pool);
                self.report = Report { revision, first: proof.outcome.score, best: proof.outcome.score, proof: Some(Arc::new(proof)), packed: Arc::new(packed), library: self.report.library.clone(), number: self.report.number, ..Report::default() };
            }
            Order::Save(behavior) => {
                self.report.trouble = library::save(&self.dir, &behavior).err().map(|why| format!("The behavior was not saved: {why}").into());
                self.read_library();
            }
            Order::Forget(name) => {
                self.report.trouble = library::forget(&self.dir, &name).err().map(|why| format!("The behavior is still there: {why}").into());
                self.read_library();
            }
        }
    }

    fn read_library(&mut self) {
        let (behaviors, trouble) = library::load(&self.dir);
        self.report.library = Arc::new(behaviors);
        if let Some(why) = trouble {
            self.report.trouble.get_or_insert(format!("Not every behavior could be read: {why}").into());
        }
    }

    fn learn(&mut self) {
        let Some(learner) = &mut self.learner else {
            self.report.trains = false;
            return;
        };
        let (began, before) = (Instant::now(), learner.episodes);
        let is_better = learner.generation(&mut self.pool);
        let rate = (learner.episodes - before) as f32 / began.elapsed().as_secs_f32().max(1e-6);
        let report = &mut self.report;
        report.episodes_per_s = if report.episodes_per_s == 0. { rate } else { report.episodes_per_s + (rate - report.episodes_per_s) * 0.1 };
        (report.generation, report.episodes, report.best) = (learner.generation, learner.episodes, learner.score);
        if learner.generation % self.every == 0 {
            if report.curve_len == CURVE {
                (0..CURVE / 2).for_each(|i| report.curve[i] = report.curve[2 * i]);
                (report.curve_len, self.every) = (CURVE / 2, self.every * 2);
            }
            report.curve[report.curve_len] = learner.score;
            report.curve_len += 1;
        }
        if is_better {
            report.packed = Arc::new(learner.best.clone());
            report.proof = Some(Arc::new(Proof::of(learner.program(), &learner.best, &mut self.pool)));
        }
        if learner.is_settled() {
            (report.trains, report.settled) = (false, true);
        }
    }
}

/// How fast the twin shows a try.
pub const REPLAY_SPEEDS: [f32; 3] = [0.25, 0.5, 1.];
/// Between the end of a try and its next showing, in ticks.
const PAUSE_TICKS: f32 = 25.;

/// Where the twin is in the try that it shows.
#[derive(Clone, Copy, Debug)]
struct Replay {
    /// In ticks, with a share of the next one.
    at: f32,
    speed: usize,
    plays: bool,
    last: f64,
    /// The frame shown last, and how many were, for a screen that looks at whether a snapshot is new.
    frame: usize,
    shown: u64,
}

pub struct Training {
    orders: SyncSender<Order>,
    /// Orders that found the queue full.
    waiting: VecDeque<Order>,
    reports: Reader<Report>,
    pub report: Report,
    pub name: String,
    pub text: String,
    /// Training also meets other floors, gears and batteries.
    pub varies: bool,
    pub program: Result<Arc<Program>, ScriptError>,
    /// The last script without a mistake, and its numbers.
    learned: Arc<Program>,
    pub packed: Arc<Vec<i16>>,
    revision: u32,
    /// The script or its numbers are not in the library as they are here.
    pub is_changed: bool,
    replay: Replay,
    performance: Option<Performance>,
    /// What to say about the last thing that was asked for.
    pub said: String,
}

/// Where the behaviors are kept.
pub fn behaviors_dir() -> PathBuf {
    makepad_widgets::makepad_platform::home::app_state_home().join("duck").join("behaviors")
}

impl Training {
    pub fn start(spawner: &ThreadSpawner) -> Result<Self, String> {
        // The screen and the simulated duck keep a core each.
        let helpers = std::thread::available_parallelism().map_or(1, |cores| cores.get().saturating_sub(3));
        let threads = spawner.clone();
        Self::start_with(&behaviors_dir(), helpers, Arc::new(move |name, run| {
            let options = ThreadOptions { name: Some(name.into()), priority: CxThreadPriority::Utility, ..Default::default() };
            threads.spawn_worker(options, run).map(|thread| thread.detach()).map_err(|e| e.to_string())
        }))
    }

    fn start_with(dir: &Path, helpers: usize, spawn: Spawner) -> Result<Self, String> {
        let (orders, taken) = sync_channel(16);
        let (reports, seen) = triple_buffer(Report::default());
        let (threads, dir) = (spawn.clone(), dir.to_path_buf());
        // The thread builds its own duck.
        spawn("duck-trainer", Box::new(move || {
            let pool = Pool::new(0, &mut |_, _| Ok(()));
            Bench { dir, orders: taken, reports, helpers, spawn: threads, pool, learner: None, varies: true, report: Report::default(), every: 1 }.run()
        }))?;
        let mut training = Self {
            orders, waiting: VecDeque::new(), reports: seen, report: Report::default(), name: String::new(), text: String::new(), varies: true, program: Ok(Arc::default()),
            learned: Arc::default(), packed: Arc::default(), revision: 0, is_changed: false, replay: Replay { at: 0., speed: 1, plays: true, last: 0., frame: 0, shown: 0 }, performance: None, said: String::new(),
        };
        let (name, script) = presets::PRESETS[0];
        training.open_script(name, script, &[]);
        Ok(training)
    }

    fn order(&mut self, order: Order) {
        // A newer wish for the trainer makes an older one that still waits pointless.
        if matches!(order, Order::Train { .. } | Order::Show(..)) {
            self.waiting.retain(|waits| matches!(waits, Order::Save(_) | Order::Forget(_)));
        }
        self.waiting.push_back(order);
        self.flush();
    }

    fn flush(&mut self) {
        while let Some(order) = self.waiting.pop_front() {
            match self.orders.try_send(order) {
                Ok(()) => {}
                Err(TrySendError::Full(order)) => return self.waiting.push_front(order),
                Err(TrySendError::Disconnected(_)) => {
                    self.waiting.clear();
                    self.said = "The trainer's thread has ended: start the app again.".into();
                }
            }
        }
    }

    /// The names that can be chosen: what comes with the facility, then the library's own.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let own = self.report.library.iter().map(|behavior| behavior.name.as_str());
        presets::PRESETS.iter().map(|(name, _)| *name).chain(own.filter(|name| !presets::PRESETS.iter().any(|(preset, _)| preset == name)))
    }

    /// Opens the behavior of that name: as it was saved, else as it comes with the facility.
    pub fn open(&mut self, name: &str) -> bool {
        let library = self.report.library.clone();
        if let Some(behavior) = library.iter().find(|behavior| behavior.name == name) {
            self.open_script(name, &behavior.script, &behavior.packed);
        } else if let Some((name, script)) = presets::PRESETS.iter().find(|(preset, _)| *preset == name) {
            self.open_script(name, script, &[]);
        } else {
            return false;
        }
        true
    }

    fn open_script(&mut self, name: &str, script: &str, packed: &[i16]) {
        self.name = name.into();
        self.said.clear();
        self.compile(script.into(), Some(packed));
        self.is_changed = false;
        self.play(true);
    }

    /// A small script to begin with, under a name that is free.
    pub fn create(&mut self) {
        let name = (1..).map(|i| format!("My Trick {i}")).find(|name| !self.names().any(|known| known == name)).unwrap_or_default();
        self.open_script(&name, presets::NEW, &[]);
        self.is_changed = true;
    }

    /// The operator typed. What was learned stays where a parameter is still the same.
    pub fn edit(&mut self, text: String) {
        if text != self.text {
            self.is_changed = true;
            self.said.clear();
            self.compile(text, None);
        }
    }

    fn compile(&mut self, text: String, packed: Option<&[i16]>) {
        let program = Program::compile(&text).map(Arc::new);
        self.text = text;
        self.revision += 1;
        if let Ok(new) = &program {
            let mut numbers = new.defaults();
            match packed {
                Some(packed) if packed.len() == numbers.len() => numbers.copy_from_slice(packed),
                Some(_) => {}
                None => {
                    for (number, param) in numbers.iter_mut().zip(&new.params) {
                        if let Some(at) = self.learned.params.iter().position(|known| known == param) {
                            *number = self.packed.get(at).copied().unwrap_or(*number);
                        }
                    }
                }
            }
            self.learned = new.clone();
            self.packed = Arc::new(numbers.clone());
            self.order(Order::Show(self.revision, new.clone(), numbers));
        } else {
            self.order(Order::Pause);
        }
        self.program = program;
    }

    pub fn is_training(&self) -> bool {
        self.is_current() && self.report.trains
    }

    fn is_current(&self) -> bool {
        self.report.revision == self.revision && self.program.is_ok()
    }

    /// The report, if it is about the script on the screen.
    pub fn current(&self) -> Option<&Report> {
        self.is_current().then_some(&self.report)
    }

    pub fn toggle_training(&mut self) {
        let Ok(program) = self.program.clone() else { return };
        if self.is_training() {
            self.order(Order::Pause);
        } else if program.params.is_empty() {
            self.said = "There is nothing to learn: declare a number with `param name = 0.5 [0..1]`.".into();
        } else {
            self.said.clear();
            self.order(Order::Train { revision: self.revision, program, packed: self.packed.to_vec(), varies: self.varies });
        }
    }

    /// Whether training meets other worlds too. A search that runs begins anew with that.
    pub fn set_varies(&mut self, varies: bool) {
        let trains = self.is_training();
        self.varies = varies;
        if let (true, Ok(program)) = (trains, self.program.clone()) {
            self.order(Order::Train { revision: self.revision, program, packed: self.packed.to_vec(), varies });
        }
    }

    pub fn save(&mut self) {
        let name = self.name.trim().to_string();
        if name.is_empty() {
            self.said = "Give the behavior a name first.".into();
            return;
        }
        let packed = if self.program.is_ok() { self.packed.to_vec() } else { Vec::new() };
        self.order(Order::Save(Behavior { name: name.clone(), script: self.text.clone(), packed }));
        (self.name, self.is_changed) = (name, false);
    }

    /// Takes the saved one out of the library. One that comes with the facility is as it came again.
    pub fn forget(&mut self) {
        let name = self.name.clone();
        self.order(Order::Forget(name.clone()));
        let (name, script) = presets::PRESETS.into_iter().find(|(preset, _)| *preset == name).unwrap_or(presets::PRESETS[0]);
        self.open_script(name, script, &[]);
    }

    pub fn is_saved(&self) -> bool {
        self.report.library.iter().any(|behavior| behavior.name == self.name)
    }

    /// Takes what the trainer has found, every frame.
    pub fn poll(&mut self) {
        self.flush();
        let newest = self.reports.latest();
        if newest.number == self.report.number {
            return;
        }
        let tried = |report: &Report| report.proof.as_ref().map(Arc::as_ptr);
        let (is_other, had) = (tried(newest) != tried(&self.report), self.report.trouble.take());
        self.report = newest.clone();
        if let Some(why) = self.report.trouble.as_ref().filter(|why| !had.is_some_and(|had| Arc::ptr_eq(&had, why))) {
            (self.said, self.is_changed) = (why.to_string(), true);
        }
        if self.is_current() && is_other {
            if self.report.generation > 0 {
                self.is_changed = true;
            }
            self.packed = self.report.packed.clone();
            // A better try is shown from its start once the one on the screen is through.
            let most = self.tape().len() as f32;
            self.replay.at = self.replay.at.min(most);
        }
    }

    /// The frames of the newest try. While a script is half typed, that is the last whole one's.
    fn tape(&self) -> &[Frame] {
        self.report.proof.as_ref().map_or(&[], |proof| &proof.tape)
    }

    /// The frame that the twin shows, if it is of the script on the screen.
    pub fn running(&self) -> Option<&Frame> {
        self.frame().filter(|_| self.is_current())
    }

    /// The frame that the twin shows.
    fn frame(&self) -> Option<&Frame> {
        let tape = self.tape();
        tape.get((self.replay.at as usize).min(tape.len().saturating_sub(1)))
    }

    /// Shows the try from where it is, or holds it there. At its end it begins anew.
    pub fn play(&mut self, plays: bool) {
        if plays && self.replay.at as usize + 1 >= self.tape().len() {
            self.replay.at = 0.;
        }
        self.replay.plays = plays;
    }

    pub fn plays(&self) -> bool {
        self.replay.plays
    }

    pub fn replay_speed(&self) -> usize {
        self.replay.speed
    }

    pub fn set_replay_speed(&mut self, speed: usize) {
        self.replay.speed = speed.min(REPLAY_SPEEDS.len() - 1);
    }

    /// Goes to a place in the try, from 0 to 1, and stays there.
    pub fn scrub(&mut self, share: f32) {
        self.replay.at = share.clamp(0., 1.) * self.tape().len().saturating_sub(1) as f32;
        self.replay.plays = false;
    }

    /// How far through the try the twin is, from 0 to 1.
    pub fn progress(&self) -> f32 {
        (self.replay.at / self.tape().len().saturating_sub(1).max(1) as f32).min(1.)
    }

    /// The time in the try and its length, s.
    pub fn seconds(&self) -> (f32, f32) {
        let all = self.tape().len().saturating_sub(1) as f32;
        (self.replay.at.min(all) * CONTROL_PERIOD, all * CONTROL_PERIOD)
    }

    /// The duck as the twin is to show it at `now`: `duck` with the try's pose. `None` while there is none.
    pub fn replay(&mut self, now: f64, duck: &DuckSnapshot) -> Option<DuckSnapshot> {
        let len = self.tape().len() as f32;
        let replay = &mut self.replay;
        if replay.plays {
            replay.at += (now - replay.last).clamp(0., 0.1) as f32 / CONTROL_PERIOD * REPLAY_SPEEDS[replay.speed];
            if replay.at >= len + PAUSE_TICKS {
                replay.at = 0.;
            }
        }
        replay.last = now;
        let at = replay.at as usize;
        if at != replay.frame || replay.shown == 0 {
            (replay.frame, replay.shown) = (at, replay.shown + 1);
        }
        let shown = replay.shown;
        let frame = self.frame().filter(|_| self.performance.is_none())?;
        let mut out = *duck;
        (out.source, out.is_stock_body, out.step) = (DuckSource::Sim, true, u64::MAX / 2 + shown);
        (out.link_poses, out.foot_contacts, out.com_world) = (frame.poses, frame.feet, frame.com);
        out.foot_loads = [0, 4].map(|first| frame.feet[first..first + 4].iter().map(|foot| foot.force[2]).sum());
        (out.mode, out.recovery, out.picked_up, out.fallen) = (DuckMode::Stand, FallRecoveryBadge::Armed, false, false);
        (out.waypoint, out.skill, out.telemetry.policy_mode) = (None, None, ShortStr::of("training replay"));
        out.telemetry.policy_model = ShortStr::of(&self.name);
        out.forget_tof();
        Some(out)
    }

    /// Lets that duck perform what is on the screen, or says why not.
    pub fn perform(&mut self, now: f64, duck: &DuckSnapshot, stopped: bool, docked: bool) {
        let Ok(program) = self.program.clone() else {
            self.said = "The script has a mistake.".into();
            return;
        };
        let proof = self.current().and_then(|report| report.proof.clone());
        match (Performance::check(&program, proof.as_deref(), duck, stopped, docked), proof) {
            (Ok(()), Some(proof)) => {
                self.said.clear();
                self.performance = Some(Performance::new(proof, duck, now));
            }
            (Err(why), _) => self.said = why,
            (Ok(()), None) => {}
        }
    }

    pub fn is_performing(&self) -> bool {
        self.performance.is_some()
    }

    /// Nothing more is sent, whatever he was doing.
    pub fn stop(&mut self) {
        self.performance = None;
    }

    /// Ends a performance in the middle, with the pose that it ends in anyway.
    pub fn end_performance(&mut self) {
        if let Some(performance) = &mut self.performance {
            performance.end();
        }
    }

    /// What the performing duck is to be sent now: poses of the head, and of the body if it takes them.
    pub fn performed(&mut self, now: f64, duck: &DuckSnapshot, stopped: bool, docked: bool, hands: bool) -> Option<(UiCmd, Option<UiCmd>)> {
        match self.performance.as_mut()?.step(now, duck, stopped, docked, hands) {
            Step::Wait => None,
            Step::Pose(head, body) => Some((head, body)),
            Step::Ends(head, body) => {
                self.performance = None;
                Some((head, body))
            }
            Step::Breaks(why) => {
                (self.performance, self.said) = (None, why.into());
                None
            }
        }
    }

    /// What a wish in words asks to be performed, as in "Elvis, do the victory bow": the name of a
    /// behavior. Other words are for the model.
    pub fn named_in(&self, words: &str) -> Option<String> {
        let plain = |text: &str| text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect::<Vec<_>>();
        let words = plain(words);
        let mut words = &words[..];
        for skipped in ["hey", "elvis", "please"] {
            words = if words.first().is_some_and(|word| word == skipped) { &words[1..] } else { words };
        }
        let (verb, mut wish) = words.split_first()?;
        if !matches!(verb.as_str(), "do" | "perform" | "show") {
            return None;
        }
        for skipped in ["me", "us", "a", "the", "your"] {
            wish = if wish.first().is_some_and(|word| word == skipped) { &wish[1..] } else { wish };
        }
        self.names().find(|name| !wish.is_empty() && plain(name) == wish).map(str::to_string)
    }
}
