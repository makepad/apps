//! The room around the duck, for the brain: what [`crate::world`] knows becomes what the companion looks at,
//! what the model is told, and where the duck can be sent.
use super::tools::{done, failed, Act, Now, Reply};
use crate::companion::host::Trackers;
use crate::companion::Sighting;
use crate::home::store;
use crate::types::{DuckSnapshot, DuckSource};
use crate::world::costmap::Errand;
use crate::world::entities::{label_of, EntityKind, Label, WorldEntity};
use crate::world::hub_client::{Lane, Shot};
use crate::world::tools::{self as world_tools, WorldTools};
use crate::stream::video_router::StampedFrame;
use crate::world::render_data::WorldOverlayMesh;
use crate::world::{wrap, Order, Pose, Sensed, World, WorldConfig, WorldSnapshot};
use makepad_ai_hub::local_llm::ToolSpec;
use makepad_strict_json::{obj, parse, s, Value};
use makepad_widgets::makepad_platform::thread::{ThreadOptions, ThreadSpawner};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

/// How long the world may be silent before what it saw counts no more, s.
const QUIET: f64 = 0.5;
/// How high a face is over what is seen of a person whose head was not found, m below their top.
const UNDER_TOP_M: f32 = 0.1;

/// A place with a name, in the map's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub at: [f32; 2],
    source: DuckSource,
    /// The map it was named in is the one that is there now. A robot that was switched off meanwhile counts
    /// its steps from somewhere else.
    pub is_sure: bool,
}

/// The operator's named places, kept in one file by a thread of its own.
#[derive(Default)]
pub struct Places {
    list: Vec<Place>,
    /// The file is still being read. Until then nothing is named, as that would take the place of what is in it.
    is_unread: bool,
    keeper: Option<(Sender<String>, Receiver<Kept>)>,
    /// What went wrong with the file, until it was told.
    pub trouble: Option<String>,
}

const MOST_PLACES: usize = 200;
const FILE: &str = "places.json";

enum Kept {
    Read(Vec<Place>),
    Failed(String),
}

/// The thread's side of [`Places`].
struct Keeper {
    dir: PathBuf,
    texts: Receiver<String>,
    tell: Sender<Kept>,
}

impl Keeper {
    /// Reads the file, and then writes each new one until nobody can name a place any more.
    fn run(self) {
        let read = store::read(&self.dir, FILE);
        let places = read.as_ref().ok().and_then(Option::as_ref).map(Places::read).unwrap_or_default();
        let _ = self.tell.send(Kept::Read(places));
        if let Err(why) = read {
            let _ = self.tell.send(Kept::Failed(format!("The places are not known any more: {why}")));
        }
        while let Ok(text) = self.texts.recv() {
            // Each is whole, so of several only the last counts.
            let text = self.texts.try_iter().last().unwrap_or(text);
            if let Err(why) = store::save(&self.dir, FILE, &text) {
                let _ = self.tell.send(Kept::Failed(format!("The places are not kept: {why}")));
            }
        }
    }
}

impl Places {
    fn kept_in(dir: PathBuf) -> (Self, Keeper) {
        let ((save, texts), (tell, kept)) = (channel(), channel());
        (Self { is_unread: true, keeper: Some((save, kept)), ..Self::default() }, Keeper { dir, texts, tell })
    }

    /// Those in the file of that folder, as soon as they are read. Its thread ends with them.
    pub fn spawn(spawner: &ThreadSpawner, dir: PathBuf) -> Self {
        let (places, keeper) = Self::kept_in(dir);
        let options = ThreadOptions { name: Some("duck-places".into()), ..Default::default() };
        match spawner.spawn_worker(options, move || keeper.run()) {
            Ok(thread) => {
                thread.detach();
                places
            }
            Err(e) => Self { trouble: Some(format!("The places are not kept: {e}")), ..Self::default() },
        }
    }

    /// Takes what the thread has told. Call it every frame.
    fn poll(&mut self) {
        while let Some(kept) = self.keeper.as_ref().and_then(|(_, kept)| kept.try_recv().ok()) {
            match kept {
                Kept::Read(list) => (self.list, self.is_unread) = (list, false),
                Kept::Failed(why) => self.trouble = Some(why),
            }
        }
    }

    fn read(value: &Value) -> Vec<Place> {
        let Some(Value::Arr(places)) = value.get("places") else { return Vec::new() };
        let number = |value: Option<&Value>| match value? {
            Value::Int(v) => Some(*v as f32),
            Value::F64(v) => Some(*v as f32).filter(|v| v.is_finite()),
            _ => None,
        };
        let place = |value: &Value| {
            let Some(Value::Str(name)) = value.get("name") else { return None };
            let source = if value.get("robot") == Some(&Value::Bool(true)) { DuckSource::LiveLink } else { DuckSource::Sim };
            Some(Place { name: named(name)?, at: [number(value.get("x"))?, number(value.get("y"))?], source, is_sure: source == DuckSource::Sim })
        };
        places.iter().filter_map(place).take(MOST_PLACES).collect()
    }

    fn save(&self) {
        let Some((save, _)) = &self.keeper else { return };
        let place = |place: &Place| {
            obj(vec![("name", s(place.name.as_str())), ("x", Value::F64(place.at[0].into())), ("y", Value::F64(place.at[1].into())), ("robot", Value::Bool(place.source == DuckSource::LiveLink))])
        };
        let text = obj(vec![("places", Value::Arr(self.list.iter().map(place).collect()))]).to_json();
        // A thread that is gone has told why.
        let _ = save.send(text);
    }

    fn check_read(&self) -> Result<(), String> {
        if self.is_unread { Err("the places are still being read; try again in a moment".into()) } else { Ok(()) }
    }

    /// Those of the duck shown.
    pub fn of(&self, source: DuckSource) -> impl Iterator<Item = &Place> {
        self.list.iter().filter(move |place| place.source == source)
    }

    fn find(&self, words: &str, source: DuckSource) -> Option<&Place> {
        let words = named(words)?;
        self.of(source).find(|place| place.name == words)
    }

    /// Names a place, or moves the one of that name.
    pub fn set(&mut self, name: &str, at: [f32; 2], source: DuckSource) -> Result<String, String> {
        self.check_read()?;
        let name = named(name).ok_or("a place needs a name of letters or digits")?;
        let place = Place { name: name.clone(), at, source, is_sure: true };
        match self.list.iter().position(|known| known.name == name && known.source == source) {
            Some(i) => self.list[i] = place,
            None if self.list.len() >= MOST_PLACES => return Err("there are too many places; forget one first".into()),
            None => self.list.push(place),
        }
        self.save();
        Ok(name)
    }

    pub fn forget(&mut self, name: &str, source: DuckSource) -> Result<(), String> {
        self.check_read()?;
        self.list.retain(|place| place.name != name || place.source != source);
        self.save();
        Ok(())
    }

    /// Another robot, or the same one from somewhere else, or carried there.
    fn doubt(&mut self) {
        self.list.iter_mut().filter(|place| place.source == DuckSource::LiveLink).for_each(|place| place.is_sure = false);
    }
}

/// A place's name as it is kept: "The Toy-Box!" is "toy box".
pub fn named(name: &str) -> Option<String> {
    let words: Vec<_> = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect();
    let from = words.iter().take_while(|word| matches!(word.as_str(), "the" | "a" | "an" | "my" | "our")).count();
    let name: String = words[from..].join(" ").chars().take(40).collect();
    (!name.is_empty()).then_some(name)
}

const SAVE_PLACE: &str = "save_place";
const GO_TO_PLACE: &str = "go_to_place";
const GO_TO_POINT: &str = "go_to_point";
const EXPLORE: &str = "explore_frontier";
/// These plan over the whole room, which the small quick model is not asked to do.
pub const FOR_PLANNERS: [&str; 2] = [GO_TO_POINT, EXPLORE];
/// How far one exploring walk goes where nobody says otherwise, m.
const EXPLORE_M: f32 = 3.;
/// A thing to peck at is no larger than that, m, was seen this recently, s, and is no farther away, m.
const THING_M: f32 = 0.12;
const THING_S: f64 = 20.;
const THING_FAR_M: f32 = 1.5;

pub fn specs() -> Vec<ToolSpec> {
    let name = |what: &str| format!(r#"{{"type":"object","properties":{{"name":{{"type":"string","description":"{what}"}}}},"required":["name"],"additionalProperties":false}}"#);
    let mut specs = world_tools::specs();
    specs.push(ToolSpec::new(GO_TO_PLACE, "Walks to a place that has been given a name before, such as the desk. world_summary tells the names.", name("the place's name")));
    specs.push(ToolSpec::new(SAVE_PLACE, "Gives the place where the duck stands now a name, to walk back to later.", name("one to three plain words, such as toy box")));
    specs.push(ToolSpec::new(GO_TO_POINT, "Walks to a point of the map, around what is in the way and never over an edge; answers when it is there. Take the point from what is around you.",
        r#"{"type":"object","properties":{"x":{"type":"number","description":"m, in the map's frame"},"y":{"type":"number","description":"m"}},"required":["x","y"],"additionalProperties":false}"#));
    specs.push(ToolSpec::new(EXPLORE, "Walks to the safe place at the edge of the known floor where there is the most to discover. Call it again and again to explore a room, with scan_surroundings in between.",
        r#"{"type":"object","properties":{"max_dist_m":{"type":"number","description":"the longest way there, m; 3 if left out"}},"additionalProperties":false}"#));
    specs
}

/// Finite numbers by these names, each at most once and nothing else.
fn numbers<const N: usize>(args: &[(String, String)], names: [&str; N]) -> Result<[Option<f32>; N], String> {
    let mut out = [None; N];
    for (key, value) in args {
        let at = names.iter().position(|name| name == key).ok_or_else(|| format!("there is no {key}"))?;
        let number = value.trim().parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{key} must be a number, not {value:?}"))?;
        if out[at].replace(number).is_some() {
            return Err(format!("{key} is given twice"));
        }
    }
    Ok(out)
}

/// Who waits to hear how a walk ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asker {
    /// The model, for the answer with that number.
    Model(usize),
    /// Whoever clicked or spoke.
    Person,
}

pub struct Room {
    world: World,
    tools: WorldTools,
    pub places: Places,
    asker: Option<Asker>,
    /// The answers of walks that another one has replaced: the model still waits for them.
    displaced: Vec<usize>,
    orders: Vec<Order>,
    /// The newest of it, for this frame, and when that is. Of a map that is over nothing is kept: until the new one
    /// has the duck's place in it, this is of no duck and no time.
    now: WorldSnapshot,
    at: f64,
    /// Whose map it is: which duck, and in which session.
    of: (DuckSource, u32),
    /// Where the duck was last sent, in the map's frame.
    pub goal: Option<[f32; 2]>,
    /// When it was last shown a picture.
    seen: f64,
    /// The robot is in somebody's hand, and will be put down somewhere else.
    is_held: bool,
}

/// What came of a walk.
pub enum Ended {
    ForModel(usize, Reply),
    ForPerson(Reply),
}

/// From the map's frame to the one in which the duck tells where it is: how it is turned about which point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shift {
    pub turn: f32,
    pub from: [f32; 2],
    pub to: [f32; 2],
}

impl Shift {
    pub fn apply(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let ((sin, cos), dx, dy) = (self.turn.sin_cos(), x - self.from[0], y - self.from[1]);
        [self.to[0] + dx * cos - dy * sin, self.to[1] + dx * sin + dy * cos]
    }

    fn back(&self) -> Self {
        Self { turn: -self.turn, from: self.to, to: self.from }
    }
}

impl Room {
    pub fn new(world: World, places: Places) -> Self {
        Self { world, tools: WorldTools::default(), places, asker: None, displaced: Vec::new(), orders: Vec::new(), now: WorldSnapshot::default(), at: 0., of: (DuckSource::Sim, 0), goal: None, seen: f64::NEG_INFINITY, is_held: false }
    }

    pub fn config() -> WorldConfig {
        WorldConfig { knows_sim: true, ..WorldConfig::default() }
    }

    /// Follows the duck, frame by frame.
    pub fn sense(&mut self, duck: &DuckSnapshot, at: f64) {
        self.places.poll();
        if duck.step > 0 && (duck.source == DuckSource::Sim || duck.connected) {
            if self.of != (duck.source, duck.session) {
                if duck.source == DuckSource::LiveLink {
                    self.places.doubt();
                }
                self.of = (duck.source, duck.session);
            }
            let is_held = duck.source == DuckSource::LiveLink && duck.picked_up;
            if is_held && !std::mem::replace(&mut self.is_held, is_held) {
                // Its steps do not tell where it is carried: from here on neither the map nor a place in it is right.
                self.change_robot();
            }
            self.is_held = is_held;
            if !is_held {
                self.world.sense(Sensed::of(duck, self.world.robot(), at));
            }
        }
        self.at = at;
        self.now = Some(*self.world.latest()).filter(|now| now.reset_gen == self.world.robot()).unwrap_or_default();
    }

    /// Another robot is linked, or this one is carried somewhere: the map begins anew where it then stands.
    pub fn change_robot(&mut self) {
        self.places.doubt();
        self.world.order(Order::StartOver);
        self.now = WorldSnapshot::default();
    }

    /// Shows it a picture that has just come from the duck, which is like that.
    pub fn see(&mut self, duck: &DuckSnapshot, at: f64, picture: &StampedFrame) {
        // Several come before the world has looked at one.
        let config = Self::config();
        if self.is_held || at - self.seen < config.depth_every {
            return;
        }
        self.seen = at;
        let mut sensed = Sensed::of(duck, self.world.robot(), at);
        // The head may have turned since the picture was taken: the robot tells how it was held then.
        let told = picture.stamp.pose.and_then(|pose| Pose::of_camera(&pose.camera));
        sensed.odom_from_cam = told.unwrap_or(sensed.odom_from_cam);
        if let Some(shot) = Shot::new(sensed, picture.width, picture.height, config.camera_field, picture.rgb.clone()) {
            self.world.see(shot);
        }
    }

    /// All that a view of it needs: the map as it is drawn, how it lies to the duck, where the duck was sent,
    /// and the places that have a name.
    pub fn drawing(&mut self, duck: &DuckSnapshot) -> (&WorldOverlayMesh, Shift, Option<[f32; 2]>, &Places) {
        let shift = self.shift(duck);
        (self.world.overlay(), shift, self.goal, &self.places)
    }

    /// Whether what it knows is of the duck shown.
    pub fn knows_duck(&self, duck: &DuckSnapshot) -> bool {
        (self.now.source, self.now.session) == (duck.source, duck.session)
    }

    /// Whether it tells of this duck, and of now.
    pub fn is_of(&self, duck: &DuckSnapshot, at: f64) -> bool {
        is_of(&self.now, duck, at)
    }

    /// How the map lies to what the duck tells of itself: a map that was put right moves under its feet.
    pub fn shift(&self, duck: &DuckSnapshot) -> Shift {
        shift_of(&self.now, duck)
    }

    /// See [`sightings_of`].
    pub fn sightings(&self, duck: &DuckSnapshot, at: f64) -> (Option<Sighting>, Option<Sighting>, Trackers) {
        sightings_of(&self.now, duck, at)
    }

    /// See [`wonders_of`].
    pub fn wonders(&self, duck: &DuckSnapshot, at: f64) -> (Option<Sighting>, Option<Sighting>) {
        wonders_of(&self.now, duck, at)
    }

    /// The room in words for the model, small enough to go along with every question.
    pub fn summary(&self, duck: &DuckSnapshot, at: f64) -> Option<String> {
        self.is_of(duck, at).then(|| {
            let names = self.places.of(duck.source).filter(|place| place.is_sure).map(|place| s(place.name.as_str())).collect();
            obj(vec![("world", world_tools::context(&self.now)), ("named_places", Value::Arr(names))]).to_json()
        })
    }

    pub fn is_tool(name: &str) -> bool {
        name == SAVE_PLACE || name == GO_TO_PLACE || FOR_PLANNERS.contains(&name) || world_tools::specs().iter().any(|spec| spec.name == name)
    }

    /// Takes a call of the model whose answer has that number. The answer, if it is there at once.
    pub fn call(&mut self, number: usize, name: &str, args: &[(String, String)], now: &Now, acts: &mut Vec<Act>) -> Option<Reply> {
        let given = || match args {
            [(key, value)] if key == "name" => Ok(value.as_str()),
            _ => Err("name is missing, or something else was given"),
        };
        let reply = match name {
            SAVE_PLACE => Some(match given().map_err(Into::into).and_then(|name| self.save_place(name, now.duck)) {
                Ok(name) => done(SAVE_PLACE, vec![("saved", s(name))]),
                Err(why) => failed(SAVE_PLACE, why),
            }),
            GO_TO_PLACE => Some(match given() {
                Ok(place) => match self.go_to_place(place, now, acts) {
                    Some(Ok(())) => {
                        self.set_asker(Some(Asker::Model(number)));
                        return None;
                    }
                    Some(Err(why)) => failed(GO_TO_PLACE, why),
                    None => failed(GO_TO_PLACE, "no place has that name"),
                },
                Err(why) => failed(GO_TO_PLACE, why),
            }),
            GO_TO_POINT | EXPLORE => {
                let to = if name == EXPLORE { self.frontier(args) } else { numbers(args, ["x", "y"]).and_then(|at| if let [Some(x), Some(y)] = at { Ok([x, y]) } else { Err("x and y are needed".into()) }) };
                match to.and_then(|at| self.set_out(at, now, acts)) {
                    Ok(()) => {
                        self.set_asker(Some(Asker::Model(number)));
                        return None;
                    }
                    Err(why) => Some(failed(name, why)),
                }
            }
            _ => self.tools.call(name, args, now, &self.now, &mut self.orders, acts),
        };
        if reply.is_none() {
            self.set_asker(Some(Asker::Model(number)));
            self.goal = None;
        }
        self.flush();
        reply
    }

    /// Where there is the most to discover, no farther than it was told.
    fn frontier(&self, args: &[(String, String)]) -> Result<[f32; 2], String> {
        let [most] = numbers(args, ["max_dist_m"])?;
        let best = self.now.frontiers.best(most.unwrap_or(EXPLORE_M));
        best.map(|target| [target.x, target.y]).ok_or_else(|| "no safe place at the edge of the known floor is within reach; scan_surroundings may find one".into())
    }

    /// The newest of the map.
    pub fn world(&self) -> &WorldSnapshot {
        &self.now
    }

    /// Names the place where the duck stands.
    pub fn save_place(&mut self, name: &str, duck: &DuckSnapshot) -> Result<String, String> {
        if self.is_held || !self.is_of(duck, self.at) {
            return Err("the duck does not know yet where it is".into());
        }
        self.places.set(name, self.now.stance.at, duck.source)
    }

    /// Walks to a place that has a name. `None` if none is called that.
    pub fn go_to_place(&mut self, words: &str, now: &Now, acts: &mut Vec<Act>) -> Option<Result<(), String>> {
        let place = self.places.find(words, now.duck.source)?;
        if !place.is_sure {
            return Some(Err("the duck was switched off or carried since that place was named; carry it there and name it anew".into()));
        }
        let at = place.at;
        Some(self.set_out(at, now, acts))
    }

    /// Whether the duck knows a thing or a place that is called that.
    pub fn knows(&self, words: &str, source: DuckSource) -> bool {
        self.places.find(words, source).is_some() || self.thing(words).is_some()
    }

    fn thing(&self, words: &str) -> Option<Label> {
        let label = label_of(words);
        self.now.entities.iter().flatten().any(|entity| entity.fits(label.as_str())).then_some(label).filter(|label| !label.is_empty())
    }

    /// Walks to a thing or a place that is called that.
    pub fn go_to(&mut self, words: &str, now: &Now, acts: &mut Vec<Act>) -> Result<(), String> {
        if let Some(went) = self.go_to_place(words, now, acts) {
            return went;
        }
        let label = self.thing(words).ok_or("nothing here is called that")?;
        self.begin("walk_to_object", Errand::GoTo(label), now, acts)
    }

    /// Walks to where somebody clicked, in the duck's own frame.
    pub fn go_to_floor(&mut self, at: [f32; 2], now: &Now, acts: &mut Vec<Act>) -> Result<(), String> {
        let at = self.shift(now.duck).back().apply(at);
        self.set_out(at, now, acts)
    }

    fn set_out(&mut self, at: [f32; 2], now: &Now, acts: &mut Vec<Act>) -> Result<(), String> {
        self.begin(GO_TO_PLACE, Errand::GoToPoint(at), now, acts)?;
        self.goal = Some(at);
        Ok(())
    }

    fn begin(&mut self, name: &'static str, errand: Errand, now: &Now, acts: &mut Vec<Act>) -> Result<(), String> {
        let refused = self.tools.begin(name, errand, now, &self.now, &mut self.orders, acts);
        // One that is refused leaves the walk under way as it was.
        if refused.is_none() {
            self.set_asker(Some(Asker::Person));
            self.goal = None;
        }
        self.flush();
        refused.map_or(Ok(()), |reply| Err(why_of(&reply)))
    }

    fn set_asker(&mut self, asker: Option<Asker>) {
        if let Some(Asker::Model(number)) = std::mem::replace(&mut self.asker, asker) {
            self.displaced.push(number);
        }
    }

    /// The numbers of the answers for walks that another one has replaced.
    pub fn take_displaced(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.displaced)
    }

    pub fn is_busy(&self) -> bool {
        self.tools.is_busy()
    }

    pub fn is_for_model(&self) -> bool {
        self.is_busy() && matches!(self.asker, Some(Asker::Model(_)))
    }

    /// Ends the walk. Returns whether there was one, so that the duck must be told to stand, and the number of the
    /// answer that the model still waits for.
    pub fn halt(&mut self) -> (bool, Option<usize>) {
        let was_busy = self.tools.is_busy();
        // Whoever ends it tells the duck.
        self.tools.halt(&mut self.orders, &mut Vec::new());
        self.goal = None;
        self.flush();
        (was_busy, match self.asker.take() {
            Some(Asker::Model(number)) => Some(number),
            _ => None,
        })
    }

    /// One frame of a walk.
    pub fn tick(&mut self, now: &Now, acts: &mut Vec<Act>) -> Option<Ended> {
        let reply = self.tools.tick(now, &self.now, &mut self.orders, acts);
        self.flush();
        let reply = reply?;
        self.goal = None;
        Some(match self.asker.take() {
            Some(Asker::Model(number)) => Ended::ForModel(number, reply),
            _ => Ended::ForPerson(reply),
        })
    }

    fn flush(&mut self) {
        for order in self.orders.drain(..) {
            self.world.order(order);
        }
    }
}

/// Whether the world tells of this duck, and of now.
fn is_of(world: &WorldSnapshot, duck: &DuckSnapshot, at: f64) -> bool {
    (world.source, world.session) == (duck.source, duck.session) && (0. ..=QUIET).contains(&(at - world.at))
}

fn shift_of(world: &WorldSnapshot, duck: &DuckSnapshot) -> Shift {
    let here = Sensed::of(duck, 0, 0.).stance;
    if world.at.is_finite() && (world.source, world.session) == (duck.source, duck.session) {
        Shift { turn: wrap(here.yaw - world.stance.yaw), from: world.stance.at, to: here.at }
    } else {
        Shift::default()
    }
}

/// The person and the ball that the companion plays with, where the duck finds them; and whether the models
/// that find such things answer at all.
pub fn sightings_of(world: &WorldSnapshot, duck: &DuckSnapshot, at: f64) -> (Option<Sighting>, Option<Sighting>, Trackers) {
    if !is_of(world, duck, at) {
        return Default::default();
    }
    let shift = shift_of(world, duck);
    let sighting = |entity: &WorldEntity, at_: [f32; 3]| {
        let [x, y] = shift.apply([at_[0], at_[1]]);
        Sighting { at: [x, y, at_[2]], age_s: (at - entity.last_seen_s).max(0.) as f32 }
    };
    // The nearest in time: of two people the one it sees now.
    let newest = |kind: EntityKind| world.entities.iter().flatten().filter(|entity| entity.kind == kind).max_by(|a, b| a.last_seen_s.total_cmp(&b.last_seen_s));
    let person = newest(EntityKind::Person).map(|entity| sighting(entity, entity.head.unwrap_or([entity.center[0], entity.center[1], (entity.high[2] - UNDER_TOP_M).max(entity.center[2])])));
    let ball = newest(EntityKind::Ball).map(|entity| sighting(entity, entity.center));
    let finds = Lane::ALL.iter().any(|(lane, _)| *lane == Lane::Segment && world.answered >> *lane as usize & 1 != 0);
    (person, ball, Trackers { person: finds || person.is_some(), ball: finds || ball.is_some() })
}

/// Where a duck that is let loose could go, in its own frame: the place with the most to discover, and the nearest
/// small thing that lies on the floor.
pub fn wonders_of(world: &WorldSnapshot, duck: &DuckSnapshot, at: f64) -> (Option<Sighting>, Option<Sighting>) {
    if !is_of(world, duck, at) {
        return Default::default();
    }
    let shift = shift_of(world, duck);
    let sighting = |[x, y]: [f32; 2], z: f32, age: f64| {
        let [x, y] = shift.apply([x, y]);
        Sighting { at: [x, y, z], age_s: age.max(0.) as f32 }
    };
    let far = |entity: &WorldEntity| (entity.center[0] - world.stance.at[0]).hypot(entity.center[1] - world.stance.at[1]);
    let is_small = |entity: &&WorldEntity| {
        let size = (0..3).map(|axis| entity.high[axis] - entity.low[axis]).fold(0., f32::max);
        entity.kind == EntityKind::Object && size < THING_M && entity.high[2] < THING_M && at - entity.last_seen_s < THING_S && far(entity) < THING_FAR_M
    };
    let thing = world.entities.iter().flatten().filter(is_small).min_by(|a, b| far(a).total_cmp(&far(b)));
    let frontier = world.frontiers.best(EXPLORE_M).map(|target| sighting([target.x, target.y], 0., 0.));
    (frontier, thing.map(|thing| sighting([thing.center[0], thing.center[1]], thing.center[2], at - thing.last_seen_s)))
}

/// What a tool's answer says went wrong.
pub fn why_of((json, _): &Reply) -> String {
    match parse(json.as_bytes()).ok().as_ref().and_then(|value| value.get("error")) {
        Some(Value::Str(why)) => why.clone(),
        _ => "it did not work".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_microduck::behavior::DuckMode;

    #[test]
    fn a_named_place_outlives_the_app_but_a_robots_is_doubted() {
        let dir = std::env::temp_dir().join(format!("duck-places-{}", std::process::id()));
        let file = dir.join("places.json");
        // As often as the app is started: the thread has read the file, and has written all when it is over.
        let open = || {
            let (mut places, keeper) = Places::kept_in(dir.clone());
            assert!(places.set("early", [0.; 2], DuckSource::Sim).is_err(), "not over what is in the file");
            let thread = std::thread::spawn(move || keeper.run());
            while places.is_unread {
                places.poll();
                std::thread::yield_now();
            }
            (places, thread)
        };
        let close = |(places, thread): (Places, std::thread::JoinHandle<()>)| {
            drop(places);
            thread.join().unwrap();
        };
        let (mut places, thread) = open();
        assert_eq!(places.set("The Toy-Box!", [0.5, -0.25], DuckSource::Sim), Ok("toy box".into()));
        places.set("desk", [1., 0.], DuckSource::LiveLink).unwrap();
        places.set("desk", [2., 0.], DuckSource::LiveLink).unwrap();
        assert!(places.set(" ?! ", [0.; 2], DuckSource::Sim).is_err());
        close((places, thread));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let (mut again, thread) = open();
        assert_eq!(again.find("my toy box", DuckSource::Sim).map(|place| (place.at, place.is_sure)), Some(([0.5, -0.25], true)));
        assert_eq!(again.find("Desk", DuckSource::LiveLink).map(|place| (place.at, place.is_sure)), Some(([2., 0.], false)), "it was put down somewhere else since");
        assert!(again.find("desk", DuckSource::Sim).is_none());
        again.forget("toy box", DuckSource::Sim).unwrap();
        close((again, thread));
        let once_more = open();
        assert_eq!(once_more.0.list.len(), 1);
        close(once_more);
        for broken in ["", "{", "[]", r#"{"places":[{"name":"x"},{"name":3,"x":1,"y":1},{"name":"y","x":1e999,"y":0}]}"#] {
            std::fs::write(&file, broken).unwrap();
            let places = open();
            assert!(places.0.list.is_empty(), "{broken}");
            close(places);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn robot() -> DuckSnapshot {
        let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
        (duck.step, duck.connected, duck.session, duck.mode) = (1, true, 1, DuckMode::Stand);
        duck
    }

    #[test]
    fn a_robot_that_is_picked_up_knows_no_place_until_it_is_named_anew() {
        let (world, mut tells, mut orders) = World::detached();
        let mut room = Room::new(world, Places::default());
        let mut duck = robot();
        tells.publish(WorldSnapshot { at: 1., source: DuckSource::LiveLink, session: 1, ..WorldSnapshot::default() });
        room.sense(&duck, 1.);
        room.save_place("desk", &duck).unwrap();
        let is_sure = |room: &Room| room.places.find("desk", DuckSource::LiveLink).unwrap().is_sure;
        assert!(orders().is_empty() && is_sure(&room));
        duck.picked_up = true;
        (0..3).for_each(|_| room.sense(&duck, 1.1));
        assert_eq!(orders(), [Order::StartOver], "once");
        assert!(!is_sure(&room) && room.save_place("desk", &duck).is_err());
        duck.picked_up = false;
        // Put down, the newest that is told is still of the old map, also where the world goes on telling it; then the
        // new map begins, and does not know yet where in it the duck stands.
        let told = WorldSnapshot { at: 1.2, source: DuckSource::LiveLink, session: 1, ..WorldSnapshot::default() };
        let stale = [None, Some(told), Some(WorldSnapshot { reset_gen: 1, ..WorldSnapshot::default() }), Some(WorldSnapshot { reset_gen: 1, at: 0.5, ..told })];
        let mut acts = Vec::new();
        for (i, tells_it) in stale.into_iter().enumerate() {
            tells_it.into_iter().for_each(|told| tells.publish(told));
            room.sense(&duck, 1.2);
            let now = Now { at: 1.2, duck: &duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
            assert!(room.save_place("desk", &duck).is_err() && !is_sure(&room), "{i}: it was put down somewhere else");
            assert!(room.go_to("desk", &now, &mut acts).is_err() && room.go_to_floor([0.5, 0.], &now, &mut acts).is_err(), "{i}");
            let calls: [(&str, Vec<(String, String)>); 2] = [("save_place", vec![("name".into(), "desk".into())]), ("scan_surroundings", vec![])];
            assert!(calls.iter().all(|(name, args)| room.call(1, name, args, &now, &mut acts).is_some_and(|(_, is_error)| is_error)), "{i}");
            assert!(orders().is_empty() && acts.is_empty() && !room.is_busy(), "{i}: {acts:?}");
        }
        tells.publish(WorldSnapshot { reset_gen: 1, stance: crate::world::Stance { at: [0.3, 0.1], ..told.stance }, ..told });
        room.sense(&duck, 1.2);
        room.save_place("desk", &duck).unwrap();
        assert!(is_sure(&room) && room.places.find("desk", DuckSource::LiveLink).unwrap().at == [0.3, 0.1]);
        let now = Now { at: 1.2, duck: &duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
        room.go_to("desk", &now, &mut acts).unwrap();
        assert!(matches!(orders()[..], [Order::Begin(_, Errand::GoToPoint([0.3, 0.1]))]) && room.is_busy());
    }

    #[test]
    fn a_walk_that_a_click_replaces_is_still_answered() {
        let (world, mut tells, _orders) = World::detached();
        let mut room = Room::new(world, Places::default());
        let duck = robot();
        tells.publish(WorldSnapshot { at: 1., source: DuckSource::LiveLink, session: 1, ..WorldSnapshot::default() });
        room.sense(&duck, 1.);
        let (now, mut acts) = (Now { at: 1., duck: &duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false }, vec![]);
        assert_eq!(room.call(3, "scan_surroundings", &[], &now, &mut acts), None);
        assert!(room.is_for_model() && room.take_displaced().is_empty());
        room.go_to_floor([0.5, 0.], &now, &mut acts).unwrap();
        assert_eq!((room.take_displaced(), room.is_busy(), room.is_for_model(), room.halt().1), (vec![3], true, false, None));
    }

    #[test]
    fn a_map_that_moved_under_the_duck_is_put_back_under_its_feet() {
        let shift = Shift { turn: std::f32::consts::FRAC_PI_2, from: [1., 0.], to: [0., 2.] };
        let [x, y] = shift.apply([2., 0.]);
        assert!(x.abs() < 1e-6 && (y - 3.).abs() < 1e-6, "{x} {y}");
        let [x, y] = shift.back().apply([x, y]);
        assert!((x - 2.).abs() < 1e-6 && y.abs() < 1e-6, "{x} {y}");
    }

    #[test]
    fn no_tool_has_two_owners() {
        let mut names: Vec<_> = super::super::all_tools().into_iter().map(|spec| spec.name).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }
}
