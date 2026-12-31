//! The stock robot's looks: its printed shells, bare servos, slab of a beak and shoes, sculpted as distance fields and meshed
//! once, on the task pool. Everything is in mm in its link's frame, Z up, with all joints at zero;
//! where the joints are is [`alpha::body`]'s word, and the parts are built around them.
//!
//! A left limb's meshes are mirrored for the right one. Servos and horns are one mesh each, drawn in
//! many places. Colours are not in the meshes: see [`Colorway`].
use fab_microduck::alpha;
use fab_microduck::cad::{Joint, BEAK_LINK};
use makepad_csg_math::Vec3d;
use makepad_csg_sdf::*;
use makepad_widgets::*;
use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

/// What a surface is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Role {
    /// The printed hood, body and thigh plates.
    Shell,
    /// The brackets between the servos.
    Accent,
    /// The beak and the shoes.
    Beak,
    /// Servo housings, the chassis and bolts.
    Servo,
    /// Horns.
    Metal,
    /// Dark insets.
    Visor,
    Glass,
    Rubber,
    /// The plate that the camera looks out of.
    Face,
    /// The camera's ring and the soles.
    Gold,
}

impl Role {
    pub const ALL: [Self; 10] = [Self::Shell, Self::Accent, Self::Beak, Self::Servo, Self::Metal, Self::Visor, Self::Glass, Self::Rubber, Self::Face, Self::Gold];

    /// Roughness and metalness.
    pub fn surface(self) -> (f32, f32) {
        match self {
            Self::Shell => (0.52, 0.),
            Self::Accent => (0.42, 0.55),
            Self::Beak => (0.46, 0.),
            Self::Servo => (0.62, 0.06),
            Self::Metal => (0.28, 0.88),
            Self::Visor => (0.22, 0.10),
            Self::Glass => (0.04, 0.02),
            Self::Rubber => (0.90, 0.),
            Self::Face => (0.72, 0.),
            Self::Gold => (0.50, 0.),
        }
    }
}

/// A set of colours for the whole duck. Changing it changes tints alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colorway {
    #[default]
    Cream,
    Yellow,
    Graphite,
    Lavender,
    Sky,
}

impl Colorway {
    pub const ALL: [Self; 5] = [Self::Cream, Self::Yellow, Self::Graphite, Self::Lavender, Self::Sky];

    pub fn color(self, role: Role) -> Vec4f {
        let [shell, beak, servo] = match self {
            Self::Cream => [0xf1e8d9, 0xe2591c, 0x1f2124],
            Self::Yellow => [0xf6be2e, 0xe2591c, 0x1f2124],
            Self::Graphite => [0x30353e, 0xe8601c, 0x1b1d21],
            Self::Lavender => [0xc9bce8, 0xe2591c, 0x1f2124],
            Self::Sky => [0x93cde6, 0xe2591c, 0x1f2124],
        };
        rgb(match role {
            Role::Shell => shell,
            Role::Accent => 0x9a9ea3,
            Role::Beak => beak,
            Role::Servo => servo,
            Role::Metal => 0xc9ccd1,
            Role::Visor => 0x101318,
            Role::Glass => 0x05080f,
            Role::Rubber => 0x17181a,
            Role::Face => 0xc8ccd1,
            Role::Gold => 0xeca024,
        })
    }
}

/// A colour as designers write it, for a tint: what share of the light comes back.
pub fn rgb(hex: u32) -> Vec4f {
    let part = |shift: u32| {
        let shown = (hex >> shift & 255) as f32 / 255.;
        if shown <= 0.04045 { shown / 12.92 } else { ((shown + 0.055) / 1.055).powf(2.4) }
    };
    vec4(part(16), part(8), part(0), 1.)
}

/// Triangles with a normal and an openness (0 in a crease, 1 in the open) at every corner. Metres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub open: Vec<f32>,
    pub indices: Vec<u32>,
}

/// Rounded to what a mesh holds, `k` times as large.
fn narrow(v: Vec3d, k: f64) -> [f32; 3] {
    [(v.x * k) as f32, (v.y * k) as f32, (v.z * k) as f32]
}

/// Twice a triangle's area.
fn doubled_area([a, b, c]: [[f32; 3]; 3]) -> f32 {
    Vec3f::cross(vec(b) - vec(a), vec(c) - vec(a)).length()
}

impl Mesh {
    fn corner(&mut self, p: Vec3d, n: Vec3d, open: f64) -> u32 {
        self.positions.push(narrow(p, 1e-3));
        self.normals.push(narrow(n, 1.));
        self.open.push(open as f32);
        self.positions.len() as u32 - 1
    }

    /// A corner in the open, in m.
    pub fn push(&mut self, at: Vec3f, normal: Vec3f) {
        self.positions.push(xyz(at));
        self.normals.push(xyz(normal));
        self.open.push(1.);
    }

    /// The other side's limb.
    fn mirrored(&self) -> Self {
        let mut out = self.clone();
        for v in out.positions.iter_mut().chain(&mut out.normals) {
            v[1] = -v[1];
        }
        out.indices.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
        out
    }

    #[cfg(test)]
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        self.positions.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(low, high), p| {
            (std::array::from_fn(|i| low[i].min(p[i])), std::array::from_fn(|i| high[i].max(p[i])))
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NamedMesh {
    pub name: String,
    pub role: Role,
    pub mesh: Mesh,
}

/// A mesh at its place on a link.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    /// Its place in the list of meshes.
    pub mesh: usize,
    /// Its link's place in `DuckSnapshot::link_poses`.
    pub pose: usize,
    /// In its link's frame, in metres.
    pub at: Mat4f,
}

pub fn vec([x, y, z]: [f32; 3]) -> Vec3f {
    vec3(x, y, z)
}

pub fn xyz(v: Vec3f) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn v(x: f64, y: f64, z: f64) -> Vec3d {
    Vec3d::new(x, y, z)
}

/// A solid under construction.
struct Form(Box<dyn Sdf3 + Send + Sync>);

impl Sdf3 for Form {
    fn distance(&self, p: Vec3d) -> f64 {
        self.0.distance(p)
    }
}

struct Func<F>(F);

impl<F: Fn(Vec3d) -> f64> Sdf3 for Func<F> {
    fn distance(&self, p: Vec3d) -> f64 {
        (self.0)(p)
    }
}

fn form(sdf: impl Sdf3 + Send + Sync + 'static) -> Form {
    Form(Box::new(sdf))
}

fn func(f: impl Fn(Vec3d) -> f64 + Send + Sync + 'static) -> Form {
    form(Func(f))
}

fn block(low: Vec3d, high: Vec3d, round: f64) -> Form {
    form(SdfRoundedBox::new((low + high) * 0.5, high - low, round))
}

impl Form {
    /// Both, blended over about `k` mm; sharp at 0.
    fn and(self, other: Form, k: f64) -> Form {
        form(SdfSmoothUnion::new(self, other, k))
    }

    fn less(self, other: Form, k: f64) -> Form {
        form(SdfSmoothDifference::new(self, other, k))
    }

    /// The same on the other side of the middle plane as well.
    fn both(self) -> Form {
        func(move |p| self.distance(v(p.x, p.y.abs(), p.z)))
    }

    /// A round groove `wide` and `deep` where `line` is 0: the seam between two printed halves.
    fn seam(self, wide: f64, deep: f64, line: impl Fn(Vec3d) -> f64 + Send + Sync + 'static) -> Form {
        func(move |p| {
            let across = (1. - (2. * line(p) / wide).powi(2)).max(0.);
            self.distance(p) + deep * across * across
        })
    }
}

/// What two distances share, the edge between them rounded.
fn rounded(a: f64, b: f64, round: f64) -> f64 {
    let (a, b) = (a + round, b + round);
    a.max(b).min(0.) + a.max(0.).hypot(b.max(0.)) - round
}

/// A plate across y from `low` to `high`, its edges broken by `round`. `outline` is its shape's distance
/// in x and z.
fn plate(low: f64, high: f64, round: f64, outline: impl Fn(f64, f64) -> f64 + Send + Sync + 'static) -> Form {
    func(move |p| rounded(outline(p.x, p.z), (p.y - (low + high) * 0.5).abs() - (high - low) * 0.5, round))
}

/// A flat link from one axis to the next: round about both, slim between them.
fn arm(a: [f64; 2], b: [f64; 2], ra: f64, rb: f64, waist: f64) -> impl Fn(f64, f64) -> f64 + Send + Sync + Copy {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let square = dx * dx + dz * dz;
    move |x, z| {
        let t = (((x - a[0]) * dx + (z - a[1]) * dz) / square).clamp(0., 1.);
        let s = (t * TAU / 2.).sin();
        (x - a[0] - dx * t).hypot(z - a[1] - dz * t) - (ra + (rb - ra) * t - waist * s * s)
    }
}

/// The distance to a convex shape with rounded corners in a plane: `corners` are the middles of its rounds.
fn rounded_corners<const N: usize>(corners: [[f64; 2]; N], round: f64) -> impl Fn(f64, f64) -> f64 + Send + Sync + Copy {
    move |x, z| {
        let (mut near, mut inside) = (f64::MAX, false);
        for (i, &[ax, az]) in corners.iter().enumerate() {
            let [bx, bz] = corners[(i + 1) % N];
            let (dx, dz, px, pz) = (bx - ax, bz - az, x - ax, z - az);
            let t = ((px * dx + pz * dz) / (dx * dx + dz * dz)).clamp(0., 1.);
            near = near.min((px - dx * t).hypot(pz - dz * t));
            if (az > z) != (bz > z) && x < ax + dx * (z - az) / dz {
                inside = !inside;
            }
        }
        if inside { -near - round } else { near - round }
    }
}

/// An upright rectangle's distance in x and z, its corners rounded.
fn panel(low: [f64; 2], high: [f64; 2], round: f64) -> impl Fn(f64, f64) -> f64 + Send + Sync + Copy {
    move |x, z| {
        let [a, b] = [(x, 0), (z, 1)].map(|(at, i)| (at - (low[i] + high[i]) * 0.5).abs() - (high[i] - low[i]) * 0.5);
        rounded(a, b, round)
    }
}

/// How deep a bolt's hole is, and how wide.
const HOLE: [f64; 2] = [1.3, 2.3];

/// Holes for bolts along y at those places in x and z, in a surface at `face` on either side.
fn holes<const N: usize>(at: [[f64; 2]; N], face: f64) -> Form {
    func(move |p| (at.iter().map(|[x, z]| (p.x - x).hypot(p.z - z)).fold(f64::MAX, f64::min) - HOLE[1]).max(face - HOLE[0] - p.y.abs()))
}

/// One solid to be meshed.
struct Cast {
    name: &'static str,
    role: Role,
    form: Arc<Form>,
    low: Vec3d,
    high: Vec3d,
    cell: f64,
}

/// The field's values are estimates for the ellipsoids and blends in it: this many times the slope of
/// a true distance is allowed for when empty space is skipped.
const SLOPE: f64 = 2.5;
/// Faces that meet at more than this (its cosine) have an edge between them.
const SMOOTH_COS: f64 = 0.82;

impl Cast {
    /// The field's slope, which is the surface's normal where there is one.
    fn slope(&self, p: Vec3d) -> Vec3d {
        // Four corners of a tetrahedron, 0.1 mm away.
        let at = |x: f64, y: f64, z: f64| v(x, y, z) * self.form.distance(p + v(x, y, z) * 0.1);
        (at(1., -1., -1.) + at(-1., -1., 1.) + at(-1., 1., -1.) + at(1., 1., 1.)) * 2.5
    }

    /// Evens out the triangles and puts their corners on the surface: the mesher places them by the
    /// field's values, which are no exact distances here. Edges stay where they are.
    fn settle(&self, points: &mut [Vec3d], triangles: &[[u32; 3]]) {
        let mut around = vec![(v(0., 0., 0.), 0.); points.len()];
        for _ in 0..4 {
            let slopes: Vec<Vec3d> = points.iter().map(|&p| self.slope(p)).collect();
            around.fill((v(0., 0., 0.), 0.));
            for t in triangles {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])].map(|(a, b)| (a as usize, b as usize)) {
                    if slopes[a].normalize().dot(slopes[b].normalize()) > SMOOTH_COS {
                        // Every edge comes by twice, once from either end.
                        around[a] = (around[a].0 + points[b], around[a].1 + 1.);
                    } else {
                        (around[a].1, around[b].1) = (f64::NAN, f64::NAN);
                    }
                }
            }
            for ((p, slope), (sum, count)) in points.iter_mut().zip(&slopes).zip(&around) {
                let normal = slope.normalize();
                if *count > 0. {
                    let to = *sum * (1. / count) - *p;
                    *p = *p + (to - normal * to.dot(normal)) * 0.7;
                }
                let off = self.form.distance(*p) / slope.length().max(0.2);
                *p = *p - normal * off.clamp(-0.5 * self.cell, 0.5 * self.cell);
            }
        }
    }

    fn mesh(&self) -> Mesh {
        let mut solid = mesh_field(self.form.clone(), self.low, self.high, self.cell, Clearance::uniform(SLOPE));
        self.settle(&mut solid.vertices, &solid.triangles);
        let open = |p: Vec3d, n: Vec3d| {
            let blocked = [(1.5, 0.45), (4., 0.35), (9., 0.20)].map(|(far, weight)| weight * (1. - self.form.distance(p + n * far) / far).clamp(0., 1.));
            1. - blocked.iter().sum::<f64>() * 0.9
        };
        let mut mesh = Mesh::default();
        let own: Vec<Vec3d> = solid.vertices.iter().map(|&p| self.slope(p).normalize()).collect();
        // A vertex's index in the mesh while its own normal serves the face; edges get corners of their own.
        let mut shared = vec![u32::MAX; solid.vertices.len()];
        for t in &solid.triangles {
            let [a, b, c] = t.map(|i| solid.vertices[i as usize]);
            let area = (b - a).cross(c - a);
            // Some slivers lose what area they have when their corners are rounded.
            if area.length() < 1e-6 || doubled_area([a, b, c].map(|p| narrow(p, 1e-3))) <= 0. {
                continue;
            }
            let (face, middle) = (area.normalize(), (a + b + c) * (1. / 3.));
            for &i in t {
                let (p, n) = (solid.vertices[i as usize], own[i as usize]);
                let index = if n.dot(face) > SMOOTH_COS {
                    if shared[i as usize] == u32::MAX {
                        shared[i as usize] = mesh.corner(p, n, open(p, n));
                    }
                    shared[i as usize]
                } else {
                    let n = self.slope(p + (middle - p) * 0.6).normalize();
                    mesh.corner(p, n, open(p, n))
                };
                mesh.indices.push(index);
            }
        }
        mesh
    }
}

/// A turned part about z: `profile` is its radius and height from bottom to top, on the outside.
fn lathe(profile: &[[f64; 2]]) -> Mesh {
    const SIDES: usize = 64;
    let mut mesh = Mesh::default();
    let normal = |i: usize| {
        let ([ra, za], [rb, zb]) = (profile[i], profile[i + 1]);
        let length = (rb - ra).hypot(zb - za).max(1e-9);
        [(zb - za) / length, (ra - rb) / length]
    };
    for i in 0..profile.len() - 1 {
        let own = normal(i);
        // Rounds are given as many short steps, which share their normals.
        let at_end = |other: Option<usize>| match other.map(normal) {
            Some(n) if n[0] * own[0] + n[1] * own[1] > 0.9 => [n[0] + own[0], n[1] + own[1]],
            _ => own,
        };
        let ends = [(profile[i], at_end(i.checked_sub(1))), (profile[i + 1], at_end((i + 2 < profile.len()).then_some(i + 1)))];
        let first = mesh.positions.len() as u32;
        for side in 0..=SIDES {
            let (s, c) = (TAU * side as f64 / SIDES as f64).sin_cos();
            for ([r, z], [nr, nz]) in ends {
                mesh.corner(v(r * c, r * s, z), v(nr * c, nr * s, nz).normalize(), 1.);
            }
        }
        for side in 0..SIDES as u32 {
            let [a, b, c, d] = [0, 1, 2, 3].map(|k| first + side * 2 + k);
            // No triangles without an area at the axis.
            if profile[i][0] > 0. {
                mesh.indices.extend([a, c, b]);
            }
            if profile[i + 1][0] > 0. {
                mesh.indices.extend([b, c, d]);
            }
        }
    }
    mesh
}

/// The camera's place in the head's frame, mm: `scene::STOCK_EYE_M`.
const EYE: [f64; 3] = [57., 0., 12.];
/// The lamp in the face and the red light in the range sensor's window, in the head's frame, mm.
pub const LAMP: [f64; 3] = [56.4, -19., 5.];
pub const RECORDING: [f64; 3] = [54.2, 21.8, 6.4];
/// The hood's ends along x, and where it stands on the beak's slab.
const HOOD: [f64; 2] = [-20., 62.5];
const CHIN: f64 = -8.;
/// The face and the hood's rim lean back by this much for each mm up.
const LEAN: f64 = 0.10;
/// The beak's hinge in the head's frame, in x and z, and its bolts.
const HINGE: [f64; 2] = [16., 3.2];
const HINGE_BOLTS: [[f64; 2]; 3] = [HINGE, [11.6, 9.4], [20.4, 9.4]];
/// The outside of the hinge's tabs.
const TAB: f64 = 41.2;
/// The thigh's plate: its outside, and its bolts at the hip and the knee.
const FAIRING: f64 = 21.;
const FAIRING_BOLTS: [[f64; 2]; 2] = [[0., 0.], [-35.77, -22.]];
/// The outside of a shoe's ankle, and its bolts.
const CUFF: f64 = 17.6;
const CUFF_BOLTS: [[f64; 2]; 3] = [[0., 2.], [-8.5, -8.], [8., -8.]];
/// Bolts in the body's sides, and that side.
const BODY_BOLTS: [[f64; 2]; 4] = [[36., 11.], [-31., 13.], [-31., 31.], [5., 31.]];
const BODY_SIDE: f64 = 30.;
/// How far the hip is turned as the robot stands, rad.
const STANDING_HIP: f64 = -0.45;
/// Half of a servo's depth along its axis.
const DEEP: f64 = 11.;

/// A mesh's place: its middle in mm, where its z points, and its y as nearly as that allows.
fn place(middle: Vec3d, z: Vec3d, y: Vec3d) -> Mat4f {
    let z = z.normalize();
    let x = y.cross(z).normalize();
    let y = z.cross(x);
    let column = |v: Vec3d| [v.x as f32, v.y as f32, v.z as f32];
    let ([a, b, c], [d, e, f], [g, h, i], [p, q, r]) = (column(x), column(y), column(z), column(middle * 1e-3));
    Mat4f { v: [a, b, c, 0., d, e, f, 0., g, h, i, 0., p, q, r, 1.] }
}

/// Half the head's width there.
fn head_half(x: f64) -> f64 {
    40. - 4. * ((HOOD[1] - x) / (HOOD[1] - HOOD[0])).clamp(0., 1.)
}

/// The hood across x, `inset` mm inside its surface: upright sides and a broad arch, lower towards the back.
fn arch(p: Vec3d, inset: f64) -> f64 {
    const ROUND: f64 = 25.;
    let back = ((HOOD[1] - p.x) / (HOOD[1] - HOOD[0])).clamp(0., 1.);
    let top = 35.5 - 15. * back.powf(1.4);
    rounded(p.y.abs() - head_half(p.x), p.z - top, ROUND) + inset
}

/// How far a point is before the leaning plane that crosses the camera's height at `x`.
fn before(p: Vec3d, x: f64) -> f64 {
    p.x - x + (p.z - EYE[2]) * LEAN
}

/// The whole flat slab under the hood.
fn slab(p: Vec3d) -> f64 {
    let sides = rounded(p.y.abs() - head_half(p.x) + 0.3, HOOD[0] - p.x, 11.);
    rounded(rounded(sides, p.x - 66.5, 4.), (p.z - CHIN + 5.2).abs() - 5.2, 1.5)
}

/// The slab's part that opens: all before the hinge but the middle, where the neck comes in. It ends
/// behind the hinge on a circle about it, so it turns past the rest. `ahead` is `p.x` for the part itself,
/// and [`comes_from`] for all that it passes through.
fn opens(p: Vec3d, ahead: f64) -> f64 {
    let round_hinge = (HINGE[0] - p.x).min((p.x - HINGE[0]).hypot(p.z - HINGE[1]) - 23.);
    let neck = rounded(p.y.abs() - 21.5, ahead - 33., 5.);
    round_hinge.max(-neck)
}

/// The furthest ahead that the opening part's points which pass through `p` come from: it is turned back
/// all the way, or until it is at the slab's top.
fn comes_from(p: Vec3d, (s, c): (f64, f64)) -> f64 {
    let (x, z, top) = (p.x - HINGE[0], p.z - HINGE[1], CHIN - HINGE[1]);
    HINGE[0] + if z * c + x * s < top { x * c - z * s } else { (x * x + z * z - top * top).max(0.).sqrt().max(x) }
}

/// The dark slot for the range sensor beside the camera: a pill that slants down and outwards.
fn pill(p: Vec3d, radius: f64) -> f64 {
    arm([16.4, 11.], [22.2, 6.2], radius, radius, 0.)(p.y, p.z)
}

/// A shoe from above, `grow` mm wider.
fn footprint(p: Vec3d, grow: f64) -> f64 {
    let toe = rounded(p.y.abs() - 19., p.x - 41., 13.);
    rounded(toe, -30. - p.x, 9.) - grow
}

/// All solids but the turned ones. The lathe's are in [`turned`].
fn casts() -> Vec<Cast> {
    let mut out = Vec::new();
    let mut cast = |name, role, low: [f64; 3], high: [f64; 3], cell, form| {
        out.push(Cast { name, role, form: Arc::new(form), low: v(low[0], low[1], low[2]), high: v(high[0], high[1], high[2]), cell });
    };

    // The body: a rounded box over the hips, with a low step before the neck, whose servo stands bare.
    let step = |x: f64, z: f64| {
        let (a, b) = (panel([-41., 3.5], [14., 41.], 9.)(x, z), panel([-41., 3.5], [45., 18.5], 6.)(x, z));
        let blend = (0.5 + 0.5 * (b - a) / 4.).clamp(0., 1.);
        b + (a - b) * blend - 4. * blend * (1. - blend)
    };
    let torso = func(move |p| rounded(step(p.x, p.z), p.y.abs() - BODY_SIDE, 8.))
        .less(holes(BODY_BOLTS, BODY_SIDE), 0.)
        // Round pockets in its sides.
        .less(func(|p| ((p.x + 13.).hypot(p.z - 22.) - 9.5).max(BODY_SIDE - 1.2 - p.y.abs())), 0.6)
        .less(block(v(-60., -5.6, 14.4), v(-39., 5.6, 19.6), 2.), 0.6)
        .less(func(|p| (p.y.hypot(p.z - 26.) - 2.2).max(p.x + 39.5)), 0.);
    cast("torso", Role::Shell, [-43., -32., 1.], [47., 32., 43.], 0.7, torso);
    let chassis = block(v(-27., -25., -8.), v(37., 25., 12.), 2.5)
        .seam(1.8, 0.8, |p| p.z + 2.)
        .less(func(|p| ((p.x / 8. - (p.x / 8.).round()).abs() * 8. - 1.2).max(23.8 - p.y.abs()).max((p.z + 4.5).abs() - 1.6)), 0.);
    cast("chassis", Role::Servo, [-28., -26., -9.], [38., 26., 13.], 0.9, chassis);
    cast("charge_port", Role::Visor, [-41., -6., 13.], [-33., 6., 21.], 0.4, block(v(-40., -4.6, 15.4), v(-34., 4.6, 18.6), 1.5).less(block(v(-43., -3.6, 16.2), v(-38., 3.6, 17.8), 0.7), 0.));

    // The hip's bracket hangs the roll servo under the yaw axis.
    let hanger = block(v(-9., -11.5, -3.6), v(15.4, 11.5, -0.6), 1.2).and(block(v(-11.6, -9., -23.), v(-8.4, 9., -0.6), 1.2), 2.5);
    cast("left_hip_hanger", Role::Accent, [-13., -13., -26.], [17., 13., 1.], 0.9, hanger);
    // From the roll horn round the corner into the side of the hip's servo.
    let corner = func(|p| {
        let (x, y) = ((p.x - 1.7).abs() - 1.7, (p.y - 11.).abs() - 21.);
        let z = p.z.hypot(p.y.min(0.)) - (9.4 - 0.13 * p.y.max(0.));
        rounded(rounded(y, z, 1.4), x, 1.4)
    });
    let corner = corner.and(block(v(-10.5, 16., -4.6), v(3.2, 30.6, 4.6), 1.6), 3.)
        .less(func(|p| ((p.y - 22.).hypot(p.z) - 2.).max(2.2 - p.x)), 0.);
    cast("left_hip_corner", Role::Accent, [-13., -13., -12.], [5., 34., 12.], 0.7, corner);

    // The thigh: a bracket on its inside from the hip to the knee, and outside the plate that everyone
    // knows this robot by. Its corners are given as it stands, about the hip.
    let (hip, knee) = (FAIRING_BOLTS[0], FAIRING_BOLTS[1]);
    cast("left_thigh", Role::Accent, [-49., -16., -35.], [13., -10., 13.], 0.8, plate(-14.4, -11.3, 1., arm(hip, knee, 10., 9.5, 2.5)));
    let (s, c) = STANDING_HIP.sin_cos();
    let outline = rounded_corners([[2., 1.5], [-33., -1.], [-34., -7.], [-27.5, -36.5], [-19.5, -37.5]].map(|[x, z]| [x * c - z * s, z * c + x * s]), 8.2);
    let boss = |p: Vec3d| rounded((p.x + 19.7).hypot(p.z + 12.1) - 4.5, (p.y - 13.).abs() - 4., 0.5);
    let fairing = plate(15.6, FAIRING, 1.8, outline).and(func(boss), 0.).less(holes(FAIRING_BOLTS, FAIRING), 0.);
    cast("left_fairing", Role::Shell, [-54., 8., -36.], [13., 22.5, 26.], 0.6, fairing);
    // The shin: a flat strip beside the knee and a bridge over the ankle's servo.
    let strip = plate(11.6, 14.6, 1., arm([0., 0.], [0., -28.], 9.5, 9.5, 1.))
        .and(block(v(-9.5, 11.6, -17.2), v(9.5, 37., -14.2), 1.), 1.5);
    cast("left_shin", Role::Accent, [-11., 10., -39.], [11., 42., 11.], 0.75, strip);

    // The shoes stand on thick soles, whose lower side is the robot's. A shoe's cuff holds the ankle.
    let cuff = plate(11.8, CUFF, 1.4, rounded_corners([[-2.5, 1.5], [2.5, 1.5], [13., -13.], [-19., -13.]], 8.)).both();
    let upper = func(|p| {
        let top = if p.x > 0. { -3. - 4. * (p.x / 41.).clamp(0., 1.).powi(2) } else { -3. };
        rounded(footprint(p, 0.), (p.z - top).max(-18. - p.z), 4.)
    });
    let ankle = func(|p| rounded(p.x.hypot(p.z) - 14.4, p.y.abs() - 11.8, 0.6));
    let shoe = upper.and(cuff, 2.5).less(ankle, 0.6).less(holes(CUFF_BOLTS, CUFF), 0.);
    let shoe = func(move |p| shoe.distance(p).max(-14.8 - p.z));
    cast("left_foot", Role::Beak, [-32., -21., -18.], [43., 21., 12.], 0.65, shoe);
    let sole = func(|p| rounded(footprint(p, 1.4), (p.z + 18.2).abs() - 3.8, 2.)).seam(1.4, 0.5, |p| p.z + 16.4);
    // Three grooves across it.
    let sole = func(move |p| sole.distance(p).max(1.1 - [-10., 6., 22.].map(|x| (p.x - x).hypot(p.z + 22.)).into_iter().fold(f64::MAX, f64::min)));
    cast("left_sole", Role::Gold, [-33., -22., -23.], [44., 22., -13.], 0.7, sole);

    // The neck: bare servos, two black cheeks and a ribbed block between them.
    let cheeks = |a: f64, b: f64| plate(a - 14.5, b - 14.5, 1., arm([0., 0.], [0., 50.02], 10., 10., 2.5));
    cast("neck_cheeks", Role::Servo, [-12., -31., -12.], [12., 2., 63.], 0.7, cheeks(11.3, 14.2).and(cheeks(-14.2, -11.3), 0.));
    let spine = block(v(-9.6, -25.4, 10.), v(9.6, -3.6, 25.), 1.2)
        .less(func(|p| ((p.z / 3.6 - (p.z / 3.6).round()).abs() * 3.6 - 0.8).max(8.6 - p.x.abs()).max((p.z - 18.).abs() - 5.)), 0.);
    cast("neck_spine", Role::Servo, [-11., -27., 9.], [11., -2., 26.], 0.5, spine);
    // The servos' leads hang in a loop behind it.
    let leads = func(|p| {
        (0..3).map(|i| {
            let (y, out) = (-18.5 + 4. * f64::from(i), 12. + 2.6 * f64::from(i));
            let at = |k: i32| { let (s, c) = (f64::from(k) * TAU / 32.).sin_cos(); v(-8. - out * s, y, 37. - 19. * c) };
            (0..16).map(|k| {
                let (a, b) = (at(k), at(k + 1));
                let (along, d) = (b - a, p - a);
                (d - along * (d.dot(along) / along.dot(along)).clamp(0., 1.)).length()
            }).fold(f64::MAX, f64::min)
        }).fold(f64::MAX, f64::min) - 1.1
    });
    cast("neck_leads", Role::Rubber, [-28., -21., 16.], [-6., -8., 58.], 0.5, leads);
    let yoke = |a: f64, b: f64| plate(a - 14.5, b - 14.5, 1., arm([0., 0.], [0., 12.], 9., 9., 0.));
    let yoke = yoke(14.6, 17.4).and(yoke(-17.4, -14.6), 0.).and(block(v(-9., -31.9, 12.6), v(9., 2.9, 16.4), 1.2), 2.);
    let yoke = func(move |p| rounded(yoke.distance(p), p.z - 16.2, 0.8));
    cast("head_yoke", Role::Accent, [-11., -34., -11.], [11., 5., 18.], 0.7, yoke);

    // The head: a hood like an old camera's over a flat face, on a slab that is the beak.
    let hood = func(|p| rounded(rounded(rounded(arch(p, 0.), HOOD[0] - p.x, 11.), before(p, HOOD[1]), 1.2), CHIN - p.z, 0.7))
        .less(func(|p| arch(p, 3.4).max(-before(p, 52.))), 0.8)
        .less(block(v(-40., -5.6, -2.), v(HOOD[0] + 1.8, 5.6, 3.2), 1.6), 0.4);
    cast("head", Role::Shell, [-22., -42., -9.], [68., 42., 38.], 0.7, hood);
    cast("head_port", Role::Visor, [-20., -6., -3.], [-12., 6., 5.], 0.4, block(v(-19., -4.6, -1.), v(-13., 4.6, 2.2), 1.5).less(block(v(-22., -3.6, -0.2), v(-17., 3.6, 1.4), 0.7), 0.));
    let face = func(|p| rounded(arch(p, 3.6), before(p, 56.), 0.5).max(-before(p, 51.)).max(CHIN + 0.1 - p.z))
        .less(func(|p| pill(p, 3.2).max(-before(p, 53.))), 0.4);
    cast("face", Role::Face, [48., -38., -9.], [59., 38., 34.], 0.7, face);
    let [x, _, z] = crate::daemon::tof::STOCK_SENSOR_M.map(|m| m * 1e3);
    cast("range_window", Role::Glass, [51., 11., 1.], [57., 27., 16.], 0.45, func(move |p| pill(p, 3.4).max(p.x - x + (p.z - z) * LEAN).max(52. - p.x)));

    // The beak: the slab with a tab on either side for the hinge. What is about the neck stays put.
    let tabs = plate(33., TAB, 1.2, rounded_corners([[13., 7.5], [19., 7.5], [21., -12.], [11., -12.]], 5.5)).both();
    // Behind the hinge it is slimmer, as it goes up into the hood there, which narrows.
    let slim = |p: Vec3d| p.y.abs() - head_half(p.x) + 1.8 * ((22. - p.x) / 4.).clamp(0., 1.);
    let jaw = func(move |p| rounded(slab(p).max(slim(p)), opens(p, p.x), 0.8))
        .less(block(v(37., -32., CHIN - 2.4), v(61., 32., 10.), 2.), 0.6)
        .and(tabs, 0.8)
        .less(holes(HINGE_BOLTS, TAB), 0.);
    cast("beak_lower", Role::Beak, [-9., -43., -20.], [70., 43., 15.], 0.7, jaw);
    let widest = alpha::body().beak.max_rad.sin_cos();
    cast("beak_base", Role::Beak, [-22., -42., -20.], [36., 42., -7.], 0.8, func(move |p| rounded(slab(p), 0.4 - opens(p, comes_from(p, widest)), 0.8)));

    // An XL330, about: 20 x 34 x 26 mm, its horn towards z and the axis near its end.
    let housing = block(v(-10., -24.5, -DEEP), v(10., 9.5, DEEP), 1.4)
        .seam(1.6, 0.6, |p| p.z - 3.6)
        .seam(1.6, 0.6, |p| p.z + 6.8)
        .less(func(|p| ((p.x.abs() - 10.4).abs() - 1.1).max(((p.y + 12.) / 4. - ((p.y + 12.) / 4.).round()).abs() * 4. - 1.).max((p.y + 12.).abs() - 9.).max((p.z + 1.6).abs() - 3.2)), 0.8)
        .less(func(|p| (((p.x.abs() - 7.4).hypot(p.y + 21.8) - 1.5).min((p.x.abs() - 7.4).hypot(p.y - 6.8) - 1.5)).max(DEEP - 1.4 - p.z.abs())), 0.);
    cast("servo", Role::Servo, [-11., -26., -12.], [11., 11., 12.], 0.5, housing);
    // From the servo's face: a disc with six bolts round a seventh.
    let horn = func(|p| {
        let r = p.x.hypot(p.y);
        let step = TAU / 6.;
        let turn = p.y.atan2(p.x);
        let turn = turn - (turn / step).round() * step;
        let bolt = (r * turn.cos() - 5.9).hypot(r * turn.sin()) - 1.15;
        rounded(r - 8.8, (p.z - 2.1).abs() - 2.1, 0.5).max(-bolt.max(3.1 - p.z)).max(-(r - 2.6).max(3.3 - p.z))
    });
    cast("horn", Role::Metal, [-10., -10., -1.], [10., 10., 5.], 0.4, horn);
    out
}

/// The turned parts, their axis z.
fn turned() -> Vec<NamedMesh> {
    let dome = |r: f64, bottom: f64, tall: f64| (0..10).map(move |i| (i as f64 * TAU / 40.).sin_cos()).map(move |(s, c)| [r * c, bottom + tall * s]).chain([[0., bottom + tall]]);
    let with = |start: &[[f64; 2]], round: &mut dyn Iterator<Item = [f64; 2]>| start.iter().copied().chain(round).collect::<Vec<_>>();
    let part = |name: &str, role, profile: &[[f64; 2]]| NamedMesh { name: String::from(name), role, mesh: lathe(profile) };
    vec![
        // Round the camera, its middle at the eye: a thick ring, the barrel in it and the lens.
        part("eye_ring", Role::Gold, &[[13.8, -4.], [13.8, 3.6], [13.4, 4.6], [12.4, 5.2], [8.8, 5.2], [8.2, 4.9], [6.4, 1.8], [6.4, -2.]]),
        part("barrel", Role::Visor, &[[6.5, -2.], [6.5, 2.2], [6., 2.5], [5.4, 2.5], [4.6, 0.4]]),
        part("lens", Role::Glass, &with(&[], &mut dome(5., -0.8, 2.6))),
        part("lamp_rim", Role::Visor, &[[2.6, -2.], [2.6, 0.2], [2.2, 0.4], [1.8, 0.2], [0., 0.]]),
        // A bolt's black head, from the bottom of its hole.
        part("bolt", Role::Rubber, &[[2., -0.4], [2., 0.4], [1.7, 0.7], [1., 0.7], [0.9, 0.1], [0., 0.1]]),
        part("status_light", Role::Gold, &with(&[[1.6, -1.]], &mut dome(1.6, 0., 0.8))),
        part("collar", Role::Servo, &[[12.5, -1.5], [13.5, -0.5], [13.5, 6.], [0., 6.]]),
    ]
}

/// All meshes, the right limbs' too. `run` spreads the work.
pub fn sculpt(run: impl Fn(usize, &(dyn Fn(usize) + Sync))) -> Vec<NamedMesh> {
    finish(&casts(), run)
}

fn finish(casts: &[Cast], run: impl Fn(usize, &(dyn Fn(usize) + Sync))) -> Vec<NamedMesh> {
    let done: Vec<Mutex<Mesh>> = casts.iter().map(|_| Mutex::default()).collect();
    run(casts.len(), &|i| {
        let mesh = casts[i].mesh();
        *done[i].lock().unwrap() = mesh;
    });
    let mut meshes: Vec<_> = casts.iter().zip(done).map(|(cast, mesh)| NamedMesh { name: cast.name.into(), role: cast.role, mesh: mesh.into_inner().unwrap() }).collect();
    let mirrored: Vec<_> = meshes.iter().filter_map(|part| Some(NamedMesh { name: right_name(&part.name)?.into(), role: part.role, mesh: part.mesh.mirrored() })).collect();
    meshes.extend(mirrored);
    meshes.extend(turned());
    meshes
}

/// A tag's pad on the floor: a low disc with a raised rim and a coil's rings.
pub fn tag_pad(radius_mm: f64) -> Mesh {
    let r = |share: f64| radius_mm * share;
    lathe(&[[r(1.), 0.], [r(1.), 1.6], [r(0.985), 2.2], [r(0.94), 2.2], [r(0.92), 1.5], [r(0.70), 1.5], [r(0.69), 2.], [r(0.64), 2.], [r(0.63), 1.5],
        [r(0.50), 1.5], [r(0.49), 2.], [r(0.44), 2.], [r(0.43), 1.5], [r(0.16), 1.5], [r(0.15), 2.2], [0., 2.2]])
}

/// The ball: a sphere with a groove about its middle, which shows it rolling.
pub fn play_ball(radius_mm: f64) -> Mesh {
    lathe(&(-24..=24).map(|i: i32| {
        let ((s, c), r) = ((f64::from(i) * TAU / 96.).sin_cos(), if i.abs() < 2 { radius_mm * 0.96 } else { radius_mm });
        [if i.abs() == 24 { 0. } else { r * c }, r * s]
    }).collect::<Vec<_>>())
}

/// The right limb's name for a left one's part.
fn right_name(left: &str) -> Option<&'static str> {
    Some(match left {
        "left_hip_hanger" => "right_hip_hanger",
        "left_hip_corner" => "right_hip_corner",
        "left_thigh" => "right_thigh",
        "left_fairing" => "right_fairing",
        "left_shin" => "right_shin",
        "left_foot" => "right_foot",
        "left_sole" => "right_sole",
        _ => return None,
    })
}

/// Where on the links everything goes, given the meshes' names; `None` if one is missing.
pub fn places(names: &[&str]) -> Option<Vec<Placed>> {
    let (mut placed, mut whole) = (Vec::new(), true);
    let mut put = |name: &str, pose: usize, at: Mat4f| match names.iter().position(|&own| own == name) {
        Some(mesh) => placed.push(Placed { mesh, pose, at }),
        None => whole = false,
    };
    let (x, y, z, still) = (v(1., 0., 0.), v(0., 1., 0.), v(0., 0., 1.), Mat4f::identity());
    let pose = |joint: Joint| joint as usize + 1;
    let head = pose(Joint::HeadRoll);
    let still_ones = [
        ("torso", 0), ("chassis", 0), ("charge_port", 0),
        ("neck_cheeks", pose(Joint::NeckPitch)), ("neck_spine", pose(Joint::NeckPitch)), ("neck_leads", pose(Joint::NeckPitch)), ("head_yoke", pose(Joint::HeadPitch)),
        ("head", head), ("head_port", head), ("face", head), ("range_window", head), ("beak_base", head), ("beak_lower", BEAK_LINK),
    ];
    still_ones.into_iter().for_each(|(name, pose)| put(name, pose, still));

    let body = alpha::body();
    let next = |joint: Joint| { let [x, y, z] = body.joints[joint as usize + 1].origin_m; v(x, y, z) * 1e3 };
    for (first, side) in [(Joint::LeftHipYaw, 1.), (Joint::RightHipYaw, -1.)] {
        let [yaw, roll, pitch, knee, ankle] = std::array::from_fn(|i| Joint::ALL[first as usize + i]);
        for (left, joint) in [("left_hip_hanger", yaw), ("left_hip_corner", roll), ("left_thigh", pitch), ("left_fairing", pitch), ("left_shin", knee), ("left_foot", ankle), ("left_sole", ankle)] {
            put(if side > 0. { left } else { right_name(left).unwrap_or(left) }, pose(joint), still);
        }
        let out = y * side;
        // The yaw horn under the chassis; the roll servo, its horn to the front.
        put("horn", pose(yaw), place(v(0., 0., 2.4), z * -1., x));
        put("servo", pose(yaw), place(next(yaw) - x * (DEEP + 3.5), x, z * -1.));
        put("horn", pose(roll), place(v(-4.2, 0., 0.), x, z));
        put("horn", pose(roll), place(v(1.6, 0., 0.), x, z));
        // The hip's servo stands beside the body, the knee's lies along the thigh and the ankle's stands in
        // the shin.
        put("servo", pose(roll), place(next(roll), out, z * -1.));
        put("servo", pose(pitch), place(next(pitch), out, next(pitch)));
        put("servo", pose(knee), place(next(knee), out, z * -1.));
        // The horns, and their idlers on the inside.
        put("horn", pose(pitch), place(out * 11.4, out, z));
        put("horn", pose(pitch), place(out * -11.4, out * -1., z));
        put("horn", pose(pitch), place(next(pitch) - out * 11.4, out * -1., z));
        put("horn", pose(knee), place(out * 11.2, out, z));
        put("horn", pose(ankle), place(out * 11.2, out, z));
        put("horn", pose(ankle), place(out * -11.2, out * -1., z));
        for [at_x, at_z] in FAIRING_BOLTS {
            put("bolt", pose(pitch), place(v(at_x, (FAIRING - HOLE[0]) * side, at_z), out, z));
        }
        for [at_x, at_z] in CUFF_BOLTS {
            [out, out * -1.].into_iter().for_each(|to| put("bolt", pose(ankle), place(v(at_x, 0., at_z) + to * (CUFF - HOLE[0]), to, z)));
        }
        for [at_x, at_z] in HINGE_BOLTS {
            put("bolt", BEAK_LINK, place(v(at_x, (TAB - HOLE[0]) * side, at_z), out, z));
        }
        for [at_x, at_z] in BODY_BOLTS {
            put("bolt", 0, place(v(at_x, (BODY_SIDE - HOLE[0]) * side, at_z), out, z));
        }
        put("horn", 0, place(v(-13., (BODY_SIDE - 3.4) * side, 22.), out, z));
    }
    let middle = v(0., body.joints[Joint::NeckPitch as usize].origin_m[1] * -1e3, 0.);
    let [neck_x, neck_y, neck_z] = body.joints[Joint::NeckPitch as usize].origin_m;
    put("servo", 0, place(v(neck_x, neck_y, neck_z) * 1e3 + middle, y, z));
    put("servo", pose(Joint::NeckPitch), place(next(Joint::NeckPitch) + middle, y, z));
    for side in [1., -1.] {
        let out = y * side;
        put("horn", pose(Joint::NeckPitch), place(middle + out * 13., out, z));
        put("horn", pose(Joint::HeadPitch), place(middle + out * 15., out, z));
    }
    put("collar", pose(Joint::HeadYaw), still);
    let (eye, ahead) = (v(EYE[0], EYE[1], EYE[2]), v(1., 0., LEAN));
    ["eye_ring", "barrel", "lens"].into_iter().for_each(|name| put(name, head, place(eye, ahead, z)));
    put("lamp_rim", head, place(v(LAMP[0], LAMP[1], LAMP[2]), ahead, z));
    put("status_light", 0, place(v(-39.6, 0., 26.), x * -1., z));
    whole.then_some(placed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::tof::{direction, HEAD_LINK};
    use crate::link::TOF_ZONES;
    use std::sync::OnceLock;

    struct Sculpture {
        meshes: Vec<NamedMesh>,
        placed: Vec<Placed>,
    }

    /// Coarse meshes, made once: their places and sides are the fine ones'.
    fn coarse() -> &'static Sculpture {
        static MADE: OnceLock<Sculpture> = OnceLock::new();
        MADE.get_or_init(|| {
            let mut casts = casts();
            casts.iter_mut().for_each(|cast| cast.cell *= 2.);
            let meshes = finish(&casts, |count, work| std::thread::scope(|scope| (0..count).for_each(|i| { scope.spawn(move || work(i)); })));
            let names: Vec<_> = meshes.iter().map(|part| part.name.as_str()).collect();
            let placed = places(&names).unwrap();
            Sculpture { meshes, placed }
        })
    }

    fn volume_mm3(mesh: &Mesh) -> f64 {
        mesh.indices.as_chunks::<3>().0.iter().map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize].map(f64::from));
            v(a[0], a[1], a[2]).dot(v(b[0], b[1], b[2]).cross(v(c[0], c[1], c[2]))) / 6. * 1e9
        }).sum()
    }

    #[test]
    fn every_mesh_is_whole_and_faces_outwards() {
        for NamedMesh { name, mesh, .. } in &coarse().meshes {
            assert!(mesh.indices.len() > 100, "{name} is nearly empty");
            let (mut whole, mut turned) = (0., 0.);
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| vec(mesh.positions[i as usize]));
                let face = Vec3f::cross(b - a, c - a);
                for &i in t {
                    let n = vec(mesh.normals[i as usize]);
                    assert!((n.length() - 1.).abs() < 1e-3, "{name}: {n:?}");
                    whole += f64::from(face.length());
                    turned += f64::from(face.length()) * f64::from(u8::from(n.dot(face) < 0.));
                }
            }
            // At this coarseness small edges fold; a wall or a side that faces inwards is far more.
            assert!(turned < 0.04 * whole, "{name}: {turned} of {whole}");
            assert!(mesh.open.iter().all(|open| (0. ..=1.).contains(open)), "{name}");
        }
        for (name, least) in [("torso", 120e3), ("head", 90e3), ("left_foot", 10e3), ("right_foot", 10e3), ("servo", 13e3)] {
            let part = coarse().meshes.iter().find(|part| part.name == name).unwrap();
            assert!(volume_mm3(&part.mesh) > least, "{name}: {} mm^3", volume_mm3(&part.mesh));
        }
    }

    #[test]
    fn every_triangle_has_an_area() {
        let things = [("pad", &tag_pad(40.)), ("ball", &play_ball(30.))];
        for (name, mesh) in coarse().meshes.iter().map(|part| (part.name.as_str(), &part.mesh)).chain(things) {
            assert!(mesh.positions.iter().chain(&mesh.normals).flatten().all(|x| x.is_finite()), "{name}");
            let flat = mesh.indices.as_chunks::<3>().0.iter().filter(|t| doubled_area(t.map(|i| mesh.positions[i as usize])) <= 0.).count();
            assert_eq!(flat, 0, "{name}");
        }
    }

    #[test]
    fn it_stands_on_the_robots_soles_and_stays_near_its_hull() {
        let body = alpha::body();
        for (pose, reach) in [(0, 32.), (5, 13.), (10, 13.), (14, 17.), (BEAK_LINK, 23.)] {
            let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
            for placed in coarse().placed.iter().filter(|placed| placed.pose == pose) {
                for p in &coarse().meshes[placed.mesh].mesh.positions {
                    let p = placed.at.transform_vec4(vec4(p[0], p[1], p[2], 1.));
                    for (i, p) in [p.x, p.y, p.z].into_iter().enumerate() {
                        (low[i], high[i]) = (low[i].min(p * 1e3), high[i].max(p * 1e3));
                    }
                }
            }
            let hull = body.parts.iter().filter(|part| part.pose == pose || pose >= 14 && part.pose >= 14).map(|part| part.mesh.bounds())
                .reduce(|(a, b), (c, d)| (std::array::from_fn(|i| a[i].min(c[i])), std::array::from_fn(|i| b[i].max(d[i])))).unwrap();
            if matches!(pose, 5 | 10) {
                // Neither over the floor nor in it.
                assert!((low[2] - hull.0[2]).abs() < 0.15, "sole at {}", low[2]);
                high[2] = hull.1[2];
            }
            for i in 0..3 {
                assert!(low[i] > hull.0[i] - reach && high[i] < hull.1[i] + reach, "link {pose}: {low:?} to {high:?} about {hull:?}");
            }
        }
    }

    #[test]
    fn both_sides_are_alike_and_every_link_is_dressed() {
        let sculpture = coarse();
        for part in sculpture.meshes.iter() {
            let Some(right) = right_name(&part.name) else { continue };
            let right = &sculpture.meshes.iter().find(|other| other.name == right).unwrap().mesh;
            assert!((volume_mm3(&part.mesh) - volume_mm3(right)).abs() < 1., "{}", part.name);
            let ((a, b), (c, d)) = (part.mesh.bounds(), right.bounds());
            assert_eq!((a[1], b[1]), (-d[1], -c[1]));
        }
        for pose in 0..=BEAK_LINK {
            assert!(sculpture.placed.iter().any(|placed| placed.pose == pose), "link {pose} is bare");
        }
        // A place turns and moves, and does not mirror: that would turn a mesh inside out.
        for placed in &sculpture.placed {
            let axis = |i: usize| vec3(placed.at.v[i], placed.at.v[i + 1], placed.at.v[i + 2]);
            let turned = Vec3f::cross(axis(0), axis(4));
            assert!((turned.dot(axis(8)) - 1.).abs() < 1e-4, "{placed:?}");
        }
    }

    /// The servos and brackets turn about the joints that the policies know, wherever those are.
    #[test]
    fn horns_sit_on_the_joints_axes() {
        let (sculpture, body) = (coarse(), alpha::body());
        let horn = sculpture.meshes.iter().position(|part| part.name == "horn").unwrap();
        for joint in Joint::ALL.into_iter().filter(|joint| !matches!(joint, Joint::HeadYaw | Joint::HeadRoll)) {
            let axis = body.joints[joint as usize].axis;
            let axis = vec3(axis[0] as f32, axis[1] as f32, axis[2] as f32);
            let on_it = sculpture.placed.iter().filter(|placed| placed.mesh == horn && placed.pose == joint as usize + 1).filter(|placed| {
                let (at, along) = (vec3(placed.at.v[12], placed.at.v[13], placed.at.v[14]), vec3(placed.at.v[8], placed.at.v[9], placed.at.v[10]));
                along.dot(axis).abs() > 0.9999 && Vec3f::cross(at, axis).length() < 1e-5
            });
            assert!(on_it.count() > 0, "{joint:?} has no horn on its axis");
        }
    }

    /// What a joint moves stays in touch with what holds it.
    #[test]
    fn jaw_and_hips_hold_together_in_every_pose() {
        let (casts, sculpture, body) = (casts(), coarse(), alpha::body());
        let solid = |name: &str| casts.iter().find(|cast| cast.name == name).unwrap();
        let (head, hinge) = (solid("head"), body.beak);
        assert!((hinge.origin_m[0] * 1e3 - HINGE[0]).hypot(hinge.origin_m[2] * 1e3 - HINGE[1]) < 1e-6);
        // The tabs reach into the hood where they turn, so they hold it in every pose.
        for side in [1., -1.] {
            let at = v(HINGE[0], 35. * side, HINGE[1]);
            assert!(head.form.distance(at) < -1. && solid("beak_lower").form.distance(at) < -1., "a tab is off the hood");
        }
        // Whatever of the beak goes up behind the hinge goes into the hood, and none of it into the slab's fixed part.
        let points = |name: &str| sculpture.meshes.iter().find(|part| part.name == name).unwrap().mesh.positions.iter().map(|p| v(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])) * 1e3);
        let (jaw, base) = (solid("beak_lower"), solid("beak_base"));
        for i in 0..=20 {
            let (s, c) = (hinge.max_rad * f64::from(i) / 20.).sin_cos();
            for p in points("beak_lower") {
                let on_tab = p.y.abs() > 33. && (5. ..27.).contains(&p.x);
                let d = v(p.x - HINGE[0], 0., p.z - HINGE[1]);
                let p = v(HINGE[0] + d.x * c + d.z * s, p.y, HINGE[1] + d.z * c - d.x * s);
                assert!(p.z < CHIN + 0.1 || on_tab || head.form.distance(p) < 0.3, "step {i}: the beak shows at {p:?}");
                assert!(base.form.distance(p) > 0.2, "step {i}: the beak is {} mm from its base at {p:?}", base.form.distance(p));
            }
            for p in points("beak_base") {
                let d = v(p.x - HINGE[0], 0., p.z - HINGE[1]);
                let shut = v(HINGE[0] + d.x * c - d.z * s, p.y, HINGE[1] + d.z * c + d.x * s);
                assert!(jaw.form.distance(shut) > 0.2, "step {i}: the base is {} mm from the beak at {p:?}", jaw.form.distance(shut));
            }
        }
        // The hip's bracket and servo are on one link; a corner of the bracket is inside the servo.
        let servo = sculpture.meshes.iter().position(|part| part.name == "servo").unwrap();
        for (joint, name) in [(Joint::LeftHipRoll, "left_hip_corner"), (Joint::RightHipRoll, "right_hip_corner")] {
            let at = sculpture.placed.iter().find(|placed| placed.mesh == servo && placed.pose == joint as usize + 1).unwrap().at.v;
            let bracket = &sculpture.meshes.iter().find(|part| part.name == name).unwrap().mesh;
            let deepest = bracket.positions.iter().map(|p| {
                let d = vec3(p[0] - at[12], p[1] - at[13], p[2] - at[14]);
                let own = [0, 4, 8].map(|i| f64::from(d.dot(vec3(at[i], at[i + 1], at[i + 2]))) * 1e3);
                solid("servo").form.distance(v(own[0], own[1], own[2]))
            }).fold(f64::MAX, f64::min);
            assert!(deepest < -1., "{name} ends {deepest} mm from its servo");
        }
    }

    #[test]
    fn the_simulated_sensor_looks_out_of_its_window() {
        let [x, y, z] = crate::daemon::tof::STOCK_SENSOR_M.map(|m| m * 1e3);
        let window = casts().into_iter().find(|cast| cast.name == "range_window").unwrap();
        assert!(window.form.distance(v(x, y, z)).abs() < 1e-6);
        // Nothing of the head but that window's glass is in any zone's way.
        let (sculpture, from) = (coarse(), v(x, y, z));
        let rays: [Vec3d; TOF_ZONES] = std::array::from_fn(|zone| { let [x, y, z] = direction(zone); v(x, y, z) });
        for placed in sculpture.placed.iter().filter(|placed| matches!(placed.pose, HEAD_LINK | BEAK_LINK)) {
            let NamedMesh { name, mesh, .. } = &sculpture.meshes[placed.mesh];
            if name == "range_window" {
                continue;
            }
            let points: Vec<Vec3d> = mesh.positions.iter().map(|p| {
                let p = placed.at.transform_vec4(vec4(p[0], p[1], p[2], 1.));
                v(f64::from(p.x), f64::from(p.y), f64::from(p.z)) * 1e3 - from
            }).collect();
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| points[i as usize]);
                if a.x.max(b.x).max(c.x) < 0. {
                    continue;
                }
                let sides = [a.cross(b), b.cross(c), c.cross(a)];
                for (zone, ray) in rays.iter().enumerate() {
                    // The ray's line is on the same side of all three edges; then the plane is before the sensor or behind it.
                    let [p, q, r] = sides.map(|side| side.dot(*ray));
                    let hit = (p >= 0. && q >= 0. && r >= 0. || p <= 0. && q <= 0. && r <= 0.) && (a * q + b * r + c * p).dot(*ray) * (p + q + r) > 0.;
                    assert!(!hit, "zone {zone} looks at {name}, at {:?}", a + from);
                }
            }
        }
    }

    #[test]
    fn colorways_differ_in_their_shells() {
        let shells = Colorway::ALL.map(|colors| colors.color(Role::Shell));
        for (i, a) in shells.iter().enumerate() {
            assert!(shells[..i].iter().all(|b| a != b));
        }
        assert_eq!(Colorway::default().color(Role::Shell), rgb(0xf1e8d9));
    }
}
