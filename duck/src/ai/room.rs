//! The room around the duck, for the brain: what [`crate::world`] knows becomes what the companion looks at,
//! what the model is told, and where the duck can be sent.
use super::tools::{done, failed, Act, Now, Reply};
use crate::companion::host::Trackers;
use crate::companion::Sighting;
use crate::types::{DuckSnapshot, DuckSource};
use crate::world::costmap::Errand;
use crate::world::entities::{label_of, EntityKind, Label, WorldEntity};
use crate::world::hub_client::{Lane, Shot};
use crate::world::tools::{self as world_tools, WorldTools};
use crate::link::CameraPose;
use crate::stream::video_router::StampedFrame;
use crate::world::render_data::WorldOverlayMesh;
use crate::world::{wrap, Order, Pose, Sensed, World, WorldConfig, WorldSnapshot};
use makepad_ai_hub::local_llm::ToolSpec;
use makepad_strict_json::{obj, parse, s, Value};
use std::path::{Path, PathBuf};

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

/// The operator's named places, kept in one file.
#[derive(Default)]
pub struct Places {
    file: Option<PathBuf>,
    list: Vec<Place>,
}

const MOST_PLACES: usize = 200;

impl Places {
    pub fn open(file: PathBuf) -> Self {
        let list = std::fs::read(&file).ok().filter(|bytes| bytes.len() < 1 << 20).and_then(|bytes| parse(&bytes).ok()).map(|value| Self::read(&value)).unwrap_or_default();
        Self { file: Some(file), list }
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

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        let place = |place: &Place| {
            obj(vec![("name", s(place.name.as_str())), ("x", Value::F64(place.at[0].into())), ("y", Value::F64(place.at[1].into())), ("robot", Value::Bool(place.source == DuckSource::LiveLink))])
        };
        let text = obj(vec![("places", Value::Arr(self.list.iter().map(place).collect()))]).to_json();
        write_whole(file, &text).map_err(|e| format!("the place is not kept: {e}"))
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
        let name = named(name).ok_or("a place needs a name of letters or digits")?;
        let place = Place { name: name.clone(), at, source, is_sure: true };
        match self.list.iter().position(|known| known.name == name && known.source == source) {
            Some(i) => self.list[i] = place,
            None if self.list.len() >= MOST_PLACES => return Err("there are too many places; forget one first".into()),
            None => self.list.push(place),
        }
        self.save().map(|()| name)
    }

    pub fn forget(&mut self, name: &str, source: DuckSource) -> Result<(), String> {
        self.list.retain(|place| place.name != name || place.source != source);
        self.save()
    }

    /// Another robot, or the same one from somewhere else.
    fn doubt(&mut self) {
        self.list.iter_mut().filter(|place| place.source == DuckSource::LiveLink).for_each(|place| place.is_sure = false);
    }
}

/// A place's name as it is kept: "The Toy-Box!" is "toy box".
fn named(name: &str) -> Option<String> {
    let words: Vec<_> = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect();
    let from = words.iter().take_while(|word| matches!(word.as_str(), "the" | "a" | "an" | "my" | "our")).count();
    let name: String = words[from..].join(" ").chars().take(40).collect();
    (!name.is_empty()).then_some(name)
}

/// Written beside it first: a file is never half there.
fn write_whole(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let beside = file.with_extension("json.new");
    std::fs::write(&beside, text)?;
    std::fs::rename(beside, file)
}

const SAVE_PLACE: &str = "save_place";
const GO_TO_PLACE: &str = "go_to_place";

pub fn specs() -> Vec<ToolSpec> {
    let name = |what: &str| format!(r#"{{"type":"object","properties":{{"name":{{"type":"string","description":"{what}"}}}},"required":["name"],"additionalProperties":false}}"#);
    let mut specs = world_tools::specs();
    specs.push(ToolSpec::new(GO_TO_PLACE, "Walks to a place that has been given a name before, such as the desk. world_summary tells the names.", name("the place's name")));
    specs.push(ToolSpec::new(SAVE_PLACE, "Gives the place where the duck stands now a name, to walk back to later.", name("one to three plain words, such as toy box")));
    specs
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
    orders: Vec<Order>,
    /// The newest of it, for this frame.
    now: WorldSnapshot,
    /// Whose map it is: which duck, and in which session.
    of: (DuckSource, u32),
    /// Where the duck was last sent, in the map's frame.
    pub goal: Option<[f32; 2]>,
    /// When it was last shown a picture.
    seen: f64,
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
        Self { world, tools: WorldTools::default(), places, asker: None, orders: Vec::new(), now: WorldSnapshot::default(), of: (DuckSource::Sim, 0), goal: None, seen: f64::NEG_INFINITY }
    }

    pub fn config() -> WorldConfig {
        WorldConfig { knows_sim: true, ..WorldConfig::default() }
    }

    /// Follows the duck, frame by frame.
    pub fn sense(&mut self, duck: &DuckSnapshot, at: f64) {
        if duck.step > 0 && (duck.source == DuckSource::Sim || duck.connected) {
            if self.of != (duck.source, duck.session) {
                if duck.source == DuckSource::LiveLink {
                    self.places.doubt();
                }
                self.of = (duck.source, duck.session);
            }
            self.world.sense(Sensed::of(duck, self.world.robot(), at));
        }
        self.now = *self.world.latest();
    }

    /// Another robot is linked.
    pub fn change_robot(&mut self) {
        self.places.doubt();
        self.world.order(Order::StartOver);
    }

    /// Shows it a picture that has just come from the duck, which is like that.
    pub fn see(&mut self, duck: &DuckSnapshot, at: f64, picture: &StampedFrame) {
        // Several come before the world has looked at one.
        let config = Self::config();
        if at - self.seen < config.depth_every {
            return;
        }
        self.seen = at;
        let mut sensed = Sensed::of(duck, self.world.robot(), at);
        // The head may have turned since the picture was taken: the robot tells how it was held then.
        let told = picture.stamp.pose.map(|pose| pose.camera).and_then(|CameraPose { position_m, quat_wxyz: [w, x, y, z] }| Pose::from_xyzw([x, y, z, w], position_m));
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

    fn is_of(&self, duck: &DuckSnapshot, at: f64) -> bool {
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

    /// The room in words for the model, small enough to go along with every question.
    pub fn summary(&self, duck: &DuckSnapshot, at: f64) -> Option<String> {
        self.is_of(duck, at).then(|| {
            let names = self.places.of(duck.source).filter(|place| place.is_sure).map(|place| s(place.name.as_str())).collect();
            obj(vec![("world", world_tools::context(&self.now)), ("named_places", Value::Arr(names))]).to_json()
        })
    }

    pub fn is_tool(name: &str) -> bool {
        name == SAVE_PLACE || name == GO_TO_PLACE || world_tools::specs().iter().any(|spec| spec.name == name)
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
                        self.asker = Some(Asker::Model(number));
                        return None;
                    }
                    Some(Err(why)) => failed(GO_TO_PLACE, why),
                    None => failed(GO_TO_PLACE, "no place has that name"),
                },
                Err(why) => failed(GO_TO_PLACE, why),
            }),
            _ => self.tools.call(name, args, now, &self.now, &mut self.orders, acts),
        };
        if reply.is_none() {
            (self.asker, self.goal) = (Some(Asker::Model(number)), None);
        }
        self.flush();
        reply
    }

    /// Names the place where the duck stands.
    pub fn save_place(&mut self, name: &str, duck: &DuckSnapshot) -> Result<String, String> {
        if !self.now.at.is_finite() || (self.now.source, self.now.session) != (duck.source, duck.session) {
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
        (self.asker, self.goal) = (refused.is_none().then_some(Asker::Person), None);
        self.flush();
        refused.map_or(Ok(()), |reply| Err(why_of(&reply)))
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

    #[test]
    fn a_named_place_outlives_the_app_but_a_robots_is_doubted() {
        let dir = std::env::temp_dir().join(format!("duck-places-{}", std::process::id()));
        let file = dir.join("places.json");
        let mut places = Places::open(file.clone());
        assert_eq!(places.set("The Toy-Box!", [0.5, -0.25], DuckSource::Sim), Ok("toy box".into()));
        places.set("desk", [1., 0.], DuckSource::LiveLink).unwrap();
        places.set("desk", [2., 0.], DuckSource::LiveLink).unwrap();
        assert!(places.set(" ?! ", [0.; 2], DuckSource::Sim).is_err());
        let mut again = Places::open(file.clone());
        assert_eq!(again.find("my toy box", DuckSource::Sim).map(|place| (place.at, place.is_sure)), Some(([0.5, -0.25], true)));
        assert_eq!(again.find("Desk", DuckSource::LiveLink).map(|place| (place.at, place.is_sure)), Some(([2., 0.], false)), "it was put down somewhere else since");
        assert!(again.find("desk", DuckSource::Sim).is_none());
        again.forget("toy box", DuckSource::Sim).unwrap();
        assert_eq!(Places::open(file.clone()).list.len(), 1);
        for broken in ["", "{", "[]", r#"{"places":[{"name":"x"},{"name":3,"x":1,"y":1},{"name":"y","x":1e999,"y":0}]}"#] {
            std::fs::write(&file, broken).unwrap();
            assert!(Places::open(file.clone()).list.is_empty(), "{broken}");
        }
        std::fs::remove_dir_all(dir).unwrap();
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
