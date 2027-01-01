//! What the duck projects: films, models and music written as Splash programs, and pages of the web.
//!
//! [`Projector`] is the one place that knows what is shown. It keeps the last slides, has each built on
//! the task pool, and hands a slide to the screens ([`sink`]) once it was built without a fault. Until
//! then, and after a fault, the slide before it stays there.
//!
//! Work that is called off ends by itself, at once or after a while. It is kept on a [`Bench`] until it
//! has, and nothing new begins while that is full.
pub mod holo;
pub mod model3d;
pub mod motion;
pub mod panel;
pub mod playback;
pub mod presets;
pub mod sink;
pub mod synth;
pub mod view;
pub mod web;

use makepad_motion_draw::evaluated::EvaluationStop;
use makepad_score_live::PrepareControl;
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, TaskPool};
use sink::{DesktopWindowSink, ProjectorSink};
use std::collections::VecDeque;
use std::sync::Arc;

/// So many slides can be gone back to.
const DECK: usize = 32;
/// Longer programs are not read, bytes.
const LONGEST_SOURCE: usize = 64 * 1024;
/// How long a slide may take to be built, s. The engines' own limits end most programs far sooner.
const BUILD_S: f64 = 20.;
/// How long the first picture of a slide that was built may take to be seen, s. A browser may have to be started for it.
const PRESENT_S: f64 = 15.;
/// By then it was told how a slide came out, s.
pub const ANSWER_S: f64 = BUILD_S + PRESENT_S;
/// The most work that may still be ending when another slide is begun.
const MOST_ENDING: usize = 3;
/// The most of an engine's complaints that anybody reads, and that a model is told.
const MOST_FAULTS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideKind {
    Motion,
    Model3d,
    Synth,
    Web,
}

impl SlideKind {
    pub const ALL: [Self; 4] = [Self::Motion, Self::Model3d, Self::Synth, Self::Web];

    pub fn name(self) -> &'static str {
        ["Film", "3D model", "Music", "Web page"][self as usize]
    }
}

/// Whose words a model is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelDialect {
    /// `game.model_new`: coloured shapes, in m.
    Sandbox,
    /// `mod.model`: solid parts, in mm.
    Fab,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopMode {
    #[default]
    Loop,
    /// The last picture stays.
    Once,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProjectorContent {
    /// `duration_s` is the film's own where it is left out.
    Motion { title: String, splash_code: String, caption: String, duration_s: Option<f64>, loop_mode: LoopMode },
    Model3d { title: String, dialect: ModelDialect, splash_code: String, caption: String },
    /// `to_robot`: it sounds from the robot's loudspeaker instead of this computer's.
    Synth { title: String, splash_score: String, caption: String, to_robot: bool },
    /// `typed`: somebody wrote the address here, so it may be on the local network.
    Web { title: String, url: String, caption: String, typed: bool },
}

impl ProjectorContent {
    pub fn kind(&self) -> SlideKind {
        match self {
            Self::Motion { .. } => SlideKind::Motion,
            Self::Model3d { .. } => SlideKind::Model3d,
            Self::Synth { .. } => SlideKind::Synth,
            Self::Web { .. } => SlideKind::Web,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Motion { title, .. } | Self::Model3d { title, .. } | Self::Synth { title, .. } | Self::Web { title, .. } => title,
        }
    }

    pub fn caption(&self) -> &str {
        match self {
            Self::Motion { caption, .. } | Self::Model3d { caption, .. } | Self::Synth { caption, .. } | Self::Web { caption, .. } => caption,
        }
    }

    /// The program, or the address.
    pub fn source(&self) -> &str {
        match self {
            Self::Motion { splash_code, .. } | Self::Model3d { splash_code, .. } => splash_code,
            Self::Synth { splash_score, .. } => splash_score,
            Self::Web { url, .. } => url,
        }
    }

    /// The same with what somebody wrote in the place of its program or address.
    pub fn with_source(&self, text: &str) -> Self {
        let mut new = self.clone();
        match &mut new {
            Self::Motion { splash_code: source, .. } | Self::Model3d { splash_code: source, .. } | Self::Synth { splash_score: source, .. } => *source = text.into(),
            Self::Web { url, typed, .. } => (*url, *typed) = (text.into(), true),
        }
        new
    }
}

/// What the engine made of a slide's program.
pub enum Made {
    Film(motion::Film),
    Model(model3d::Model),
    Music(Arc<synth::Track>),
    /// The address to open.
    Page(String),
}

/// A slide that can be shown.
pub struct ProjectorSlide {
    /// Another one each time that a slide is shown, also when it is the same again.
    pub id: u64,
    pub content: ProjectorContent,
    pub made: Made,
}

/// Calls a slide's work off, whichever engine is at it and wherever it runs.
#[derive(Clone, Default)]
pub struct Cancel {
    pub prepare: PrepareControl,
    /// A film is stopped with this as long as it is shown, too.
    pub films: EvaluationStop,
}

impl Cancel {
    pub fn cancel(&self) {
        self.prepare.cancel();
        self.films.stop();
    }

    pub fn is_cancelled(&self) -> bool {
        self.prepare.is_cancelled()
    }
}

/// A slide to be built.
pub struct Order {
    pub content: ProjectorContent,
    /// Called off when another slide is wanted.
    pub control: Cancel,
}

/// Work that was called off and has not ended yet. It is heard by nobody any more, but it takes memory
/// and a worker, so it counts until it is over.
#[derive(Default)]
pub struct Bench(Vec<Box<dyn Fn() -> bool>>);

impl Bench {
    pub fn retire<T: 'static>(&mut self, task: TaskHandle<T>) {
        if !task.is_finished() {
            self.0.push(Box::new(move || task.is_finished()));
        }
    }

    /// Lets go of what has ended.
    fn sweep(&mut self) {
        self.0.retain(|has_ended| !has_ended());
    }

    fn is_full(&self) -> bool {
        self.0.len() >= MOST_ENDING
    }
}

/// Which emergency stops hold. What sounds by itself stands still meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hold {
    /// That of the duck shown.
    pub all: bool,
    /// That of the robot, for tunes that are meant for it.
    pub robot: bool,
}

/// Why a slide with sound is not shown meanwhile.
pub const HELD: &str = "the E-STOP holds: music and web pages are off until the operator takes it back";

/// An engine's complaints as text, no more than are of use, and without the place in the engine's own source.
fn faults(all: impl IntoIterator<Item = String>) -> String {
    let mut all = all.into_iter().map(|mut line| {
        if let Some(end) = line.find(" (from: ") {
            line.truncate(end);
        }
        line
    });
    let mut text = all.by_ref().take(MOST_FAULTS).collect::<Vec<_>>().join("\n");
    let more = all.count();
    if more > 0 {
        text.push_str(&format!("\nand {more} more"));
    }
    text
}

/// Runs a slide's engine. It may take seconds: never on the screen's thread.
pub fn build(order: &Order) -> Result<Made, String> {
    build_with(order, web::RESOLVE)
}

fn build_with(order: &Order, resolve: web::Resolve) -> Result<Made, String> {
    let control = &order.control;
    let source = order.content.source();
    if control.is_cancelled() {
        return Err("called off".into());
    }
    if source.trim().is_empty() {
        return Err("there is nothing in it to show".into());
    }
    if source.len() > LONGEST_SOURCE {
        return Err(format!("the program is too long: {} of {LONGEST_SOURCE} bytes", source.len()));
    }
    match &order.content {
        ProjectorContent::Motion { splash_code, duration_s, .. } => motion::load(splash_code, *duration_s, control).map(Made::Film),
        ProjectorContent::Model3d { splash_code, dialect, .. } => model3d::build(splash_code, *dialect, &control.prepare).map(Made::Model),
        ProjectorContent::Synth { splash_score, to_robot, .. } => synth::render(splash_score, &control.prepare).map(|mut track| {
            if *to_robot {
                track.robot = synth::for_robot(&track);
            }
            Made::Music(Arc::new(track))
        }),
        ProjectorContent::Web { url, typed: true, .. } => web::read_typed(url).map(Made::Page),
        ProjectorContent::Web { url, typed: false, .. } => web::check_resolved(url, resolve).map(|()| Made::Page(url.clone())),
    }
}

/// How the slide that was last asked for came out.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Building,
    Ready,
    Failed(String),
}

struct Entry {
    content: ProjectorContent,
    /// The order that was given for it last.
    order: u64,
    outcome: Outcome,
}

/// How far a slide has played, and whether it goes on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playhead {
    pub at: f64,
    pub plays: bool,
}

/// Whether anything has come of the slide on the screens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Seen {
    #[default]
    NotYet,
    /// Since then it is waited for, s.
    Since(f64),
    Yes,
    /// It took too long. The slide stays: a hidden window draws nothing, and is no fault of it.
    Late,
}

#[derive(Default)]
pub struct Projector {
    deck: VecDeque<Entry>,
    /// The entry that was asked for last.
    at: usize,
    orders: u64,
    /// Not handed to the pool yet.
    ordered: Option<Order>,
    building: Option<(u64, Cancel)>,
    /// When it has to be built.
    due: Option<f64>,
    job: Option<TaskHandle<Result<Made, String>>>,
    pub bench: Bench,
    hold: Hold,
    seen: Seen,
    screen: DesktopWindowSink,
    others: Vec<Box<dyn ProjectorSink>>,
    pub head: Playhead,
}

impl Projector {
    /// Adds another place to show slides at.
    pub fn attach(&mut self, sink: Box<dyn ProjectorSink>) {
        self.others.push(sink);
    }

    /// The slide on the screens; `None` while the projector stands by.
    pub fn shown(&self) -> Option<&Arc<ProjectorSlide>> {
        self.screen.shown()
    }

    /// The slide that was asked for last, whatever became of it.
    pub fn asked(&self) -> Option<&ProjectorContent> {
        self.deck.get(self.at).map(|entry| &entry.content)
    }

    pub fn is_building(&self) -> bool {
        self.building.is_some()
    }

    /// Why the slide that was asked for last cannot be shown.
    pub fn fault(&self) -> Option<&str> {
        match &self.deck.get(self.at)?.outcome {
            Outcome::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// Which slide of how many.
    pub fn place(&self) -> (usize, usize) {
        ((self.at + 1).min(self.deck.len()), self.deck.len())
    }

    /// Puts a new slide on top of the deck and has it built. Returns the number of the order.
    pub fn show(&mut self, content: ProjectorContent) -> u64 {
        if self.deck.len() == DECK {
            self.deck.pop_front();
        }
        self.deck.push_back(Entry { content, order: 0, outcome: Outcome::Building });
        self.at = self.deck.len() - 1;
        self.order()
    }

    /// Goes to the slide before or after. From standby, back to the one that was there.
    pub fn step(&mut self, by: isize) {
        let to = if self.shown().is_none() && !self.is_building() && self.fault().is_none() && by < 0 { Some(self.at) } else { self.at.checked_add_signed(by) };
        if let Some(to) = to.filter(|to| *to < self.deck.len()) {
            self.at = to;
            self.order();
        }
    }

    pub fn can_step(&self, by: isize) -> bool {
        let is_away = self.shown().is_none() && !self.is_building() && self.fault().is_none();
        !self.deck.is_empty() && (is_away && by < 0 || self.at.checked_add_signed(by).is_some_and(|to| to < self.deck.len()))
    }

    /// Shows the slide from its beginning.
    pub fn replay(&mut self) {
        if self.shown().is_some() && !self.is_building() && self.fault().is_none() {
            self.head = Playhead { at: 0., plays: !self.is_shown_held() };
        } else if !self.deck.is_empty() {
            self.order();
        }
    }

    /// Shows the slide with another program, as a new one.
    pub fn rerun(&mut self, source: &str) {
        if let Some(content) = self.asked().map(|content| content.with_source(source)) {
            self.show(content);
        }
    }

    /// Stands by. The deck stays.
    pub fn clear(&mut self) {
        self.call_off();
        if let Some(entry) = self.deck.get_mut(self.at) {
            entry.outcome = Outcome::Ready;
        }
        self.head = Playhead::default();
        self.screen.clear();
        self.others.iter_mut().for_each(|sink| sink.clear());
    }

    fn call_off(&mut self) {
        if let Some((_, control)) = self.building.take() {
            control.cancel();
        }
        (self.ordered, self.due) = (None, None);
        if let Some(job) = self.job.take() {
            self.bench.retire(job);
        }
    }

    /// Calls off the slide that is built, for this reason.
    fn fail(&mut self, why: String) {
        self.call_off();
        if let Some(entry) = self.deck.get_mut(self.at) {
            entry.outcome = Outcome::Failed(why);
        }
    }

    fn is_held(&self, content: &ProjectorContent) -> bool {
        match content {
            ProjectorContent::Synth { to_robot, .. } => self.hold.all || self.hold.robot && *to_robot,
            ProjectorContent::Web { .. } => self.hold.all,
            _ => false,
        }
    }

    /// Whether what is on the screens may not sound now.
    pub fn is_shown_held(&self) -> bool {
        self.shown().is_some_and(|slide| self.is_held(&slide.content))
    }

    /// Tells it which emergency stops hold, each frame and at once when one is pressed. What sounds ends,
    /// and what would sound once it is built is called off: nothing starts by itself when the stop ends.
    pub fn hold(&mut self, hold: Hold) {
        self.hold = hold;
        if self.is_building() && self.asked().is_some_and(|content| self.is_held(content)) {
            self.fail(HELD.into());
        }
        if self.is_shown_held() {
            let slide = self.shown().map(|slide| (slide.id, slide.content.kind()));
            match slide {
                // A page cannot be told to be silent.
                Some((id, SlideKind::Web)) => self.withdraw(id, HELD.into()),
                _ => self.head.plays = false,
            }
        }
    }

    fn order(&mut self) -> u64 {
        self.call_off();
        self.orders += 1;
        let id = self.orders;
        let is_held = self.asked().is_some_and(|content| self.is_held(content));
        let Some(entry) = self.deck.get_mut(self.at) else { return id };
        (entry.order, entry.outcome) = (id, Outcome::Building);
        if is_held {
            entry.outcome = Outcome::Failed(HELD.into());
            return id;
        }
        let control = Cancel::default();
        self.building = Some((id, control.clone()));
        self.ordered = Some(Order { content: entry.content.clone(), control });
        id
    }

    /// The number of the order that was given last.
    pub fn last_order(&self) -> u64 {
        self.orders
    }

    /// Whether the slide on the screens was seen there, or nothing waits for that any more.
    pub fn is_seen(&self) -> bool {
        self.shown().is_none() || self.seen == Seen::Yes
    }

    /// The slide with that order is seen or heard.
    pub fn saw(&mut self, id: u64) {
        if self.shown().is_some_and(|slide| slide.id == id) {
            self.seen = Seen::Yes;
        }
    }

    /// Takes a slide off the screens that turned out not to be fit for them.
    pub fn withdraw(&mut self, id: u64, why: String) {
        if !self.shown().is_some_and(|slide| slide.id == id) {
            return;
        }
        if let Some(entry) = self.deck.iter_mut().find(|entry| entry.order == id) {
            entry.outcome = Outcome::Failed(why);
        }
        self.head = Playhead::default();
        self.screen.clear();
        self.others.iter_mut().for_each(|sink| sink.clear());
    }

    /// Builds it elsewhere than on the pool.
    #[cfg(test)]
    pub fn take_order(&mut self) -> Option<Order> {
        self.ordered.take()
    }

    /// Takes what came of an order. One that was called off changes nothing. Returns whether it counted.
    pub fn finish(&mut self, id: u64, made: Result<Made, String>) -> bool {
        if self.building.take_if(|(building, _)| *building == id).is_none() {
            return false;
        }
        (self.job, self.due) = (None, None);
        let Some(entry) = self.deck.get_mut(self.at).filter(|entry| entry.order == id) else { return false };
        match made {
            Err(why) => entry.outcome = Outcome::Failed(why),
            Ok(made) => {
                entry.outcome = Outcome::Ready;
                let slide = Arc::new(ProjectorSlide { id, content: entry.content.clone(), made });
                (self.head, self.seen) = (Playhead { at: 0., plays: true }, Seen::NotYet);
                self.screen.present(&slide);
                for sink in &mut self.others {
                    if sink.capabilities().takes(slide.content.kind()) { sink.present(&slide) } else { sink.clear() }
                }
            }
        }
        true
    }

    /// How the order went; `None` while it is built and until it is seen. One that another slide or a clearing overtook failed.
    pub fn outcome(&self, id: u64) -> Option<Result<(), String>> {
        match self.deck.iter().find(|entry| entry.order == id).map(|entry| &entry.outcome) {
            Some(Outcome::Building) if self.building.as_ref().is_some_and(|(building, _)| *building == id) => None,
            Some(Outcome::Ready) if self.shown().is_some_and(|slide| slide.id == id) => match self.seen {
                Seen::Yes => Some(Ok(())),
                Seen::Late => Some(Err("it was built, but nothing of it is seen yet: the projector may be hidden, or still load".into())),
                _ => None,
            },
            Some(Outcome::Failed(why)) => Some(Err(why.clone())),
            _ => Some(Err("another slide was asked for meanwhile, or the projector was cleared".into())),
        }
    }

    /// Hands orders to the pool and takes what it has done. Returns whether anything changed.
    pub fn poll(&mut self, pool: &TaskPool, now: f64) -> bool {
        self.bench.sweep();
        if self.shown().is_some() {
            match self.seen {
                Seen::NotYet => self.seen = Seen::Since(now),
                Seen::Since(then) if now - then > PRESENT_S => self.seen = Seen::Late,
                _ => {}
            }
        }
        let Some(&(id, _)) = self.building.as_ref() else { return false };
        let due = *self.due.get_or_insert(now + BUILD_S);
        if let Some(done) = self.job.as_mut().and_then(TaskHandle::try_take) {
            return self.finish(id, done.unwrap_or_else(|_| Err("the engine broke off over this program".into())));
        }
        if let Some(order) = self.ordered.take_if(|_| !self.bench.is_full()) {
            let work = move || {
                let made = build(&order);
                // Nobody waits for it: it goes here, and not on the screen's thread.
                if order.control.is_cancelled() { Err("called off".into()) } else { made }
            };
            match pool.submit_named(Class::Interactive, "projector", work) {
                Ok(job) => self.job = Some(job),
                Err(e) => return self.finish(id, Err(format!("it cannot be built now: {e:?}"))),
            }
        }
        if now < due {
            return false;
        }
        self.fail(if self.job.is_some() {
            format!("it took longer than {BUILD_S:.0} s; make it simpler")
        } else {
            "the slides before it have not ended yet; try it again in a moment".into()
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::presets::*;
    use super::sink::{NullSink, RecordingSink};
    use super::*;

    fn page(url: &str) -> ProjectorContent {
        ProjectorContent::Web { title: url.into(), url: url.into(), caption: String::new(), typed: false }
    }

    fn settle(projector: &mut Projector) {
        while let Some(order) = projector.take_order() {
            let made = built(&order);
            let id = projector.last_order();
            assert!(projector.finish(id, made));
            projector.saw(id);
        }
    }

    /// As on the pool, in a world where every name leads to a public host.
    fn built(order: &Order) -> Result<Made, String> {
        build_with(order, &|_, _| Ok(vec!["93.184.215.14".parse().unwrap()]))
    }

    fn tune(to_robot: bool) -> ProjectorContent {
        Preset::Chiptune.content(to_robot)
    }

    fn title(projector: &Projector) -> Option<&str> {
        projector.shown().map(|slide| slide.content.title())
    }

    #[test]
    fn complaints_are_few_and_name_no_file_of_the_engine() {
        let all = (1..=9).map(|line| format!("{line}:1: Expected expression (from: engine/src/parser.rs:{line})"));
        let text = faults(all);
        assert!(text.starts_with("1:1: Expected expression\n2:1: ") && text.ends_with("\n6:1: Expected expression\nand 3 more"), "{text}");
        for (kind, content) in [("film", Preset::SolarSystem), ("model", Preset::Rocket), ("part", Preset::DuckBadge), ("tune", Preset::Chiptune)] {
            let order = Order { content: content.content(false).with_source("let x = {\n  a: }"), control: Cancel::default() };
            let why = build(&order).err().unwrap();
            assert!(!why.is_empty() && !why.contains(".rs") && !why.contains(env!("CARGO_MANIFEST_DIR")), "{kind}: {why}");
        }
    }

    #[test]
    fn a_page_that_leads_astray_is_taken_down_and_its_neighbours_stay() {
        let mut projector = Projector::default();
        projector.show(Preset::Rocket.content(false));
        settle(&mut projector);
        let id = projector.show(page("https://example.com/"));
        settle(&mut projector);
        projector.withdraw(id - 1, "late news of another slide".into());
        assert_eq!((title(&projector), projector.fault()), (Some("https://example.com/"), None));
        projector.withdraw(id, "it led to a private address".into());
        assert!(projector.shown().is_none() && !projector.head.plays);
        assert_eq!((projector.fault(), projector.outcome(id)), (Some("it led to a private address"), Some(Err("it led to a private address".into()))));
        projector.step(-1);
        settle(&mut projector);
        assert_eq!((title(&projector), projector.fault()), (Some("Rocket"), None));
    }

    #[test]
    fn every_preset_is_built_and_the_deck_goes_back_and_forth() {
        let mut projector = Projector::default();
        assert!(!projector.can_step(-1) && !projector.can_step(1) && projector.place() == (0, 0));
        for preset in Preset::ALL {
            let id = projector.show(preset.content(false));
            assert_eq!((projector.outcome(id), projector.is_building()), (None, true));
            settle(&mut projector);
            assert_eq!((projector.outcome(id), projector.fault()), (Some(Ok(())), None), "{preset:?}");
            assert_eq!(projector.shown().unwrap().content, preset.content(false));
        }
        assert_eq!(projector.place(), (5, 5));
        assert!(projector.can_step(-1) && !projector.can_step(1));
        projector.step(1);
        assert!(!projector.is_building());
        projector.step(-1);
        assert_eq!(title(&projector), Some("Makepad"), "it stays until the other one is there");
        settle(&mut projector);
        assert_eq!((title(&projector), projector.place()), (Some("Robot Parade"), (4, 5)));
        projector.clear();
        assert!(projector.shown().is_none() && projector.place() == (4, 5));
        projector.step(-1);
        settle(&mut projector);
        assert_eq!(title(&projector), Some("Robot Parade"), "from standby, back to what was there");
    }

    #[test]
    fn the_deck_keeps_the_last_slides_only() {
        let mut projector = Projector::default();
        for i in 0..DECK + 5 {
            projector.show(page(&format!("https://example.com/{i}")));
            settle(&mut projector);
        }
        assert_eq!(projector.place(), (DECK, DECK));
        (0..DECK * 2).for_each(|_| projector.step(-1));
        settle(&mut projector);
        assert_eq!((title(&projector), projector.place()), (Some("https://example.com/5"), (1, DECK)));
    }

    #[test]
    fn a_late_result_of_an_older_order_changes_nothing() {
        let mut projector = Projector::default();
        let first = projector.show(page("https://example.com/1"));
        let old = projector.take_order().unwrap();
        let second = projector.show(page("https://example.com/2"));
        assert!(old.control.is_cancelled() && matches!(built(&old), Err(why) if why == "called off"));
        let new = projector.take_order().unwrap();
        assert!(!projector.finish(first, Ok(Made::Page("https://example.com/1".into()))));
        assert!(projector.shown().is_none() && projector.is_building());
        assert!(matches!(projector.outcome(first), Some(Err(_))) && projector.outcome(second).is_none());
        let made = built(&new);
        assert!(projector.finish(second, made) && !projector.finish(second, Err(String::new())), "once");
        assert_eq!(title(&projector), Some("https://example.com/2"));
        // Clearing calls it off too.
        let third = projector.show(page("https://example.com/3"));
        let order = projector.take_order().unwrap();
        projector.clear();
        let made = Ok(Made::Page("https://example.com/3".into()));
        assert!(order.control.is_cancelled() && !projector.finish(third, made) && projector.shown().is_none());
        assert!(matches!(projector.outcome(third), Some(Err(_))));
    }

    #[test]
    fn a_broken_program_tells_what_is_wrong_and_leaves_the_slide_before_it() {
        let mut projector = Projector::default();
        projector.show(Preset::Rocket.content(false));
        settle(&mut projector);
        let film = |source: &str| ProjectorContent::Motion { title: "x".into(), splash_code: source.into(), caption: String::new(), duration_s: None, loop_mode: LoopMode::Once };
        let model = |dialect, source: &str| ProjectorContent::Model3d { title: "x".into(), dialect, splash_code: source.into(), caption: String::new() };
        let score = |source: &str| ProjectorContent::Synth { title: "x".into(), splash_score: source.into(), caption: String::new(), to_robot: false };
        let long = " ".repeat(LONGEST_SOURCE) + SOLAR_SYSTEM;
        let endless = "use mod.pod.*\nlet game = mod.game\nlet m = game.model_new(\"x\")\nwhile true { }\nm.build()\n";
        let broken = [
            film(""), film("Motion{"), film("nonsense(1"), film(&long), film("use mod.motion.*\nMotion{size: vec2(100, 100) duration: 1.0 layers: [Nothing{}]}"),
            model(ModelDialect::Sandbox, ""), model(ModelDialect::Sandbox, "let game = mod.game\nlet m = game.model_new(\"x\")\nm.nope({})\nm.build()"), model(ModelDialect::Sandbox, "let a = 1"), model(ModelDialect::Sandbox, endless),
            model(ModelDialect::Fab, "}"), model(ModelDialect::Fab, "let a = 1"), model(ModelDialect::Fab, DUCK_BADGE.split_once("teeth").unwrap().0),
            score("Score{"), score("let a = 1"), score("use mod.score.*\nlet clock = Clock{bpm: 120}\nScore{label: \"x\" clock}"),
            page("file:///etc/passwd"), page("http://localhost/"),
        ];
        let count = broken.len();
        for content in broken {
            let words = format!("{:?}", content.source().chars().take(80).collect::<String>());
            let id = projector.show(content);
            settle(&mut projector);
            let fault = projector.fault().unwrap_or_else(|| panic!("nothing is wrong with {words}"));
            assert!(!fault.trim().is_empty() && fault.lines().count() <= 3 * MOST_FAULTS + 1, "{words}: {fault}");
            assert!(matches!(projector.outcome(id), Some(Err(_))));
            assert_eq!(title(&projector), Some("Rocket"));
        }
        // Every one is in the deck, to be mended there.
        assert_eq!(projector.place(), (count + 1, count + 1));
        projector.rerun("https://example.com/");
        settle(&mut projector);
        assert_eq!((title(&projector), projector.fault()), (Some("http://localhost/"), None));
        assert!(matches!(projector.asked(), Some(ProjectorContent::Web { url, typed: true, .. }) if url == "https://example.com/"));
    }

    #[test]
    fn other_projectors_get_the_kinds_of_slides_that_they_take() {
        let recording = RecordingSink::default();
        let mut projector = Projector::default();
        projector.attach(Box::new(NullSink));
        projector.attach(Box::new(recording.clone()));
        let model = projector.show(Preset::Rocket.content(false));
        settle(&mut projector);
        projector.show(page("https://example.com/"));
        settle(&mut projector);
        projector.show(page("file:///etc/passwd"));
        settle(&mut projector);
        projector.clear();
        assert_eq!(*recording.told.borrow(), [Some(model), None, None], "nothing for a slide with a fault");
    }

    #[test]
    fn a_replay_begins_anew_without_building_again() {
        let mut projector = Projector::default();
        projector.show(page("https://example.com/"));
        settle(&mut projector);
        projector.head = Playhead { at: 3., plays: false };
        projector.replay();
        assert_eq!(projector.head, Playhead { at: 0., plays: true });
        assert!(!projector.is_building());
        projector.clear();
        projector.replay();
        assert!(projector.is_building());
    }

    const ALL: Hold = Hold { all: true, robot: true };

    #[test]
    fn an_emergency_stop_ends_what_sounds_and_what_was_about_to() {
        for content in [tune(false), tune(true), page("https://example.com/")] {
            // While it is built: done or not, it does not start, and not when the stop is over either.
            let mut projector = Projector::default();
            let id = projector.show(content.clone());
            let order = projector.take_order().unwrap();
            let made = built(&order);
            projector.hold(ALL);
            assert!(order.control.is_cancelled() && !projector.is_building());
            assert!(!projector.finish(id, made) && projector.shown().is_none() && !projector.head.plays);
            assert_eq!(projector.outcome(id), Some(Err(HELD.into())));
            // Nor does another one begin.
            let id = projector.show(content.clone());
            assert!(projector.take_order().is_none());
            assert_eq!((projector.outcome(id), projector.fault()), (Some(Err(HELD.into())), Some(HELD)));
            projector.hold(Hold::default());
            assert!(projector.take_order().is_none() && projector.shown().is_none());
            // Once it is over, somebody can ask for it again.
            let id = projector.show(content);
            settle(&mut projector);
            assert_eq!(projector.outcome(id), Some(Ok(())));
            assert!(projector.head.plays);
            // While it sounds.
            projector.hold(ALL);
            assert!(!projector.head.plays);
            assert_eq!(projector.shown().is_some(), !matches!(projector.asked(), Some(ProjectorContent::Web { .. })), "a page is closed, a tune stands");
            projector.replay();
            assert!(!projector.head.plays && !projector.is_building());
        }
        // What makes no sound goes on, also while the stop holds.
        let mut projector = Projector::default();
        projector.hold(ALL);
        projector.show(Preset::Rocket.content(false));
        settle(&mut projector);
        projector.hold(ALL);
        assert!(projector.shown().is_some() && projector.head.plays);
    }

    #[test]
    fn a_stopped_robot_gets_no_tune_and_none_falls_back_to_this_computer() {
        let mut projector = Projector::default();
        projector.hold(Hold { all: false, robot: true });
        let id = projector.show(tune(true));
        assert!(projector.take_order().is_none());
        assert_eq!(projector.outcome(id), Some(Err(HELD.into())));
        projector.show(tune(false));
        settle(&mut projector);
        projector.hold(Hold { all: false, robot: true });
        assert!(projector.shown().is_some() && projector.head.plays, "one that was meant for this computer sounds");
    }

    #[test]
    fn a_slide_came_out_well_once_it_is_seen() {
        let cx = makepad_widgets::Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let mut projector = Projector::default();
        let id = projector.show(Preset::Rocket.content(false));
        let order = projector.take_order().unwrap();
        let made = built(&order);
        assert!(projector.finish(id, made));
        projector.poll(&pool, 100.);
        assert_eq!((projector.outcome(id), projector.is_seen()), (None, false));
        projector.saw(id + 1);
        assert_eq!(projector.outcome(id), None);
        projector.poll(&pool, 101. + PRESENT_S);
        assert!(matches!(projector.outcome(id), Some(Err(_))) && projector.shown().is_some(), "late, but there");
        projector.saw(id);
        assert_eq!(projector.outcome(id), Some(Ok(())));
        // What goes wrong before that is told as well.
        let id = projector.show(Preset::Rocket.content(false));
        let order = projector.take_order().unwrap();
        let made = built(&order);
        assert!(projector.finish(id, made));
        projector.withdraw(id, "there is no browser".into());
        assert_eq!(projector.outcome(id), Some(Err("there is no browser".into())));
    }

    #[test]
    fn work_that_was_called_off_counts_until_it_has_ended() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::mpsc::channel;
        let cx = makepad_widgets::Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let mut projector = Projector::default();
        // Work that hears of no end.
        let running = Arc::new(AtomicUsize::new(0));
        let mut ends = Vec::new();
        let mut stubborn = |projector: &mut Projector| {
            let (end, ended) = channel::<()>();
            let count = running.clone();
            count.fetch_add(1, Ordering::AcqRel);
            let job = cx.spawn_worker(move || {
                let _ = ended.recv();
                count.fetch_sub(1, Ordering::AcqRel);
                Err(String::new())
            });
            projector.job = Some(job.unwrap());
            ends.push(end);
        };
        let mut now = 0.;
        for i in 0..MOST_ENDING {
            projector.show(page("https://example.com/"));
            projector.take_order().unwrap();
            stubborn(&mut projector);
            projector.poll(&pool, now);
            now += BUILD_S + 1.;
            assert!(projector.poll(&pool, now), "its time is over");
            assert!(projector.fault().unwrap().contains("longer than") && projector.bench.0.len() == i + 1);
        }
        // Now nothing begins, and the order waits for as long as any other.
        let id = projector.show(Preset::Rocket.content(false));
        for _ in 0..50 {
            projector.poll(&pool, now);
        }
        assert!(projector.job.is_none() && projector.ordered.is_some() && projector.is_building());
        now += BUILD_S + 1.;
        assert!(projector.poll(&pool, now) && matches!(projector.outcome(id), Some(Err(why)) if why.contains("not ended")));
        assert_eq!((projector.bench.0.len(), running.load(Ordering::Acquire)), (MOST_ENDING, MOST_ENDING));
        // One ends, and the next slide is built.
        let id = projector.show(Preset::Rocket.content(false));
        drop(ends.pop());
        let began = std::time::Instant::now();
        while projector.shown().is_none() {
            projector.poll(&pool, now);
            assert!(began.elapsed().as_secs() < 30, "{:?}", projector.fault());
            std::thread::yield_now();
        }
        assert!(projector.shown().unwrap().id == id && projector.bench.0.len() == MOST_ENDING - 1);
        drop(ends);
        while !projector.bench.0.is_empty() {
            projector.poll(&pool, now);
            std::thread::yield_now();
        }
        assert_eq!(running.load(Ordering::Acquire), 0);
    }
}
