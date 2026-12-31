//! The duck's body from one set of dimensions: printable parts, and the kinematic tree with the
//! masses and inertias those parts and the bought-in components have.
//!
//! The parts are drawn in their link's frame, which sits in the joint that moves the link and is
//! parallel to the body's axes when every joint is at zero (legs straight down). Structural parts
//! are boxes added and cut on a micron grid, so their surfaces are exact and closed. The shapes
//! and numbers are this crate's own; servo and board sizes are their makers' outer dimensions.

use crate::dynamixel::{xl330, JointServo, TICKS_PER_TURN};
use crate::math::{add, cross, dot, scale, sub, Mat3, Vec3};
use crate::{BEAK_SERVO_ID, JOINTS};
use std::collections::{BTreeSet, HashMap};
use std::fmt;

/// The joints, in the order every array of fourteen uses. A joint also names the link it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Joint {
    LeftHipYaw,
    LeftHipRoll,
    LeftHipPitch,
    LeftKnee,
    LeftAnkle,
    RightHipYaw,
    RightHipRoll,
    RightHipPitch,
    RightKnee,
    RightAnkle,
    NeckPitch,
    HeadPitch,
    HeadYaw,
    HeadRoll,
}

impl Joint {
    pub const ALL: [Joint; JOINTS] = [
        Joint::LeftHipYaw,
        Joint::LeftHipRoll,
        Joint::LeftHipPitch,
        Joint::LeftKnee,
        Joint::LeftAnkle,
        Joint::RightHipYaw,
        Joint::RightHipRoll,
        Joint::RightHipPitch,
        Joint::RightKnee,
        Joint::RightAnkle,
        Joint::NeckPitch,
        Joint::HeadPitch,
        Joint::HeadYaw,
        Joint::HeadRoll,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Joint::LeftHipYaw => "left_hip_yaw",
            Joint::LeftHipRoll => "left_hip_roll",
            Joint::LeftHipPitch => "left_hip_pitch",
            Joint::LeftKnee => "left_knee",
            Joint::LeftAnkle => "left_ankle",
            Joint::RightHipYaw => "right_hip_yaw",
            Joint::RightHipRoll => "right_hip_roll",
            Joint::RightHipPitch => "right_hip_pitch",
            Joint::RightKnee => "right_knee",
            Joint::RightAnkle => "right_ankle",
            Joint::NeckPitch => "neck_pitch",
            Joint::HeadPitch => "head_pitch",
            Joint::HeadYaw => "head_yaw",
            Joint::HeadRoll => "head_roll",
        }
    }

    /// The joint whose link carries this one; `None` for the torso.
    pub fn parent(self) -> Option<Joint> {
        match self {
            Joint::LeftHipYaw | Joint::RightHipYaw | Joint::NeckPitch => None,
            _ => Some(Joint::ALL[self as usize - 1]),
        }
    }
}

/// The pose the policies' actions are relative to: knees bent, feet flat under the hips.
pub const DEFAULT_POSE: [f32; JOINTS] = [0., 0., -0.5, 1., -0.5, 0., 0., -0.5, 1., -0.5, 0., 0., 0., 0.];

/// Every size of the duck, in mm (and g, for the bought-in parts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckDimensions {
    /// Along x, y and z.
    pub torso: Vec3,
    pub wall: f64,
    /// Thickness of the plates bolted to the servo horns.
    pub plate: f64,
    /// Left free around everything that slides into a pocket.
    pub clearance: f64,
    /// Left free between a horn and what faces it, and between parts that swing past each other.
    pub joint_gap: f64,
    /// Printed plastic per volume: walls and infill.
    pub solid_fraction: f64,
    /// Radxa Zero 3W, lying across the back: along x and y, and the height kept free over it.
    pub board: Vec3,
    pub board_mass_g: f64,
    /// The battery pack, standing behind the hips.
    pub battery: Vec3,
    pub battery_mass_g: f64,
    /// XL330: width, length and depth, the depth along its axis.
    pub servo: Vec3,
    /// From the servo's end to its axis, along its length. Not in the maker's table: measure one.
    pub servo_axis_from_end: f64,
    /// Between the hip yaw axes.
    pub hip_spacing: f64,
    /// The hips' and the feet's place along x.
    pub hip_forward: f64,
    pub thigh: f64,
    pub shin: f64,
    pub foot_width: f64,
    /// From the ankle axis back and forward.
    pub heel: f64,
    pub toe: f64,
    pub sole: f64,
    /// The soft pad glued under the sole.
    pub pad: f64,
    pub neck: f64,
    pub head: Vec3,
    pub beak: Vec3,
}

impl Default for DuckDimensions {
    fn default() -> Self {
        Self {
            torso: [80., 82., 57.],
            wall: 2.,
            plate: 3.,
            clearance: 0.3,
            joint_gap: 1.,
            solid_fraction: 0.45,
            board: [30., 65., 17.],
            board_mass_g: 15.,
            battery: [17., 59., 28.],
            battery_mass_g: 50.,
            servo: [20., 34., 26.],
            servo_axis_from_end: 9.5,
            hip_spacing: 50.,
            hip_forward: 12.,
            thigh: 46.,
            shin: 46.,
            foot_width: 38.,
            heel: 32.,
            toe: 42.,
            sole: 3.,
            pad: 1.5,
            neck: 52.,
            head: [46., 48., 44.],
            beak: [34., 30., 13.],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CadError {
    /// A size that is not a positive number.
    NotPositive(&'static str),
    /// A size too small for what goes inside or swings past.
    TooSmall { what: &'static str, least: f64, got: f64 },
    /// A part whose surface did not close.
    Mesh { part: &'static str, error: MeshError },
}

impl fmt::Display for CadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPositive(what) => write!(f, "{what} must be a positive number"),
            Self::TooSmall { what, least, got } => write!(f, "{what} is {got:.1} mm and needs at least {least:.1} mm"),
            Self::Mesh { part, error } => write!(f, "part {part}: {error}"),
        }
    }
}

impl std::error::Error for CadError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshError {
    BadIndex,
    NotFinite,
    /// An edge without exactly one triangle on each side.
    Open,
    NoVolume,
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadIndex => "a triangle names a vertex that is not there",
            Self::NotFinite => "a vertex is not finite",
            Self::Open => "the surface is not closed",
            Self::NoVolume => "the surface encloses nothing",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    /// The rigid body colour.
    Shell,
    Beak,
    Eye,
    /// Soft and grippy: the foot pads.
    Rubber,
}

impl Material {
    fn density_g_cm3(self) -> f64 {
        match self {
            Material::Rubber => 1.21,
            _ => 1.24,
        }
    }
}

/// A closed triangle mesh in mm, its triangles counterclockwise from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct PartMesh {
    pub name: &'static str,
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub material: Material,
}

impl PartMesh {
    fn corners(&self, triangle: [u32; 3]) -> [Vec3; 3] {
        triangle.map(|i| self.vertices[i as usize].map(f64::from))
    }

    /// Checks that a slicer can take the mesh: finite, closed, outward and not flat.
    pub fn check(&self) -> Result<(), MeshError> {
        if self.vertices.iter().flatten().any(|v| !v.is_finite()) {
            return Err(MeshError::NotFinite);
        }
        if self.triangles.iter().flatten().any(|&i| i as usize >= self.vertices.len()) {
            return Err(MeshError::BadIndex);
        }
        let mut edges = HashMap::new();
        for &[a, b, c] in &self.triangles {
            for edge in [(a, b), (b, c), (c, a)] {
                *edges.entry(edge).or_insert(0) += 1;
            }
        }
        if edges.iter().any(|(&(a, b), &count)| a == b || count != 1 || !edges.contains_key(&(b, a))) {
            return Err(MeshError::Open);
        }
        if self.volume_mm3() > 0. { Ok(()) } else { Err(MeshError::NoVolume) }
    }

    pub fn volume_mm3(&self) -> f64 {
        self.triangles.iter().map(|&t| self.corners(t)).map(|[a, b, c]| dot(a, cross(b, c))).sum::<f64>() / 6.
    }

    /// The lowest and highest corner.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        self.vertices.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(low, high), v| {
            (std::array::from_fn(|i| low[i].min(v[i])), std::array::from_fn(|i| high[i].max(v[i])))
        })
    }

    /// The part as a rigid body of even density.
    fn body(&self, solid_fraction: f64) -> RigidBody {
        // Sums over the tetrahedra between the origin and each triangle.
        let (mut volume, mut first, mut second) = (0., [0.; 3], [[0.; 3]; 3]);
        for &triangle in &self.triangles {
            let [a, b, c] = self.corners(triangle);
            let det = dot(a, cross(b, c));
            let sum = add(add(a, b), c);
            volume += det / 6.;
            first = add(first, scale(sum, det / 24.));
            for r in 0..3 {
                for k in 0..3 {
                    second[r][k] += det / 120. * (sum[r] * sum[k] + a[r] * a[k] + b[r] * b[k] + c[r] * c[k]);
                }
            }
        }
        let density = self.material.density_g_cm3() * 1e-6 * solid_fraction;
        let (com, trace) = (scale(first, 1. / volume), second[0][0] + second[1][1] + second[2][2]);
        let inertia = std::array::from_fn(|r| {
            std::array::from_fn(|k| {
                let about_origin = if r == k { trace } else { 0. } - second[r][k];
                density * 1e-6 * (about_origin - volume * parallel(com, r, k))
            })
        });
        RigidBody { mass_kg: density * volume, com_m: scale(com, 1e-3), inertia }
    }
}

/// The inertia of a unit mass at `d`, one entry.
fn parallel(d: Vec3, r: usize, k: usize) -> f64 {
    if r == k { dot(d, d) - d[r] * d[k] } else { -d[r] * d[k] }
}

/// Mass, its centre in the link's frame, and the inertia about that centre in kg m^2.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigidBody {
    pub mass_kg: f64,
    pub com_m: Vec3,
    pub inertia: Mat3,
}

impl RigidBody {
    /// A box of even density, from its corners in mm.
    pub(crate) fn cuboid((min, max): Bounds, mass_kg: f64) -> Self {
        let size = scale(sub(max, min), 1e-3).map(|v| v * v);
        let sum = size[0] + size[1] + size[2];
        let inertia = std::array::from_fn(|r| std::array::from_fn(|k| if r == k { mass_kg / 12. * (sum - size[r]) } else { 0. }));
        Self { mass_kg, com_m: scale(add(min, max), 0.5e-3), inertia }
    }

    fn join(self, other: Self) -> Self {
        let mass_kg = self.mass_kg + other.mass_kg;
        let com_m = scale(add(scale(self.com_m, self.mass_kg), scale(other.com_m, other.mass_kg)), 1. / mass_kg);
        let mut inertia = [[0.; 3]; 3];
        for body in [self, other] {
            let d = sub(body.com_m, com_m);
            for r in 0..3 {
                for k in 0..3 {
                    inertia[r][k] += body.inertia[r][k] + body.mass_kg * parallel(d, r, k);
                }
            }
        }
        Self { mass_kg, com_m, inertia }
    }
}

/// A box's lowest and highest corner.
pub(crate) type Bounds = (Vec3, Vec3);

fn grown((min, max): Bounds, by: f64) -> Bounds {
    (min.map(|v| v - by), max.map(|v| v + by))
}

/// Boxes added and cut in order, on a micron grid. A mirrored solid takes every box at `-y`.
struct Solid {
    boxes: Vec<([i64; 3], [i64; 3], bool)>,
    mirrored: bool,
}

impl Solid {
    fn new(mirrored: bool) -> Self {
        Self { boxes: Vec::new(), mirrored }
    }

    fn put(&mut self, (mut min, mut max): Bounds, solid: bool) -> &mut Self {
        if self.mirrored {
            (min[1], max[1]) = (-max[1], -min[1]);
        }
        let grid = |v: Vec3| v.map(|v| (v * 1000.).round() as i64);
        self.boxes.push((grid(min), grid(max), solid));
        self
    }

    fn add(&mut self, bounds: Bounds) -> &mut Self {
        self.put(bounds, true)
    }

    fn cut(&mut self, bounds: Bounds) -> &mut Self {
        self.put(bounds, false)
    }

    /// The surface: every face between a filled and an empty cell of the grid the boxes' sides make.
    fn mesh(&self, name: &'static str, material: Material) -> PartMesh {
        let sides: [Vec<i64>; 3] = std::array::from_fn(|axis| {
            let sides: BTreeSet<i64> = self.boxes.iter().flat_map(|(min, max, _)| [min[axis], max[axis]]).collect();
            sides.into_iter().collect()
        });
        let counts = [0, 1, 2].map(|axis| sides[axis].len() - 1);
        let mut filled = vec![false; counts.iter().product()];
        let index = |c: [usize; 3]| (c[2] * counts[1] + c[1]) * counts[0] + c[0];
        for (min, max, solid) in &self.boxes {
            let range = [0, 1, 2].map(|axis| {
                let at = |v: i64| sides[axis].partition_point(|&s| s < v);
                at(min[axis])..at(max[axis])
            });
            for z in range[2].clone() {
                for y in range[1].clone() {
                    filled[index([range[0].start, y, z])..][..range[0].len()].fill(*solid);
                }
            }
        }
        let mut mesh = PartMesh { name, vertices: Vec::new(), triangles: Vec::new(), material };
        let mut seen = HashMap::new();
        for at in 0..filled.len() {
            if !filled[at] {
                continue;
            }
            let cell = [at % counts[0], at / counts[0] % counts[1], at / counts[0] / counts[1]];
            for axis in 0..3 {
                for high in [false, true] {
                    let mut next = cell;
                    next[axis] = if high { cell[axis] + 1 } else { cell[axis].wrapping_sub(1) };
                    if next[axis] < counts[axis] && filled[index(next)] {
                        continue;
                    }
                    // The face's corners, counterclockwise seen from the higher side.
                    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                    let corners = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(du, dv)| {
                        let mut corner = cell;
                        corner[axis] += usize::from(high);
                        corner[u] += du;
                        corner[v] += dv;
                        *seen.entry(corner).or_insert_with(|| {
                            mesh.vertices.push([0, 1, 2].map(|axis| (sides[axis][corner[axis]] as f64 / 1000.) as f32));
                            mesh.vertices.len() as u32 - 1
                        })
                    });
                    let [a, b, c, d] = corners;
                    mesh.triangles.extend(if high { [[a, b, c], [a, c, d]] } else { [[a, c, b], [a, d, c]] });
                }
            }
        }
        mesh
    }
}

/// A plain box, for a body that is measured and not drawn here.
pub(crate) fn box_mesh(name: &'static str, material: Material, bounds: Bounds) -> PartMesh {
    let mut solid = Solid::new(false);
    solid.add(bounds);
    solid.mesh(name, material)
}

/// Skins rings of equally many points, each counterclockwise about the direction the rings go in.
/// The first and last ring may be a single point; a longer one is closed flat and must be convex.
fn loft(name: &'static str, material: Material, rings: &[Vec<Vec3>]) -> PartMesh {
    let mut mesh = PartMesh { name, vertices: Vec::new(), triangles: Vec::new(), material };
    let mut starts = Vec::new();
    for ring in rings {
        starts.push(mesh.vertices.len() as u32);
        mesh.vertices.extend(ring.iter().map(|p| p.map(|v| v as f32)));
    }
    for (pair, start) in rings.windows(2).zip(starts.windows(2)) {
        let (a, b) = (pair[0].len() as u32, pair[1].len() as u32);
        for i in 0..a.max(b) {
            let (a0, a1) = (start[0] + i % a, start[0] + (i + 1) % a);
            let (b0, b1) = (start[1] + i % b, start[1] + (i + 1) % b);
            if a > 1 {
                mesh.triangles.push([a0, a1, b1]);
            }
            if b > 1 {
                mesh.triangles.push([a0, b1, b0]);
            }
        }
    }
    for (ring, &start, first) in [(&rings[0], &starts[0], true), (&rings[rings.len() - 1], &starts[rings.len() - 1], false)] {
        for i in 1..(ring.len() as u32).saturating_sub(1) {
            let (a, b) = (start + i, start + i + 1);
            mesh.triangles.push(if first { [start, b, a] } else { [start, a, b] });
        }
    }
    mesh
}

/// A circle of 32 points about +y.
fn circle(centre: Vec3, radius: f64) -> Vec<Vec3> {
    if radius < 1e-9 {
        return vec![centre];
    }
    (0..32).map(|i| (f64::from(i) * std::f64::consts::TAU / 32.).sin_cos()).map(|(s, c)| add(centre, [radius * s, 0., radius * c])).collect()
}

/// A round bar along y.
fn cylinder(name: &'static str, material: Material, centre: Vec3, radius: f64, length: f64) -> PartMesh {
    loft(name, material, &[-0.5, 0.5].map(|end| circle(add(centre, [0., end * length, 0.]), radius)))
}

/// A round bar along y with ball ends; `length` is between the balls' centres.
fn capsule(name: &'static str, material: Material, centre: Vec3, radius: f64, length: f64) -> PartMesh {
    let rings: Vec<_> = [-1., 1.]
        .into_iter()
        .flat_map(|side| (0..=8).map(move |i| (side, f64::from(if side < 0. { i } else { 8 - i }) * std::f64::consts::FRAC_PI_2 / 8.)))
        .map(|(side, angle)| circle(add(centre, [0., side * (length / 2. + radius * angle.cos()), 0.]), if angle == 0. { 0. } else { radius * angle.sin() }))
        .collect();
    loft(name, material, &rings)
}

/// A block along +x from one y-z rectangle (its x, half width, low and high z) to another.
fn taper(name: &'static str, material: Material, ends: [[f64; 4]; 2]) -> PartMesh {
    loft(name, material, &ends.map(|[x, w, low, high]| vec![[x, -w, low], [x, w, low], [x, w, high], [x, -w, high]]))
}

/// One printed part, on the link the joint moves (`None`: the torso).
#[derive(Clone, Debug)]
pub struct Part {
    pub link: Option<Joint>,
    /// The place of this part's pose in [`crate::sim::Simulator::link_poses`]: the link's own, but
    /// for the lower beak, which the beak's servo swings.
    pub pose: usize,
    pub mesh: PartMesh,
}

/// One joint of the tree and the link it moves.
#[derive(Clone, Copy, Debug)]
pub struct JointFrame {
    pub joint: Joint,
    /// In the parent link's frame, in m.
    pub origin_m: Vec3,
    pub axis: Vec3,
    pub min_rad: f64,
    pub max_rad: f64,
    pub link: RigidBody,
}

/// The hinge of the lower beak, in [`Joint::HeadRoll`]'s frame, in which its mesh is drawn closed.
#[derive(Clone, Copy, Debug, Default)]
pub struct BeakHinge {
    pub origin_m: Vec3,
    /// Turning about it by a positive angle opens the beak.
    pub axis: Vec3,
    pub max_rad: f64,
    /// The jaw alone. The head's own link counts it too.
    pub jaw: RigidBody,
}

/// A generated duck.
#[derive(Clone, Debug)]
pub struct Duck {
    pub dimensions: DuckDimensions,
    pub parts: Vec<Part>,
    pub torso: RigidBody,
    /// In [`Joint::ALL`]'s order, parents before children.
    pub joints: [JointFrame; JOINTS],
    pub beak: BeakHinge,
    /// Both ankles' sole corners, in the foot link's frame in m.
    pub sole_corners_m: [Vec3; 4],
}

/// Space left around the computer board in its bay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardClearance {
    /// On each side along x and y, and over the parts on it.
    pub margins: Vec3,
}

/// A unit direction: an axis index and a sign.
type Direction = (usize, f64);

impl DuckDimensions {
    /// The servo's case: `horn` is where its axis meets the horn's face, which looks to `facing`;
    /// most of the case lies to `long` of the axis.
    fn servo_case(&self, horn: Vec3, facing: Direction, long: Direction) -> Bounds {
        let [width, length, depth] = self.servo;
        let (mut min, mut max) = (horn.map(|v| v - width / 2.), horn.map(|v| v + width / 2.));
        for ((axis, sign), back, ahead) in [(facing, depth, 0.), (long, self.servo_axis_from_end, length - self.servo_axis_from_end)] {
            let (low, high) = if sign > 0. { (back, ahead) } else { (ahead, back) };
            (min[axis], max[axis]) = (horn[axis] - low, horn[axis] + high);
        }
        (min, max)
    }

    /// The holder around a servo, flush with its horn's face.
    fn cradle(&self, case: Bounds, (axis, sign): Direction) -> Bounds {
        let mut outer = grown(case, self.clearance + self.wall);
        if sign > 0. { outer.1[axis] = case.1[axis] } else { outer.0[axis] = case.0[axis] }
        outer
    }

    /// Cuts the servo's pocket, open at the horn, and a cable hole through what is behind it.
    fn cut_pocket(&self, solid: &mut Solid, case: Bounds, (axis, sign): Direction) {
        let mut pocket = grown(case, self.clearance);
        let mut cable = ([0, 1, 2].map(|i| (case.0[i] + case.1[i]) / 2. - 4.), [0, 1, 2].map(|i| (case.0[i] + case.1[i]) / 2. + 4.));
        let through = self.clearance + self.wall + self.plate + 2.;
        if sign > 0. {
            pocket.1[axis] = case.1[axis];
            (cable.0[axis], cable.1[axis]) = (case.0[axis] - through, case.0[axis]);
        } else {
            pocket.0[axis] = case.0[axis];
            (cable.0[axis], cable.1[axis]) = (case.1[axis], case.1[axis] + through);
        }
        solid.cut(pocket).cut(cable);
    }

    /// From a servo's axis to its cradle's near end.
    fn cradle_end(&self) -> f64 {
        self.servo_axis_from_end + self.clearance + self.wall
    }

    /// From a servo's axis to its cradle's far end.
    fn cradle_reach(&self) -> f64 {
        self.servo[1] - self.servo_axis_from_end + self.clearance + self.wall
    }

    fn cradle_half_width(&self) -> f64 {
        self.servo[0] / 2. + self.clearance + self.wall
    }

    /// Radius that clears a cradle's near corners at any angle.
    fn swing_radius(&self) -> f64 {
        self.cradle_end().hypot(self.cradle_half_width()) + self.joint_gap
    }

    /// The deck's underside: over the hip servos and the battery.
    fn deck(&self) -> f64 {
        self.servo[2].max(self.battery[2]) + self.clearance
    }

    fn deck_top(&self) -> f64 {
        self.deck() + self.wall
    }

    /// The board's bay: from the back wall to the neck servo's cradle, side to side, and from the
    /// top of the posts to the lid.
    fn board_bay(&self) -> Bounds {
        let [depth, width, height] = self.torso;
        let front = self.neck_axis()[0] - self.cradle_reach();
        ([self.wall - depth / 2., self.wall - width / 2., self.deck_top() + POST_HEIGHT], [front, width / 2. - self.wall, height])
    }

    /// How much room the board has; negative where it does not fit.
    pub fn board_clearance(&self) -> BoardClearance {
        let (min, max) = self.board_bay();
        let free = sub(sub(max, min), self.board);
        BoardClearance { margins: [free[0] / 2., free[1] / 2., free[2]] }
    }

    fn neck_axis(&self) -> Vec3 {
        [self.torso[0] / 2. - self.wall - self.cradle_end(), 0., self.deck_top() + self.clearance + self.servo[0] / 2.]
    }

    /// From the ankle axis down to the pad's underside.
    fn ankle_height(&self) -> f64 {
        self.swing_radius() + self.sole + self.pad
    }

    pub fn check(&self) -> Result<(), CadError> {
        let sizes = [
            ("torso", &self.torso[..]),
            ("wall, plate, clearance and joint gap", &[self.wall, self.plate, self.clearance, self.joint_gap]),
            ("solid fraction", &[self.solid_fraction]),
            ("board", &self.board),
            ("battery", &self.battery),
            ("board and battery mass", &[self.board_mass_g, self.battery_mass_g]),
            ("servo", &self.servo),
            ("servo axis", &[self.servo_axis_from_end]),
            ("hip spacing", &[self.hip_spacing]),
            ("thigh and shin", &[self.thigh, self.shin]),
            ("foot", &[self.foot_width, self.heel, self.toe, self.sole, self.pad]),
            ("neck", &[self.neck]),
            ("head", &self.head),
            ("beak", &self.beak),
        ];
        for (what, sizes) in sizes {
            if sizes.iter().any(|v| !v.is_finite() || *v <= 0.) {
                return Err(CadError::NotPositive(what));
            }
        }
        if !self.hip_forward.is_finite() {
            return Err(CadError::NotPositive("hip position"));
        }
        let (half_width, reach) = (self.cradle_half_width(), self.cradle_reach());
        let inside = |size: f64| size + 2. * (self.clearance + self.wall);
        let board = self.board_clearance().margins;
        let battery_front = self.battery[0] + 2. * self.clearance + self.wall * 2. - self.torso[0] / 2.;
        let hips_low = self.hip_forward - reach;
        let least = [
            ("the board bay's depth", self.board[0] + 2. * self.clearance, self.board[0] + 2. * board[0]),
            ("the board bay's width", self.board[1] + 2. * self.clearance, self.board[1] + 2. * board[1]),
            ("the board bay's height", self.board[2], self.board[2] + board[2]),
            ("torso height", self.neck_axis()[2] + half_width, self.torso[2]),
            ("torso width", inside(self.battery[1]).max(self.hip_spacing + 2. * half_width), self.torso[1]),
            ("the space behind the hips", 0., hips_low - battery_front + 1e-9),
            ("the space before the hips", 0., self.torso[0] / 2. - self.hip_forward - self.cradle_end()),
            // The yoke plates of both legs pass each other.
            ("hip spacing", self.servo[2] + 2. * (self.plate + self.joint_gap) + self.joint_gap, self.hip_spacing),
            ("foot spacing", self.foot_width + 2. * self.joint_gap, self.hip_spacing),
            ("foot width", self.servo[2] + 2. * (self.plate + self.joint_gap), self.foot_width),
            ("heel and toe", self.servo[0] / 2., self.heel.min(self.toe - TOE_SLOT)),
            ("thigh", self.swing_radius() + reach, self.thigh),
            ("shin", self.swing_radius() + reach, self.shin),
            ("neck", self.torso[2] + self.wall - self.neck_axis()[2] + reach + self.joint_gap, self.neck),
            ("head length", self.servo[2] + self.clearance + 2. * self.wall, self.head[0]),
            ("head width", 2. * (half_width + self.wall), self.head[1]),
            ("head height", inside(self.servo[1]), self.head[2]),
            ("beak", 8., self.beak[0].min(self.beak[1]).min(self.beak[2])),
        ];
        match least.into_iter().find(|(_, least, got)| got < least) {
            Some((what, least, got)) => Err(CadError::TooSmall { what, least, got }),
            None => Ok(()),
        }
    }

    /// Generates the duck, or says which size does not work.
    pub fn build(&self) -> Result<Duck, CadError> {
        self.check()?;
        let mut drawing = Drawing { dimensions: *self, parts: Vec::new(), bodies: [RigidBody::default(); JOINTS + 1], joints: Vec::new(), beak: BeakHinge::default() };
        drawing.torso();
        drawing.leg(false);
        drawing.leg(true);
        drawing.head();
        for part in &drawing.parts {
            part.mesh.check().map_err(|error| CadError::Mesh { part: part.mesh.name, error })?;
        }
        let Drawing { mut parts, bodies, joints, beak, .. } = drawing;
        parts.sort_by_key(|part| part.link.map_or(0, |joint| joint as usize + 1));
        let frames = &joints;
        let (w, z) = (self.foot_width / 2., -self.ankle_height());
        Ok(Duck {
            dimensions: *self,
            parts,
            torso: bodies[0],
            joints: Joint::ALL.map(|joint| {
                let (origin, axis, min_rad, max_rad) = frames[joint as usize];
                JointFrame { joint, origin_m: scale(origin, 1e-3), axis, min_rad, max_rad, link: bodies[joint as usize + 1] }
            }),
            beak,
            sole_corners_m: [[self.toe, w, z], [self.toe, -w, z], [-self.heel, w, z], [-self.heel, -w, z]].map(|p| scale(p, 1e-3)),
        })
    }
}

/// The posts that carry the board, and the length of the slots between the toes.
const POST_HEIGHT: f64 = 3.;
const TOE_SLOT: f64 = 14.;
/// The board's screw holes, along x and y.
const BOARD_HOLES: [f64; 2] = [23., 58.];

/// How far the hips roll; what is under them keeps clear of that.
const HIP_ROLL_LIMIT: f64 = 0.4;

/// How far the lower beak opens.
pub(crate) const BEAK_OPEN_RAD: f64 = 0.6;
/// The lower beak's place among the links' poses, after the torso's and the joints'.
pub const BEAK_LINK: usize = 1 + JOINTS;

const X: Vec3 = [1., 0., 0.];
const Y: Vec3 = [0., 1., 0.];
const Z: Vec3 = [0., 0., 1.];

struct Drawing {
    dimensions: DuckDimensions,
    parts: Vec<Part>,
    /// The torso, then the joints' links.
    bodies: [RigidBody; JOINTS + 1],
    /// Origin in mm, axis and limits, in the joints' order.
    joints: Vec<(Vec3, Vec3, f64, f64)>,
    beak: BeakHinge,
}

impl Drawing {
    fn part(&mut self, link: Option<Joint>, mesh: PartMesh) {
        // The pads are printed solid.
        let fraction = if mesh.material == Material::Rubber { 1. } else { self.dimensions.solid_fraction };
        self.load(link, mesh.body(fraction));
        self.parts.push(Part { link, pose: link.map_or(0, |joint| joint as usize + 1), mesh });
    }

    fn load(&mut self, link: Option<Joint>, body: RigidBody) {
        let total = &mut self.bodies[link.map_or(0, |joint| joint as usize + 1)];
        *total = total.join(body);
    }

    fn servo(&mut self, link: Option<Joint>, case: Bounds, mirrored: bool) {
        let mut body = RigidBody::cuboid(case, xl330::MASS_KG);
        if mirrored {
            body.com_m[1] = -body.com_m[1];
        }
        self.load(link, body);
    }

    fn torso(&mut self) {
        let d = self.dimensions;
        let [half_x, half_y, height] = [d.torso[0] / 2., d.torso[1] / 2., d.torso[2]];
        let (deck, deck_top) = (d.deck(), d.deck_top());
        let mut solid = Solid::new(false);
        // Four walls and a deck between the hips and battery below and the board and neck above.
        solid.add(([-half_x, -half_y, 0.], [half_x, half_y, height]));
        solid.cut(([d.wall - half_x, d.wall - half_y, 0.], [half_x - d.wall, half_y - d.wall, height]));
        solid.add(([-half_x, -half_y, deck], [half_x, half_y, deck_top]));
        let battery = ([d.wall + d.clearance - half_x, -d.battery[1] / 2., deck - d.clearance - d.battery[2]], [d.wall + d.clearance - half_x + d.battery[0], d.battery[1] / 2., deck - d.clearance]);
        let mut bay = grown(battery, d.clearance);
        bay.0[2] = 0.;
        let mut around = grown(bay, d.wall);
        (around.0[2], around.1[2]) = (0., deck);
        solid.add(around).cut(bay);
        let down = (2, -1.);
        for side in [1., -1.] {
            let case = d.servo_case([d.hip_forward, side * d.hip_spacing / 2., 0.], down, (0, -1.));
            let mut cradle = d.cradle(case, down);
            cradle.1[2] = deck;
            solid.add(cradle);
            d.cut_pocket(&mut solid, case, down);
            self.servo(None, case, false);
        }
        let (neck, left) = (d.neck_axis(), (1, 1.));
        let case = d.servo_case([neck[0], d.servo[2] / 2., neck[2]], left, (0, -1.));
        let mut cradle = d.cradle(case, left);
        cradle.0[2] = deck;
        solid.add(cradle);
        d.cut_pocket(&mut solid, case, left);
        self.servo(None, case, false);
        // The board on four posts with pilot holes, its ports to the back.
        let (bay, margins) = (d.board_bay(), d.board_clearance().margins);
        let board = (add(bay.0, [margins[0], margins[1], 0.]), sub(bay.1, margins));
        let middle = scale(add(board.0, board.1), 0.5);
        for sx in [-0.5, 0.5] {
            for sy in [-0.5, 0.5] {
                let post = [middle[0] + sx * BOARD_HOLES[0], middle[1] + sy * BOARD_HOLES[1]];
                let column = |half: f64| ([post[0] - half, post[1] - half, deck_top], [post[0] + half, post[1] + half, deck_top + POST_HEIGHT]);
                solid.add(column(2.75)).cut(column(1.));
            }
        }
        // Room in front for the neck to nod: its plate, and the servo it carries.
        let yoke = d.servo[2] / 2. + d.joint_gap + d.plate + 2.;
        solid.cut(([half_x - d.wall, yoke - d.plate - 3., neck[2] + 3.], [half_x, yoke, height]));
        solid.cut(([half_x - d.wall, -yoke, height - 3.], [half_x, yoke, height]));
        solid.cut(([-half_x, middle[1] - 28., board.0[2] - 1.], [d.wall - half_x, middle[1] + 28., board.0[2] + 7.]));
        self.part(None, solid.mesh("torso", Material::Shell));
        self.load(None, RigidBody::cuboid(battery, d.battery_mass_g * 1e-3));
        self.load(None, RigidBody::cuboid((board.0, add(board.0, [d.board[0], d.board[1], 6.])), d.board_mass_g * 1e-3));

        let mut lid = Solid::new(false);
        lid.add(([-half_x, -half_y, height], [half_x, half_y, height + d.wall]));
        // The neck comes through.
        lid.cut(([neck[0] - 27., -yoke, height], [half_x, yoke, height + d.wall]));
        for side in [-1., 1.] {
            // Lips that keep the lid from sliding.
            let y = side * (half_y - d.wall - d.clearance - 1.);
            lid.add(([-half_x + 8., y - 1., height - 2.], [-half_x + 28., y + 1., height]));
        }
        self.part(None, lid.mesh("torso_lid", Material::Shell));
    }

    /// The left leg, or its mirror image.
    fn leg(&mut self, right: bool) {
        let d = self.dimensions;
        let side = if right { -1. } else { 1. };
        let [yaw, roll, pitch, knee, ankle] = std::array::from_fn(|i| Joint::ALL[i + if right { 5 } else { 0 }]);
        let name = |left: &'static str, mirrored: &'static str| if right { mirrored } else { left };
        let (half_depth, half_width) = (d.servo[2] / 2., d.cradle_half_width());
        let (plate_in, plate_out) = (half_depth + d.joint_gap, half_depth + d.joint_gap + d.plate);
        let screw = |solid: &mut Solid, axis: usize, from: f64, to: f64| {
            let (mut min, mut max) = ([-3.; 3], [3.; 3]);
            (min[axis], max[axis]) = (from, to);
            solid.cut((min, max));
        };
        let (front, out, inward, up) = ((0, 1.), (1, 1.), (1, -1.), (2, 1.));

        // Under the torso: a plate on the yaw horn, over the roll servo, whose axis runs forward.
        let roll_down = d.joint_gap + d.plate + d.cradle_reach();
        let case = d.servo_case([half_depth, 0., -roll_down], front, up);
        let mut solid = Solid::new(right);
        let cradle = d.cradle(case, front);
        solid.add(cradle).add(([cradle.0[0], -half_width, cradle.1[2]], [cradle.1[0], half_width, -d.joint_gap]));
        d.cut_pocket(&mut solid, case, front);
        screw(&mut solid, 2, -d.joint_gap - d.plate, -d.joint_gap);
        self.part(Some(yaw), solid.mesh(name("left_hip_yaw", "right_hip_yaw"), Material::Shell));
        self.servo(Some(yaw), case, right);
        self.joints.push(([d.hip_forward, side * d.hip_spacing / 2., 0.], Z, -0.5, 0.5));

        // From the roll horn down in front, and back under it around the pitch servo.
        let (s, c) = HIP_ROLL_LIMIT.sin_cos();
        let pitch_down = d.cradle_end() * c + half_width * s + d.joint_gap + half_width;
        let case = d.servo_case([0., half_depth, -pitch_down], out, (0, -1.));
        let mut solid = Solid::new(right);
        let cradle = d.cradle(case, out);
        // Ends just under the pitch axis, out of the thigh's way when it swings forward.
        let low = -pitch_down - 4.;
        solid.add(([plate_in, -8., low], [plate_out, 8., 8.])).add(cradle);
        solid.add(([cradle.0[0], -8., low], [plate_out, 8., cradle.1[2]]));
        d.cut_pocket(&mut solid, case, out);
        screw(&mut solid, 0, plate_in, plate_out);
        self.part(Some(roll), solid.mesh(name("left_hip_roll", "right_hip_roll"), Material::Shell));
        self.servo(Some(roll), case, right);
        self.joints.push(([0., 0., -roll_down], X, -HIP_ROLL_LIMIT, HIP_ROLL_LIMIT));

        // Thigh and shin: a plate on the servo above, on alternating sides, down to the next servo.
        for (link, length, plate_side, facing, drop, limits, names) in [
            (pitch, d.thigh, 1., inward, pitch_down, (-1.2, 0.4), name("left_thigh", "right_thigh")),
            (knee, d.shin, -1., out, d.thigh, (0., 1.8), name("left_shin", "right_shin")),
        ] {
            let case = d.servo_case([0., facing.1 * half_depth, -length], facing, up);
            let mut solid = Solid::new(right);
            let mut cradle = d.cradle(case, facing);
            let (near, far) = (f64::min(plate_side * plate_in, plate_side * plate_out), f64::max(plate_side * plate_in, plate_side * plate_out));
            if plate_side > 0. { cradle.1[1] = far } else { cradle.0[1] = near }
            solid.add(cradle).add(([-8., near, -length], [8., far, 8.]));
            d.cut_pocket(&mut solid, case, facing);
            screw(&mut solid, 1, near, far);
            self.part(Some(link), solid.mesh(names, Material::Shell));
            self.servo(Some(link), case, right);
            self.joints.push(([0., 0., -drop], Y, limits.0, limits.1));
        }

        // The foot: a plate on the ankle horn, a webbed sole and its pad.
        let top = -d.ankle_height() + d.pad + d.sole;
        let half_foot = d.foot_width / 2.;
        let outline = |low: f64, high: f64| ([-d.heel, -half_foot, low], [d.toe, half_foot, high]);
        for (names, material, low, high) in [
            (name("left_foot", "right_foot"), Material::Shell, top - d.sole, top),
            (name("left_foot_pad", "right_foot_pad"), Material::Rubber, top - d.sole - d.pad, top - d.sole),
        ] {
            let mut solid = Solid::new(right);
            solid.add(outline(low, high));
            for y in [-half_foot / 3., half_foot / 3.] {
                solid.cut(([d.toe - TOE_SLOT, y - 1.5, low], [d.toe, y + 1.5, high]));
            }
            if material == Material::Shell {
                solid.add(([-8., plate_in, low], [8., plate_out, 8.]));
                screw(&mut solid, 1, plate_in, plate_out);
            }
            self.part(Some(ankle), solid.mesh(names, material));
        }
        self.joints.push(([0., 0., -d.shin], Y, -0.9, 0.9));
    }

    fn head(&mut self) {
        let d = self.dimensions;
        let half_depth = d.servo[2] / 2.;
        let (plate_in, plate_out) = (half_depth + d.joint_gap, half_depth + d.joint_gap + d.plate);

        // The neck: a plate on the neck servo's horn, up to the head pitch servo.
        let right = (1, -1.);
        let case = d.servo_case([0., -half_depth, d.neck], right, (2, -1.));
        let mut solid = Solid::new(false);
        let mut cradle = d.cradle(case, right);
        cradle.1[1] = plate_out;
        solid.add(cradle).add(([-8., plate_in, -6.], [8., plate_out, d.neck]));
        d.cut_pocket(&mut solid, case, right);
        solid.cut(([-3., plate_in, -3.], [3., plate_out, 3.]));
        self.part(Some(Joint::NeckPitch), solid.mesh("neck", Material::Shell));
        self.servo(Some(Joint::NeckPitch), case, false);
        self.joints.push((d.neck_axis(), Y, -0.5, 0.5));

        // A bracket on that servo's horn and over its top, which the yaw servo's horn stands on.
        let over = d.swing_radius();
        let mut solid = Solid::new(false);
        solid.add(([-8., -plate_out, -8.], [8., -plate_in, over + d.plate])).add(([-8., -plate_out, over], [8., 8., over + d.plate]));
        solid.cut(([-3., -plate_out, -3.], [3., -plate_in, 3.])).cut(([-3., -3., over], [3., 3., over + d.plate]));
        self.part(Some(Joint::HeadPitch), solid.mesh("head_bracket", Material::Shell));
        self.joints.push(([0., 0., d.neck], Y, -0.6, 0.6));

        // The yaw servo stands on its horn; the roll servo's horn holds on to the front of its cradle.
        let down = (2, -1.);
        let case = d.servo_case([0., 0., d.joint_gap], down, (0, -1.));
        let mut solid = Solid::new(false);
        let mut cradle = d.cradle(case, down);
        cradle.1[0] = case.1[0] + d.clearance + d.plate;
        let (face, middle) = (cradle.1[0], (case.0[2] + case.1[2]) / 2.);
        solid.add(cradle);
        d.cut_pocket(&mut solid, case, down);
        solid.cut(([case.1[0], -3., middle - 3.], [face, 3., middle + 3.]));
        self.part(Some(Joint::HeadYaw), solid.mesh("head_swivel", Material::Shell));
        self.servo(Some(Joint::HeadYaw), case, false);
        self.joints.push(([0., 0., over + d.plate], Z, -1., 1.));

        // The head: a shell, open at the back, around the roll servo.
        let back = (0, -1.);
        let case = d.servo_case([d.joint_gap, 0., 0.], back, (2, 1.));
        let [length, width, height] = d.head;
        // As high over the bracket as the servo inside allows.
        let low = case.0[2] - d.clearance - d.wall;
        let (centre, high, front) = (low + height / 2., low + height, d.joint_gap + length);
        let mut solid = Solid::new(false);
        solid.add(([d.joint_gap, -width / 2., low], [front, width / 2., high]));
        solid.cut(([d.joint_gap, d.wall - width / 2., low + d.wall], [front - d.wall, width / 2. - d.wall, high - d.wall]));
        let mut cradle = d.cradle(case, back);
        (cradle.0[2], cradle.1[2]) = (low, high);
        solid.add(cradle);
        d.cut_pocket(&mut solid, case, back);
        let link = Some(Joint::HeadRoll);
        self.part(link, solid.mesh("head", Material::Shell));
        self.servo(link, case, false);
        self.joints.push(([face, 0., middle], X, -0.6, 0.6));

        let [reach, wide, tall] = d.beak;
        let mouth = centre - height / 6.;
        let (wide, tip) = (wide / 2., front + reach);
        self.part(link, taper("beak_upper", Material::Beak, [[front, wide, mouth, mouth + tall * 0.6], [tip, wide * 0.75, mouth, mouth + tall * 0.25]]));
        let lower = taper("beak_lower", Material::Beak, [[front, wide * 0.9, mouth - tall * 0.4, mouth - 0.4], [tip - 4., wide * 0.65, mouth - tall * 0.2, mouth - 0.4]]);
        // Hinged along its lower back edge: all of it swings forward and down, clear of the head.
        self.beak = BeakHinge { origin_m: scale([front, 0., mouth - tall * 0.4], 1e-3), axis: Y, max_rad: BEAK_OPEN_RAD, jaw: lower.body(d.solid_fraction) };
        self.part(link, lower);
        if let Some(jaw) = self.parts.last_mut() {
            jaw.pose = BEAK_LINK;
        }
        let eye = [front - 11., 0., centre + height / 6.];
        for (rim, name, flap, side) in [("left_eye_rim", "left_eye", "left_ear_flap", 1.), ("right_eye_rim", "right_eye", "right_ear_flap", -1.)] {
            // Glued on: a disc against the head and a ball-ended eye on it.
            self.part(link, cylinder(rim, Material::Beak, add(eye, [0., side * (width / 2. + 1.), 0.]), 7., 2.));
            self.part(link, capsule(name, Material::Eye, add(eye, [0., side * (width / 2. + 7.), 0.]), 4.5, 1.));
            let y = side * (width / 2. + 1.5);
            let flap_at = |x: f64, z: f64, half: f64| vec![[x - half, y - 1., z], [x + half, y - 1., z], [x + half, y + 1., z], [x - half, y + 1., z]];
            self.part(link, loft(flap, Material::Shell, &[flap_at(d.joint_gap + 8., centre - 4., 7.), flap_at(d.joint_gap + 6., high + 6., 4.)]));
        }
    }
}

impl Duck {
    pub fn mass_kg(&self) -> f64 {
        self.torso.mass_kg + self.joints.iter().map(|joint| joint.link.mass_kg).sum::<f64>()
    }

    /// The servos as the duck wires them: ids 1 to 14 in the joints' order, each at the middle of
    /// its turn when its joint is at zero, and turned over where its horn faces against the axis.
    pub fn servos(&self) -> [JointServo; JOINTS] {
        self.joints.map(|frame| {
            let reversed = match frame.joint {
                // The hip yaw and the head yaw horns face down.
                Joint::LeftHipYaw | Joint::RightHipYaw => true,
                // These servos ride on the moving link, their horns facing against the axis: turned twice.
                Joint::HeadYaw | Joint::HeadRoll => false,
                // Left thigh and foot horns face out, along +y; the knee's and the mirrored ones do not.
                Joint::LeftKnee | Joint::RightHipPitch | Joint::RightAnkle | Joint::HeadPitch => true,
                _ => false,
            };
            JointServo {
                id: frame.joint as u8 + 1,
                reversed,
                zero_ticks: TICKS_PER_TURN / 2,
                min_rad: frame.min_rad as f32,
                max_rad: frame.max_rad as f32,
                max_rad_s: 8.,
                max_torque_nm: 0.45,
            }
        })
    }

    /// The beak's servo: closed at the middle of its turn, and gentle on what it holds.
    pub fn beak_servo(&self) -> JointServo {
        JointServo {
            id: BEAK_SERVO_ID,
            reversed: false,
            zero_ticks: TICKS_PER_TURN / 2,
            min_rad: 0.,
            max_rad: self.beak.max_rad as f32,
            max_rad_s: 8.,
            max_torque_nm: 0.2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duck() -> Duck {
        DuckDimensions::default().build().unwrap()
    }

    #[test]
    fn every_part_is_a_closed_solid() {
        let duck = duck();
        for part in &duck.parts {
            part.mesh.check().unwrap_or_else(|e| panic!("{}: {e}", part.mesh.name));
            let (min, max) = part.mesh.bounds();
            println!("{:16} {:5} triangles {:6.1} cm3  {:5.1} x {:5.1} x {:5.1} mm", part.mesh.name, part.mesh.triangles.len(), part.mesh.volume_mm3() / 1000., max[0] - min[0], max[1] - min[1], max[2] - min[2]);
            assert!((0..3).all(|i| max[i] - min[i] < 180.), "{} fits a small printer", part.mesh.name);
        }
        println!("mass {:.0} g", duck.mass_kg() * 1000.);
        assert!((0.35..0.75).contains(&duck.mass_kg()), "{} kg", duck.mass_kg());
        assert!(Joint::ALL.iter().all(|&joint| duck.parts.iter().any(|part| part.link == Some(joint))));
    }

    #[test]
    fn primitive_volumes_and_mass_properties_are_right() {
        let mut solid = Solid::new(false);
        solid.add(([0.; 3], [10., 20., 30.])).cut(([2., 2., 2.], [8., 18., 30.])).add(([10., 0., 0.], [12., 5., 5.]));
        let mesh = solid.mesh("tray", Material::Shell);
        mesh.check().unwrap();
        assert!((mesh.volume_mm3() - (6000. - 6. * 16. * 28. + 50.)).abs() < 0.01);
        let round = std::f64::consts::PI;
        let rod = cylinder("rod", Material::Shell, [1., 2., 3.], 5., 20.);
        rod.check().unwrap();
        assert!((rod.volume_mm3() / (round * 25. * 20.) - 1.).abs() < 0.01);
        let pill = capsule("pill", Material::Shell, [1., 2., 3.], 5., 20.);
        pill.check().unwrap();
        assert!((pill.volume_mm3() / (round * (25. * 20. + 4. / 3. * 125.)) - 1.).abs() < 0.02);
        taper("beak", Material::Beak, [[0., 5., 0., 5.], [9., 3., 1., 2.]]).check().unwrap();
        // A box as a mesh and as a formula, away from the origin.
        let bounds = ([5., -3., 7.], [25., 9., 11.]);
        let mut solid = Solid::new(false);
        let body = solid.add(bounds).mesh("box", Material::Shell).body(1.);
        let exact = RigidBody::cuboid(bounds, 20. * 12. * 4. * 1.24e-6);
        assert!((body.mass_kg - exact.mass_kg).abs() < 1e-12 && (0..3).all(|i| (body.com_m[i] - exact.com_m[i]).abs() < 1e-9));
        assert!((0..9).all(|i| (body.inertia[i / 3][i % 3] - exact.inertia[i / 3][i % 3]).abs() < 1e-14), "{body:?} {exact:?}");
        // Damage is noticed.
        let open = PartMesh { triangles: rod.triangles[1..].to_vec(), ..rod.clone() };
        assert_eq!(open.check(), Err(MeshError::Open));
        let inside_out = PartMesh { triangles: rod.triangles.iter().map(|&[a, b, c]| [a, c, b]).collect(), ..rod.clone() };
        assert_eq!(inside_out.check(), Err(MeshError::NoVolume));
        assert_eq!(PartMesh { triangles: vec![[0, 1, 9999]], ..rod }.check(), Err(MeshError::BadIndex));
    }

    #[test]
    fn links_can_move() {
        let duck = duck();
        for (name, body) in std::iter::once(("torso", duck.torso)).chain(duck.joints.iter().map(|j| (j.joint.name(), j.link))) {
            let i = body.inertia;
            assert!(body.mass_kg > 0. && i[0][0] > 0. && i[1][1] > 0. && i[2][2] > 0., "{name}: {body:?}");
            assert!(i[0][0] + i[1][1] > i[2][2] && i[1][1] + i[2][2] > i[0][0] && i[2][2] + i[0][0] > i[1][1], "{name}: {i:?}");
        }
        for (frame, default) in duck.joints.iter().zip(DEFAULT_POSE) {
            assert!((frame.min_rad..=frame.max_rad).contains(&f64::from(default)) && frame.min_rad < frame.max_rad);
            assert!((crate::math::norm(frame.axis) - 1.).abs() < 1e-12);
        }
    }

    #[test]
    fn the_right_leg_mirrors_the_left() {
        let duck = duck();
        let flip = |v: Vec3| [v[0], -v[1], v[2]];
        for i in 0..5 {
            let (left, right) = (&duck.joints[i], &duck.joints[i + 5]);
            assert_eq!((left.origin_m, left.min_rad, left.max_rad, left.axis), (flip(right.origin_m), right.min_rad, right.max_rad, right.axis));
            assert!((left.link.mass_kg - right.link.mass_kg).abs() < 1e-12);
            assert!((0..3).all(|k| (left.link.com_m[k] - flip(right.link.com_m)[k]).abs() < 1e-9));
        }
        let count = |link| duck.parts.iter().filter(|p| p.link == Some(link)).map(|p| p.mesh.vertices.len()).sum::<usize>();
        assert_eq!(count(Joint::LeftKnee), count(Joint::RightKnee));
        assert_eq!(duck.sole_corners_m[0], flip(duck.sole_corners_m[1]));
    }

    #[test]
    fn the_board_fits_and_bad_sizes_are_refused() {
        let good = DuckDimensions::default();
        let margins = good.board_clearance().margins;
        println!("board clearance {margins:.1?} mm");
        assert!(margins[0] >= 0.3 && margins[1] >= 0.3 && margins[2] >= 0.);
        let refused = |d: DuckDimensions| d.build().unwrap_err();
        assert!(matches!(refused(DuckDimensions { torso: [80., 66., 57.], ..good }), CadError::TooSmall { what: "the board bay's width", .. }));
        assert!(matches!(refused(DuckDimensions { torso: [60., 82., 57.], ..good }), CadError::TooSmall { what: "the board bay's depth", .. }));
        assert!(matches!(refused(DuckDimensions { thigh: 30., ..good }), CadError::TooSmall { what: "thigh", .. }));
        assert!(matches!(refused(DuckDimensions { wall: 0., ..good }), CadError::NotPositive(_)));
        assert!(matches!(refused(DuckDimensions { neck: f64::NAN, ..good }), CadError::NotPositive("neck")));
        // Other ducks: longer legs, thicker walls, a bigger battery.
        DuckDimensions { thigh: 70., shin: 62., neck: 80., ..good }.build().unwrap();
        DuckDimensions { wall: 2.4, torso: [86., 90., 60.], thigh: 50., shin: 50., hip_spacing: 56., neck: 60., head: [50., 52., 48.], ..good }.build().unwrap();
        DuckDimensions { battery: [17., 70., 34.], torso: [80., 90., 63.], ..good }.build().unwrap();
    }

    /// Whether a ray from `point` leaves the mesh, by counting the triangles it crosses.
    fn is_inside(point: Vec3, triangles: &[[Vec3; 3]]) -> bool {
        let ray = [0.0123, 0.0457, 1.];
        let crossed = triangles.iter().filter(|[a, b, c]| {
            let (e, f) = (sub(*b, *a), sub(*c, *a));
            let p = cross(ray, f);
            let det = dot(e, p);
            let from = sub(point, *a);
            let u = dot(from, p) / det;
            let q = cross(from, e);
            let v = dot(ray, q) / det;
            det.abs() > 1e-12 && u >= 0. && v >= 0. && u + v <= 1. && dot(f, q) / det > 0.
        });
        crossed.count() % 2 == 1
    }

    /// No part has a corner inside a part of another link: in the resting pose, legs straight, and
    /// with each joint at either end of its range.
    #[test]
    fn parts_swing_clear_of_each_other() {
        let duck = duck();
        let rest = DEFAULT_POSE.map(f64::from);
        let mut poses = vec![rest, [0.; JOINTS]];
        for (i, frame) in duck.joints.iter().enumerate() {
            for end in [frame.min_rad, frame.max_rad] {
                let mut pose = rest;
                pose[i] = end;
                poses.push(pose);
            }
        }
        // One leg against the other is for whoever moves both: narrow hips let any duck cross its legs.
        let leg = |part: &Part| part.link.map(|joint| joint as usize / 5).filter(|leg| *leg < 2);
        let are_legs_apart = |a: &Part, b: &Part| leg(a).is_some() && leg(b).is_some() && leg(a) != leg(b);
        let mut hits = BTreeSet::new();
        for pose in poses {
            let mut frames = vec![(crate::math::IDENTITY, [0.; 3])];
            for (frame, angle) in duck.joints.iter().zip(pose) {
                let (rotation, origin) = frames[frame.joint.parent().map_or(0, |parent| parent as usize + 1)];
                let turned = crate::math::multiply(&rotation, &crate::math::axis_angle(frame.axis, angle));
                frames.push((turned, add(origin, crate::math::rotate(&rotation, scale(frame.origin_m, 1e3)))));
            }
            let placed: Vec<_> = duck
                .parts
                .iter()
                .map(|part| {
                    let (rotation, origin) = frames[part.link.map_or(0, |joint| joint as usize + 1)];
                    let vertices: Vec<Vec3> = part.mesh.vertices.iter().map(|v| add(origin, crate::math::rotate(&rotation, v.map(f64::from)))).collect();
                    let triangles: Vec<[Vec3; 3]> = part.mesh.triangles.iter().map(|t| t.map(|i| vertices[i as usize])).collect();
                    let low = vertices.iter().fold([f64::MAX; 3], |m, v| [0, 1, 2].map(|i| m[i].min(v[i])));
                    let high = vertices.iter().fold([f64::MIN; 3], |m, v| [0, 1, 2].map(|i| m[i].max(v[i])));
                    (part, vertices, triangles, low, high)
                })
                .collect();
            for (a, vertices, ..) in &placed {
                for (b, _, triangles, low, high) in placed.iter().filter(|b| b.0.link != a.link && !are_legs_apart(a, b.0)) {
                    let near = |v: &&Vec3| (0..3).all(|i| (low[i]..=high[i]).contains(&v[i]));
                    if vertices.iter().filter(near).any(|v| is_inside(*v, triangles)) {
                        let moved = (0..JOINTS).find(|&i| pose[i] != rest[i]).map(|i| (Joint::ALL[i].name(), (pose[i] * 100.) as i32));
                        hits.insert((a.mesh.name, b.mesh.name, moved));
                    }
                }
            }
        }
        for hit in &hits {
            println!("{hit:?}");
        }
        assert!(hits.is_empty(), "parts collide");
    }
}
