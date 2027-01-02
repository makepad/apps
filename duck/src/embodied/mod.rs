//! Who thinks for the duck: the models of this computer, or, where the operator lets it, an agent from outside that
//! gets the duck's pictures and what it hears, and sends it about.
//!
//! An agent holds a [`MindLease`]: one at a time, for as long as it goes on asking. All it can do is in three
//! requests, see [`remote`]: to perceive, to act and to wait for an event. What it wants done becomes calls of the
//! tools that the local model has ([`act`]), so each passes the same gates; nothing here moves the duck.
//!
//! Everything happens on the screen's thread, a little in each frame, and nothing waits there: a request that must
//! wait is put down in [`Mind`] and answered from a later frame.
pub mod act;
pub mod frames;
pub mod frontiers;
pub mod remote;

use crate::ai::tools::{objects, Now};
use crate::companion::host::{Idle, Trackers};
use crate::companion::play_modes::Play;
use crate::types::{DuckSnapshot, DuckSource};
use crate::world::entities::{EntityId, EntityKind};
use crate::world::tools::refusal;
use crate::world::WorldSnapshot;
use act::{ActSkill, Args, Uses};
use fab_microduck::imu::roll_pitch_yaw;
use frames::{FrameRing, FrameSlot};
use makepad_strict_json::{obj, s, Value};
use makepad_widgets::makepad_platform::thread::TaskHandle;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

/// Whose mind the duck has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MindMode {
    /// The quick model of this computer's hub.
    #[default]
    LocalFast,
    /// The same, and the large one for what needs a plan, a close look or a long explanation. Nothing leaves here either.
    LocalDeep26B,
    /// An agent from outside. It gets pictures.
    EmbodiedAgent,
    /// The local hub listens and speaks concurrently.
    OmniDuplex,
}

impl MindMode {
    pub const ALL: [Self; 4] = [Self::LocalFast, Self::LocalDeep26B, Self::EmbodiedAgent, Self::OmniDuplex];

    pub fn name(self) -> &'static str {
        match self {
            Self::LocalFast => "LocalFast",
            Self::LocalDeep26B => "LocalDeep26B",
            Self::EmbodiedAgent => "EmbodiedAgent",
            Self::OmniDuplex => "OmniDuplex",
        }
    }
}

pub const NOT_ENABLED: &str = "embodied mode not enabled in Duck UI";
pub const NO_WALK: &str = "Click to Go is off in the Duck UI: only the operator can let the duck walk about";
const NAMELESS: &str = "agent is missing: give a name of your own, the same one with every request";
/// An agent that asks for nothing for so long has gone, s.
pub const LEASE_S: f64 = 60.;
/// The longest that a request for an event waits, s: well within the lease that it renews.
const WAITS_MOST: f64 = 50.;
const WAITS: f64 = 15.;
/// How long a picture may take, s.
const PICTURE: f64 = 4.;
/// The longest side of a picture where nobody says otherwise, and the limits of what may be asked for.
const WIDE: usize = 640;
const WIDE_LIMITS: (f64, f64) = (64., 1920.);
/// How many events and utterances are remembered, and how many requests and wishes may wait.
const EVENTS: usize = 64;
const HEARD: usize = 16;
const WAITING: usize = 16;
const ORDERS: usize = 32;
/// The nearest named places that are told.
const PLACES: usize = 64;
/// How long no agent walks the duck after somebody said "stop", s.
const STOP_HOLDS: f64 = 5.;
/// How long the head stays where an agent has turned it, s.
const PINS: f64 = 8.;
/// How long the direction of a voice counts for what was said, s.
const VOICE: f64 = 4.;

/// Who may think for the duck, and until when.
pub struct MindLease {
    mode: MindMode,
    /// Which of the local ones comes back after an agent.
    local: MindMode,
    /// The agent that came first, by the name it gives. Another one waits until this lease is over or that one has left.
    owner: Option<String>,
    until: f64,
}

impl Default for MindLease {
    fn default() -> Self {
        Self { mode: MindMode::LocalFast, local: MindMode::LocalFast, owner: None, until: f64::NEG_INFINITY }
    }
}

impl MindLease {
    /// The operator chooses. Only they can let an agent in.
    fn choose(&mut self, mode: MindMode, at: f64) {
        if mode != MindMode::EmbodiedAgent {
            self.local = mode;
        }
        (self.mode, self.owner, self.until) = (mode, None, at + LEASE_S);
    }

    pub fn is_over(&self, at: f64) -> bool {
        self.mode == MindMode::EmbodiedAgent && at >= self.until
    }

    /// An agent asks for something: it has the duck for another while, if it may.
    fn renew(&mut self, who: &str, at: f64) -> Result<(), String> {
        if self.mode != MindMode::EmbodiedAgent || self.is_over(at) {
            return Err(NOT_ENABLED.into());
        }
        let who = who.trim();
        if who.is_empty() {
            return Err(NAMELESS.into());
        }
        if self.owner.get_or_insert_with(|| who.into()) != who {
            return Err("another agent holds the duck".into());
        }
        self.until = at + LEASE_S;
        Ok(())
    }

    fn left(&self, at: f64) -> Option<f64> {
        (self.mode == MindMode::EmbodiedAgent).then(|| (self.until - at).max(0.))
    }
}

/// Something that an agent may want to know at once.
#[derive(Clone, Debug, PartialEq)]
pub struct MindEvent {
    pub seq: u64,
    pub kind: &'static str,
    pub what: String,
    pub skill: Option<u64>,
    at: f64,
}

/// The newest events. Their numbers only grow.
#[derive(Default)]
pub struct EmbodiedEventLog {
    events: VecDeque<MindEvent>,
    last: u64,
    /// Those up to here were for somebody else.
    from: u64,
}

impl EmbodiedEventLog {
    fn clear(&mut self) {
        self.events.clear();
        self.from = self.last;
    }

    /// The first event after that number, in words.
    fn tell(&self, seq: u64, at: f64) -> Option<Value> {
        let event = self.after(seq)?;
        Some(obj(vec![
            ("seq", Value::Int(event.seq as i64)), ("kind", s(event.kind)), ("what", s(event.what.as_str())), ("skill_id", event.skill.map_or(Value::Null, |id| Value::Int(id as i64))), ("age_s", round((at - event.at) as f32)),
            // More came than are kept.
            ("missed", Value::Int((event.seq - seq.max(self.from) - 1) as i64)),
        ]))
    }

    fn push(&mut self, kind: &'static str, what: String, skill: Option<u64>, at: f64) {
        if self.events.len() == EVENTS {
            self.events.pop_front();
        }
        self.last += 1;
        self.events.push_back(MindEvent { seq: self.last, kind, what, skill, at });
    }

    /// The oldest one after that number that is still known.
    pub fn after(&self, seq: u64) -> Option<&MindEvent> {
        self.events.iter().find(|event| event.seq > seq)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Succeeded,
    Blocked,
}

/// What an agent had the duck do.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub id: u64,
    pub kind: &'static str,
    pub status: Status,
    pub reason: String,
    pub uses: Uses,
    /// The number of its answer, once it was begun.
    pub number: Option<usize>,
    /// It is this game now, and goes on until that ends.
    pub play: Option<Play>,
}

/// A wish that was accepted, for the brain to carry out in its next frame.
pub struct Order {
    pub id: u64,
    pub skill: ActSkill,
}

struct Heard {
    seq: u64,
    text: String,
    speaker: Option<String>,
    doa_rad: Option<f32>,
    at: f64,
}

/// The duck and its room as they were in the newest frame, for whoever plans: an agent and the large local model see
/// the same.
pub struct View {
    at: f64,
    duck: DuckSnapshot,
    world: WorldSnapshot,
    /// The map is of this duck, and of now.
    is_mapped: bool,
    /// Name, place, and whether it still is there.
    places: Vec<(String, [f32; 2], bool)>,
    stopped: bool,
    paused: bool,
    hands: bool,
    sees: bool,
    mute: Option<String>,
    idle: Idle,
    docked: bool,
    /// The operator lets it walk about by itself ("Click to Go").
    may_walk: bool,
    trackers: Trackers,
}

impl Default for View {
    fn default() -> Self {
        Self {
            at: f64::NEG_INFINITY, duck: DuckSnapshot::new(DuckSource::Sim), world: WorldSnapshot::default(), is_mapped: false, places: Vec::new(), stopped: false, paused: false, hands: false, sees: false, mute: None,
            idle: Idle::HeadOnly, docked: true, may_walk: false, trackers: Trackers::default(),
        }
    }
}

/// What of a [`View`] is not in [`Now`].
pub struct Surroundings<'a, 'b> {
    pub world: Option<&'b WorldSnapshot>,
    pub places: &'a mut (dyn Iterator<Item = (&'b str, [f32; 2], bool)> + 'b),
    pub idle: Idle,
    pub may_walk: bool,
    pub trackers: Trackers,
}

fn round(value: f32) -> Value {
    if value.is_finite() { Value::F64((f64::from(value) * 1e3).round() / 1e3) } else { Value::Null }
}

impl View {
    fn now(&self) -> Now<'_> {
        Now { at: self.at, duck: &self.duck, stopped: self.stopped, paused: self.paused, hands: self.hands, sees: self.sees, mute: self.mute.as_deref(), docked: self.docked }
    }

    pub fn world(&self) -> Option<&WorldSnapshot> {
        Some(&self.world).filter(|_| self.is_mapped)
    }

    pub fn knows_place(&self, words: &str) -> bool {
        crate::ai::room::named(words).is_some_and(|words| self.places.iter().any(|(name, ..)| *name == words))
    }

    /// Why no mind may walk the duck now.
    fn forbids_walk(&self) -> Option<&'static str> {
        refusal(&self.now()).or((!self.may_walk).then_some(NO_WALK))
    }

    fn pose(&self) -> Value {
        let (duck, body) = (&self.duck, &self.duck.link_poses[0]);
        let [roll, pitch, yaw] = roll_pitch_yaw(body.quat.map(|v| v as f32));
        let ([x, y], yaw) = match self.world() {
            Some(world) => (world.stance.at, world.stance.yaw),
            None => ([body.pos[0] as f32, body.pos[1] as f32], yaw),
        };
        let known = |value: f32| if value > 0. { round(value) } else { Value::Null };
        obj(vec![
            ("x", round(x)), ("y", round(y)), ("z", round(body.pos[2] as f32)), ("yaw", round(yaw)), ("pitch", round(pitch)), ("roll", round(roll)), ("is_held", Value::Bool(duck.picked_up)),
            ("battery_v", known(duck.battery_v)), ("battery_pct", known(duck.telemetry.battery_pct)), ("motor_max_c", known(duck.telemetry.motor_max_c)),
        ])
    }

    fn room(&self) -> Value {
        let Some(world) = self.world() else { return Value::Null };
        let far = |at: [f32; 2]| (at[0] - world.stance.at[0]).hypot(at[1] - world.stance.at[1]);
        let mut places: Vec<_> = self.places.iter().collect();
        places.sort_by(|a, b| far(a.1).total_cmp(&far(b.1)));
        let place = |(name, [x, y], is_sure): &&(String, [f32; 2], bool)| obj(vec![("name", s(name.as_str())), ("x", round(*x)), ("y", round(*y)), ("is_sure", Value::Bool(*is_sure))]);
        let object = |entity: &crate::world::entities::WorldEntity| {
            obj(vec![
                ("id", Value::Int(entity.id.into())), ("label", s(entity.label.as_str())), ("pos_xyz", Value::Arr(entity.center.map(round).into())), ("dist_m", round(far(entity.floor()))),
                ("confidence", round(entity.confidence)), ("seen_s_ago", round((world.at - entity.last_seen_s) as f32)),
            ])
        };
        let frontier = |target: &frontiers::FrontierTarget| obj(vec![("x", round(target.x)), ("y", round(target.y)), ("dist_m", round(target.dist_m)), ("gain_score", round(target.gain_score))]);
        let hazard = |hazard: Option<(f32, f32)>| hazard.map_or(Value::Null, |(far, bearing)| obj(vec![("dist_m", round(far)), ("bearing_rad", round(bearing))]));
        obj(vec![
            ("map_epoch", Value::Int(world.reset_gen.into())), ("explored_m2", round(world.frontiers.explored_m2)), ("places_known", Value::Int(places.len() as i64)),
            ("places", Value::Arr(places.iter().take(PLACES).map(place).collect())), ("visible_objects", Value::Arr(world.entities.iter().flatten().map(object).collect())),
            ("frontier_targets", Value::Arr(world.frontiers.targets.iter().flatten().map(frontier).collect())), ("nearest_cliff", hazard(world.cliff)), ("nearest_obstacle", hazard(world.obstacle)),
        ])
    }
}

/// The duck's state as a planner gets it. Of the picture only the name of its file, and that only for an agent.
pub struct PerceivePacket<'a> {
    mind: &'a Mind,
    at: f64,
    /// The file, or why there is none; `None` where nobody asked for a picture.
    image: Option<Result<&'a Frame, &'a str>>,
}

impl PerceivePacket<'_> {
    fn to_value(&self) -> Value {
        let (mind, view) = (self.mind, &self.mind.view);
        let age = |at: f64| round((self.at - at).max(0.) as f32);
        let why = view.forbids_walk();
        let mut out = vec![
            ("mind_mode", s(mind.mode().name())), ("lease_remaining_s", mind.lease.left(self.at).map_or(Value::Null, |left| round(left as f32))),
            ("freedom", s(match view.idle { Idle::HeadOnly => "HeadOnly", Idle::Still => "Still", Idle::Full => "Full" })),
            ("can_walk", Value::Bool(why.is_none())), ("cannot_walk_because", why.map_or(Value::Null, s)),
            ("is_live_robot", Value::Bool(view.duck.source == DuckSource::LiveLink)), ("age_s", age(view.at)), ("pose", view.pose()), ("world", view.room()),
        ];
        if mind.is_agent() {
            let heard = |heard: &Heard| {
                let speaker = heard.speaker.as_deref().map_or(Value::Null, s);
                obj(vec![("seq", Value::Int(heard.seq as i64)), ("text", s(heard.text.as_str())), ("speaker", speaker), ("doa_rad", heard.doa_rad.map_or(Value::Null, round)), ("age_s", age(heard.at))])
            };
            out.extend([("heard", Value::Arr(mind.heard.iter().map(heard).collect())), ("active_skill", mind.active_skill()), ("event_seq", Value::Int(mind.events.last as i64))]);
            match self.image {
                None => {}
                Some(Ok(frame)) => out.extend([("image_path", s(frame.path.to_string_lossy())), ("image_age_s", age(frame.at))]),
                Some(Err(why)) => out.extend([("image_path", Value::Null), ("no_image_because", s(why))]),
            }
        }
        obj(out)
    }
}

/// A picture that was written, and when it was asked for: it shows nothing older.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub seq: u64,
    pub path: PathBuf,
    at: f64,
}

/// How far the next picture is.
#[derive(Default)]
enum Shot {
    #[default]
    None,
    /// The app is to take one. All of them carry when they were asked for.
    Wanted(f64),
    /// The GPU has been asked.
    Taken(f64),
    Written(f64, u64, TaskHandle<Result<PathBuf, String>>),
}

pub type Answer = Result<String, String>;

/// What a request that waits is waiting for.
struct Waiting {
    call_id: String,
    wants_image: bool,
    /// When it was asked, and until when it waits for its picture.
    asked: f64,
    until: f64,
    /// The event it waits for comes after that number, until that time. It has its event, or needs none, when this is `None`.
    event: Option<(u64, f64)>,
    /// What its answer begins with.
    found: Option<Value>,
    is_wait: bool,
}

/// All that an agent has to do with the duck. The brain has it, and so have the requests that come from outside.
pub struct Mind {
    lease: MindLease,
    events: EmbodiedEventLog,
    heard: VecDeque<Heard>,
    view: Box<View>,
    /// The next view is the first one for this agent: what it shows is no news.
    is_first: bool,
    newest_entity: EntityId,
    running: Vec<Skill>,
    last: Option<Skill>,
    skills: u64,
    orders: Vec<Order>,
    ring: FrameRing,
    frame: Option<Frame>,
    shot: Shot,
    wide: usize,
    /// Why the last picture did not come, and when that one was asked for: it says nothing of a later one.
    no_picture: Option<(f64, String)>,
    /// When a request that cannot wait asked for a picture.
    owed: Option<f64>,
    waiting: Vec<Waiting>,
    answers: Vec<(String, Answer)>,
    held_until: f64,
    pinned_until: f64,
    voice: Option<(f32, f64)>,
    /// The agent has left: what it had the duck do is still to be stopped.
    has_left: bool,
}

pub type SharedMind = Rc<RefCell<Mind>>;

impl Default for Mind {
    fn default() -> Self {
        Self::new(crate::memory_dir().join("embodied"))
    }
}

impl Mind {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            lease: MindLease::default(), events: EmbodiedEventLog::default(), heard: VecDeque::new(), view: Box::default(), is_first: true, newest_entity: 0, running: Vec::new(), last: None, skills: 0, orders: Vec::new(),
            ring: FrameRing::new(dir), frame: None, shot: Shot::None, wide: WIDE, no_picture: None, owed: None, waiting: Vec::new(), answers: Vec::new(), held_until: f64::NEG_INFINITY, pinned_until: f64::NEG_INFINITY, voice: None, has_left: false,
        }
    }

    pub fn mode(&self) -> MindMode {
        self.lease.mode
    }

    pub fn is_agent(&self) -> bool {
        self.lease.mode == MindMode::EmbodiedAgent
    }

    /// Which local mind it is when no agent is there.
    pub fn local(&self) -> MindMode {
        self.lease.local
    }

    pub fn lease_left(&self, at: f64) -> Option<f64> {
        self.lease.left(at)
    }

    pub fn is_over(&self, at: f64) -> bool {
        self.lease.is_over(at)
    }

    /// Removes the pictures that an app which crashed has left.
    pub fn clean_up(&mut self) {
        self.ring.clear();
    }

    /// The operator chooses a mind, or an agent's time is over. Nothing of one agent is there for the next.
    pub fn choose(&mut self, mode: MindMode, at: f64) {
        let was_agent = self.is_agent();
        self.has_left = false;
        self.lease.choose(mode, at);
        if !was_agent && !self.is_agent() {
            return;
        }
        self.held_until = f64::NEG_INFINITY;
        self.forget_agent();
    }

    /// Nothing of this agent is left.
    fn forget_agent(&mut self) {
        for waiting in self.waiting.drain(..) {
            self.answers.push((waiting.call_id, Err(NOT_ENABLED.into())));
        }
        self.heard.clear();
        self.events.clear();
        self.running.clear();
        self.orders.clear();
        (self.frame, self.shot, self.last, self.no_picture, self.owed, self.voice, self.is_first) = (None, Shot::None, None, None, None, None, true);
        self.pinned_until = f64::NEG_INFINITY;
        if self.is_agent() { self.ring.open() } else { self.ring.clear() }
    }

    // ---- What the brain tells

    /// The newest frame, for whoever plans. Call it only while somebody does.
    pub fn publish(&mut self, now: &Now, around: Surroundings) {
        let was = (self.view.duck.picked_up, self.view.stopped, self.view.world.reset_gen);
        let view = &mut *self.view;
        (view.at, view.duck, view.stopped, view.paused, view.hands, view.sees, view.docked) = (now.at, *now.duck, now.stopped, now.paused, now.hands, now.sees, now.docked);
        (view.idle, view.may_walk, view.trackers, view.is_mapped) = (around.idle, around.may_walk, around.trackers, around.world.is_some());
        if view.mute.as_deref() != now.mute {
            view.mute = now.mute.map(Into::into);
        }
        if let Some(world) = around.world {
            view.world = *world;
        }
        let mut count = 0;
        for (name, at, is_sure) in around.places {
            match view.places.get_mut(count) {
                Some(place) if place.0 == name => (place.1, place.2) = (at, is_sure),
                Some(place) => *place = (name.into(), at, is_sure),
                None => view.places.push((name.into(), at, is_sure)),
            }
            count += 1;
        }
        view.places.truncate(count);
        self.notice(was);
    }

    /// Tells what has changed since the frame before.
    fn notice(&mut self, (was_held, was_stopped, map): (bool, bool, u32)) {
        if !self.is_agent() {
            return;
        }
        let (at, is_first) = (self.view.at, std::mem::take(&mut self.is_first));
        if self.view.duck.picked_up && !was_held && !is_first {
            self.events.push("picked_up", String::new(), None, at);
        }
        if self.view.stopped && !was_stopped && !is_first {
            self.events.push("estop", String::new(), None, at);
        }
        if self.view.world.reset_gen != map {
            self.newest_entity = 0;
        }
        let Some(world) = Some(&self.view.world).filter(|_| self.view.is_mapped) else { return };
        let before = self.newest_entity;
        for entity in world.entities.iter().flatten().filter(|entity| entity.id > before) {
            self.newest_entity = self.newest_entity.max(entity.id);
            if !is_first {
                let kind = if entity.kind == EntityKind::Person { "person_seen" } else { "object_spotted" };
                self.events.push(kind, format!("{} #{}", entity.label.as_str(), entity.id), None, at);
            }
        }
    }

    /// The button: what is asked for from now on finds the duck stopped, before any frame tells of it.
    pub fn on_estop(&mut self, at: f64) {
        if self.is_agent() && !std::mem::replace(&mut self.view.stopped, true) {
            self.events.push("estop", String::new(), None, at);
        }
    }

    /// The operator lets a mind walk the duck about, or not any more: that counts before any frame tells of it.
    pub fn let_walk(&mut self, may_walk: bool) {
        self.view.may_walk = may_walk;
    }

    /// Whether an agent has left since this was last asked. The duck then goes on with nothing of what it wanted.
    pub fn take_left(&mut self) -> bool {
        std::mem::take(&mut self.has_left)
    }

    /// Somebody talks there, rad to the left of where the head looks.
    pub fn hear_voice(&mut self, left: f32, at: f64) {
        self.voice = Some((left, at));
    }

    /// Somebody has said this to the duck. `stops`: it was to stop, and an agent does not walk it on right away.
    pub fn hear(&mut self, text: &str, speaker: Option<&str>, stops: bool, at: f64) {
        if !self.is_agent() {
            return;
        }
        if stops {
            self.held_until = at + STOP_HOLDS;
        }
        self.events.push("speech_heard", text.into(), None, at);
        if self.heard.len() == HEARD {
            self.heard.pop_front();
        }
        let doa_rad = self.voice.filter(|(_, heard)| at - heard < VOICE).map(|(left, _)| left);
        self.heard.push_back(Heard { seq: self.events.last, text: text.into(), speaker: speaker.map(Into::into), doa_rad, at });
    }

    /// Who said the last thing was known only afterwards.
    pub fn name_speaker(&mut self, name: &str) {
        if let Some(heard) = self.heard.back_mut() {
            heard.speaker = Some(name.into());
        }
    }

    /// An agent has turned the head, and nothing else does for now.
    pub fn pins_gaze(&self, at: f64) -> bool {
        self.is_agent() && at < self.pinned_until
    }

    /// The wishes to carry out now. What was forbidden since it was accepted is over, and the agent is told why.
    pub fn take_orders(&mut self, at: f64) -> Vec<Order> {
        let mut orders = std::mem::take(&mut self.orders);
        orders.retain(|order| {
            let why = self.objection(&order.skill, order.id, at);
            if let Some(why) = &why {
                self.settle_skills(at, |skill| (skill.id == order.id).then(|| Err(why.clone())));
            }
            why.is_none()
        });
        orders
    }

    #[cfg(test)]
    pub fn event_after(&self, seq: u64) -> Option<&MindEvent> {
        self.events.after(seq)
    }

    pub fn is_acting(&self) -> bool {
        !self.running.is_empty()
    }

    /// Goes through what is being done. `step` tells of each how it ended, or `None` while it goes on.
    pub fn settle_skills(&mut self, at: f64, mut step: impl FnMut(&mut Skill) -> Option<Result<(), String>>) {
        let mut i = 0;
        while i < self.running.len() {
            match step(&mut self.running[i]) {
                Some(ended) => {
                    let skill = self.running.remove(i);
                    self.end(skill, ended, at);
                }
                None => i += 1,
            }
        }
    }

    fn end(&mut self, mut skill: Skill, ended: Result<(), String>, at: f64) {
        let kind = if ended.is_ok() { "skill_finished" } else { "skill_blocked" };
        (skill.status, skill.reason) = if let Err(why) = ended { (Status::Blocked, why) } else { (Status::Succeeded, String::new()) };
        self.events.push(kind, if skill.reason.is_empty() { skill.kind.into() } else { format!("{}: {}", skill.kind, skill.reason) }, Some(skill.id), at);
        // How a walk ended matters longer than that something was said meanwhile.
        if skill.uses == Uses::Legs || self.last.as_ref().is_none_or(|last| last.uses != Uses::Legs) {
            self.last = Some(skill);
        }
    }

    /// Everything that was being done is over, and so is what waited to begin.
    pub fn drop_skills(&mut self, why: &str, at: f64) {
        self.orders.clear();
        self.settle_skills(at, |_| Some(Err(why.into())));
    }

    pub fn set_number(&mut self, id: u64, number: Option<usize>) {
        if let Some(skill) = self.running.iter_mut().find(|skill| skill.id == id) {
            skill.number = number;
        }
    }

    fn active_skill(&self) -> Value {
        let skill = self.running.iter().rev().find(|skill| skill.uses == Uses::Legs).or(self.running.last()).or(self.last.as_ref());
        let Some(skill) = skill else { return obj(vec![("id", Value::Null), ("kind", Value::Null), ("status", s("idle")), ("reason", Value::Null)]) };
        let status = match skill.status {
            Status::Running => "running",
            Status::Succeeded => "succeeded",
            Status::Blocked => "blocked",
        };
        obj(vec![("id", Value::Int(skill.id as i64)), ("kind", s(skill.kind)), ("status", s(status)), ("reason", if skill.reason.is_empty() { Value::Null } else { s(skill.reason.as_str()) })])
    }

    // ---- What the local planner gets

    /// The same as an agent's, without pictures and what was heard: the conversation has those.
    pub fn packet_for_planner(&self, at: f64) -> Option<String> {
        (self.mode() == MindMode::LocalDeep26B && self.view.at > 0.).then(|| PerceivePacket { mind: self, at, image: None }.to_value().to_json())
    }

    // ---- The pictures

    fn want_picture(&mut self, at: f64) {
        if matches!(self.shot, Shot::None) {
            self.shot = Shot::Wanted(at);
        }
    }

    /// The app is to take a picture for the agent now.
    pub fn wants_picture(&self) -> bool {
        self.is_agent() && matches!(self.shot, Shot::Wanted(_))
    }

    /// The GPU was asked for it.
    pub fn picture_is_coming(&mut self) {
        if let Shot::Wanted(at) = self.shot {
            self.shot = Shot::Taken(at);
        }
    }

    /// Where the picture that has come is to be written, and how large; `None` if nobody may see it any more.
    pub fn place_picture(&mut self) -> Option<(FrameSlot, usize)> {
        (self.is_agent() && self.view.sees && matches!(self.shot, Shot::Taken(_))).then(|| (self.ring.slot(), self.wide))
    }

    pub fn picture_is_written(&mut self, seq: u64, task: TaskHandle<Result<PathBuf, String>>) {
        if let Shot::Taken(at) = self.shot {
            self.shot = Shot::Written(at, seq, task);
        }
    }

    /// The operator lets the duck's eye be seen, or not any more: then also what was already taken goes.
    pub fn let_see(&mut self, sees: bool) {
        self.view.sees = sees;
        if !sees && self.is_agent() {
            (self.shot, self.frame, self.owed) = (Shot::None, None, None);
            self.ring.open();
        }
    }

    pub fn lose_picture(&mut self, why: &str) {
        if let Shot::Wanted(asked) | Shot::Taken(asked) | Shot::Written(asked, ..) = std::mem::take(&mut self.shot) {
            self.no_picture = Some((asked, why.into()));
        }
    }

    fn take_written(&mut self, at: f64) {
        if matches!(self.shot, Shot::Wanted(asked) | Shot::Taken(asked) if at - asked > PICTURE) {
            return self.lose_picture("the camera gave none in time");
        }
        let Shot::Written(asked, seq, task) = &mut self.shot else { return };
        let Some(done) = task.try_take() else { return };
        let (at, seq) = (*asked, *seq);
        match done.unwrap_or_else(|e| Err(format!("{e:?}"))) {
            Ok(path) => (self.shot, self.frame) = (Shot::None, Some(Frame { seq, path, at })),
            Err(why) => self.lose_picture(&why),
        }
    }

    // ---- What is asked from outside

    /// Lets the caller in, and takes the arguments that every request has.
    fn admit(&mut self, args: &mut Args, at: f64) -> Result<(), String> {
        if self.has_left {
            return Err("the previous agent is still leaving; try again in a moment".into());
        }
        let who = act::take(args, "agent").unwrap_or_default();
        self.lease.renew(&who, at)
    }

    /// How a picture is wanted, if it is.
    fn read_image(&mut self, args: &mut Args) -> Result<bool, String> {
        let wants = act::flag(args, "include_image", true)?;
        if act::flag(args, "annotate_sam", false)? {
            return Err("pictures cannot be marked yet; visible_objects tells what is where".into());
        }
        if let Some(wide) = act::number(args, "max_width")? {
            self.wide = wide.clamp(WIDE_LIMITS.0, WIDE_LIMITS.1) as usize;
        }
        Ok(wants)
    }

    /// Takes a wish: whether it is carried out, and its number.
    pub fn act(&mut self, mut args: Args, at: f64) -> Answer {
        self.admit(&mut args, at)?;
        let told = |id: Option<u64>, why: Option<String>| {
            obj(vec![("accepted", Value::Bool(why.is_none())), ("skill_id", id.map_or(Value::Null, |id| Value::Int(id as i64))), ("refused_reason", why.map_or(Value::Null, s))]).to_json()
        };
        let skill = match ActSkill::read(args, &self.view) {
            Ok(skill) => skill,
            Err(why) => return Ok(told(None, Some(why))),
        };
        if skill.uses != Uses::Stop && (self.orders.len() >= ORDERS || self.running.len() >= ORDERS) {
            return Ok(told(None, Some("too much is waiting to be done already".into())));
        }
        if let Some(why) = self.objection(&skill, self.skills + 1, at) {
            return Ok(told(None, Some(why)));
        }
        if skill.uses == Uses::Stop {
            // What waits to begin never does.
            let waits: Vec<u64> = self.orders.drain(..).map(|order| order.id).collect();
            self.settle_skills(at, |skill| waits.contains(&skill.id).then(|| Err("it was stopped".into())));
            self.pinned_until = f64::NEG_INFINITY;
        }
        if skill.uses == Uses::Head {
            self.pinned_until = at + PINS;
        }
        self.skills += 1;
        let id = self.skills;
        self.running.push(Skill { id, kind: skill.kind, status: Status::Running, reason: String::new(), uses: skill.uses, number: None, play: None });
        self.orders.push(Order { id, skill });
        Ok(told(Some(id), None))
    }

    /// Why this, with that number, would not be done now.
    fn objection(&self, skill: &ActSkill, id: u64, at: f64) -> Option<String> {
        if skill.uses == Uses::Stop {
            return None;
        }
        if skill.uses == Uses::Head && self.running.iter().any(|other| other.uses == Uses::Legs && other.id < id) {
            return Some("the duck needs its head to see where it goes; stop it first".into());
        }
        let now = self.view.now();
        // A dance is done with the head alone where it must be.
        let is_dance = skill.calls.iter().any(|(tool, _)| *tool == "dance_party");
        if skill.uses == Uses::Legs {
            if at < self.held_until {
                return Some("somebody has just said stop".into());
            }
            if self.view.duck.picked_up {
                return Some("the duck is held in a hand".into());
            }
            if let Some(why) = self.view.forbids_walk().filter(|_| !is_dance) {
                return Some(why.into());
            }
        }
        skill.calls.iter().find_map(|(tool, args)| objects(tool, args, &now, &self.view.trackers))
    }

    /// The state at once. A picture that is not there yet is on its way, for whoever asks again.
    pub fn perceive_now(&mut self, mut args: Args, at: f64) -> Answer {
        self.admit(&mut args, at)?;
        let wants = self.read_image(&mut args)?;
        act::nothing_else(&args)?;
        Ok(self.packet_now(wants, at).to_json())
    }

    fn packet_now(&mut self, wants_image: bool, at: f64) -> Value {
        let mut why = Some("the picture is being taken; ask again in a moment".to_string());
        if wants_image {
            self.take_written(at);
            if !self.view.sees {
                why = Some(BLIND.into());
            } else if self.owed.is_some_and(|owed| self.frame.as_ref().is_some_and(|frame| frame.at >= owed)) {
                (self.owed, why) = (None, None);
            } else if let Some(lost) = self.no_picture.take_if(|(failed_at, _)| self.owed.is_some_and(|owed| *failed_at >= owed)) {
                (self.owed, why) = (None, Some(lost.1));
            } else {
                self.owed.get_or_insert(at);
                self.want_picture(at);
            }
        }
        let image = wants_image.then(|| match &why {
            Some(why) => Err(why.as_str()),
            None => self.frame.as_ref().ok_or(BLIND),
        });
        PerceivePacket { mind: &*self, at, image }.to_value()
    }

    /// The next event if it is there, or that there is none yet: this one does not wait.
    pub fn event_now(&mut self, mut args: Args, at: f64) -> Answer {
        self.admit(&mut args, at)?;
        let (after, _) = self.read_wait(&mut args)?;
        let wants = self.read_image(&mut args)?;
        act::nothing_else(&args)?;
        let event = self.events.tell(after, at);
        // Without an event nobody needs a picture.
        let packet = self.packet_now(wants && event.is_some(), at);
        Ok(obj(vec![("pending", Value::Bool(event.is_none())), ("after_seq", Value::Int(after as i64)), ("event", event.unwrap_or(Value::Null)), ("perceive", packet)]).to_json())
    }

    fn read_wait(&self, args: &mut Args) -> Result<(u64, f64), String> {
        let after = act::number(args, "after_seq")?.map_or(self.events.last, |seq| seq.max(0.) as u64);
        let wait = act::number(args, "timeout_ms")?.map_or(WAITS, |ms| (ms / 1e3).clamp(0., WAITS_MOST));
        Ok((after, wait))
    }

    /// A request whose answer may come later: [`Self::take_answers`] has it then, by that name.
    pub fn ask(&mut self, call_id: &str, tool: &str, args: Args, at: f64) {
        let answer = match tool {
            "act" => Some(self.act(args, at)),
            "perceive" | "wait_event" => self.put_down(call_id, tool == "wait_event", args, at).err().map(Err),
            other => Some(Err(format!("there is no elvis.{other}"))),
        };
        self.answers.extend(answer.map(|answer| (call_id.to_string(), answer)));
    }

    fn put_down(&mut self, call_id: &str, is_wait: bool, mut args: Args, at: f64) -> Result<(), String> {
        self.admit(&mut args, at)?;
        let event = if is_wait { Some(self.read_wait(&mut args)?) } else { None };
        let wants_image = self.read_image(&mut args)?;
        act::nothing_else(&args)?;
        if self.waiting.len() >= WAITING {
            return Err("too many requests are waiting already".into());
        }
        self.waiting.push(Waiting { call_id: call_id.into(), wants_image, asked: at, until: at + PICTURE, event: event.map(|(after, wait)| (after, at + wait)), found: None, is_wait });
        Ok(())
    }

    /// Nobody waits for that answer any more. An agent that waited for no other one has left: the next one may come, for
    /// as long as the operator's leave still lasts.
    pub fn forget_call(&mut self, call_id: &str) {
        let before = self.waiting.len();
        self.waiting.retain(|waiting| waiting.call_id != call_id);
        if self.waiting.is_empty() && before > 0 {
            (self.lease.owner, self.has_left) = (None, true);
            self.forget_agent();
        }
    }

    /// One frame for the requests that wait. Without any it costs nothing.
    pub fn answer_waiting(&mut self, at: f64) {
        self.take_written(at);
        let mut i = 0;
        while i < self.waiting.len() {
            let waiting = &mut self.waiting[i];
            if let Some((after, until)) = waiting.event {
                waiting.found = self.events.tell(after, at);
                if waiting.found.is_none() && at < until {
                    i += 1;
                    continue;
                }
                // Its picture shows what came of the event.
                (waiting.event, waiting.asked, waiting.until) = (None, at, at + PICTURE);
            }
            let (wants_image, asked, until) = (waiting.wants_image, waiting.asked, waiting.until);
            let image = if !wants_image {
                None
            } else if !self.view.sees {
                Some(Err(BLIND))
            } else if self.frame.as_ref().is_some_and(|frame| frame.at >= asked) {
                self.frame.as_ref().map(Ok)
            } else if let Some((_, why)) = self.no_picture.as_ref().filter(|(failed_at, _)| *failed_at >= asked) {
                Some(Err(why.as_str()))
            } else if at >= until {
                Some(Err("the camera gave none in time"))
            } else {
                // One that was under way before is too old; the next one follows it.
                self.want_picture(at);
                i += 1;
                continue;
            };
            let packet = PerceivePacket { mind: &*self, at, image }.to_value();
            let waiting = self.waiting.remove(i);
            let answer = if waiting.is_wait { obj(vec![("event", waiting.found.unwrap_or(Value::Null)), ("perceive", packet)]) } else { packet };
            self.answers.push((waiting.call_id, Ok(answer.to_json())));
        }
    }

    pub fn take_answers(&mut self) -> Vec<(String, Answer)> {
        std::mem::take(&mut self.answers)
    }
}

const BLIND: &str = "the operator has switched the duck's vision off";

#[cfg(test)]
mod tests;
