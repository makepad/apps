//! The home around the duck: its rooms, lights and scenes, and one place for all that switches them.
//!
//! [`Home`] belongs to the screen: it knows how everything should be, answers at once and waits for
//! nothing. A thread of its own talks to the [`HomeBackend`]s. What cannot be done is told later, with
//! [`HomeEvent::Failed`], and the screen's picture is put right.
//!
//! A backend that is switched off lights nothing, whoever asks. It is only made dark, by "all off".
mod dmx;
mod elvis;
mod hue;
pub(crate) mod store;
pub(crate) mod words;

use crate::ai::tools::Reply;
use makepad_ai_hub::local_llm::ToolSpec;
use makepad_ai_hub::speech::WakeHook;
use makepad_widgets::makepad_platform::thread::{SpawnError, ThreadOptions, ThreadSpawner};
use std::collections::VecDeque;
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::Stored;
pub use words::understand;

/// What is wanted of the home.
#[derive(Clone, Debug, PartialEq)]
pub enum HomeOrder {
    /// `target`: a light or a room; empty for all lights. `level`: 0 to 1.
    Set { target: String, action: Action, level: Option<f32>, color: Option<[u8; 3]> },
    Scene(String),
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    On,
    Off,
    Toggle,
    Dim,
    Brighten,
    /// To the level and the colour given.
    Set,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// The house's rig over Art-Net.
    ArtNet,
    Hue,
    /// The duck itself.
    Elvis,
}

impl Backend {
    pub const ALL: [Self; 3] = [Self::ArtNet, Self::Hue, Self::Elvis];

    pub fn name(self) -> &'static str {
        match self {
            Self::ArtNet => "Art-Net rig",
            Self::Hue => "Philips Hue",
            Self::Elvis => "Elvis",
        }
    }

    /// Why it does nothing.
    fn refusal(self) -> String {
        format!("{}{} is switched off on my Home page.", if self == Self::ArtNet { "The " } else { "" }, self.name())
    }

    /// Its name in the file and before its devices' numbers.
    fn key(self) -> &'static str {
        match self {
            Self::ArtNet => "artnet",
            Self::Hue => "hue",
            Self::Elvis => "elvis",
        }
    }
}

/// What a device can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Switch,
    /// One colour, any level.
    Dimmer,
    /// White, from warm to cool.
    White,
    Color,
}

impl DeviceKind {
    pub fn has_level(self) -> bool {
        self != Self::Switch
    }

    pub fn has_color(self) -> bool {
        matches!(self, Self::White | Self::Color)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HomeDevice {
    /// Its backend's key and its number there, as in `hue:3`.
    pub id: String,
    pub name: String,
    /// Empty where it is in none.
    pub room: String,
    pub kind: DeviceKind,
    pub is_on: bool,
    /// 0 to 1; kept while it is off.
    pub level: f32,
    /// As far as it is known.
    pub color: Option<[u8; 3]>,
    pub backend: Backend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub name: String,
    /// Places in [`HomeView::devices`].
    pub devices: Vec<usize>,
}

/// How a scene lights the home.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mood {
    Off,
    All(f32, [u8; 3]),
    /// Each light another colour.
    Colors(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HomeScene {
    pub name: &'static str,
    mood: Mood,
    /// What the duck does with it.
    pub elvis: ElvisOrder,
    says: &'static str,
}

/// What the home wishes of the duck itself. The app does it, as far as the duck may move.
#[derive(Clone, Debug, PartialEq)]
pub enum ElvisOrder {
    Lamp([u8; 3]),
    Dance,
    Sleep,
    Wake,
    /// The projector is wanted, for this.
    ShowMovie(String),
}

fn scenes() -> Vec<HomeScene> {
    vec![
        HomeScene { name: "Morning", mood: Mood::All(1., [255, 226, 190]), elvis: ElvisOrder::Wake, says: "Good morning! Rise and shine!" },
        HomeScene { name: "Cozy", mood: Mood::All(0.4, [255, 150, 60]), elvis: ElvisOrder::Lamp([255, 150, 20]), says: "Mmm, nice and cozy!" },
        HomeScene { name: "Movie Night", mood: Mood::All(0.1, [255, 130, 50]), elvis: ElvisOrder::ShowMovie("movie night".into()), says: "Movie night! Get the popcorn!" },
        HomeScene { name: "Party", mood: Mood::Colors(1.), elvis: ElvisOrder::Dance, says: "Party time!" },
        HomeScene { name: "All Off", mood: Mood::Off, elvis: ElvisOrder::Sleep, says: "All off. Good night!" },
    ]
}

const PARTY: [[u8; 3]; 6] = [[255, 0, 90], [0, 120, 255], [255, 160, 0], [120, 0, 255], [0, 255, 120], [255, 0, 220]];

#[derive(Clone, Debug, PartialEq)]
pub struct BackendView {
    pub backend: Backend,
    pub enabled: bool,
    pub status: String,
}

/// The home as the screen shows it.
#[derive(Clone, Debug)]
pub struct HomeView {
    pub rooms: Vec<Room>,
    /// Also those of backends that are switched off, see [`Self::is_enabled`].
    pub devices: Vec<HomeDevice>,
    pub scenes: Vec<HomeScene>,
    pub backends: Vec<BackendView>,
    /// The Hue bridge's, or empty.
    pub hue_address: String,
    pub is_pairing: bool,
}

impl HomeView {
    pub fn is_enabled(&self, backend: Backend) -> bool {
        self.backends.iter().any(|view| view.backend == backend && view.enabled)
    }

    /// Whether a device is lit though its backend was switched off meanwhile.
    fn is_left_on(&self, device: &HomeDevice) -> bool {
        device.is_on && !self.is_enabled(device.backend)
    }

    /// The lights that "the lights" means: not the duck's own.
    fn all_lights(&self) -> Vec<usize> {
        (0..self.devices.len()).filter(|i| self.devices[*i].backend != Backend::Elvis && self.is_enabled(self.devices[*i].backend)).collect()
    }

    /// Sorts the devices into their rooms, by their first appearance.
    fn sort_rooms(&mut self) {
        self.rooms.clear();
        for (i, device) in self.devices.iter().enumerate().filter(|(_, device)| !device.room.is_empty()) {
            match self.rooms.iter_mut().find(|room| room.name.eq_ignore_ascii_case(&device.room)) {
                Some(room) => room.devices.push(i),
                None => self.rooms.push(Room { name: device.room.clone(), devices: vec![i] }),
            }
        }
    }
}

/// How one device should be from now on; `None` leaves a thing as it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub id: String,
    pub on: bool,
    pub level: Option<f32>,
    pub color: Option<[u8; 3]>,
}

impl Want {
    /// Leaves its place in the queue to a newer one for the same device.
    fn join(&mut self, newer: Want) {
        (self.on, self.level, self.color) = (newer.on, newer.level.or(self.level), newer.color.or(self.color));
    }

    fn put(&self, device: &mut HomeDevice) {
        device.is_on = self.on;
        device.level = self.level.unwrap_or(device.level);
        device.color = self.color.or(device.color);
    }
}

/// Adds them; of two for the same device one is made.
fn join(wants: &mut Vec<Want>, new: Vec<Want>) {
    for new in new {
        match wants.iter_mut().find(|want| want.id == new.id) {
            Some(want) => want.join(new),
            None => wants.push(new),
        }
    }
}

/// What a bridge gave whom it was paired with: a secret.
pub struct Grant(String);

pub enum Pairing {
    /// Ask again in a second.
    Waits,
    /// Nothing is changed by it until it is [accepted](HomeBackend::accept).
    Done(Grant),
    Fails(String),
}

/// Something that switches devices. All of it runs on the home's own thread and may take its time, a
/// few seconds at most.
pub trait HomeBackend: Send {
    fn backend(&self) -> Backend;
    /// Reads its own settings. `known`: its devices as they were last. Returns whether it was set up, which
    /// switches it on where the operator has not said otherwise.
    fn load(&mut self, known: Vec<HomeDevice>) -> bool;
    fn enable(&mut self, _on: bool) {}
    /// Looks at how its devices are now.
    fn refresh(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// How often to look while it is on, or never.
    fn refresh_every(&self) -> Option<Duration> {
        None
    }
    /// Each device at most once.
    fn apply(&mut self, wants: &[Want], out: &mut Vec<HomeEvent>) -> Result<(), String>;
    /// As they were known to be last.
    fn devices(&self) -> &[HomeDevice];
    fn status(&self) -> String;
    fn address(&self) -> String {
        String::new()
    }
    fn set_address(&mut self, _address: &str) -> Result<(), String> {
        Err("this has no address".into())
    }
    fn pair(&mut self) -> Pairing {
        Pairing::Fails("this needs no pairing".into())
    }
    /// Uses it from now on, and writes nothing down: until [`Self::keep`], [`Self::load`] takes it back.
    fn accept(&mut self, _grant: Grant) {}
    /// Writes down what was accepted.
    fn keep(&mut self) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HomeEvent {
    /// The [`HomeView`] is another one.
    Changed,
    /// Something did not work: words to speak.
    Failed(String),
    /// With so many lights.
    Paired(Backend, usize),
    Elvis(ElvisOrder),
}

#[derive(Debug)]
enum Job {
    /// All of one order, so that a group of lights can change at one moment.
    Want(Vec<Want>),
    Enable(Backend, bool),
    Address(Backend, String),
    /// With the one at this address, if there is a new one; and its number, see [`Home::pairings`].
    Pair(Backend, Option<String>, u64),
    Save(Stored),
}

/// What the home's thread tells.
enum News {
    Loaded(Stored),
    /// As it is after the job with that number.
    State { after: u64, view: BackendView, devices: Vec<HomeDevice>, address: String, pairing: Option<u64> },
    /// The pairing with that number is done, with so many lights.
    Paired(u64, Backend, usize),
    Event(HomeEvent),
}

/// Jobs under way; what finds no room waits on the screen's side, where newer ones take the place of older.
const JOBS: usize = 64;
const PAIR_FOR: Duration = Duration::from_secs(30);
const PAIR_EVERY: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 1000 });
/// The step of "dim" and "brighter" without a number.
const STEP: f32 = 0.3;
const DARKEST: f32 = 0.1;

pub struct Home {
    view: HomeView,
    jobs: SyncSender<(u64, Job)>,
    news: Receiver<News>,
    waiting: VecDeque<Job>,
    /// Counts the jobs handed over.
    sent: u64,
    /// Counts the pairings that were begun and called off. A bridge can take seconds to answer, and its answer to
    /// one that is over by then counts no more.
    pairings: Arc<AtomicU64>,
    events: Vec<HomeEvent>,
}

/// All backends, none of them on, and no devices.
#[cfg(test)]
pub fn view_for_tests() -> HomeView {
    Home::with(Backend::ALL.into_iter()).0.view
}

impl Home {
    pub fn spawn(spawner: &ThreadSpawner, dir: PathBuf, wake: WakeHook) -> Result<Self, SpawnError> {
        let backends: Vec<Box<dyn HomeBackend>> =
            vec![Box::new(dmx::ArtNetDmxBackend::new(dir.join("dmx"))), Box::new(hue::PhilipsHueBackend::new(dir.clone())), Box::new(elvis::ElvisEntityBackend::default())];
        let (home, ends) = Self::with(backends.iter().map(|backend| backend.backend()));
        let options = ThreadOptions { name: Some("duck-home".into()), ..Default::default() };
        spawner.spawn_worker(options, move || ends.run(dir, backends, wake))?.detach();
        Ok(home)
    }

    fn with(backends: impl Iterator<Item = Backend>) -> (Self, Ends) {
        let ((jobs, taken), (tell, news)) = (sync_channel(JOBS), sync_channel(JOBS));
        let backends = backends.map(|backend| BackendView { backend, enabled: false, status: String::new() }).collect();
        let view = HomeView { rooms: Vec::new(), devices: Vec::new(), scenes: scenes(), backends, hue_address: String::new(), is_pairing: false };
        let pairings = Arc::new(AtomicU64::new(0));
        (Self { view, jobs, news, waiting: VecDeque::new(), sent: 0, pairings: pairings.clone(), events: Vec::new() }, Ends { jobs: taken, news: tell, pairings })
    }

    pub fn view(&self) -> &HomeView {
        &self.view
    }

    /// Does it and answers in words to speak. Whether the lights obeyed is known only later.
    pub fn order(&mut self, order: &HomeOrder) -> Result<String, String> {
        match order {
            HomeOrder::Status => Ok(self.told()),
            HomeOrder::Scene(name) => self.play_scene(name),
            HomeOrder::Set { target, action, level, color } => {
                let level = level.filter(|level| level.is_finite()).map(|level| level.clamp(0., 1.));
                let (of, name) = words::find(&self.view, target)?;
                let any_on = of.iter().any(|i| self.view.devices[*i].is_on);
                let action = if *action == Action::Toggle { if any_on { Action::Off } else { Action::On } } else { *action };
                let wants: Vec<_> = of.iter().filter_map(|i| want(&self.view.devices[*i], action, level, *color, any_on)).collect();
                if wants.is_empty() {
                    return Err(format!("{name} cannot do that."));
                }
                let is_off = wants.iter().all(|want| !want.on);
                self.change(wants);
                Ok(match (action, color) {
                    _ if is_off => format!("{name} off!"),
                    (Action::Dim, _) => format!("{name} dimmed!"),
                    (Action::Brighten, _) => format!("{name} brighter!"),
                    (_, Some(_)) => "Ooh, pretty colour!".into(),
                    (Action::Set, _) => format!("{name} set!"),
                    _ => format!("{name} on!"),
                })
            }
        }
    }

    /// One light by its number, from the panel. What is `None` stays as it is.
    pub fn set(&mut self, id: &str, on: bool, level: Option<f32>, color: Option<[u8; 3]>) {
        if let Some(device) = self.view.devices.iter().find(|device| device.id == id) {
            if !self.view.is_enabled(device.backend) {
                // The panel is drawn again as it was.
                self.events.extend([HomeEvent::Changed, HomeEvent::Failed(device.backend.refusal())]);
                return;
            }
            let level = level.filter(|level| device.kind.has_level() && level.is_finite()).map(|level| level.clamp(0., 1.));
            let color = color.filter(|_| device.kind.has_color());
            self.change(vec![Want { id: id.into(), on, level, color }]);
        }
    }

    fn play_scene(&mut self, name: &str) -> Result<String, String> {
        let same = |scene: &&HomeScene| words::plain(scene.name) == words::plain(name).replace("cosy", "cozy");
        let Some(scene) = self.view.scenes.iter().find(same).cloned() else {
            let names: Vec<_> = self.view.scenes.iter().map(|scene| scene.name).collect();
            return Err(format!("I know no scene {name:?}, only {}.", names.join(", ")));
        };
        // "All off" also reaches the duck's lamp, and whatever was left on when its backend was switched off.
        let is_lit = |i: &usize| self.view.devices[*i].backend == Backend::Elvis || self.view.is_left_on(&self.view.devices[*i]);
        let of = self.view.all_lights().into_iter().chain((0..self.view.devices.len()).filter(|i| scene.mood == Mood::Off && is_lit(i)));
        let wants = of.enumerate().filter_map(|(n, i)| {
            let device = &self.view.devices[i];
            match scene.mood {
                Mood::Off => want(device, Action::Off, None, None, true),
                Mood::All(level, color) => want(device, Action::On, Some(level), Some(color), true),
                Mood::Colors(level) => want(device, Action::On, Some(level), Some(PARTY[n % PARTY.len()]), true),
            }
        });
        let wants = wants.collect();
        self.change(wants);
        self.events.push(HomeEvent::Elvis(scene.elvis));
        Ok(scene.says.into())
    }

    /// Shows it so and has it done.
    fn change(&mut self, wants: Vec<Want>) {
        for want in &wants {
            if let Some(device) = self.view.devices.iter_mut().find(|device| device.id == want.id) {
                want.put(device);
            }
        }
        if !wants.is_empty() {
            self.send(Job::Want(wants));
        }
        self.save();
    }

    fn save(&mut self) {
        self.events.push(HomeEvent::Changed);
        let enabled = self.view.backends.iter().map(|view| (view.backend, view.enabled)).collect();
        self.send(Job::Save(Stored { enabled, devices: self.view.devices.clone() }));
    }

    fn send(&mut self, job: Job) {
        // Only what nothing else was asked after may be replaced: the order of the others counts.
        let from = self.waiting.iter().rposition(|kept| !matches!(kept, Job::Want(_) | Job::Save(_))).map_or(0, |at| at + 1);
        let same = self.waiting.iter_mut().skip(from).find(|kept| match (kept, &job) {
            (Job::Want(_), Job::Want(_)) | (Job::Save(_), Job::Save(_)) => true,
            _ => false,
        });
        match (same, job) {
            (Some(Job::Want(kept)), Job::Want(new)) => join(kept, new),
            (Some(kept), job) => *kept = job,
            (None, job) => self.waiting.push_back(job),
        }
        self.flush();
    }

    fn flush(&mut self) {
        while let Some(job) = self.waiting.pop_front() {
            // A save changes nothing that a backend could tell of.
            let number = self.sent + u64::from(!matches!(job, Job::Save(_)));
            match self.jobs.try_send((number, job)) {
                Ok(()) => self.sent = number,
                Err(TrySendError::Full((_, job))) => return self.waiting.push_front(job),
                // Its thread is gone with the app.
                Err(TrySendError::Disconnected(_)) => return self.waiting.clear(),
            }
        }
    }

    /// Switches a backend on or off. One that is on sends nothing by itself.
    pub fn set_enabled(&mut self, backend: Backend, on: bool) {
        let Some(view) = self.view.backends.iter_mut().find(|view| view.backend == backend) else { return };
        view.enabled = on;
        if !on && backend == Backend::Hue {
            self.call_pairing_off();
        }
        self.send(Job::Enable(backend, on));
        self.save();
    }

    /// Where the Hue bridge is, as the operator has typed it.
    pub fn set_hue_address(&mut self, address: &str) {
        self.call_pairing_off();
        self.send(Job::Address(Backend::Hue, address.trim().into()));
    }

    /// Whoever switches the bridge off or looks for another one does not want it paired any more. Returns the
    /// number of the next pairing.
    fn call_pairing_off(&mut self) -> u64 {
        self.view.is_pairing = false;
        self.pairings.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Makes friends with the bridge while its button is pressed; tries for half a minute.
    /// `address`: where it is, if that is another place than before.
    pub fn pair_hue(&mut self, address: Option<&str>) {
        let number = self.call_pairing_off();
        self.view.is_pairing = true;
        self.events.push(HomeEvent::Changed);
        self.send(Job::Pair(Backend::Hue, address.map(|address| address.trim().into()), number));
    }

    /// Takes the news in; call it every frame.
    pub fn poll(&mut self, out: &mut Vec<HomeEvent>) {
        self.flush();
        while let Ok(news) = self.news.try_recv() {
            self.hear(news);
        }
        // Many small changes are one.
        if self.events.contains(&HomeEvent::Changed) {
            self.events.retain(|event| *event != HomeEvent::Changed);
            out.push(HomeEvent::Changed);
        }
        out.append(&mut self.events);
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Loaded(stored) => {
                for (backend, enabled) in stored.enabled {
                    // Unless it was switched meanwhile.
                    if let Some(view) = self.view.backends.iter_mut().find(|view| view.backend == backend && self.sent == 0) {
                        view.enabled = enabled;
                    }
                }
                self.view.devices = stored.devices;
            }
            News::State { after, view, devices, address, pairing } => {
                if view.backend == Backend::Hue {
                    self.view.hue_address = address;
                    self.view.is_pairing = pairing == Some(self.pairings.load(Ordering::Acquire));
                }
                // What was asked for since then is not in it yet; another one follows.
                let is_newest = after == self.sent && self.waiting.iter().all(|job| matches!(job, Job::Save(_)));
                if let Some(kept) = self.view.backends.iter_mut().find(|kept| kept.backend == view.backend) {
                    kept.status = view.status;
                    if is_newest {
                        kept.enabled = view.enabled;
                    }
                }
                let is_same = self.view.devices.iter().filter(|device| device.backend == view.backend).eq(devices.iter());
                if is_newest && !is_same {
                    let at = self.view.devices.iter().position(|device| device.backend == view.backend).unwrap_or(self.view.devices.len());
                    self.view.devices.retain(|device| device.backend != view.backend);
                    let at = at.min(self.view.devices.len());
                    self.view.devices.splice(at..at, devices);
                    self.save();
                }
            }
            // It may have been called off while this was on its way.
            News::Paired(number, backend, count) => {
                if number == self.pairings.load(Ordering::Acquire) {
                    self.events.push(HomeEvent::Paired(backend, count));
                }
            }
            News::Event(event) => self.events.push(event),
        }
        self.view.sort_rooms();
        self.events.push(HomeEvent::Changed);
    }

    /// The home in words, for the duck to tell.
    fn told(&self) -> String {
        let on: Vec<_> = self.view.all_lights().into_iter().filter(|i| self.view.devices[*i].is_on).map(|i| self.view.devices[i].name.as_str()).collect();
        match on.len() {
            _ if self.view.all_lights().is_empty() => words::NO_LIGHTS.into(),
            0 => "All the lights are off.".into(),
            1..=3 => format!("On now: {}.", on.join(", ")),
            count => format!("{count} lights are on."),
        }
    }

    pub fn specs() -> Vec<ToolSpec> {
        words::specs()
    }

    /// Answers a tool of the home; `None` for any other.
    pub fn call(&mut self, name: &str, args: &[(String, String)]) -> Option<Reply> {
        let order = match words::read_call(name, args)? {
            Ok(order) => order,
            Err(why) => return Some((why, true)),
        };
        Some(match &order {
            HomeOrder::Status => (self.report(), false),
            _ => match self.order(&order) {
                Ok(done) => (format!("asked for; say something like: {done}"), false),
                Err(why) => (why, true),
            },
        })
    }

    /// All there is to know, for the model.
    fn report(&self) -> String {
        let mut out = String::new();
        for device in self.view.devices.iter().filter(|device| self.view.is_enabled(device.backend)) {
            let _ = write!(out, "{}{}{}: {}", device.name, if device.room.is_empty() { "" } else { " in " }, device.room, if device.is_on { "on" } else { "off" });
            if device.is_on && device.kind.has_level() {
                let _ = write!(out, " at {:.0}%", device.level * 100.);
            }
            out.push_str("; ");
        }
        let scenes: Vec<_> = self.view.scenes.iter().map(|scene| scene.name).collect();
        let _ = write!(out, "scenes: {}", scenes.join(", "));
        for view in self.view.backends.iter().filter(|view| !view.status.is_empty()) {
            let _ = write!(out, "; {}: {}", view.backend.name(), view.status);
        }
        out
    }
}

/// What an action means for a device, or `None` if nothing. `any_on`: among those it was said to.
fn want(device: &HomeDevice, action: Action, level: Option<f32>, color: Option<[u8; 3]>, any_on: bool) -> Option<Want> {
    let is_plain = matches!(action, Action::On | Action::Off);
    if !device.kind.has_level() && !is_plain && color.is_none() && level.is_none_or(|level| level > 0.) {
        return None;
    }
    let to = match action {
        // Those that are off stay so while others are on.
        Action::Dim if any_on && !device.is_on => return None,
        Action::Dim if !device.is_on => Some(level.unwrap_or(STEP)),
        Action::Dim => Some(level.unwrap_or((device.level - STEP).max(DARKEST))),
        Action::Brighten => Some(level.unwrap_or(if device.is_on { (device.level + STEP).min(1.) } else { 1. })),
        // One that was dimmed to nothing would seem broken.
        Action::On if level.is_none() && device.level < DARKEST => Some(1.),
        Action::Off => None,
        _ => level,
    };
    let on = action != Action::Off && to != Some(0.);
    Some(Want { id: device.id.clone(), on, level: to.filter(|level| *level > 0. && device.kind.has_level()), color: color.filter(|_| on && device.kind.has_color()) })
}

/// The home's thread's ends of the queues.
struct Ends {
    jobs: Receiver<(u64, Job)>,
    news: SyncSender<News>,
    pairings: Arc<AtomicU64>,
}

impl Ends {
    fn run(self, dir: PathBuf, backends: Vec<Box<dyn HomeBackend>>, wake: WakeHook) {
        let mut works = Works { dir, backends: Vec::new(), news: self.news, wake, after: 0, pairing: None, pairings: self.pairings };
        works.load(backends);
        loop {
            let now = Instant::now();
            let due = works.backends.iter().filter_map(|of| of.due).chain(works.pairing.map(|pairing| pairing.next)).min();
            let first = match due {
                Some(due) => self.jobs.recv_timeout(due.saturating_duration_since(now)),
                None => self.jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match first {
                Ok(first) => works.work(std::iter::once(first).chain(self.jobs.try_iter())),
                Err(RecvTimeoutError::Timeout) => works.look(Instant::now()),
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if works.is_over() {
                return;
            }
        }
    }
}

struct Hosted {
    backend: Box<dyn HomeBackend>,
    enabled: bool,
    /// When its devices are looked at next.
    due: Option<Instant>,
    /// What went wrong last, until something works.
    trouble: Option<String>,
}

#[derive(Clone, Copy)]
struct PairingWith {
    backend: Backend,
    /// Its number among [`Home::pairings`].
    number: u64,
    /// When it is tried next, and until when.
    next: Instant,
    until: Instant,
}

struct Works {
    dir: PathBuf,
    backends: Vec<Hosted>,
    news: SyncSender<News>,
    wake: WakeHook,
    /// The number of the last job that was done.
    after: u64,
    pairing: Option<PairingWith>,
    pairings: Arc<AtomicU64>,
}

impl Works {
    /// Nobody listens any more.
    fn is_over(&self) -> bool {
        self.backends.is_empty()
    }

    fn tell(&mut self, news: News) {
        if self.news.send(news).is_err() {
            self.backends.clear();
        }
        (self.wake)();
    }

    fn load(&mut self, backends: Vec<Box<dyn HomeBackend>>) {
        let stored = store::load(&self.dir).unwrap_or_else(|why| {
            self.tell(News::Event(HomeEvent::Failed(format!("I cannot read how the home was: {why}"))));
            Stored::default()
        });
        for mut backend in backends {
            let of = backend.backend();
            let is_set_up = backend.load(stored.devices.iter().filter(|device| device.backend == of).cloned().collect());
            let enabled = stored.enabled.iter().find(|(kept, _)| *kept == of).map_or(is_set_up, |(_, enabled)| *enabled);
            self.backends.push(Hosted { due: (enabled && backend.refresh_every().is_some()).then(Instant::now), backend, enabled, trouble: None });
        }
        let enabled = self.backends.iter().map(|of| (of.backend.backend(), of.enabled)).collect();
        let devices = self.backends.iter().flat_map(|of| of.backend.devices().to_vec()).collect();
        self.tell(News::Loaded(Stored { enabled, devices }));
        (0..self.backends.len()).for_each(|i| self.tell_state(i));
    }

    fn tell_state(&mut self, i: usize) {
        let Some(of) = self.backends.get(i) else { return };
        let backend = of.backend.backend();
        let view = BackendView { backend, enabled: of.enabled, status: of.trouble.clone().unwrap_or_else(|| of.backend.status()) };
        let pairing = self.pairing.filter(|pairing| pairing.backend == backend).map(|pairing| pairing.number);
        self.tell(News::State { after: self.after, view, devices: of.backend.devices().to_vec(), address: of.backend.address(), pairing });
    }

    fn work(&mut self, jobs: impl Iterator<Item = (u64, Job)>) {
        let (mut wants, mut save) = (Vec::<Want>::new(), None);
        for (number, job) in jobs {
            if !matches!(job, Job::Want(_) | Job::Save(_)) {
                self.apply(&mut wants);
            }
            self.after = number;
            match job {
                Job::Want(new) => join(&mut wants, new),
                Job::Save(stored) => save = Some(stored),
                Job::Enable(backend, on) => {
                    self.pairing.take_if(|pairing| !on && pairing.backend == backend);
                    self.with(backend, |of| {
                        (of.enabled, of.trouble) = (on, None);
                        of.backend.enable(on);
                        of.due = (on && of.backend.refresh_every().is_some()).then(Instant::now);
                        Ok(())
                    });
                }
                Job::Address(backend, address) => {
                    self.pairing.take_if(|pairing| pairing.backend == backend);
                    self.with(backend, |of| of.backend.set_address(&address));
                }
                Job::Pair(backend, address, number) => {
                    self.pairing = None;
                    let mut is_there = true;
                    if let Some(address) = address {
                        self.with(backend, |of| of.backend.set_address(&address).inspect_err(|_| is_there = false));
                    }
                    if !is_there {
                        continue;
                    }
                    let now = Instant::now();
                    self.pairing = Some(PairingWith { backend, number, next: now, until: now + PAIR_FOR });
                    self.pair(now);
                }
            }
        }
        self.apply(&mut wants);
        if let Some(Err(why)) = save.map(|stored| store::save(&self.dir, store::HOME, &stored.to_json())) {
            self.tell(News::Event(HomeEvent::Failed(format!("I could not write down how the home is: {why}"))));
        }
        self.look(Instant::now());
    }

    /// Does something with a backend and tells how it is then.
    fn with(&mut self, backend: Backend, act: impl FnOnce(&mut Hosted) -> Result<(), String>) {
        let Some(i) = self.backends.iter().position(|of| of.backend.backend() == backend) else { return };
        let of = &mut self.backends[i];
        of.trouble = act(of).err();
        if let Some(why) = of.trouble.clone() {
            self.tell(News::Event(HomeEvent::Failed(why)));
        }
        self.tell_state(i);
    }

    fn apply(&mut self, wants: &mut Vec<Want>) {
        for backend in Backend::ALL {
            let (ours, others) = std::mem::take(wants).into_iter().partition::<Vec<_>, _>(|want| want.id.split_once(':').is_some_and(|(of, _)| of == backend.key()));
            *wants = others;
            if ours.is_empty() {
                continue;
            }
            let mut out = Vec::new();
            self.with(backend, |of| {
                // It may have been switched off since they were asked for.
                if !of.enabled && ours.iter().any(|want| want.on) {
                    return Err(backend.refusal());
                }
                of.backend.apply(&ours, &mut out)
            });
            out.into_iter().for_each(|event| self.tell(News::Event(event)));
        }
        wants.clear();
    }

    /// Does what time brings: looks at the devices, and pairs on.
    fn look(&mut self, now: Instant) {
        if self.pairing.is_some_and(|pairing| pairing.next <= now) {
            self.pair(now);
        }
        for i in 0..self.backends.len() {
            let Some(of) = self.backends.get_mut(i).filter(|of| of.due.is_some_and(|due| due <= now)) else { continue };
            // Nobody asked, so nobody is told aloud.
            of.trouble = of.backend.refresh().err();
            of.due = of.backend.refresh_every().map(|every| Instant::now() + every);
            self.tell_state(i);
        }
    }

    fn pair(&mut self, now: Instant) {
        let Some(PairingWith { backend: with, number, until, .. }) = self.pairing else { return };
        let Some(i) = self.backends.iter().position(|of| of.backend.backend() == with) else { return };
        let is_over = || self.pairings.load(Ordering::Acquire) != number;
        // Before the bridge is asked, and again once it has answered: what was called off brings nothing with it.
        let answer = if is_over() { None } else { Some(self.backends[i].backend.pair()).filter(|_| !is_over()) };
        let Some(answer) = answer else {
            self.pairing = None;
            return self.tell_state(i);
        };
        let of = &mut self.backends[i];
        let why = match answer {
            Pairing::Waits if now < until => {
                self.pairing = Some(PairingWith { backend: with, number, next: Instant::now() + PAIR_EVERY, until });
                return self.tell_state(i);
            }
            Pairing::Done(grant) => {
                let before = of.backend.devices().to_vec();
                of.backend.accept(grant);
                // The lights take seconds to come, in which it can still be called off. Only then is it written down.
                let trouble = of.backend.refresh().err();
                let kept = (!is_over()).then(|| of.backend.keep());
                match kept {
                    Some(Ok(())) => {
                        (of.enabled, of.trouble) = (true, trouble);
                        of.due = of.backend.refresh_every().map(|every| Instant::now() + every);
                        let count = of.backend.devices().len();
                        self.pairing = None;
                        self.tell_state(i);
                        return self.tell(News::Paired(number, with, count));
                    }
                    Some(Err(why)) => {
                        of.backend.load(before);
                        why
                    }
                    None => {
                        of.backend.load(before);
                        self.pairing = None;
                        return self.tell_state(i);
                    }
                }
            }
            Pairing::Waits => "Nobody pressed the button on the bridge. Press it, then pair again.".to_string(),
            Pairing::Fails(why) => why,
        };
        of.trouble = Some(why.clone());
        self.pairing = None;
        self.tell_state(i);
        self.tell(News::Event(HomeEvent::Failed(why)));
    }
}

#[cfg(test)]
mod tests;
