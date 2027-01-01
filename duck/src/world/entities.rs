//! The things in the room that have a name. A thing stays known while the duck looks elsewhere; it fades
//! when the camera looks at its place and it is not there.
use super::hub_client::DepthFrame;
use super::voxel_map::Move;
use super::{add, dot, length, scale, sub, Class, Point, Pose, Stance};
use crate::link::ShortStr;
use makepad_strict_json::{obj, s, Value};

pub type Label = ShortStr<24>;

/// A label as the segmenter's prompt can carry it: small letters, digits, and single spaces.
pub fn label_of(text: &str) -> Label {
    let mut out = Label::default();
    for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').filter(|word| !word.is_empty()) {
        if matches!(word, "the" | "a" | "an" | "The" | "A" | "An") {
            continue;
        }
        if !out.is_empty() {
            out.push(" ");
        }
        out.push(&word.to_ascii_lowercase());
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum EntityKind {
    #[default]
    Object,
    Person,
    Ball,
    Hazard,
    Furniture,
}

impl EntityKind {
    pub const ALL: [Self; 5] = [Self::Object, Self::Person, Self::Ball, Self::Hazard, Self::Furniture];

    pub fn of(label: &str) -> Self {
        let has = |words: &[&str]| label.split(' ').any(|word| words.contains(&word));
        if has(&["person", "child", "kid", "man", "woman", "boy", "girl", "human", "people"]) {
            Self::Person
        } else if has(&["edge", "cliff", "stairs", "drop"]) {
            Self::Hazard
        } else if has(&["ball", "football", "basketball"]) {
            Self::Ball
        } else if has(&["chair", "table", "sofa", "couch", "shelf", "cabinet", "bed", "desk", "door"]) {
            Self::Furniture
        } else {
            Self::Object
        }
    }

    pub fn class(self) -> Class {
        self as Class + 1
    }

    /// It goes elsewhere by itself.
    fn is_mobile(self) -> bool {
        matches!(self, Self::Person | Self::Ball)
    }

    /// After how long, s, it is half as likely still to be where it was.
    fn half_life(self) -> f64 {
        match self {
            Self::Person => 40.,
            Self::Ball => 300.,
            _ => 1800.,
        }
    }
}

/// One thing in one picture, in the odometry's frame of that moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sighting {
    pub label: Label,
    pub kind: EntityKind,
    /// How sure the model is, 0 to 1.
    pub score: f32,
    /// Points of its surface.
    pub points: Vec<Point>,
    /// Its middle, and for a ball its radius (else 0).
    pub center: Point,
    pub radius: f32,
    pub rgb: [u8; 3],
    /// Where to look a person in the face, and the middle of their body.
    pub head: Option<Point>,
    pub torso: Option<Point>,
}

pub type EntityId = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldEntity {
    pub id: EntityId,
    pub label: Label,
    pub kind: EntityKind,
    pub confidence: f32,
    pub center: Point,
    /// Its middle as the newest picture alone shows it.
    pub last_center: Point,
    /// The box around it, along the world's axes.
    pub low: Point,
    pub high: Point,
    pub rgb: [u8; 3],
    pub observations: u32,
    pub last_seen_s: f64,
    pub head: Option<Point>,
    pub torso: Option<Point>,
    /// The keyframe that it moves along with.
    anchor: u32,
}
const _: () = assert!(size_of::<WorldEntity>() <= 144 && !std::mem::needs_drop::<WorldEntity>());

impl WorldEntity {
    pub fn floor(&self) -> [f32; 2] {
        let [x, y, _] = self.torso.unwrap_or(self.center);
        [x, y]
    }

    /// The same by the newest picture alone, for what has no trunk.
    pub fn floor_at_last(&self) -> [f32; 2] {
        let [x, y, _] = self.last_center;
        [x, y]
    }

    /// Half its size along the floor, the longer way.
    pub fn reach(&self) -> f32 {
        (self.high[0] - self.low[0]).max(self.high[1] - self.low[1]) * 0.5
    }

    /// Whether these words are about it: each is in its name, or is its colour.
    pub fn fits(&self, words: &str) -> bool {
        if let Ok(id) = words.trim_start_matches('#').parse::<EntityId>() {
            return id == self.id;
        }
        words.split(' ').filter(|word| !word.is_empty()).all(|word| {
            self.label.as_str().contains(word) || word == colour(self.rgb) || EntityKind::of(word) == self.kind && matches!(self.kind, EntityKind::Ball | EntityKind::Person)
        })
    }
}

/// The plain name of a colour.
pub fn colour(rgb: [u8; 3]) -> &'static str {
    let [r, g, b] = rgb.map(f32::from);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let spread = high - low;
    if high < 45. {
        return "black";
    }
    if spread < 0.2 * high {
        return if high > 185. { "white" } else { "grey" };
    }
    let turn = if high == r { (g - b) / spread } else if high == g { 2. + (b - r) / spread } else { 4. + (r - g) / spread };
    match (turn * 60.).rem_euclid(360.) {
        hue if !(16. ..330.).contains(&hue) => "red",
        hue if hue < 42. => "orange",
        hue if hue < 70. => "yellow",
        hue if hue < 170. => "green",
        hue if hue < 255. => "blue",
        hue if hue < 295. => "purple",
        _ => "pink",
    }
}

/// One name says at least what the other says: "ball" and "red ball", but not "blue ball" and "red ball".
fn agree(a: &str, b: &str) -> bool {
    let within = |a: &str, b: &str| a.split(' ').all(|word| b.split(' ').any(|other| other == word));
    within(a, b) || within(b, a)
}

/// How much two boxes share of what they fill together.
fn overlap(a: (Point, Point), b: (Point, Point)) -> f32 {
    let volume = |(low, high): (Point, Point)| (0..3).map(|i| (high[i] - low[i]).max(0.)).product::<f32>();
    let shared = volume((std::array::from_fn(|i| a.0[i].max(b.0[i])), std::array::from_fn(|i| a.1[i].min(b.1[i]))));
    let both = volume(a) + volume(b) - shared;
    if both > 0. { shared / both } else { 0. }
}

/// More things than this are not kept: the least likely one goes. One bit for each is used below.
const MOST: usize = 64;
/// Less likely than this, it is forgotten.
const FORGET: f32 = 0.1;

#[derive(Default)]
pub struct EntityGraph {
    entities: Vec<WorldEntity>,
    last_id: EntityId,
    faded: Option<f64>,
    scratch: Vec<f32>,
}

impl EntityGraph {
    /// The likeliest first.
    pub fn iter(&self) -> std::slice::Iter<'_, WorldEntity> {
        self.entities.iter()
    }

    /// The likeliest thing of that kind that the words fit.
    pub fn best(&self, kind: Option<EntityKind>, words: &str) -> Option<&WorldEntity> {
        self.entities.iter().find(|entity| kind.is_none_or(|kind| kind == entity.kind) && entity.fits(words))
    }

    /// What to look for when these words are asked for: a number means the thing that has it.
    pub fn name_of(&self, words: Label) -> Option<Label> {
        match words.as_str().parse::<EntityId>() {
            Ok(id) => self.entities.iter().find(|entity| entity.id == id).map(|entity| entity.label),
            Err(_) => Some(words),
        }
    }

    /// Lets time pass.
    pub fn fade(&mut self, now: f64) {
        let passed = now - *self.faded.get_or_insert(now);
        // Seldom, so that the rounding does not add up.
        if passed < 1. {
            return;
        }
        self.faded = Some(now);
        for entity in &mut self.entities {
            entity.confidence *= 0.5f64.powf(passed / entity.kind.half_life()) as f32;
        }
        self.tidy();
    }

    fn tidy(&mut self) {
        self.entities.retain(|entity| entity.confidence >= FORGET);
        self.entities.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    }

    /// The box around most of the points: the outermost ones are often of something else.
    fn bounds(&mut self, sighting: &Sighting, world_from_odom: &Pose) -> (Point, Point) {
        let center = world_from_odom.apply(sighting.center);
        if sighting.radius > 0. || sighting.points.is_empty() {
            return (center.map(|v| v - sighting.radius), center.map(|v| v + sighting.radius));
        }
        let (mut low, mut high) = ([0.; 3], [0.; 3]);
        let cut = sighting.points.len() / 25;
        for axis in 0..3 {
            self.scratch.clear();
            self.scratch.extend(sighting.points.iter().map(|p| world_from_odom.apply(*p)[axis]));
            self.scratch.sort_unstable_by(f32::total_cmp);
            (low[axis], high[axis]) = (self.scratch[cut], self.scratch[self.scratch.len() - 1 - cut]);
        }
        (low, high)
    }

    /// Takes in what was found of `query` in one picture, and that the rest of it was not.
    pub fn observe(&mut self, query: Label, sightings: &[Sighting], world_from_odom: &Pose, world_from_cam: &Pose, view: &DepthFrame, anchor: u32) {
        let at = view.sensed.at;
        let mut met = 0u64;
        for sighting in sightings {
            let center = world_from_odom.apply(sighting.center);
            let bounds = self.bounds(sighting, world_from_odom);
            let known = self.entities.iter().enumerate().filter(|(i, entity)| {
                let passed = (at - entity.last_seen_s).abs().min(60.) as f32;
                let gate = match entity.kind {
                    // As far as it may have gone meanwhile.
                    EntityKind::Person => (0.6 + passed).min(3.),
                    EntityKind::Ball => (0.25 + 0.6 * passed).min(1.5),
                    _ => (0.6 * length(sub(entity.high, entity.low))).clamp(0.15, 0.8),
                };
                met >> i & 1 == 0 && entity.kind == sighting.kind && agree(entity.label.as_str(), sighting.label.as_str())
                    && (length(sub(entity.center, center)) < gate || overlap((entity.low, entity.high), bounds) > 0.1)
            });
            let known = known.min_by(|(_, a), (_, b)| length(sub(a.center, center)).total_cmp(&length(sub(b.center, center)))).map(|(i, _)| i);
            let [head, torso] = [sighting.head, sighting.torso].map(|p| p.map(|p| world_from_odom.apply(p)));
            if let Some(i) = known {
                met |= 1 << i;
                let entity = &mut self.entities[i];
                if at < entity.last_seen_s {
                    // A slower model tells of an older picture. Where the thing is now is known better; only
                    // how high the head is may still be news.
                    if entity.head.is_none() {
                        entity.head = head.map(|p| [p[0] + entity.center[0] - center[0], p[1] + entity.center[1] - center[1], p[2]]);
                    }
                    continue;
                }
                // A ball is small and measured well: a kick depends on where it is now.
                let has_moved = entity.kind.is_mobile() && length(sub(entity.center, center)) > if entity.kind == EntityKind::Ball { 0.04 } else { 0.1 };
                let share = if has_moved { 0.85 } else { (1. / (entity.observations as f32 + 1.)).max(0.25) };
                let blend = |a: Point, b: Point| add(a, scale(sub(b, a), share));
                (entity.center, entity.low, entity.high) = (blend(entity.center, center), blend(entity.low, bounds.0), blend(entity.high, bounds.1));
                entity.last_center = center;
                // The body model alone knows where the head is. What only the segmenter saw takes it along.
                let shift = sub(entity.center, entity.torso.unwrap_or(entity.center));
                entity.head = head.or_else(|| entity.head.map(|p| [p[0] + shift[0], p[1] + shift[1], p[2]]));
                entity.torso = torso.or_else(|| entity.torso.map(|p| [p[0] + shift[0], p[1] + shift[1], p[2]]));
                for (have, new) in entity.rgb.iter_mut().zip(sighting.rgb) {
                    *have = (f32::from(*have) + (f32::from(new) - f32::from(*have)) * share).round() as u8;
                }
                entity.confidence += (1. - entity.confidence) * 0.5 * sighting.score;
                (entity.observations, entity.last_seen_s) = (entity.observations + 1, at);
                if sighting.label.as_str().len() > entity.label.as_str().len() {
                    entity.label = sighting.label;
                }
                continue;
            }
            if self.entities.len() == MOST {
                // They are in order, so it is the last one, which is not one met just now unless all were.
                self.entities.pop();
                met &= !(1 << (MOST - 1));
            }
            self.last_id += 1;
            met |= 1 << self.entities.len();
            self.entities.push(WorldEntity {
                id: self.last_id, label: sighting.label, kind: sighting.kind, confidence: 0.7 * sighting.score, center, last_center: center,
                low: bounds.0, high: bounds.1, rgb: sighting.rgb, observations: 1, last_seen_s: at, head, torso, anchor,
            });
        }
        let cam_from_world = world_from_cam.inverse();
        for (_, entity) in self.entities.iter_mut().enumerate().filter(|(i, entity)| met >> i & 1 == 0 && at >= entity.last_seen_s && agree(entity.label.as_str(), query.as_str())) {
            let p = cam_from_world.apply(entity.center);
            let Some([x, y]) = view.lens.project(p).filter(|_| (0.12..2.5).contains(&p[2])) else { continue };
            let is_inside = |v: f32, size: usize| (0.08..0.92).contains(&(v / size as f32));
            if !is_inside(x, view.lens.width) || !is_inside(y, view.lens.height) {
                continue;
            }
            // Something nearer may hide it; what is behind its place says that it is gone.
            let behind = view.z[view.lens.index([x, y])] - p[2];
            entity.confidence *= if behind > entity.reach() + 0.04 + 0.05 * p[2] { 0.4 } else if behind > -0.1 { 0.7 } else { 1. };
        }
        self.tidy();
    }

    pub fn reanchor(&mut self, moves: &[Move]) {
        for entity in &mut self.entities {
            let Some(step) = moves.iter().find(|step| step.anchor == entity.anchor) else { continue };
            let half = scale(sub(entity.high, entity.low), 0.5 * step.scale);
            // The box around the turned box. A ball is as wide whichever way it is turned.
            let half = if entity.kind == EntityKind::Ball { half } else { step.delta.rot.map(|row| dot(row.map(f32::abs), half)) };
            let middle = step.apply(scale(add(entity.low, entity.high), 0.5));
            (entity.low, entity.high) = (sub(middle, half), add(middle, half));
            for p in [&mut entity.center, &mut entity.last_center].into_iter().chain(&mut entity.head).chain(&mut entity.torso) {
                *p = step.apply(*p);
            }
        }
    }
}

/// Things that the model is told about at once.
const TOLD: usize = 5;

/// To two decimals.
pub fn number(value: f32) -> Value {
    if value.is_finite() { Value::F64((f64::from(value) * 100.).round() / 100.) } else { Value::Null }
}

fn degrees(angle: f32) -> Value {
    Value::Int(angle.to_degrees().round() as i64)
}

/// One thing as the model is told about it, from where the duck stands. Bearings count to the left.
pub fn describe(entity: &WorldEntity, stance: &Stance, now: f64) -> Value {
    let (far, bearing) = stance.to(entity.floor());
    let colour = matches!(entity.kind, EntityKind::Ball | EntityKind::Object).then(|| ("colour", s(colour(entity.rgb))));
    let facts = [("id", Value::Int(entity.id.into())), ("label", s(entity.label.as_str()))];
    let place = [
        ("dist_m", number(far)),
        ("bearing_deg", degrees(bearing)),
        ("xyz_m", Value::Arr(entity.center.map(number).into())),
        ("age_s", Value::Int((now - entity.last_seen_s).max(0.).round() as i64)),
    ];
    obj(facts.into_iter().chain(colour).chain(place).collect())
}

/// The room in some 200 tokens: where the duck is, the nearest things, and what it could fall off or run into.
pub fn to_llm_context<'a>(entities: impl Iterator<Item = &'a WorldEntity>, stance: &Stance, now: f64, cliff: Option<(f32, f32)>, obstacle: Option<(f32, f32)>) -> Value {
    let mut near: Vec<_> = entities.collect();
    near.sort_by(|a, b| stance.to(a.floor()).0.total_cmp(&stance.to(b.floor()).0));
    // Nobody is left out for being farther away than a cup.
    near.sort_by_key(|entity| !matches!(entity.kind, EntityKind::Person | EntityKind::Ball));
    let place = |at: Option<(f32, f32)>| at.map_or(Value::Null, |(far, bearing)| obj(vec![("dist_m", number(far)), ("bearing_deg", degrees(bearing))]));
    obj(vec![
        ("robot", obj(vec![("xy_m", Value::Arr(stance.at.map(number).into())), ("yaw_deg", degrees(stance.yaw))])),
        ("things", Value::Arr(near.iter().take(TOLD).map(|entity| describe(entity, stance, now)).collect())),
        ("more_things", Value::Int(near.len().saturating_sub(TOLD) as i64)),
        ("nearest_cliff", place(cliff)),
        ("nearest_obstacle", place(obstacle)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_colours_are_told_apart() {
        assert_eq!(label_of("  The RED, ball:3 ").as_str(), "red ball 3");
        assert_eq!(label_of("a coffee-mug!").as_str(), "coffee-mug");
        for (label, kind) in [("red ball", EntityKind::Ball), ("small child", EntityKind::Person), ("table edge", EntityKind::Hazard), ("table", EntityKind::Furniture), ("mug", EntityKind::Object)] {
            assert_eq!(EntityKind::of(label), kind, "{label}");
        }
        assert!(EntityKind::ALL.iter().enumerate().all(|(i, kind)| usize::from(kind.class()) == i + 1));
        assert!(agree("ball", "red ball") && !agree("blue ball", "red ball") && !agree("chair", "table"));
        for (rgb, name) in [([210, 30, 25], "red"), ([230, 120, 20], "orange"), ([230, 210, 40], "yellow"), ([40, 160, 60], "green"), ([30, 60, 200], "blue"), ([120, 50, 200], "purple"), ([240, 90, 180], "pink"), ([240, 240, 235], "white"), ([12, 12, 12], "black"), ([120, 118, 115], "grey")] {
            assert_eq!(colour(rgb), name);
        }
        let ball = WorldEntity { id: 7, label: label_of("ball"), kind: EntityKind::Ball, rgb: [210, 30, 25], ..WorldEntity::default() };
        assert!(["", "ball", "red ball", "red", "7", "#7"].iter().all(|words| ball.fits(words)));
        assert!(!["blue ball", "8", "mug"].iter().any(|words| ball.fits(words)));
    }

    #[test]
    fn the_words_for_the_model_stay_short_and_name_the_person() {
        let thing = |id: u32, label: &str, x: f32| WorldEntity {
            id, label: label_of(label), kind: EntityKind::of(label), confidence: 0.9, center: [x, 0.5, 0.1], last_seen_s: 90., ..WorldEntity::default()
        };
        let room: Vec<_> = (0..20).map(|i| thing(i, "wooden box", 0.3 + 0.1 * i as f32)).chain([thing(40, "person", 6.), thing(41, "red ball", 5.)]).collect();
        let stance = Stance { at: [0., 0.5], yaw: std::f32::consts::FRAC_PI_2, eye_height: 0.2 };
        let told = to_llm_context(room.iter(), &stance, 100., Some((0.42, 0.1)), None);
        let json = told.to_json();
        // Four characters make a token, about.
        assert!((400..1000).contains(&json.len()), "{} characters: {json}", json.len());
        let things = told.get("things").and_then(Value::as_arr).unwrap();
        let labels: Vec<_> = things.iter().map(|thing| thing.get("label").and_then(Value::as_str).unwrap()).collect();
        assert_eq!(labels, ["red ball", "person", "wooden box", "wooden box", "wooden box"]);
        assert_eq!((things[0].get("bearing_deg"), things[0].get("age_s")), (Some(&Value::Int(-90)), Some(&Value::Int(10))));
        assert_eq!((told.get("more_things"), told.get("nearest_obstacle")), (Some(&Value::Int(17)), Some(&Value::Null)));
    }

    #[test]
    fn a_person_fades_sooner_than_a_chair() {
        let mut graph = EntityGraph::default();
        for label in ["person", "chair"] {
            graph.entities.push(WorldEntity { label: label_of(label), kind: EntityKind::of(label), confidence: 0.8, ..WorldEntity::default() });
        }
        (0..=1500).for_each(|i| graph.fade(f64::from(i) * 0.1));
        let left: Vec<_> = graph.iter().map(|entity| (entity.label.as_str().to_string(), entity.confidence)).collect();
        assert!(left.len() == 1 && left[0].0 == "chair" && left[0].1 > 0.7, "{left:?}");
    }
}
