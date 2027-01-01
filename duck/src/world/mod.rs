//! What the duck knows of the room: one metric map, and everything else read off it.
//!
//! [`DuckWorldMap`] is the only place where the room is kept: surfaces as voxels, and the things that have
//! a name as entities. The walking grid, the words for the model and the 3D overlay are worked out from it.
//! It lives in a [`WorldEngine`] on a thread of its own; the screen takes a [`WorldSnapshot`] and an overlay
//! from triple buffers and waits for neither.
//!
//! Frames: metres, Z up, the floor at 0. *Odom* is where the duck's own odometry puts it. *World* is odom
//! after what the multi-view model corrected, a turn about Z and a shift: gravity and the floor under the
//! feet are known better by the duck itself. A camera's frame is OpenCV's: x right, y down, z forward.
pub mod costmap;
pub mod entities;
pub mod hub_client;
pub mod render_data;
#[cfg(test)]
mod sim_tests;
pub mod tools;
pub mod voxel_map;

use crate::daemon::tof::{direction, place, sensor_m, turn, HEAD_LINK};
use crate::daemon::world::SimWorld;
use crate::embodied::frontiers::{FrontierFinder, Frontiers};
use crate::link::{CameraPose, TOF_ZONES};
use crate::stream::video_router::{stock_camera, STOCK_EYE_M};
use crate::types::{tof_is_usable, DuckSnapshot, DuckSource, TOF_NO_TARGET};
use costmap::{Costmap, Errand, Navigator, Steering};
use fab_microduck::sim::LinkPose;
use entities::{EntityGraph, Sighting, WorldEntity};
use hub_client::{Answer, DepthFrame, HubWorkers, Job, Perception, Shot, VisionHub};
use makepad_lock_free::{ring, triple_buffer, Consumer, Producer, Reader, Writer};
use makepad_widgets::makepad_platform::thread::{SpawnError, ThreadOptions, ThreadSpawner};
use render_data::WorldOverlayMesh;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use voxel_map::{Move, SparseVoxelMap};

pub type Point = [f32; 3];

pub fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: Point, s: f32) -> Point {
    a.map(|v| v * s)
}

pub fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn length(a: Point) -> f32 {
    dot(a, a).sqrt()
}

/// The same angle between -π and π.
pub fn wrap(angle: f32) -> f32 {
    angle.sin().atan2(angle.cos())
}

/// The middle one; the values end up in another order.
pub fn median(values: &mut [f32]) -> Option<f32> {
    let middle = values.len() / 2;
    (!values.is_empty()).then(|| *values.select_nth_unstable_by(middle, f32::total_cmp).1)
}

/// A frame in another one: where its axes point (the columns) and where its origin is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub rot: [[f32; 3]; 3],
    pub pos: Point,
}

impl Pose {
    pub const IDENTITY: Self = Self { rot: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]], pos: [0.; 3] };

    /// Turned about Z alone.
    pub fn flat(x: f32, y: f32, yaw: f32) -> Self {
        let (s, c) = yaw.sin_cos();
        Self { rot: [[c, -s, 0.], [s, c, 0.], [0., 0., 1.]], pos: [x, y, 0.] }
    }

    /// From a quaternion, x first; `None` for one without a direction.
    pub fn from_xyzw(quat: [f32; 4], pos: Point) -> Option<Self> {
        let norm = quat.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !(norm.is_finite() && norm > 1e-3 && pos.iter().all(|v| v.is_finite())) {
            return None;
        }
        let [x, y, z, w] = quat.map(|v| v / norm);
        let rot = [
            [1. - 2. * (y * y + z * z), 2. * (x * y - w * z), 2. * (x * z + w * y)],
            [2. * (x * y + w * z), 1. - 2. * (x * x + z * z), 2. * (y * z - w * x)],
            [2. * (x * z - w * y), 2. * (y * z + w * x), 1. - 2. * (x * x + y * y)],
        ];
        Some(Self { rot, pos })
    }

    pub fn of_camera(CameraPose { position_m, quat_wxyz: [w, x, y, z] }: &CameraPose) -> Option<Self> {
        Self::from_xyzw([*x, *y, *z, *w], *position_m)
    }

    /// The rotation as a quaternion, x first.
    pub fn quat_xyzw(&self) -> [f32; 4] {
        let r = &self.rot;
        // From the largest of the four, so that nothing small is divided by.
        let squares = [1. + r[0][0] - r[1][1] - r[2][2], 1. - r[0][0] + r[1][1] - r[2][2], 1. - r[0][0] - r[1][1] + r[2][2], 1. + r[0][0] + r[1][1] + r[2][2]];
        let largest = (0..4).max_by(|a, b| squares[*a].total_cmp(&squares[*b])).unwrap_or(3);
        let (sx, sy, sz) = (r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]);
        let (xy, xz, yz) = (r[0][1] + r[1][0], r[0][2] + r[2][0], r[1][2] + r[2][1]);
        let raw = match largest {
            0 => [squares[0], xy, xz, sx],
            1 => [xy, squares[1], yz, sy],
            2 => [xz, yz, squares[2], sz],
            _ => [sx, sy, sz, squares[3]],
        };
        let norm = raw.iter().map(|v| v * v).sum::<f32>().sqrt();
        raw.map(|v| v / norm)
    }

    pub fn turn(&self, v: Point) -> Point {
        self.rot.map(|row| dot(row, v))
    }

    pub fn apply(&self, p: Point) -> Point {
        add(self.turn(p), self.pos)
    }

    /// `self` after `first`.
    pub fn after(&self, first: &Pose) -> Pose {
        let column = |c: usize| self.turn([first.rot[0][c], first.rot[1][c], first.rot[2][c]]);
        let columns = [column(0), column(1), column(2)];
        Pose { rot: std::array::from_fn(|r| std::array::from_fn(|c| columns[c][r])), pos: self.apply(first.pos) }
    }

    pub fn inverse(&self) -> Pose {
        let rot = std::array::from_fn(|r| std::array::from_fn(|c| self.rot[c][r]));
        let back = Pose { rot, pos: [0.; 3] };
        Pose { rot, pos: scale(back.turn(self.pos), -1.) }
    }

    /// How far it is turned about Z.
    pub fn yaw(&self) -> f32 {
        // The best turn about Z for the whole rotation: it does not depend on where one axis points.
        (self.rot[1][0] - self.rot[0][1]).atan2(self.rot[0][0] + self.rot[1][1])
    }

    /// The turn about Z and the shift along the floor that come nearest to it, seen at `about`.
    fn flattened(&self, about: Point) -> Pose {
        let mut flat = Self::flat(0., 0., self.yaw());
        let (to, turned) = (self.apply(about), flat.turn(about));
        flat.pos = [to[0] - turned[0], to[1] - turned[1], 0.];
        flat
    }
}

/// A pinhole camera in OpenCV's pixels: the middle of the first one is at (0, 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub f: [f32; 2],
    pub c: [f32; 2],
    pub width: usize,
    pub height: usize,
}

impl Lens {
    /// Square pixels and a vertical field of view, in degrees.
    pub fn of_field(width: usize, height: usize, degrees: f32) -> Self {
        let f = height as f32 * 0.5 / (degrees.to_radians() * 0.5).tan();
        Self { f: [f; 2], c: [(width as f32 - 1.) * 0.5, (height as f32 - 1.) * 0.5], width, height }
    }

    /// The same view in another number of pixels.
    pub fn resized(&self, width: usize, height: usize) -> Self {
        let by = [width as f32 / self.width as f32, height as f32 / self.height as f32];
        Self { f: [0, 1].map(|i| self.f[i] * by[i]), c: [0, 1].map(|i| (self.c[i] + 0.5) * by[i] - 0.5), width, height }
    }

    /// Where a point at depth 1 is that this pixel shows.
    pub fn ray(&self, x: f32, y: f32) -> Point {
        [(x - self.c[0]) / self.f[0], (y - self.c[1]) / self.f[1], 1.]
    }

    /// The pixel that shows a point of the camera's frame, if it is before the camera and in the picture.
    pub fn project(&self, p: Point) -> Option<[f32; 2]> {
        if p[2] < 0.01 {
            return None;
        }
        let at = [0, 1].map(|i| p[i] / p[2] * self.f[i] + self.c[i]);
        let inside = |v: f32, size: usize| v > -0.5 && v < size as f32 - 0.5;
        (inside(at[0], self.width) && inside(at[1], self.height)).then_some(at)
    }

    /// The nearest pixel's place in a row by row picture.
    pub fn index(&self, at: [f32; 2]) -> usize {
        let [x, y] = at.map(|v| (v + 0.5).max(0.) as usize);
        y.min(self.height - 1) * self.width + x.min(self.width - 1)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WorldConfig {
    /// Vertical, in degrees.
    pub camera_field: f32,
    /// Surfaces farther than this are not kept, m.
    pub range: f32,
    /// How wide the depth picture is that goes into the map, in pixels.
    pub depth_width: usize,
    /// The least time between two depth pictures, s.
    pub depth_every: f64,
    /// How far the camera must have moved (m) or turned (rad) for another keyframe.
    pub keyframe_move: f32,
    pub keyframe_turn: f32,
    /// Keyframes that the multi-view model sees at once.
    pub window: usize,
    pub segment_every: f64,
    pub body_every: f64,
    /// In the simulator it knows what is around it without a model that measures pictures: the floor and the
    /// blocks are asked for themselves. It changes nothing for a robot.
    pub knows_sim: bool,
}

impl Default for WorldConfig {
    fn default() -> Self {
        Self {
            camera_field: 52.,
            range: 3.,
            depth_width: 160,
            depth_every: 0.3,
            keyframe_move: 0.08,
            keyframe_turn: 15f32.to_radians(),
            window: 6,
            segment_every: 0.5,
            body_every: 0.7,
            knows_sim: false,
        }
    }
}
const _: () = assert!(KEYFRAMES >= 8 && TRAIL >= 2);

/// Where the duck stands on the floor, and how high its camera is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stance {
    pub at: [f32; 2],
    pub yaw: f32,
    pub eye_height: f32,
}

impl Stance {
    pub fn ahead(&self) -> [f32; 2] {
        [self.yaw.cos(), self.yaw.sin()]
    }

    /// How far a place is, and how far to the left of ahead, rad.
    pub fn to(&self, at: [f32; 2]) -> (f32, f32) {
        let [dx, dy] = [at[0] - self.at[0], at[1] - self.at[1]];
        (dx.hypot(dy), if dx.hypot(dy) < 1e-4 { 0. } else { wrap(dy.atan2(dx) - self.yaw) })
    }
}

/// One zone of the range finder in the camera's frame: the way it looks, unit length, from `from`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beam {
    pub from: Point,
    pub along: Point,
    /// Zero for nothing measured, infinite for nothing in sight.
    pub far: f32,
}

/// What the duck's own sensors say at one moment, in its odometry's frame.
#[derive(Clone, Copy, Debug)]
pub struct Sensed {
    /// Seconds on a clock that only goes forward.
    pub at: f64,
    pub stance: Stance,
    pub odom_from_cam: Pose,
    pub beams: [Beam; TOF_ZONES],
    /// When the beams were measured, `None` for none. The same ones are still in what is sensed after them.
    pub ranged: Option<Instant>,
    /// Where the camera was at that moment. The beams are in the frame that it had there.
    pub ranged_from: Pose,
    /// The [`World::robot`] and the [`DuckSnapshot::session`] it comes from: another one has an odometry of
    /// its own.
    pub robot: u32,
    pub session: u32,
    pub source: DuckSource,
}

/// The camera's axes in the head's frame, whose x is ahead and whose y is left.
const HEAD_FROM_CAM: [[f32; 3]; 3] = [[0., 0., 1.], [-1., 0., 0.], [0., -1., 0.]];
/// The camera's place in the drawn duck's head, m. The stock robot's is [`STOCK_EYE_M`].
const EYE_M: [f64; 3] = [0.047, 0., 0.024];
/// Between these the range finder tells where a surface is. From farther away it only tells that nothing is nearer, m.
pub const TOF_RANGE: [f32; 2] = [0.05, 2.];
/// Ranges that are older than this were measured from somewhere else.
const TOF_FRESH: Duration = Duration::from_millis(200);

impl Sensed {
    /// `robot` is the [`World::robot`] at the moment when `duck` was read.
    pub fn of(duck: &DuckSnapshot, robot: u32, at: f64) -> Self {
        let narrow = |v: [f64; 3]| v.map(|v| v as f32);
        let torso = &duck.link_poses[0];
        let eye_m = if duck.is_stock_body { STOCK_EYE_M } else { EYE_M };
        let camera = |head: &LinkPose| {
            if let Some(pose) = duck.is_stock_body.then(|| Pose::of_camera(&stock_camera(head))).flatten() {
                return pose;
            }
            let axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|axis| narrow(turn(head.quat, axis)));
            let odom_from_head = Pose { rot: std::array::from_fn(|r| std::array::from_fn(|c| axes[c][r])), pos: narrow(place(head, eye_m)) };
            odom_from_head.after(&Pose { rot: HEAD_FROM_CAM, pos: [0.; 3] })
        };
        let odom_from_cam = camera(&duck.link_poses[HEAD_LINK]);
        let cam_from_head = Pose { rot: HEAD_FROM_CAM, pos: [0.; 3] }.inverse();
        // A sensor that fell silent, or was never there, says nothing: not even that nothing is in sight.
        let ranged = duck.tof_at.filter(|at| at.elapsed() < TOF_FRESH);
        let sensor = narrow(sensor_m(duck.is_stock_body));
        let beams = std::array::from_fn(|zone| {
            let far = f32::from(duck.tof_dist_mm[zone]) * 1e-3;
            Beam {
                from: cam_from_head.turn(sub(sensor, narrow(eye_m))),
                along: cam_from_head.turn(narrow(direction(zone))),
                far: match duck.tof_status[zone] {
                    _ if ranged.is_none() => 0.,
                    status if tof_is_usable(status) && far >= TOF_RANGE[0] => far,
                    TOF_NO_TARGET => f32::INFINITY,
                    _ => 0.,
                },
            }
        });
        let ahead = narrow(turn(torso.quat, [1., 0., 0.]));
        Self {
            at,
            stance: Stance { at: [torso.pos[0] as f32, torso.pos[1] as f32], yaw: ahead[1].atan2(ahead[0]), eye_height: odom_from_cam.pos[2] },
            odom_from_cam,
            beams,
            ranged,
            ranged_from: camera(&duck.tof_head),
            robot,
            session: duck.session,
            source: duck.source,
        }
    }

    /// Whether every number in it is one.
    fn is_finite(&self) -> bool {
        let Stance { at, yaw, eye_height } = self.stance;
        let poses = [&self.odom_from_cam, &self.ranged_from].into_iter().flat_map(|pose| pose.rot.iter().flatten().chain(&pose.pos));
        self.at.is_finite() && at.iter().chain([&yaw, &eye_height]).chain(poses).all(|v| v.is_finite())
    }
}

/// The class of a voxel's surface: 0 for none, else an [`entities::EntityKind`] and one.
pub type Class = u8;

/// Something new about the room, seen by a model.
pub enum WorldUpdate {
    Depth(Arc<DepthFrame>),
    /// The views' poses, camera to world, and how much farther everything is than their depth said.
    Views(Vec<ViewFix>),
    /// What was looked for in a picture, and what of it was found.
    Seen { query: entities::Label, sightings: Vec<Sighting>, view: Arc<DepthFrame> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewFix {
    /// The keyframe's number.
    pub id: u32,
    pub world_from_cam: Pose,
    pub scale: f32,
    /// The [`DepthFrame::scale_epoch`] of the depth that `scale` was measured against.
    pub scale_epoch: u64,
}

/// Where the camera was when it saw something worth coming back to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    pub id: u32,
    pub world_from_cam: Pose,
    /// The range finder had a say in its depth, so its scale is not the multi-view model's to change.
    pub is_anchored: bool,
}

/// Keyframes that are remembered, and places of the trail.
const KEYFRAMES: usize = 64;
pub const TRAIL: usize = 512;
/// How often the range finder goes into the map by itself, s.
const RANGE_EVERY: f64 = 0.2;
/// More than this between two views of one place is a mistake, not a drift: m, rad, and the lean.
const MOST_DRIFT: (f32, f32, f32) = (0.5, 0.45, 0.2);

/// The room as the duck knows it. The one place where that is kept.
pub struct DuckWorldMap {
    pub config: WorldConfig,
    pub voxels: SparseVoxelMap,
    pub entities: EntityGraph,
    pub costmap: Costmap,
    pub keyframes: VecDeque<Keyframe>,
    /// Where the duck went, the newest last.
    pub trail: VecDeque<[f32; 2]>,
    pub stance: Stance,
    pub world_from_cam: Pose,
    world_from_odom: Pose,
    /// What the depth model's metres were worth when they were last measured.
    pub depth_scale: f32,
    /// Counts what was learned about that scale: what was worked out with an older one does not change it.
    pub scale_epoch: u64,
    pub at: f64,
    /// When the range finder last went into the map, and the last beams that were seen.
    ranged: f64,
    beams: Option<Instant>,
    next_keyframe: u32,
    sim_turn: u32,
}

impl DuckWorldMap {
    pub fn new(config: WorldConfig) -> Self {
        Self {
            config,
            voxels: SparseVoxelMap::default(),
            entities: EntityGraph::default(),
            costmap: Costmap::default(),
            keyframes: VecDeque::with_capacity(KEYFRAMES + 1),
            trail: VecDeque::with_capacity(TRAIL + 1),
            stance: Stance::default(),
            world_from_cam: Pose::IDENTITY,
            world_from_odom: Pose::IDENTITY,
            depth_scale: 1.,
            scale_epoch: 0,
            at: 0.,
            ranged: f64::NEG_INFINITY,
            beams: None,
            next_keyframe: 1,
            sim_turn: 0,
        }
    }

    pub fn to_world(&self, odom: &Pose) -> Pose {
        self.world_from_odom.after(odom)
    }

    /// Follows the duck, and takes in what its range finder sees.
    pub fn sense(&mut self, sensed: &Sensed) {
        let turned = self.world_from_odom.yaw();
        let [x, y, _] = self.world_from_odom.apply([sensed.stance.at[0], sensed.stance.at[1], 0.]);
        self.at = sensed.at;
        self.stance = Stance { at: [x, y], yaw: wrap(sensed.stance.yaw + turned), eye_height: sensed.stance.eye_height };
        self.world_from_cam = self.to_world(&sensed.odom_from_cam);
        if self.trail.back().is_none_or(|last| (last[0] - x).hypot(last[1] - y) > 0.02) {
            if self.trail.len() == TRAIL {
                self.trail.pop_front();
            }
            self.trail.push_back([x, y]);
        }
        // Beams count once, and from where they were measured.
        let are_new = sensed.ranged.is_some() && sensed.ranged != self.beams;
        self.beams = sensed.ranged;
        if are_new && sensed.at - self.ranged >= RANGE_EVERY {
            self.ranged = sensed.at;
            self.voxels.fuse_beams(&self.to_world(&sensed.ranged_from), &sensed.beams, self.anchor());
        }
        self.settle();
    }

    /// A share of the simulated room as rays from the duck's eye would meet it, all around. Every few calls the
    /// round is whole.
    fn look_around_sim(&mut self) {
        const ROUND: u32 = 24;
        let (from, room) = (self.world_from_cam.pos, SimWorld { ball: [1e6; 3], ..SimWorld::default() });
        self.sim_turn = self.sim_turn.wrapping_add(1);
        let eye = from.map(f64::from);
        let beams: [Beam; TOF_ZONES] = std::array::from_fn(|i| {
            // The same few rays would always meet the same few voxels.
            let part = (self.sim_turn as f32 * 0.618_034).fract();
            let around = ((self.sim_turn % ROUND) as f32 + (i % 8) as f32 / 8. + part / 8.) / ROUND as f32 * std::f32::consts::TAU;
            // Evenly over the floor from the feet to where the range finder ends.
            let out = 0.03 + 1.5 * ((i / 8) as f32 + part) / 8.;
            let down = from[2].max(0.02).atan2(out);
            let along = [around.cos() * down.cos(), around.sin() * down.cos(), -down.sin()];
            Beam { from: [0.; 3], along, far: room.cast(eye, along.map(f64::from)) as f32 }
        });
        self.voxels.fuse_beams(&Pose { pos: from, ..Pose::IDENTITY }, &beams, self.anchor());
    }

    /// Brings the grid up to date, and then gives back what the voxels need no more.
    fn settle(&mut self) {
        self.costmap.refresh(&self.voxels, self.stance.at);
        if self.voxels.tidy(self.stance.at) {
            self.costmap.forget();
            self.costmap.refresh(&self.voxels, self.stance.at);
        }
    }

    /// Another room. The voxels' clock goes on, as whoever draws them compares it.
    fn start_over(&mut self) {
        let mut voxels = std::mem::take(&mut self.voxels);
        voxels.clear();
        *self = Self { voxels, ..Self::new(self.config) };
    }

    fn anchor(&self) -> u32 {
        self.keyframes.back().map_or(0, |keyframe| keyframe.id)
    }

    /// Whether the camera sees the room from somewhere new.
    pub fn wants_keyframe(&self, odom_from_cam: &Pose) -> bool {
        let Some(last) = self.keyframes.back() else { return true };
        let step = last.world_from_cam.inverse().after(&self.to_world(odom_from_cam));
        let turned = ((step.rot[0][0] + step.rot[1][1] + step.rot[2][2] - 1.) * 0.5).clamp(-1., 1.).acos();
        length(step.pos) > self.config.keyframe_move || turned > self.config.keyframe_turn
    }

    pub fn add_keyframe(&mut self, odom_from_cam: &Pose, is_anchored: bool) -> Keyframe {
        let keyframe = Keyframe { id: self.next_keyframe, world_from_cam: self.to_world(odom_from_cam), is_anchored };
        self.next_keyframe += 1;
        if self.keyframes.len() == KEYFRAMES {
            self.keyframes.pop_front();
        }
        self.keyframes.push_back(keyframe);
        keyframe
    }

    /// Whether a picture's metres come from a scale that was found wrong since. Those that the range finder
    /// gave itself are not worth less for what it said later.
    pub fn is_outdated(&self, view: &DepthFrame) -> bool {
        !view.is_anchored && view.scale_epoch != self.scale_epoch
    }

    /// Takes in what a model saw, unless it was measured in metres that do not count any more.
    pub fn apply(&mut self, update: &WorldUpdate) {
        if let WorldUpdate::Depth(view) | WorldUpdate::Seen { view, .. } = update {
            if self.is_outdated(view) {
                return;
            }
        }
        match update {
            WorldUpdate::Depth(frame) => {
                self.depth_scale = frame.scale;
                self.scale_epoch += u64::from(frame.is_anchored);
                let world_from_cam = self.to_world(&frame.sensed.odom_from_cam);
                self.voxels.fuse(&world_from_cam, frame, self.config.range, self.anchor());
            }
            WorldUpdate::Views(fixes) => self.correct(fixes),
            WorldUpdate::Seen { query, sightings, view } => {
                let world_from_cam = self.to_world(&view.sensed.odom_from_cam);
                self.entities.observe(*query, sightings, &self.world_from_odom, &world_from_cam, view, self.anchor());
                for sighting in sightings {
                    self.voxels.paint(sighting.points.iter().map(|p| self.world_from_odom.apply(*p)), sighting.kind.class());
                }
            }
        }
        self.settle();
    }

    /// Takes back the drift of the odometry: the views, what was seen from them, and the duck itself.
    fn correct(&mut self, fixes: &[ViewFix]) {
        let mut moves = Vec::with_capacity(fixes.len());
        let mut newest = None;
        for fix in fixes {
            let Some(keyframe) = self.keyframes.iter_mut().find(|keyframe| keyframe.id == fix.id) else { continue };
            let old = keyframe.world_from_cam;
            let delta = fix.world_from_cam.after(&old.inverse());
            let lean = delta.rot[2][2].clamp(-1., 1.).acos();
            let shift = sub(fix.world_from_cam.pos, old.pos);
            if length(shift) > MOST_DRIFT.0 || delta.yaw().abs() > MOST_DRIFT.1 || lean > MOST_DRIFT.2 {
                // One bad view spoils the whole window: they were solved together.
                return;
            }
            let flat = delta.flattened(old.pos);
            // Its pose counts. How far things are is known better since its depth was made.
            let is_known = keyframe.is_anchored || fix.scale_epoch != self.scale_epoch;
            let scale = if is_known { 1. } else { fix.scale };
            moves.push(Move { anchor: fix.id, delta: flat, about: old.pos, scale });
            newest = Some((flat, scale));
        }
        let Some((flat, scale)) = newest else { return };
        for step in &moves {
            if let Some(keyframe) = self.keyframes.iter_mut().find(|keyframe| keyframe.id == step.anchor) {
                (keyframe.world_from_cam, keyframe.is_anchored) = (step.delta.after(&keyframe.world_from_cam), true);
            }
        }
        // What came after the window drifted at least as far as its newest view.
        let last = moves[moves.len() - 1];
        for keyframe in self.keyframes.iter_mut().filter(|keyframe| keyframe.id > last.anchor) {
            keyframe.world_from_cam = flat.after(&keyframe.world_from_cam);
            moves.push(Move { anchor: keyframe.id, scale: 1., ..last });
        }
        if scale != 1. {
            self.depth_scale *= scale;
            self.scale_epoch += 1;
        }
        self.voxels.reanchor(&moves);
        self.entities.reanchor(&moves);
        let stance = &mut self.stance;
        let [x, y, _] = flat.apply([stance.at[0], stance.at[1], 0.]);
        (stance.at, stance.yaw) = ([x, y], wrap(stance.yaw + flat.yaw()));
        self.world_from_cam = flat.after(&self.world_from_cam);
        self.world_from_odom = flat.after(&self.world_from_odom);
    }
}

/// Entities that the screen is told about.
pub const SHOWN: usize = 32;

/// The newest state of the map and of what the duck does with it: a plain copy.
#[derive(Clone, Copy, Debug)]
pub struct WorldSnapshot {
    pub at: f64,
    pub stance: Stance,
    pub entities: [Option<WorldEntity>; SHOWN],
    /// The nearest drop and the nearest obstacle: how far and which way.
    pub cliff: Option<(f32, f32)>,
    pub obstacle: Option<(f32, f32)>,
    pub steering: Steering,
    /// Which [`Order::Begin`] the steering is for; 0 for none.
    pub errand: u32,
    pub voxels: u32,
    pub keyframes: u32,
    /// Which models answered the last time they were asked, a bit for each [`hub_client::Lane`].
    pub answered: u8,
    /// Whose room it is.
    pub source: DuckSource,
    pub session: u32,
    /// How many [`Order::StartOver`]s it knows of. With fewer than [`World::robot`] it tells of a map that is over.
    pub reset_gen: u32,
    /// Where there is more to see, and how much was seen.
    pub frontiers: Frontiers,
}
const _: () = assert!(size_of::<WorldSnapshot>() <= 8192 && !std::mem::needs_drop::<WorldSnapshot>());

impl Default for WorldSnapshot {
    fn default() -> Self {
        Self {
            at: f64::NEG_INFINITY,
            stance: Stance::default(),
            entities: [None; SHOWN],
            cliff: None,
            obstacle: None,
            steering: Steering::default(),
            errand: 0,
            voxels: 0,
            keyframes: 0,
            answered: 0,
            source: DuckSource::Sim,
            session: 0,
            reset_gen: 0,
            frontiers: Frontiers::default(),
        }
    }
}

/// How often it is looked for where there is more to see, s.
const EXPLORES_EVERY: f64 = 0.5;

/// What the screen asks of the world's thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// Its number, which the snapshot repeats.
    Begin(u32, Errand),
    Halt,
    /// Another robot is linked, whose first session may have the number of the one before. It counts
    /// [`World::robot`] on.
    StartOver,
}

enum Input {
    Sensed(Sensed),
    Shot(Arc<Shot>),
    Order(Order),
}

/// The map with what feeds it and what walks by it. It does one thing after the other and waits for nothing.
pub struct WorldEngine {
    pub map: DuckWorldMap,
    pub navigator: Navigator,
    pub perception: Perception,
    errand: u32,
    /// Counts the [`Order::StartOver`]s, as [`World::robot`] does on the other side.
    robot: u32,
    session: Option<(DuckSource, u32)>,
    /// The time of the newest word that counted, and when it came.
    heard: (f64, Instant),
    finder: FrontierFinder,
    frontiers: Frontiers,
    /// When they are looked for again, and the map's revision that they were last read from.
    explored: (f64, Option<u32>),
}

impl WorldEngine {
    pub fn new(config: WorldConfig) -> Self {
        Self { map: DuckWorldMap::new(config), navigator: Navigator::default(), perception: Perception::default(), errand: 0, robot: 0, session: None, heard: (0., Instant::now()), finder: FrontierFinder::default(), frontiers: Frontiers::default(), explored: (0., None) }
    }

    /// The duck's own clock, which goes on between two of its words.
    pub fn now(&self) -> f64 {
        self.heard.0 + self.heard.1.elapsed().as_secs_f64()
    }

    pub fn sense(&mut self, sensed: &Sensed) {
        if !sensed.is_finite() || sensed.robot != self.robot {
            // Nobody knows where it is, or it is not linked any more. Without news it stands still.
            return;
        }
        let session = (sensed.source, sensed.session);
        if self.session.is_some_and(|before| before != session) {
            // Another duck, or one that was switched off meanwhile: its odometry begins somewhere else.
            self.start_over();
        } else if self.session.is_some() && sensed.at < self.map.at {
            // Something newer is known already.
            return;
        }
        self.session = Some(session);
        self.heard = (sensed.at, Instant::now());
        self.navigator.limits = costmap::Gait::of(sensed.source);
        self.map.sense(sensed);
        if self.map.config.knows_sim && sensed.source == DuckSource::Sim {
            self.map.look_around_sim();
        }
    }

    fn start_over(&mut self) {
        self.map.start_over();
        self.navigator.halt();
        self.perception.start_over();
        self.session = None;
        (self.frontiers, self.explored) = (Frontiers::default(), (0., None));
    }

    /// A picture of another robot or session than the duck's shows another room.
    pub fn see(&mut self, shot: Arc<Shot>) {
        if shot.sensed.robot == self.robot && self.session == Some((shot.sensed.source, shot.sensed.session)) && shot.sensed.is_finite() {
            self.perception.offer(shot);
        }
    }

    pub fn order(&mut self, order: Order) {
        match order {
            Order::Begin(number, errand) => {
                self.errand = number;
                self.navigator.begin(errand, self.map.at);
            }
            Order::Halt => self.navigator.halt(),
            Order::StartOver => {
                self.robot = self.robot.wrapping_add(1);
                self.start_over();
            }
        }
    }

    pub fn learn(&mut self, answer: Answer) {
        self.perception.learn(answer, &mut self.map);
    }

    /// One step of walking, and the questions for the models.
    pub fn tick(&mut self, now: f64, jobs: &mut Vec<Job>) -> Steering {
        self.map.entities.fade(now);
        // The segmenter knows things by their names, not by our numbers.
        let query = self.navigator.query().and_then(|label| self.map.entities.name_of(label));
        self.perception.plan(now, &self.map, query, jobs);
        self.explore(now);
        self.navigator.step(&self.map, now)
    }

    /// Looks where there is more to see, if the map has changed since the last time.
    fn explore(&mut self, now: f64) {
        let revision = Some(self.map.costmap.revision);
        if self.session.is_some() && now >= self.explored.0 && self.explored.1 != revision {
            self.explored = (now + EXPLORES_EVERY, revision);
            self.frontiers = self.finder.find(&self.map.costmap, &self.map.stance);
        }
    }

    pub fn snapshot(&self) -> WorldSnapshot {
        let map = &self.map;
        let mut entities = [None; SHOWN];
        // The table is short, and those that matter come first.
        for (place, entity) in entities.iter_mut().zip(map.entities.iter()) {
            *place = Some(*entity);
        }
        WorldSnapshot {
            // A map that has begun anew knows no time and no place before the duck has told where it stands.
            at: if self.session.is_some() { map.at } else { f64::NEG_INFINITY },
            stance: map.stance,
            entities,
            cliff: map.costmap.nearest(costmap::Ground::Cliff, &map.stance),
            obstacle: map.costmap.nearest(costmap::Ground::Obstacle, &map.stance),
            steering: self.navigator.last,
            errand: self.errand,
            voxels: map.voxels.occupied(),
            keyframes: map.keyframes.len() as u32,
            answered: self.perception.answered(),
            source: self.session.unwrap_or_default().0,
            session: self.session.unwrap_or_default().1,
            reset_gen: self.robot,
            frontiers: self.frontiers,
        }
    }
}

/// The steering's step, s.
const TICK: Duration = Duration::from_millis(20);
/// How often the overlay is made anew, in steps.
const OVERLAY_EVERY: u32 = 6;

/// The screen's side of the world's thread. Dropping it tells the thread to end, which it does by itself.
pub struct World {
    inputs: Producer<Input>,
    /// Orders that found the ring full.
    waiting: Vec<Order>,
    robot: u32,
    snapshots: Reader<WorldSnapshot>,
    overlays: Reader<WorldOverlayMesh>,
    quit: Arc<AtomicBool>,
}

impl World {
    pub fn spawn(spawner: &ThreadSpawner, config: WorldConfig, hub: Arc<dyn VisionHub>) -> Result<Self, SpawnError> {
        let (inputs, taken) = ring(16);
        let (snapshot, snapshots) = triple_buffer(WorldSnapshot::default());
        let (overlay, overlays) = triple_buffer(WorldOverlayMesh::default());
        let quit = Arc::new(AtomicBool::new(false));
        // From here on every way out ends the hub's threads as well.
        let world = Self { inputs, waiting: Vec::new(), robot: 0, snapshots, overlays, quit: quit.clone() };
        let workers = HubWorkers::spawn(spawner, hub, quit.clone())?;
        let options = ThreadOptions { name: Some("duck-world".into()), ..Default::default() };
        spawner.spawn_worker(options, move || run(WorldEngine::new(config), taken, workers, snapshot, overlay, &quit))?.detach();
        Ok(world)
    }

    /// One without threads: what it tells is written there, and the orders it was given are read.
    #[cfg(test)]
    pub(crate) fn detached() -> (Self, Writer<WorldSnapshot>, impl FnMut() -> Vec<Order>) {
        let ((inputs, mut taken), (snapshot, snapshots)) = (ring(16), triple_buffer(WorldSnapshot::default()));
        let world = Self { inputs, waiting: Vec::new(), robot: 0, snapshots, overlays: triple_buffer(WorldOverlayMesh::default()).1, quit: Arc::default() };
        (world, snapshot, move || std::iter::from_fn(|| taken.pop()).filter_map(|input| if let Input::Order(order) = input { Some(order) } else { None }).collect())
    }

    /// What does not fit is dropped, as newer ones follow.
    pub fn sense(&mut self, sensed: Sensed) {
        self.offer(Input::Sensed(sensed));
    }

    pub fn see(&mut self, shot: Shot) {
        self.offer(Input::Shot(Arc::new(shot)));
    }

    /// Never before an order that still waits.
    fn offer(&mut self, input: Input) {
        self.flush();
        if self.waiting.is_empty() {
            let _ = self.inputs.push(input);
        }
    }

    pub fn order(&mut self, order: Order) {
        self.robot = self.robot.wrapping_add(u32::from(order == Order::StartOver));
        self.waiting.push(order);
        self.flush();
    }

    /// The number of the robot that is linked now, for [`Sensed::of`]. Read it with the snapshot that goes with
    /// a picture and not when the picture is handed over: one that is late then still tells whose it is.
    pub fn robot(&self) -> u32 {
        self.robot
    }

    /// Hands over what waited for room, in its order.
    fn flush(&mut self) {
        let sent = self.waiting.iter().take_while(|order| self.inputs.push(Input::Order(**order)).is_ok()).count();
        self.waiting.drain(..sent);
    }

    pub fn latest(&mut self) -> &WorldSnapshot {
        self.snapshots.latest()
    }

    pub fn overlay(&mut self) -> &WorldOverlayMesh {
        self.overlays.latest()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

fn run(mut engine: WorldEngine, mut inputs: Consumer<Input>, mut workers: HubWorkers, mut snapshots: Writer<WorldSnapshot>, mut overlays: Writer<WorldOverlayMesh>, quit: &AtomicBool) {
    let (mut jobs, mut next, mut step) = (Vec::new(), Instant::now(), 0u32);
    while !quit.load(Ordering::Acquire) {
        // Of several in a row only the newest tells where the duck is: a slow step must not leave the map behind.
        let mut newest = None;
        while let Some(input) = inputs.pop() {
            if let Input::Sensed(sensed) = input {
                newest = Some(sensed);
                continue;
            }
            newest.take().iter().for_each(|sensed| engine.sense(sensed));
            match input {
                Input::Shot(shot) => engine.see(shot),
                Input::Order(order) => engine.order(order),
                Input::Sensed(_) => {}
            }
        }
        newest.iter().for_each(|sensed| engine.sense(sensed));
        while let Some(answer) = workers.take() {
            engine.learn(answer);
        }
        engine.tick(engine.now(), &mut jobs);
        for job in jobs.drain(..) {
            if let Err(refused) = workers.send(job) {
                engine.learn(refused);
            }
        }
        snapshots.publish(engine.snapshot());
        if step % OVERLAY_EVERY == 0 {
            overlays.update(|overlay| overlay.rebuild(&engine.map, engine.navigator.path()));
        }
        step = step.wrapping_add(1);
        next += TICK;
        match next.checked_duration_since(Instant::now()) {
            Some(rest) => std::thread::sleep(rest),
            // It fell behind: the steps that were missed are not made up for.
            None => next = Instant::now(),
        }
    }
}
