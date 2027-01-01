//! A room without a GPU: a table top over a floor 70 cm lower, a box, a red ball and a person, all found by
//! casting rays. The hub's place is taken by [`Mock`], which answers in the models' own formats, late and
//! with a wrong scale. The duck walks with some inertia, and is told only what a real one is told.
use super::costmap::*;
use super::entities::*;
use super::hub_client::*;
use super::render_data::WorldOverlayMesh;
use super::*;
use crate::daemon::sim::SimTransport;
use crate::link::{SkillRequest, TofFrame};
use crate::test_alloc::measured;
use crate::types::{Stick, UiCmd, TOF_VALID};
use makepad_ai_hub::makepad_base64::base64_decode;
use makepad_ai_hub::protocol::GenerateRequestJson;
use makepad_ai_hub::registry::Domain;
use makepad_ai_hub::testpattern::{decode_png_rgb8, encode_png_gray16, encode_png_rgba};
use makepad_strict_json::{obj, parse, s, Value};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Thing {
    Ground,
    Box,
    Ball,
    Person,
}

#[derive(Clone)]
struct Room {
    /// The table top is between these, at height 0.
    table: ([f32; 2], [f32; 2]),
    blocks: Vec<(Point, Point)>,
    ball: Option<Point>,
    person: Option<[f32; 2]>,
}

const BALL_M: f32 = 0.035;
const FACE_M: f32 = 1.2;

impl Default for Room {
    fn default() -> Self {
        Self { table: ([-1., -1.], [2., 1.]), blocks: vec![], ball: None, person: None }
    }
}

fn hit_box(from: Point, along: Point, (low, high): (Point, Point)) -> Option<f32> {
    let (mut enter, mut leave) = (0f32, f32::INFINITY);
    for axis in 0..3 {
        let [a, b] = [low, high].map(|side| (side[axis] - from[axis]) / along[axis]);
        (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
    }
    (enter <= leave && enter > 0.).then_some(enter)
}

fn hit_sphere(from: Point, along: Point, middle: Point, radius: f32) -> Option<f32> {
    let offset = sub(from, middle);
    let (half, rest) = (dot(offset, along), dot(offset, offset) - radius * radius);
    let root = half * half - rest;
    (root >= 0.).then(|| -half - root.sqrt()).filter(|far| *far > 0.)
}

impl Room {
    /// How far along a unit vector the nearest thing is, and what.
    fn cast(&self, from: Point, along: Point) -> (f32, Thing) {
        let mut best = (f32::INFINITY, Thing::Ground);
        let mut meet = |far: Option<f32>, thing| {
            if let Some(far) = far.filter(|far| *far < best.0) {
                best = (far, thing);
            }
        };
        if along[2] < 0. {
            let far = -from[2] / along[2];
            let at = add(from, scale(along, far));
            let ([x0, y0], [x1, y1]) = self.table;
            let is_on_table = (x0..x1).contains(&at[0]) && (y0..y1).contains(&at[1]);
            meet(Some(if is_on_table { far } else { -(from[2] + 0.7) / along[2] }), Thing::Ground);
        }
        self.blocks.iter().for_each(|block| meet(hit_box(from, along, *block), Thing::Box));
        if let Some(ball) = self.ball {
            meet(hit_sphere(from, along, ball, BALL_M), Thing::Ball);
        }
        if let Some([x, y]) = self.person {
            meet(hit_box(from, along, ([x - 0.1, y - 0.16, -0.7], [x + 0.1, y + 0.16, FACE_M - 0.15])), Thing::Person);
            meet(hit_sphere(from, along, [x, y, FACE_M], 0.11), Thing::Person);
        }
        best
    }
}

/// The hub's models, knowing the room and where each picture was taken. A picture carries its number in a
/// patch that survives the crop for the multi-view model.
#[derive(Default)]
struct Mock {
    seen: Mutex<Vec<(Pose, Room)>>,
    /// What the depth model's metres are too long by.
    depth_error: f32,
    is_dead: bool,
    asked: Mutex<Vec<(Domain, String)>>,
}

const WIDTH: usize = 160;
const HEIGHT: usize = 90;
const FIELD: f32 = 52.;
const RED: [u8; 3] = [205, 35, 30];

impl Mock {
    fn new() -> Self {
        Self { depth_error: 1.25, ..Self::default() }
    }

    fn lens() -> Lens {
        Lens::of_field(WIDTH, HEIGHT, FIELD)
    }

    fn shoot(&self, room: &Room, truth: Pose, sensed: Sensed) -> Shot {
        let mut seen = self.seen.lock().unwrap();
        let number = seen.len() as u32 + 1;
        seen.push((truth, room.clone()));
        let mut rgb = Vec::with_capacity(WIDTH * HEIGHT * 3);
        for (_, _, thing) in pixels(room, &truth) {
            rgb.extend(match thing {
                Thing::Ground => [150, 130, 100],
                Thing::Box => [60, 90, 160],
                Thing::Ball => RED,
                Thing::Person => [90, 140, 90],
            });
        }
        let left = (WIDTH - HEIGHT) / 2;
        for (y, x) in (0..4).flat_map(|y| (left..left + 4).map(move |x| (y, x))) {
            rgb[(y * WIDTH + x) * 3..][..3].copy_from_slice(&number.to_be_bytes()[1..]);
        }
        Shot::new(sensed, WIDTH, HEIGHT, FIELD, rgb).unwrap()
    }

    fn number(png: &str, at: usize) -> usize {
        let (rgb, width, _) = decode_png_rgb8(&base64_decode(png.as_bytes()).unwrap()).unwrap();
        let i = (at / 10_000 * width as usize + at % 10_000) * 3;
        u32::from_be_bytes([0, rgb[i], rgb[i + 1], rgb[i + 2]]) as usize - 1
    }

    fn depth(&self, room: &Room, truth: &Pose) -> Vec<Vec<u8>> {
        // It takes our lens for one of 60 degrees across.
        let stretch = Self::lens().f[0] / WIDTH as f32 / (0.5 / 30f32.to_radians().tan());
        let mm: Vec<u16> = pixels(room, truth).map(|(_, z, _)| (z / stretch * self.depth_error * 1000.).min(65_535.) as u16).collect();
        vec![encode_png_gray16(&mm, WIDTH, HEIGHT).unwrap(), br#"{"metric":true,"unit":"mm","min":100.0,"max":9000.0,"focal_px":436.48}"#.to_vec()]
    }

    fn mask(room: &Room, truth: &Pose, prompt: &str) -> Vec<Vec<u8>> {
        let (label, count) = prompt.split_once(':').unwrap();
        assert!(count.parse::<u32>().is_ok_and(|count| count > 0));
        let wanted = match label {
            "ball" | "red ball" => Some(Thing::Ball),
            "person" => Some(Thing::Person),
            "box" => Some(Thing::Box),
            _ => None,
        };
        let grey: Vec<u16> = pixels(room, truth).map(|(_, _, thing)| if Some(thing) == wanted { 61_000 } else { 800 }).collect();
        vec![encode_png_gray16(&grey, WIDTH, HEIGHT).unwrap(), vec![]]
    }

    /// The body model guesses its focal length from the picture's size.
    fn body(room: &Room, truth: &Pose) -> Vec<Vec<u8>> {
        let focal = (WIDTH as f32).hypot(HEIGHT as f32);
        let is_seen = pixels(room, truth).any(|(_, _, thing)| thing == Thing::Person);
        let numbers = |values: &[f32]| Value::Arr(values.iter().map(|v| Value::F64((*v).into())).collect());
        let people: Vec<_> = room.person.filter(|_| is_seen).iter().map(|[x, y]| {
            let cam = truth.inverse();
            let middle = cam.apply([*x, *y, 0.6]);
            let points: Vec<f32> = (0..70).flat_map(|i| {
                let at = match i {
                    0..=4 => [*x, *y, FACE_M],
                    5 | 6 => [*x, *y + if i == 5 { 0.15 } else { -0.15 }, 0.9],
                    9 | 10 => [*x, *y + if i == 9 { 0.1 } else { -0.1 }, 0.3],
                    _ => [*x, *y, i as f32 / 70.],
                };
                sub(cam.apply(at), middle)
            }).collect();
            let at = [middle[0], middle[1], middle[2] * focal / Self::lens().f[0]];
            obj(vec![("cam_t", numbers(&at)), ("focal", Value::F64(focal.into())), ("kp3d", numbers(&points))])
        }).collect();
        vec![obj(vec![("n_people", Value::Int(people.len() as i64)), ("people", Value::Arr(people))]).to_json().into_bytes()]
    }

    /// Knows the true poses, and answers in the frame of the first view that it was given.
    fn views(&self, request: &GenerateRequestJson) -> Vec<Vec<u8>> {
        const AT: usize = 4 * 10_000 + 4;
        let inputs = request.inputs.as_ref().unwrap();
        let known = inputs.iter().find(|input| input.name == "views").unwrap();
        let known = parse(&base64_decode(known.data_b64.as_bytes()).unwrap()).unwrap();
        let known = known.get("views").and_then(Value::as_arr).unwrap();
        let float = |value: &Value| if let Value::F64(value) = value { *value as f32 } else { panic!("{value:?}") };
        let given = known[0].get("pose").unwrap();
        let list = |key: &str| given.get(key).and_then(Value::as_arr).unwrap().iter().map(float).collect::<Vec<_>>();
        let given = Pose::from_xyzw(list("quat").try_into().unwrap(), list("trans").try_into().unwrap()).unwrap();
        let mut pictures = vec![Self::number(request.input_b64.as_ref().unwrap(), AT)];
        pictures.extend((1..known.len()).map(|i| Self::number(&inputs.iter().find(|input| input.name == format!("view_{i}")).unwrap().data_b64, AT)));
        let seen = self.seen.lock().unwrap();
        let back = given.after(&seen[pictures[0]].0.inverse());
        let numbers = |values: &[f32]| Value::Arr(values.iter().map(|v| Value::F64((*v).into())).collect());
        let (mut maps, mut views) = (Vec::new(), Vec::new());
        for (picture, known) in pictures.iter().zip(known) {
            let (truth, room) = &seen[*picture];
            let k: Vec<f32> = known.get("k").and_then(Value::as_arr).unwrap().iter().map(float).collect();
            let pose = back.after(truth);
            let start = maps.len();
            for i in 0..VIEW_SIZE * VIEW_SIZE {
                // Only the samples that are looked at: the rest costs time and tells nothing.
                let (x, y) = (i % VIEW_SIZE, i / VIEW_SIZE);
                let z = if x % 8 == 0 && y % 8 == 0 {
                    let ray = [(x as f32 - k[2]) / k[0], (y as f32 - k[3]) / k[1], 1.];
                    room.cast(truth.pos, truth.turn(scale(ray, 1. / length(ray)))).0 / length(ray)
                } else {
                    0.
                };
                maps.extend(z.to_le_bytes());
            }
            maps.resize(maps.len() + VIEW_SIZE * VIEW_SIZE * 4, 0);
            maps.resize(maps.len() + VIEW_SIZE * VIEW_SIZE, 1);
            views.push(obj(vec![
                ("k", numbers(&k)),
                ("pose", obj(vec![("quat", numbers(&pose.quat_xyzw())), ("trans", numbers(&pose.pos))])),
                ("depth_offset", Value::Int(start as i64)),
                ("mask_offset", Value::Int((start + VIEW_SIZE * VIEW_SIZE * 8) as i64)),
            ]));
        }
        let json = obj(vec![("width", Value::Int(518)), ("height", Value::Int(518)), ("metric_scale", Value::F64(1.)), ("frame", s("input")), ("views", Value::Arr(views))]);
        vec![json.to_json().into_bytes(), maps]
    }
}

/// Every pixel's distance, depth and thing, row by row.
fn pixels<'a>(room: &'a Room, truth: &'a Pose) -> impl Iterator<Item = (f32, f32, Thing)> + 'a {
    let lens = Mock::lens();
    (0..WIDTH * HEIGHT).map(move |i| {
        let ray = lens.ray((i % WIDTH) as f32, (i / WIDTH) as f32);
        let (far, thing) = room.cast(truth.pos, truth.turn(scale(ray, 1. / length(ray))));
        (far, far / length(ray), thing)
    })
}

impl VisionHub for Mock {
    fn run(&self, domain: Domain, request: GenerateRequestJson, _: &AtomicBool) -> Result<Vec<Vec<u8>>, String> {
        self.asked.lock().unwrap().push((domain, request.prompt.clone().unwrap_or_default()));
        if self.is_dead {
            return Err("no hub".into());
        }
        if domain == Domain::Multiview {
            assert_eq!(request.model, VIEWS_MODEL);
            return Ok(self.views(&request));
        }
        let (truth, room) = self.seen.lock().unwrap()[Self::number(request.input_b64.as_ref().unwrap(), 10_000 + (WIDTH - HEIGHT) / 2 + 1)].clone();
        let prompt = request.prompt.unwrap_or_default();
        Ok(match (domain, request.model.as_str()) {
            (Domain::Depth, DEPTH_MODEL) => self.depth(&room, &truth),
            (Domain::Segment, SEGMENT_MODEL) => Self::mask(&room, &truth, &prompt),
            (Domain::Body, BODY_MODEL) => Self::body(&room, &truth),
            (domain, model) => panic!("{domain:?} {model}"),
        })
    }
}

const EYE_HEIGHT: f32 = 0.2;

/// Where a camera is in a duck that stands there and holds its head so.
fn eye(at: [f32; 2], yaw: f32, pitch: f32) -> Pose {
    let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
    let (ahead, right) = ([cy * cp, sy * cp, -sp], [sy, -cy, 0.]);
    let down = cross(ahead, right);
    Pose { rot: [0, 1, 2].map(|i| [right[i], down[i], ahead[i]]), pos: [at[0], at[1], EYE_HEIGHT] }
}

/// A duck in the room, with everything that thinks for it.
struct Life {
    room: Room,
    mock: Mock,
    engine: WorldEngine,
    now: f64,
    at: [f32; 2],
    yaw: f32,
    speed: [f32; 3],
    /// The head's pitch and yaw.
    head: [f32; 2],
    wanted: Steering,
    /// How wrong the odometry's turning and walking are.
    slip: f32,
    odom: ([f32; 2], f32),
    has_beams: bool,
    /// Else the multi-view model never answers: most tests do without, as its pictures are large.
    has_views: bool,
    answers: VecDeque<(f64, Answer)>,
    shot_at: f64,
    /// The clock that the range finder's frames are stamped with.
    began: Instant,
    /// The least room to the table's edge and to the blocks on the way.
    edge_room: f32,
    block_room: f32,
}

impl Life {
    fn new(room: Room) -> Self {
        Self {
            room, mock: Mock::new(), engine: WorldEngine::new(WorldConfig::default()), now: 0., at: [0.; 2], yaw: 0., speed: [0.; 3], head: [0.; 2],
            wanted: Steering::default(), slip: 0., odom: ([0.; 2], 0.), has_beams: true, has_views: false, answers: VecDeque::new(), shot_at: -1., began: Instant::now(), edge_room: 9., block_room: 9.,
        }
    }

    fn sensed(&self) -> Sensed {
        let truth = eye(self.at, self.yaw + self.head[1], self.head[0]);
        let odom_from_cam = eye(self.odom.0, self.odom.1 + self.head[1], self.head[0]);
        let beams = std::array::from_fn(|zone| {
            let [ahead, left, up] = direction(zone).map(|v| v as f32);
            let along = [-left, -up, ahead];
            let far = self.room.cast(truth.pos, truth.turn(along)).0;
            Beam { from: [0.; 3], along, far: if !self.has_beams { 0. } else if far > 4. { f32::INFINITY } else { far } }
        });
        Sensed { at: self.now, stance: Stance { at: self.odom.0, yaw: self.odom.1, eye_height: EYE_HEIGHT }, odom_from_cam, beams, ranged: self.has_beams.then(|| self.began + Duration::from_secs_f64(self.now)), ranged_from: odom_from_cam, robot: 0, session: 1, source: DuckSource::Sim }
    }

    /// 20 ms.
    fn step(&mut self) {
        const S: f32 = 0.02;
        self.now += f64::from(S);
        for (speed, wanted) in self.speed.iter_mut().zip(self.wanted.drive) {
            *speed += (wanted - *speed) * S / 0.12;
        }
        let [forward, left, turn] = self.speed;
        let walk = |(at, yaw): ([f32; 2], f32), slip: f32| {
            let (sin, cos) = yaw.sin_cos();
            let by = S * (1. + slip);
            ([at[0] + (forward * cos - left * sin) * by, at[1] + (forward * sin + left * cos) * by], yaw + turn * S + slip * forward * S)
        };
        (self.at, self.yaw) = walk((self.at, self.yaw), 0.);
        self.odom = walk(self.odom, self.slip);
        if let Some([neck, pitch, yaw, _]) = self.wanted.head {
            for (head, wanted) in self.head.iter_mut().zip([neck + pitch, yaw]) {
                *head += (wanted - *head).clamp(-4. * S, 4. * S);
            }
        }
        let ([x0, y0], [x1, y1]) = self.room.table;
        let [x, y] = self.at;
        self.edge_room = self.edge_room.min(x - x0).min(x1 - x).min(y - y0).min(y1 - y);
        for (low, high) in &self.room.blocks {
            let beside = [0, 1].map(|i| (low[i] - self.at[i]).max(self.at[i] - high[i]).max(0.));
            self.block_room = self.block_room.min(beside[0].hypot(beside[1]));
        }
        let sensed = self.sensed();
        self.engine.sense(&sensed);
        if self.now - self.shot_at > 0.2 {
            self.shot_at = self.now;
            // The picture's corner carries its number, so it is never the same twice.
            let shot = self.mock.shoot(&self.room, eye(self.at, self.yaw + self.head[1], self.head[0]), sensed);
            self.engine.see(Arc::new(shot));
        }
        while self.answers.front().is_some_and(|(at, _)| *at <= self.now) {
            let (_, answer) = self.answers.pop_front().unwrap();
            self.engine.learn(answer);
        }
        let mut jobs = Vec::new();
        self.wanted = self.engine.tick(self.now, &mut jobs);
        for job in jobs.into_iter().filter(|job| self.has_views || job.question.lane() != Lane::Views) {
            self.answers.push_back((self.now + 0.2, perform(job, &self.mock, &AtomicBool::new(false))));
        }
    }

    /// Until the errand is over, or for so many seconds.
    fn carry_out(&mut self, errand: Errand, seconds: f64) -> Option<Outcome> {
        self.engine.order(Order::Begin(1, errand));
        let end = self.now + seconds;
        while self.now < end {
            self.step();
            if self.wanted.outcome.is_some() {
                return self.wanted.outcome;
            }
        }
        None
    }

    fn wait(&mut self, seconds: f64, head: [f32; 2]) {
        self.engine.order(Order::Halt);
        let end = self.now + seconds;
        while self.now < end {
            self.wanted.head = Some([0., head[0], head[1], 0.]);
            self.step();
        }
    }

    fn map(&self) -> &DuckWorldMap {
        &self.engine.map
    }
}

const BLOCK: (Point, Point) = ([0.5, -0.2, 0.], [0.62, 0.2, 0.2]);

#[test]
fn views_from_all_sides_become_metric_voxels_and_the_tables_edge_a_cliff() {
    let mut life = Life::new(Room { table: ([-0.9, -0.9], [0.9, 0.9]), blocks: vec![BLOCK], ..Room::default() });
    life.has_views = true;
    assert_eq!(life.carry_out(Errand::Scan, 40.), Some(Outcome::Scanned));
    let map = life.map();
    // The model was a quarter off, and the range finder knew.
    assert!((map.depth_scale - 0.8).abs() < 0.02, "{}", map.depth_scale);
    assert!(map.voxels.occupied() > 2000 && map.keyframes.len() > 8);
    let (mut faces, mut floor) = (0, 0);
    for chunk in map.voxels.chunks() {
        for cell in (0..voxel_map::CELLS).filter(|cell| chunk.cells[*cell].hits > 4) {
            let p = chunk.point(cell);
            if p[2] > 0.04 && p[2] < 0.17 && p[1].abs() < 0.15 {
                // The side of the box that the duck sees, as thin as it is.
                assert!((p[0] - BLOCK.0[0]).abs() < 0.02, "{p:?}");
                faces += 1;
            } else if p[2].abs() < 0.03 {
                floor += 1;
            }
        }
    }
    assert!(faces > 60 && floor > 1000, "{faces} {floor}");
    let ground = |x: f32, y: f32| map.costmap.ground([x, y]);
    assert_eq!([ground(0.3, 0.3), ground(-0.5, 0.), ground(0.51, 0.)], [Ground::Floor, Ground::Floor, Ground::Obstacle]);
    for (x, y) in [(0., 0.98), (0., -0.98), (-0.98, 0.), (0.3, 0.98)] {
        assert_eq!(ground(x, y), Ground::Cliff, "{x} {y}");
        assert!(map.costmap.room([x * 0.9, y * 0.9]) < 0.);
    }
    // Behind the box is a shadow that nobody saw.
    assert_eq!(ground(0.72, 0.), Ground::Unknown);
    let (far, _) = life.engine.snapshot().cliff.unwrap();
    assert!((far - 0.9).abs() < 0.08, "{far}");
}

#[test]
fn a_red_ball_stays_known_while_the_duck_looks_away_and_goes_when_it_is_gone() {
    let ball = [0.6, 0.15, BALL_M];
    let mut life = Life::new(Room { ball: Some(ball), ..Room::default() });
    let red = label_of("a red ball");
    assert_eq!(life.carry_out(Errand::Find(red), 10.), Some(Outcome::Found));
    life.wait(1.5, [0.1, 0.]);
    let known = *life.map().entities.best(Some(EntityKind::Ball), "red ball").unwrap();
    assert!(length(sub(known.center, ball)) < 0.03, "{known:?}");
    assert!((known.reach() - BALL_M).abs() < 0.012, "{}", known.reach());
    assert_eq!((known.label.as_str(), colour(known.rgb)), ("red ball", "red"));
    // Its voxels know what they are.
    let class = EntityKind::Ball.class();
    assert!(life.map().voxels.chunks().iter().flat_map(|chunk| chunk.cells.iter()).any(|cell| cell.class == class));
    // Away and back: the same ball.
    for pan in [0.85, -0.85] {
        life.wait(5., [0., pan]);
        let still = life.map().entities.best(None, "red ball").unwrap();
        assert!(still.id == known.id && length(sub(still.center, ball)) < 0.04, "{still:?}");
    }
    assert!(life.now - life.map().entities.best(None, "red ball").unwrap().last_seen_s > 3.);
    assert_eq!(life.carry_out(Errand::Find(red), 10.), Some(Outcome::Found));
    assert_eq!(life.map().entities.iter().filter(|entity| entity.kind == EntityKind::Ball).count(), 1);
    // Someone takes it away while nobody looks.
    life.wait(2., [0., 0.85]);
    life.room.ball = None;
    assert_eq!(life.carry_out(Errand::Find(red), 30.), Some(Outcome::Lost));
    let left = life.map().entities.best(None, "red ball");
    assert!(left.is_none(), "{left:?}");
}

#[test]
fn it_comes_over_around_a_box_and_stops_before_the_face() {
    let person = [1.7, 0.1];
    let mut life = Life::new(Room { table: ([-0.5, -0.8], [2.2, 0.8]), blocks: vec![BLOCK], person: Some(person), ..Room::default() });
    assert_eq!(life.carry_out(Errand::ApproachPerson, 60.), Some(Outcome::Arrived), "at {:?}, {:?}", life.at, life.engine.navigator.last);
    let head = life.wanted.head.unwrap();
    let far = (life.at[0] - person[0]).hypot(life.at[1] - person[1]);
    assert!((0.58..0.72).contains(&far), "{far}");
    let bearing = wrap((person[1] - life.at[1]).atan2(person[0] - life.at[0]) - life.yaw);
    assert!(bearing.abs() < 0.3, "{bearing}");
    // Up to their face, as far as the neck goes.
    assert!(head[1] < -0.45, "{head:?}");
    assert!(life.block_room > 0.05 && life.edge_room > 0.08, "{} {}", life.block_room, life.edge_room);
    let known = life.map().entities.best(Some(EntityKind::Person), "").unwrap();
    assert!((known.head.unwrap()[2] - FACE_M).abs() < 0.1, "{known:?}");
}

#[test]
fn it_never_steps_off_a_table_to_reach_who_stands_beside_it() {
    let mut life = Life::new(Room { table: ([-0.5, -0.6], [0.7, 0.6]), person: Some([1.9, 0.]), ..Room::default() });
    let outcome = life.carry_out(Errand::ApproachPerson, 60.);
    assert!(matches!(outcome, Some(Outcome::Blocked | Outcome::NoFloor)), "{outcome:?}");
    assert!(life.edge_room > 0.05, "{}", life.edge_room);
}

#[test]
fn it_does_not_walk_where_no_floor_was_seen() {
    let mut life = Life::new(Room { ball: Some([1., 0., BALL_M]), ..Room::default() });
    (life.has_beams, life.mock.is_dead) = (false, true);
    let sighting = Sighting { label: label_of("ball"), kind: EntityKind::Ball, score: 1., center: [1., 0., BALL_M], radius: BALL_M, rgb: RED, ..Sighting::default() };
    life.step();
    let sensed = life.sensed();
    let view = Arc::new(DepthFrame { sensed, lens: Lens::of_field(16, 9, FIELD), z: vec![0.; 144], rgb: vec![[0; 3]; 144], scale: 1., is_anchored: false, scale_epoch: 0 });
    life.engine.map.apply(&WorldUpdate::Seen { query: label_of("ball"), sightings: vec![sighting], view });
    assert_eq!(life.carry_out(Errand::GoTo(label_of("ball")), 20.), Some(Outcome::NoFloor));
    assert!(life.at[0] < 0.05, "{:?}", life.at);
    // A model that never answers is asked less and less.
    let asked = life.mock.asked.lock().unwrap().iter().filter(|(domain, _)| *domain == Domain::Depth).count();
    assert!((2..=5).contains(&asked), "{asked} in {:.1} s", life.now);
    assert_eq!(life.engine.snapshot().answered, 0);
}

#[test]
fn it_follows_at_a_distance_and_looks_for_who_hid() {
    let mut life = Life::new(Room { table: ([-0.6, -1.5], [4., 1.5]), person: Some([1., 0.]), ..Room::default() });
    life.engine.order(Order::Begin(1, Errand::FollowPerson));
    let gap = |life: &Life| life.room.person.map_or(0., |[x, y]| (life.at[0] - x).hypot(life.at[1] - y));
    let run = |life: &mut Life, seconds: f64, way: [f32; 2]| {
        let end = life.now + seconds;
        while life.now < end {
            if let Some(person) = &mut life.room.person {
                (0..2).for_each(|i| person[i] += way[i] * 0.02);
            }
            life.step();
            assert_eq!(life.wanted.outcome, None);
            assert!(gap(life) > 0.5 || life.room.person.is_none(), "{} at {:.1} s", gap(life), life.now);
        }
    };
    run(&mut life, 5., [0.; 2]);
    run(&mut life, 9., [0.15, 0.05]);
    assert!(gap(&life) < 1.3, "{}", gap(&life));
    run(&mut life, 8., [0.; 2]);
    assert!((0.62..0.88).contains(&gap(&life)), "{}", gap(&life));
    assert_eq!((life.wanted.phase, life.wanted.drive), (Phase::Rest, [0.; 3]));
    // They step out of sight. It looks around, and goes on when they are back.
    let place = life.room.person.take();
    run(&mut life, 5., [0.; 2]);
    assert_eq!(life.wanted.phase, Phase::Seek);
    life.room.person = place.map(|[x, y]| [x - 0.1, y - 0.7]);
    run(&mut life, 14., [0.; 2]);
    assert!((0.6..0.9).contains(&gap(&life)), "{} {:?}", gap(&life), life.wanted);
    assert!(life.edge_room > 0.08);
}

#[test]
fn it_lines_up_behind_the_ball_and_kicks_with_the_right_foot_for_it() {
    let mut feet = Vec::new();
    for (ball, yaw) in [([0.8, 0.1], 0.), ([0.8, -0.1], 0.), ([-0.4, 0.45], -FRAC_PI_2)] {
        let mut life = Life::new(Room { ball: Some([ball[0], ball[1], BALL_M]), ..Room::default() });
        (life.yaw, life.odom.1) = (yaw, yaw);
        let outcome = life.carry_out(Errand::AlignAndKickBall(label_of("red ball")), 90.);
        let Some(Outcome::Kicked(skill)) = outcome else { panic!("{ball:?}: {outcome:?} at {:?}", life.at) };
        assert_eq!(life.wanted.skill, Some(skill));
        assert_eq!(life.wanted.drive, [0.; 3]);
        // Where the ball lies as the duck sees it: ahead, and before the foot that kicks.
        let (far, bearing) = Stance { at: life.at, yaw: life.yaw, eye_height: 0.2 }.to(ball);
        let (ahead, left) = (far * bearing.cos(), far * bearing.sin());
        let side = if skill == SkillRequest::KickLeft { FOOT_M } else { -FOOT_M };
        assert!((left - side).abs() < 0.035, "{ball:?} {skill:?}: {left}");
        assert!((0.03..=STAGE_M).contains(&ahead), "{ball:?}: {ahead}");
        assert!(life.edge_room > 0.1);
        feet.push(skill);
    }
    // The nearer foot.
    assert_eq!(feet[..2], [SkillRequest::KickLeft, SkillRequest::KickRight]);
}

/// The ball lies 10 cm from the table's edge, which it has looked at before, or not.
#[test]
fn no_ball_at_a_tables_edge_is_worth_a_fall() {
    for (yaw, is_scanned) in [(0., true), (0., false), (FRAC_PI_2, true), (FRAC_PI_2, false)] {
        let mut life = Life::new(Room { table: ([-0.9, -0.9], [1.2, 0.55]), ball: Some([0.5, 0.45, BALL_M]), ..Room::default() });
        (life.yaw, life.odom.1) = (yaw, yaw);
        if is_scanned {
            assert_eq!(life.carry_out(Errand::Scan, 40.), Some(Outcome::Scanned));
        }
        let outcome = life.carry_out(Errand::AlignAndKickBall(label_of("ball")), 120.);
        assert!(matches!(outcome, Some(Outcome::Kicked(_) | Outcome::Blocked | Outcome::NoFloor | Outcome::Misaligned)), "{outcome:?}");
        // Its middle keeps the whole distance that every walk keeps.
        assert!(life.edge_room > 0.12, "{yaw} {is_scanned}: {} and {outcome:?}", life.edge_room);
    }
}

#[test]
fn a_ball_that_rolls_aside_before_the_kick_is_not_kicked_at() {
    let mut life = Life::new(Room { ball: Some([0.8, 0.1, BALL_M]), ..Room::default() });
    life.engine.order(Order::Begin(1, Errand::AlignAndKickBall(label_of("ball"))));
    let mut stands = 0.;
    let mut has_rolled = false;
    while life.wanted.outcome.is_none() {
        life.step();
        assert!(life.now < 120., "{:?}", life.wanted);
        let far = (life.at[0] - 0.8).hypot(life.at[1] - 0.1);
        stands = if life.wanted.phase == Phase::LineUp && life.wanted.drive == [0.; 3] && far < 0.2 { stands + 0.02 } else { 0. };
        if stands > 0.1 && !has_rolled {
            has_rolled = true;
            life.room.ball = Some([0.8, 0.17, BALL_M]);
        }
    }
    assert!(has_rolled);
    let Some(Outcome::Kicked(skill)) = life.wanted.outcome else { panic!("{:?}", life.wanted) };
    let (far, bearing) = Stance { at: life.at, yaw: life.yaw, eye_height: 0.2 }.to([0.8, 0.17]);
    let side = if skill == SkillRequest::KickLeft { FOOT_M } else { -FOOT_M };
    assert!((far * bearing.sin() - side).abs() < 0.035 && far * bearing.cos() > 0., "{far} {bearing} {skill:?}");
}

/// The walking and the kicking of the app's own simulator, whose body takes real steps. Nothing but the
/// ball's place is given: the floor is what its range finder sees, and right before the feet, where that
/// one does not reach, its camera. No pose of the head shows the floor nearer than 0.12 m, so from where it
/// was put down it does not set off: somebody drives it a little first, with its head down.
#[test]
fn the_simulated_duck_walks_up_to_its_ball_and_kicks_it_away() {
    // From where it wakes up, and after a little way, straight and turned aside.
    for (start, driven) in [([0.; 3], 0), ([0.1, 0., 0.], 125), ([0.1, 0., 0.5], 125)] {
        let mut sim = SimTransport::new(Arc::default(), std::path::PathBuf::new()).unwrap();
        sim.command(UiCmd::Drive(Stick::now([0.; 3], 0)));
        (0..50).for_each(|_| sim.step());
        let mut engine = WorldEngine::new(WorldConfig::default());
        let woke_at = Sensed::of(&sim.snapshot, 0, 0.).stance.at;
        let (mut now, mut jobs, mut kicked, mut refused) = (0., Vec::new(), None, false);
        let floor = Room { table: ([-9., -9.], [9., 9.]), ..Room::default() };
        for step in 0..6000 {
            if step == driven {
                engine.order(Order::Begin(1, Errand::AlignAndKickBall(label_of("ball"))));
            }
            now += 0.02;
            let sensed = Sensed::of(&sim.snapshot, 0, now);
            engine.sense(&sensed);
            if step % 15 == 0 {
                let near: Vec<_> = pixels(&floor, &sensed.odom_from_cam).map(|(far, z, _)| if far < 0.5 { z } else { 0. }).collect();
                let view = DepthFrame { sensed, lens: Mock::lens(), rgb: vec![[90; 3]; near.len()], z: near, scale: 1., is_anchored: true, scale_epoch: 0 };
                engine.map.apply(&WorldUpdate::Depth(Arc::new(view)));
            }
            if step % 25 == 0 && kicked.is_none() {
                let [x, y, z] = sim.snapshot.ball;
                let sighting = Sighting { label: label_of("ball"), kind: EntityKind::Ball, score: 1., center: [x, y, z], radius: z, rgb: RED, ..Sighting::default() };
                let view = Arc::new(DepthFrame { sensed, lens: Lens::of_field(16, 9, FIELD), z: vec![0.; 144], rgb: vec![[0; 3]; 144], scale: 1., is_anchored: true, scale_epoch: 0 });
                engine.map.apply(&WorldUpdate::Seen { query: label_of("ball"), sightings: vec![sighting], view });
            }
            let steering = engine.tick(now, &mut jobs);
            if step < driven {
                sim.command(UiCmd::Drive(Stick::now(start, 0)));
                sim.command(UiCmd::Head([0.5, 0.5, 0., 0.]));
            } else if kicked.is_none() {
                sim.command(UiCmd::Drive(Stick::now(steering.drive, 0)));
                if let Some(head) = steering.head {
                    sim.command(UiCmd::Head(head));
                }
                if driven == 0 && steering.outcome == Some(Outcome::NoFloor) {
                    refused = true;
                    break;
                }
                if let Some(outcome) = steering.outcome {
                    let Outcome::Kicked(skill) = outcome else { panic!("{outcome:?} at {:?} after {now:.1} s", engine.map.stance) };
                    sim.command(UiCmd::Skill(skill));
                    kicked = Some((step, sim.snapshot.ball));
                }
            }
            sim.step();
            assert!(!sim.snapshot.fallen, "after {now:.1} s");
            if kicked.is_some_and(|(at, _)| step > at + 75) {
                break;
            }
        }
        if driven == 0 {
            let at = engine.map.stance.at;
            assert!(refused && (at[0] - woke_at[0]).hypot(at[1] - woke_at[1]) < 0.05, "{:?} at {at:?} from {woke_at:?}", engine.navigator.last);
            continue;
        }
        let (_, before) = kicked.unwrap_or_else(|| panic!("no kick; {:?} at {:?}", engine.navigator.last, engine.map.stance));
        let after = sim.snapshot.ball;
        let rolled = (after[0] - before[0]).hypot(after[1] - before[1]);
        assert!(rolled > 0.03, "{before:?} to {after:?}, the duck at {:?}", engine.map.stance);
    }
}

/// No hub and no picture: the simulator's own room is known by looking at it.
#[test]
fn the_simulated_duck_walks_to_a_point_that_somebody_clicked() {
    // Before it, and behind its back.
    for goal in [[0.35, -0.3], [-0.4, 0.15]] {
        let mut sim = SimTransport::new(Arc::default(), std::path::PathBuf::new()).unwrap();
        let mut engine = WorldEngine::new(WorldConfig { knows_sim: true, ..WorldConfig::default() });
        let (mut jobs, mut ended) = (Vec::new(), None);
        for step in 0..3000 {
            let now = f64::from(step) * 0.02;
            engine.sense(&Sensed::of(&sim.snapshot, 0, now));
            if step == 100 {
                engine.order(Order::Begin(1, Errand::GoToPoint(goal)));
            }
            let steering = engine.tick(now, &mut jobs);
            sim.command(UiCmd::Drive(Stick::now(steering.drive, 0)));
            sim.step();
            assert!(!sim.snapshot.fallen, "after {now:.1} s");
            if steering.outcome.is_some() {
                ended = steering.outcome;
                break;
            }
        }
        let at = engine.map.stance.at;
        assert_eq!(ended, Some(Outcome::Arrived), "to {goal:?}: {:?} at {at:?}", engine.navigator.last);
        assert!((at[0] - goal[0]).hypot(at[1] - goal[1]) < 0.1, "{at:?}");
        assert!(jobs.is_empty(), "no model is asked");
    }
}

#[test]
fn the_ducks_own_poses_put_its_range_finder_on_the_floor() {
    let mut sim = SimTransport::new(Arc::default(), std::path::PathBuf::new()).unwrap();
    sim.command(UiCmd::Head([0., 0.3, 0.4, 0.]));
    (0..60).for_each(|_| sim.step());
    let sensed = Sensed::of(&sim.snapshot, 0, 1.);
    assert!(sensed.odom_from_cam.rot[2][1] < -0.8, "the camera's y points down");
    // It looks to the left and down.
    let ahead = sensed.odom_from_cam.turn([0., 0., 1.]);
    assert!(ahead[1] > 0.2 && ahead[2] < -0.15, "{ahead:?}");
    let ends: Vec<_> = sensed.beams.iter().filter(|beam| beam.far > 0. && beam.far.is_finite()).map(|beam| sensed.odom_from_cam.apply(add(beam.from, scale(beam.along, beam.far)))).collect();
    let floor = ends.iter().filter(|p| p[2].abs() < 0.004).count();
    assert!(floor > 20 && ends.iter().all(|p| p[2] > -0.004), "{floor} of {}", ends.len());
    // Nothing measured, and nothing in sight, are two things.
    let mut snapshot = sim.snapshot;
    snapshot.set_tof(&TofFrame { dist_mm: [1000; TOF_ZONES], status: std::array::from_fn(|zone| [TOF_VALID, TOF_NO_TARGET, 0][zone % 3]) }, snapshot.link_poses[HEAD_LINK]);
    let beams = Sensed::of(&snapshot, 0, 1.).beams;
    assert_eq!([beams[0].far, beams[1].far, beams[2].far], [1., f32::INFINITY, 0.]);
}

#[test]
fn a_range_finder_that_fell_silent_makes_no_floor_and_no_cliff() {
    let mut life = Life::new(Room::default());
    life.mock.is_dead = true;
    life.head = [0.4, 0.];
    let still = life.sensed();
    life.engine.sense(&still);
    let clock = life.map().voxels.clock();
    let mut walked = still;
    // The duck goes on, and its last ranges with it.
    for i in 1..200 {
        walked.at = still.at + f64::from(i) * 0.02;
        walked.stance.at[0] = i as f32 * 0.01;
        walked.odom_from_cam.pos[0] = i as f32 * 0.01;
        life.engine.sense(&walked);
    }
    assert_eq!(life.map().voxels.clock(), clock, "ranges count once");
    assert_eq!(life.map().costmap.ground([1.8, 0.]), Ground::Unknown);
    // What a robot without the sensor says, or one that was away, is nothing: also not that all is open.
    let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
    assert!(Sensed::of(&duck, 0, 0.).beams.iter().all(|beam| beam.far == 0.));
    let frame = TofFrame { dist_mm: [500; TOF_ZONES], status: [TOF_VALID; TOF_ZONES] };
    duck.set_tof(&frame, duck.link_poses[HEAD_LINK]);
    let sensed = Sensed::of(&duck, 0, 0.);
    assert!(sensed.ranged.is_some() && sensed.beams.iter().all(|beam| beam.far == 0.5));
    duck.tof_at = duck.tof_at.and_then(|at| at.checked_sub(TOF_FRESH));
    assert!(Sensed::of(&duck, 0, 0.).ranged.is_none() && Sensed::of(&duck, 0, 0.).beams.iter().all(|beam| beam.far == 0.));
    duck.set_tof(&frame, duck.link_poses[HEAD_LINK]);
    duck.forget_tof();
    assert!(Sensed::of(&duck, 0, 0.).ranged.is_none());
}

/// Answers that took longer than what they were asked about lasted.
#[test]
fn an_answer_counts_for_its_own_room_and_its_own_scale() {
    let mut life = Life::new(Room::default());
    let mut jobs = Vec::new();
    life.now = 1.;
    let sensed = life.sensed();
    life.engine.sense(&sensed);
    let see = |life: &mut Life, sensed: Sensed| {
        let shot = life.mock.shoot(&life.room, sensed.odom_from_cam, sensed);
        life.engine.see(Arc::new(shot));
    };
    let quit = AtomicBool::new(false);
    see(&mut life, sensed);
    life.engine.tick(1., &mut jobs);
    let late = perform(jobs.pop().unwrap(), &life.mock, &quit);
    assert!(jobs.is_empty() && late.result.is_ok());
    let old = life.engine.map.voxels.clock();
    // Another robot whose session has the same number: only the order tells.
    life.engine.order(Order::StartOver);
    let empty = life.engine.snapshot();
    assert_eq!((empty.reset_gen, empty.at), (1, f64::NEG_INFINITY), "it knows of the order, and of no place yet");
    let other = Sensed { at: 1.1, ranged: None, robot: 1, ..sensed };
    life.engine.sense(&other);
    // What the first one still sent comes after the first word of the second: a picture, and where it stood.
    see(&mut life, Sensed { at: 1.05, ..sensed });
    life.engine.sense(&Sensed { at: 1.05, stance: Stance { at: [5.; 2], ..sensed.stance }, ..sensed });
    life.engine.tick(1.1, &mut jobs);
    assert!(jobs.is_empty() && life.map().stance == other.stance);
    assert_eq!((life.engine.snapshot().reset_gen, life.engine.snapshot().at), (1, 1.1));
    let sensed = other;
    life.engine.learn(late);
    assert_eq!((life.map().voxels.occupied(), life.map().keyframes.len()), (0, 0));
    assert!(life.map().voxels.clock() > old, "whoever draws it sees that it is another one");
    // The next session, and a picture that was still on its way from the one before.
    life.engine.sense(&Sensed { at: 1.2, ranged: None, session: 2, ..sensed });
    see(&mut life, sensed);
    life.engine.tick(5., &mut jobs);
    assert!(jobs.is_empty());
    // A depth without ranges is asked for, and the views find another scale before it is there.
    let blind = Sensed { at: 5.1, beams: [Beam::default(); TOF_ZONES], session: 2, ..sensed };
    let keyframe = life.engine.map.add_keyframe(&blind.odom_from_cam, false);
    life.engine.sense(&blind);
    see(&mut life, blind);
    life.engine.tick(5.2, &mut jobs);
    let late = perform(jobs.pop().unwrap(), &life.mock, &quit);
    let views = |scale: f32, scale_epoch: u64| {
        let fix = ViewFix { id: keyframe.id, world_from_cam: keyframe.world_from_cam, scale, scale_epoch };
        Answer { lane: Lane::Views, asked: Asked { session_gen: 2, scale_epoch }, shot: None, result: Ok(WorldUpdate::Views(vec![fix])) }
    };
    let answer = views(0.8, life.map().scale_epoch);
    life.engine.learn(answer);
    assert!((life.map().depth_scale - 0.8).abs() < 1e-6);
    life.engine.learn(late);
    assert!((life.map().depth_scale - 0.8).abs() < 1e-6 && life.map().voxels.occupied() == 0);
    // The range finder says how far things are, and views that were asked for before it do not object.
    let epoch = life.map().scale_epoch;
    let next = life.engine.map.add_keyframe(&blind.odom_from_cam, false);
    let seeing = Sensed { at: 9., ranged: life.sensed().ranged.map(|at| at + Duration::from_secs(8)), session: 2, ..sensed };
    life.engine.sense(&seeing);
    see(&mut life, seeing);
    life.engine.tick(9., &mut jobs);
    let answer = perform(jobs.pop().unwrap(), &life.mock, &quit);
    life.engine.learn(answer);
    let anchored = life.map().depth_scale;
    assert!(life.map().scale_epoch > epoch && anchored != 1.);
    let fix = ViewFix { id: next.id, world_from_cam: next.world_from_cam, scale: 1.5, scale_epoch: epoch };
    life.engine.learn(Answer { lane: Lane::Views, asked: Asked { session_gen: 2, scale_epoch: epoch }, shot: None, result: Ok(WorldUpdate::Views(vec![fix])) });
    assert_eq!(life.map().depth_scale, anchored);
}

/// A window of views that was asked for after the range finder had its say, with depths from before.
#[test]
fn a_scale_is_corrected_once_and_things_in_old_metres_are_not_kept() {
    let mut life = Life::new(Room::default());
    life.head = [0.4, 0.];
    let sensed = life.sensed();
    life.engine.sense(&sensed);
    let shot = Arc::new(life.mock.shoot(&life.room, sensed.odom_from_cam, sensed));
    let quit = AtomicBool::new(false);
    let depth = |life: &Life, has_ranges: bool| {
        let map = life.map();
        let asked = Asked { session_gen: 0, scale_epoch: map.scale_epoch };
        perform(Job { asked, question: Question::Depth { shot: shot.clone(), width: 160, has_ranges, scale: map.depth_scale } }, &life.mock, &quit)
    };
    let Ok(WorldUpdate::Depth(old)) = depth(&life, false).result else { panic!() };
    assert_eq!((old.scale, old.is_anchored, old.scale_epoch), (1., false, 0));
    let keyframe = life.engine.map.add_keyframe(&sensed.odom_from_cam, false);
    let anchored = depth(&life, true);
    life.engine.learn(anchored);
    let scale = life.map().depth_scale;
    assert!((scale - 0.8).abs() < 0.02 && life.map().scale_epoch == 1, "{scale}");
    // The model compares with the old depth and finds the same again.
    let key = KeyShot { id: keyframe.id, world_from_cam: keyframe.world_from_cam, shot: shot.clone(), view: old.clone() };
    let late = perform(Job { asked: Asked { session_gen: 0, scale_epoch: 1 }, question: Question::Views(vec![key]) }, &life.mock, &quit);
    assert!(matches!(&late.result, Ok(WorldUpdate::Views(fixes)) if (fixes[0].scale - 0.8).abs() < 0.02 && fixes[0].scale_epoch == 0));
    life.engine.learn(late);
    assert_eq!((life.map().depth_scale, life.map().scale_epoch), (scale, 1), "not 0.64");
    // What was found by the old depth is a quarter too far off. By a depth that was measured itself it counts.
    let Ok(WorldUpdate::Depth(measured)) = depth(&life, true).result else { panic!() };
    life.engine.map.scale_epoch += 1;
    for (view, count) in [(old, 0), (measured, 1)] {
        let sighting = Sighting { label: label_of("box"), score: 1., center: [1., 0., 0.1], ..Sighting::default() };
        let seen = WorldUpdate::Seen { query: label_of("box"), sightings: vec![sighting], view };
        life.engine.learn(Answer { lane: Lane::Segment, asked: Asked { session_gen: 0, scale_epoch: 1 }, shot: None, result: Ok(seen) });
        assert_eq!(life.map().entities.iter().count(), count);
    }
}

#[test]
fn ranges_tell_the_scale_of_one_picture_and_from_where_they_were_measured() {
    let mut life = Life::new(Room { blocks: vec![BLOCK], ..Room::default() });
    life.head = [0.4, 0.];
    let quit = AtomicBool::new(false);
    let mut jobs = Vec::new();
    let mut anchors = |life: &mut Life, sensed: Sensed| {
        life.engine.sense(&sensed);
        let shot = life.mock.shoot(&life.room, sensed.odom_from_cam, sensed);
        life.engine.see(Arc::new(shot));
        life.engine.tick(sensed.at, &mut jobs);
        let answer = perform(jobs.remove(0), &life.mock, &quit);
        jobs.clear();
        let Ok(WorldUpdate::Depth(view)) = &answer.result else { panic!() };
        let told = (view.is_anchored, view.scale);
        life.engine.learn(answer);
        told
    };
    // The head turns on, and the ranges are still those from before it did.
    let first = life.sensed();
    (life.now, life.head) = (10., [0.6, 0.1]);
    let turned = Sensed { ranged: first.ranged, ranged_from: first.ranged_from, beams: first.beams, ..life.sensed() };
    let (is_anchored, scale) = anchors(&mut life, turned);
    assert!(is_anchored && (scale - 0.8).abs() < 0.02, "{scale}");
    // Another picture with the same ranges has to do with the scale that is known, and with older ones too.
    for (at, ranged) in [(20., first.ranged), (30., first.ranged.and_then(|at| at.checked_sub(Duration::from_millis(1))))] {
        assert_eq!(anchors(&mut life, Sensed { at, ranged, ..turned }), (false, scale));
    }
    (life.now, life.head) = (40., [0.5, 0.]);
    let next = life.sensed();
    assert!(anchors(&mut life, next).0);
    // The app's own snapshots keep the head's place with the ranges.
    let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
    duck.link_poses[HEAD_LINK].pos = [1., 2., 3.];
    duck.set_tof(&TofFrame { dist_mm: [500; TOF_ZONES], status: [TOF_VALID; TOF_ZONES] }, duck.link_poses[HEAD_LINK]);
    let before = Sensed::of(&duck, 0, 0.);
    duck.link_poses[HEAD_LINK].pos = [4., 2., 3.];
    let after = Sensed::of(&duck, 0, 0.1);
    assert!(before.ranged_from == before.odom_from_cam && after.ranged_from == before.odom_from_cam && after.odom_from_cam != before.odom_from_cam);
}

#[test]
fn an_answer_for_another_room_only_sets_the_model_free() {
    let mut life = Life::new(Room::default());
    let mut jobs = Vec::new();
    let mut ask = |life: &mut Life, at: f64, session: u32| {
        let sensed = Sensed { at, session, ..life.sensed() };
        life.engine.sense(&sensed);
        let shot = life.mock.shoot(&life.room, sensed.odom_from_cam, sensed);
        life.engine.see(Arc::new(shot));
        life.engine.tick(at, &mut jobs);
        jobs.pop().map(|job| job.asked)
    };
    let failed = |asked: Asked| Answer { lane: Lane::Depth, asked, shot: None, result: Err("no hub".into()) };
    let old = ask(&mut life, 1., 1).unwrap();
    // The thread is still busy with the old question.
    assert_eq!(ask(&mut life, 5., 2), None);
    life.engine.learn(failed(old));
    let new = ask(&mut life, 5.1, 2).expect("no wait after a failure that was not this room's");
    assert_ne!(new.session_gen, old.session_gen);
    // One of its own makes it wait, and an old success does not hide that.
    life.engine.learn(failed(new));
    let update = WorldUpdate::Views(vec![]);
    life.engine.learn(Answer { lane: Lane::Depth, asked: old, shot: None, result: Ok(update) });
    assert_eq!((ask(&mut life, 6., 2), life.engine.perception.answered()), (None, 0));
    assert!(ask(&mut life, 7.5, 2).is_some());
}

#[test]
fn a_thing_is_looked_for_by_its_name_and_an_old_picture_moves_nobody() {
    let mut life = Life::new(Room { ball: Some([0.6, 0.15, BALL_M]), ..Room::default() });
    assert_eq!(life.carry_out(Errand::Find(label_of("red ball")), 10.), Some(Outcome::Found));
    let id = life.map().entities.best(None, "red ball").unwrap().id;
    life.mock.asked.lock().unwrap().clear();
    life.carry_out(Errand::GoTo(label_of(&format!("#{id}"))), 3.);
    let asked = life.mock.asked.lock().unwrap().iter().filter(|(domain, _)| *domain == Domain::Segment).map(|(_, prompt)| prompt.clone()).collect::<Vec<_>>();
    assert!(asked.iter().any(|prompt| prompt == "red ball:4") && !asked.iter().any(|prompt| prompt.starts_with(char::is_numeric)), "{asked:?}");
    // Two models tell of a person, the slower one of an older picture.
    let sensed = life.sensed();
    let mut tell = |at: f64, x: f32, head: Option<Point>| {
        let view = Arc::new(DepthFrame { sensed: Sensed { at, ..sensed }, lens: Lens::of_field(16, 9, FIELD), z: vec![0.; 144], rgb: vec![[0; 3]; 144], scale: 1., is_anchored: true, scale_epoch: 0 });
        let sighting = Sighting { label: label_of("person"), kind: EntityKind::Person, score: 1., center: [x, 0., 0.6], head, torso: head.map(|_| [x, 0., 0.6]), ..Sighting::default() };
        life.engine.map.apply(&WorldUpdate::Seen { query: Label::default(), sightings: vec![sighting], view });
        *life.engine.map.entities.best(Some(EntityKind::Person), "").unwrap()
    };
    tell(100., 1.5, None);
    let person = tell(99.5, 1.2, Some([1.2, 0., 1.1]));
    assert_eq!((person.center[0], person.last_seen_s, person.observations), (1.5, 100., 1));
    assert!(length(sub(person.head.unwrap(), [1.5, 0., 1.1])) < 1e-5, "its height is news: {person:?}");
    // A corrected keyframe turns and scales the box with the thing.
    let before = *life.map().entities.best(None, "red ball").unwrap();
    let mut graph = EntityGraph::default();
    let view = DepthFrame { sensed, lens: Lens::of_field(16, 9, FIELD), z: vec![0.; 144], rgb: vec![[0; 3]; 144], scale: 1., is_anchored: true, scale_epoch: 0 };
    let points: Vec<_> = (0..50).flat_map(|i| [[1. + 0.01 * i as f32, 0., 0.1], [1. + 0.01 * i as f32, 0.1, 0.1]]).collect();
    let table = Sighting { label: label_of("table"), kind: EntityKind::Furniture, score: 1., center: [1.25, 0.05, 0.1], points, ..Sighting::default() };
    let ball = Sighting { label: label_of("ball"), kind: EntityKind::Ball, score: 1., center: before.center, radius: 0.04, ..Sighting::default() };
    graph.observe(Label::default(), &[table, ball], &Pose::IDENTITY, &Pose::IDENTITY, &view, 7);
    let size = |graph: &EntityGraph, kind| graph.best(Some(kind), "").map(|thing| sub(thing.high, thing.low)).unwrap();
    let old = size(&graph, EntityKind::Furniture);
    graph.reanchor(&[voxel_map::Move { anchor: 7, delta: Pose::flat(0., 0., FRAC_PI_2), about: [0.; 3], scale: 2. }]);
    let new = size(&graph, EntityKind::Furniture);
    assert!((new[0] - 2. * old[1]).abs() < 1e-4 && (new[1] - 2. * old[0]).abs() < 1e-4, "{old:?} {new:?}");
    assert!(length(sub(size(&graph, EntityKind::Ball), [0.16; 3])) < 1e-4);
}

#[test]
fn the_multi_view_model_takes_back_what_the_odometry_drifted() {
    // It thinks that it walks a tenth farther than it does, and turns.
    let mut runs = [false, true].map(|corrects| {
        let mut life = Life::new(Room { table: ([-9., -9.], [9., 9.]), blocks: vec![([1.6, -0.6, 0.], [1.7, 0.6, 0.3]), ([0.9, 0.5, 0.], [1., 0.6, 0.3])], ..Room::default() });
        (life.slip, life.has_views) = (0.1, corrects);
        let end = 5.;
        while life.now < end {
            life.step();
            life.wanted = Steering { drive: [0.2, 0., 0.], head: Some([0., 0.1, 0., 0.]), ..Steering::default() };
        }
        life
    });
    let error = |life: &Life| {
        let stance = life.map().stance;
        ((stance.at[0] - life.at[0]).hypot(stance.at[1] - life.at[1]), wrap(stance.yaw - life.yaw).abs())
    };
    let [without, with] = [0, 1].map(|i| error(&runs[i]));
    assert!(without.0 > 0.08 && without.1 > 0.07, "{without:?}");
    assert!(with.0 < 0.4 * without.0 && with.1 < 0.4 * without.1, "{with:?}, not {without:?}");
    // The far wall is where it is, and not smeared along the way.
    let smear = |life: &Life| {
        let chunks = life.map().voxels.chunks().iter();
        let points = chunks.flat_map(|chunk| (0..voxel_map::CELLS).filter(|cell| chunk.cells[*cell].hits > 3).map(|cell| chunk.point(cell)));
        let off: Vec<f32> = points.filter(|p| p[2] > 0.06 && p[2] < 0.25 && p[1].abs() < 0.4 && p[0] > 1.3).map(|p| (p[0] - 1.6).abs()).collect();
        assert!(off.len() > 100);
        off.iter().sum::<f32>() / off.len() as f32
    };
    assert!(smear(&runs[1]) < 0.03 && smear(&runs[1]) < 0.6 * smear(&runs[0]), "{} {}", smear(&runs[1]), smear(&runs[0]));
    // Without a range finder the depth's scale comes from the views.
    let life = &mut runs[1];
    let fresh = Life::new(Room { person: Some([2.2, 0.]), ..life.room.clone() });
    *life = fresh;
    (life.has_beams, life.has_views) = (false, true);
    while life.now < 5. {
        life.step();
        life.wanted = Steering { drive: [0.2, 0., 0.], head: Some([0., 0.1, 0., 0.]), ..Steering::default() };
    }
    assert!((life.map().depth_scale - 0.8).abs() < 0.05, "{}", life.map().depth_scale);
    // One pose that cannot be is no reason to throw the room over.
    let (before, stance) = (life.map().voxels.occupied(), life.map().stance);
    let keyframe = *life.map().keyframes.back().unwrap();
    let far_off = Pose { pos: add(keyframe.world_from_cam.pos, [2., 0., 0.]), ..keyframe.world_from_cam };
    life.engine.map.apply(&WorldUpdate::Views(vec![ViewFix { id: keyframe.id, world_from_cam: far_off, scale: 1., scale_epoch: 0 }]));
    assert_eq!((life.map().voxels.occupied(), life.map().stance), (before, stance));
}

#[test]
fn walking_and_drawing_allocate_nothing() {
    let mut life = Life::new(Room { blocks: vec![BLOCK], person: Some([1.7, 0.1]), ball: Some([0.3, 0.6, BALL_M]), ..Room::default() });
    life.carry_out(Errand::Scan, 30.);
    life.engine.order(Order::Begin(2, Errand::FollowPerson));
    (0..150).for_each(|_| life.step());
    // A thing that stays known, so that it walks and plans all the time.
    life.engine.order(Order::Begin(3, Errand::GoTo(label_of("box"))));
    let mut overlay = WorldOverlayMesh::default();
    overlay.rebuild(life.map(), life.engine.navigator.path());
    assert!(overlay.chunks.iter().map(|mesh| mesh.vertices.len()).sum::<usize>() > 4000);
    assert!(overlay.chunks.iter().all(|mesh| mesh.indices.len() * 2 == mesh.vertices.len() * 3));
    assert!(overlay.tags.iter().any(|tag| tag.label.as_str() == "person") && overlay.lines.len() > 60);
    let at_edge = |line: &&render_data::Line| line.width == 3. && (line.from[1].abs() - 1.).abs() < 0.1;
    assert!(overlay.lines.iter().filter(at_edge).count() > 10, "the table's edge is drawn");
    // It nods where it stands, again and again: the same surfaces, each time measured anew.
    const TICKS: usize = 200;
    let mut senses: Vec<_> = (0..TICKS).map(|i| {
        life.now += 0.02;
        life.head = [0.3 + 0.25 * (i as f32 / TICKS as f32 * 4. * PI).sin(), 0.];
        life.sensed()
    }).collect();
    let engine = &mut life.engine;
    let mut lap = |senses: &mut [Sensed]| {
        let (mut walked, mut ranged, mut drawn) = (0, 0, 0);
        let mut allocations = [0; 4];
        for (i, sensed) in senses.iter_mut().enumerate() {
            let before = engine.map.voxels.clock();
            allocations[0] += measured(|| engine.map.sense(sensed));
            ranged += usize::from(engine.map.voxels.clock() != before);
            allocations[1] += measured(|| walked += usize::from(engine.navigator.step(&engine.map, sensed.at).drive != [0.; 3]));
            if i % 6 == 0 {
                let newest = overlay.chunks.iter().map(|mesh| mesh.version).max();
                allocations[2] += measured(|| overlay.rebuild(&engine.map, engine.navigator.path()));
                drawn += usize::from(overlay.chunks.iter().map(|mesh| mesh.version).max() != newest);
            }
            allocations[3] += measured(|| assert!(engine.snapshot().at > 0.));
            // The next lap goes on where this one ends.
            sensed.at += TICKS as f64 * 0.02;
            sensed.ranged = sensed.ranged.map(|at| at + Duration::from_millis(20) * TICKS as u32);
        }
        (allocations, [walked, ranged, drawn])
    };
    (0..3).for_each(|_| _ = lap(&mut senses));
    let (allocations, did) = lap(&mut senses);
    assert_eq!(allocations, [0; 4], "sensing, steering, drawing, telling");
    // It steered, took in ranges and drew them in the lap that was measured.
    assert!(did[0] > TICKS / 2 && did[1] >= 18 && did[2] >= 15, "{did:?}");
}

#[test]
fn it_stands_still_when_the_duck_is_not_heard() {
    let mut life = Life::new(Room { person: Some([1.7, 0.]), ..Room::default() });
    life.engine.order(Order::Begin(1, Errand::ApproachPerson));
    while life.wanted.drive[0] == 0. {
        life.step();
        assert!(life.now < 20.);
    }
    let mut jobs = Vec::new();
    assert!(life.engine.tick(life.now + 0.1, &mut jobs).drive[0] > 0.);
    let blind = life.engine.tick(life.now + 0.5, &mut jobs);
    assert_eq!((blind.drive, blind.outcome), ([0.; 3], None));
    life.step();
    assert!(life.wanted.drive[0] > 0.);
}

/// The threads as the app has them. Dropping the world ends all of them.
#[test]
fn the_worlds_thread_tells_what_it_sees_and_ends_with_its_handle() {
    let mut life = Life::new(Room { ball: Some([0.6, 0., BALL_M]), ..Room::default() });
    life.head = [0.3, 0.];
    let sensed = life.sensed();
    let shots: Vec<_> = (0..40).map(|_| life.mock.shoot(&life.room, sensed.odom_from_cam, sensed)).collect();
    let hub = Arc::new(life.mock);
    let spawner = makepad_widgets::Cx::new(Box::new(|_, _| {})).thread_spawner();
    let mut world = World::spawn(&spawner, WorldConfig::default(), hub.clone()).unwrap();
    let began = Instant::now();
    world.order(Order::Begin(7, Errand::Find(label_of("ball"))));
    let mut shots = shots.into_iter();
    loop {
        let at = began.elapsed().as_secs_f64();
        world.sense(Sensed { at, ..sensed });
        if at > (40 - shots.len()) as f64 * 0.5 {
            let mut shot = shots.next().unwrap();
            shot.sensed.at = at;
            world.see(shot);
        }
        let told = *world.latest();
        if told.steering.outcome == Some(Outcome::Found) {
            assert!(told.errand == 7 && told.voxels > 100 && told.keyframes > 0 && told.answered & 1 == 1);
            assert!(told.entities[0].is_some_and(|ball| (ball.center[0] - 0.6).abs() < 0.04));
            if world.overlay().chunks.iter().any(|mesh| !mesh.vertices.is_empty()) {
                break;
            }
        }
        assert!(at < 19., "{told:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(world);
    while Arc::strong_count(&hub) > 1 {
        assert!(began.elapsed() < Duration::from_secs(60), "a thread goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn broken_answers_are_told_and_change_nothing() {
    /// Says the same to every question.
    struct Says(Vec<Vec<u8>>);
    impl VisionHub for Says {
        fn run(&self, _: Domain, _: GenerateRequestJson, _: &AtomicBool) -> Result<Vec<Vec<u8>>, String> {
            Ok(self.0.clone())
        }
    }
    let life = Life::new(Room::default());
    let sensed = life.sensed();
    let shot = Arc::new(life.mock.shoot(&life.room, sensed.odom_from_cam, sensed));
    let quit = AtomicBool::new(false);
    let ask = |question, hub: &dyn VisionHub| perform(Job { asked: Asked::default(), question }, hub, &quit).result;
    let answer = ask(Question::Depth { shot: shot.clone(), width: 160, has_ranges: true, scale: 1. }, &life.mock);
    let Ok(WorldUpdate::Depth(view)) = answer else { panic!() };
    assert_eq!((view.lens.width, view.lens.height, view.is_anchored), (160, 90, true));
    let small = encode_png_gray16(&[5; 64], 8, 8).unwrap();
    // Colours and an alpha are no depth and no mask, and a size that no picture has gets no room.
    let rgba = encode_png_rgba(&vec![200; WIDTH * HEIGHT * 4], WIDTH, HEIGHT).unwrap();
    let mut huge = small.clone();
    huge[16..24].copy_from_slice(&[0, 0, 0x3f, 0, 0, 0, 0x3f, 0]);
    for mask in [&rgba, &huge, &small] {
        let question = Question::Segment { shot: shot.clone(), view: view.clone(), label: label_of("ball") };
        assert!(ask(question, &Says(vec![mask.clone(), vec![]])).is_err());
    }
    let whole = encode_png_gray16(&vec![700; WIDTH * HEIGHT], WIDTH, HEIGHT).unwrap();
    // One that is right but for its length, or for the kind that it says it is, is not even looked into.
    let long = [&whole[..], &vec![0; 100_000]].concat();
    let [mut coloured, mut thin, mut unsigned] = [whole.clone(), whole.clone(), whole.clone()];
    (coloured[25], thin[24], unsigned[1]) = (2, 1, b'Q');
    for (mask, why) in [(&long, "bytes, and its size needs"), (&coloured, "not grey"), (&thin, "not grey"), (&unsigned, "no PNG"), (&whole[..20].to_vec(), "no PNG"), (&small, "is 8×8, not")] {
        let question = Question::Segment { shot: shot.clone(), view: view.clone(), label: label_of("ball") };
        let said = ask(question, &Says(vec![mask.clone(), vec![]])).err().unwrap();
        assert!(said.contains(why), "{said}");
    }
    let [good, inches] = ["mm", "in"].map(|unit| format!(r#"{{"metric":true,"unit":"{unit}","min":1,"max":2,"focal_px":null}}"#).into_bytes());
    let bad: Vec<Vec<Vec<u8>>> = vec![
        vec![], vec![vec![]], vec![b"no picture".to_vec(), good.clone()], vec![small, good.clone()], vec![rgba, good.clone()], vec![huge, good.clone()], vec![whole.clone(), inches], vec![whole[..whole.len() / 2].to_vec(), good],
        vec![br#"{"frame":"view0","views":[]}"#.to_vec(), vec![]], vec![br#"{"frame":"input","width":518,"views":[{"pose":{"quat":[0,0,0,0],"trans":[0,0,0]}}]}"#.to_vec(), vec![]],
        vec![br#"{"frame":"input","width":518,"views":[{"pose":{"quat":[0,0,0,1],"trans":[0,0,0]},"depth_offset":18446744073709551615,"mask_offset":0}]}"#.to_vec(), vec![0; 9]],
    ];
    let key = KeyShot { id: 1, world_from_cam: Pose::IDENTITY, shot: shot.clone(), view: view.clone() };
    for (i, bad) in bad.into_iter().enumerate() {
        let hub = Says(bad);
        let jobs = [
            Question::Depth { shot: shot.clone(), width: 160, has_ranges: true, scale: 1. }, Question::Views(vec![key.clone()]),
            Question::Body { shot: shot.clone(), view: view.clone() },
        ];
        for question in jobs {
            let lane = question.lane();
            assert!(ask(question, &hub).is_err(), "case {i}, {lane:?}");
        }
    }
    // Finite, and farther away than any room is wide.
    let far = format!(r#"{{"cam_t":[1e30,0,1],"focal":300,"kp3d":{:?}}}"#, [0.5; 210]);
    for person in [r#"{}"#, r#"{"cam_t":[0,0,1],"focal":0,"kp3d":[]}"#, r#"{"cam_t":[0,0,1],"focal":300,"kp3d":[1,2]}"#, r#"{"cam_t":[null,0,1],"focal":300,"kp3d":[1,2]}"#, &far] {
        let hub = Says(vec![format!(r#"{{"n_people":1,"people":[{person}]}}"#).into_bytes()]);
        let Ok(WorldUpdate::Seen { sightings, .. }) = ask(Question::Body { shot: shot.clone(), view: view.clone() }, &hub) else { panic!("{person}") };
        assert!(sightings.is_empty());
    }
    // Pictures that are not whole never become a question.
    assert!(Shot::new(sensed, 320, 180, FIELD, vec![0; 9]).is_none() && Shot::new(sensed, 0, 0, FIELD, vec![]).is_none());
    let frame = crate::link::CameraFrame { width: 32, height: 18, rgb: vec![9; 32 * 18 * 3] };
    let picture = crate::scene::Picture { width: 32, height: 18, rgba: [9, 9, 9, 255].repeat(32 * 18) };
    let [a, b] = [Shot::of_frame(sensed, FIELD, frame), Shot::of_picture(sensed, FIELD, &picture)].map(Option::unwrap);
    assert!(a.rgb == b.rgb && a.lens == b.lens);
}

#[test]
fn poses_and_lenses_turn_back() {
    for (yaw, pitch) in [(0., 0.), (1.2, 0.4), (-2.9, -0.5), (PI, 0.)] {
        let pose = eye([0.3, -0.7], yaw, pitch);
        let again = Pose::from_xyzw(pose.quat_xyzw(), pose.pos).unwrap();
        let both = pose.after(&pose.inverse());
        for i in 0..3 {
            for j in 0..3 {
                assert!((pose.rot[i][j] - again.rot[i][j]).abs() < 1e-5);
                assert!((both.rot[i][j] - Pose::IDENTITY.rot[i][j]).abs() < 1e-5);
            }
        }
        assert!((wrap(Pose::flat(1., 2., yaw).yaw() - yaw)).abs() < 1e-5);
    }
    assert!(Pose::from_xyzw([0.; 4], [0.; 3]).is_none() && Pose::from_xyzw([0., 0., 0., 1.], [f32::NAN, 0., 0.]).is_none());
    let lens = Lens::of_field(640, 360, 52.);
    let small = lens.resized(160, 90);
    let at = lens.project(scale(small.ray(12., 71.), 2.)).unwrap();
    assert!((at[0] - 49.5).abs() < 1e-3 && (at[1] - 285.5).abs() < 1e-3, "{at:?}");
    assert!(lens.project([0., 0., -1.]).is_none() && lens.project([9., 0., 1.]).is_none());
}
