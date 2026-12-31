//! The stock robot's looks: its shells, servos, bill and feet, sculpted as distance fields and meshed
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
    /// The printed body.
    Shell,
    /// The brackets between the servos.
    Accent,
    /// The bill and the feet.
    Beak,
    /// Servo housings and the chassis.
    Servo,
    /// Horns, bolts and the camera's bezel.
    Metal,
    /// The face's dark window.
    Visor,
    Glass,
    Rubber,
}

impl Role {
    pub const ALL: [Self; 8] = [Self::Shell, Self::Accent, Self::Beak, Self::Servo, Self::Metal, Self::Visor, Self::Glass, Self::Rubber];

    /// Roughness and metalness.
    pub fn surface(self) -> (f32, f32) {
        match self {
            Self::Shell => (0.40, 0.),
            Self::Accent => (0.42, 0.10),
            Self::Beak => (0.34, 0.),
            Self::Servo => (0.62, 0.06),
            Self::Metal => (0.24, 0.88),
            Self::Visor => (0.22, 0.10),
            Self::Glass => (0.04, 0.02),
            Self::Rubber => (0.90, 0.),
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
        let [shell, beak, servo, accent] = match self {
            Self::Cream => [0xf2efe9, 0xef6a1a, 0x23262b, 0xd5d8de],
            Self::Yellow => [0xf6be2e, 0xee6316, 0x23262b, 0xece6d8],
            Self::Graphite => [0x30353e, 0xf26419, 0x1b1d21, 0xb9bec7],
            Self::Lavender => [0xc9bce8, 0xf07c38, 0x23262b, 0xefe8dc],
            Self::Sky => [0x9bc7e6, 0xf26c1d, 0x23262b, 0xefe8dc],
        };
        rgb(match role {
            Role::Shell => shell,
            Role::Accent => accent,
            Role::Beak => beak,
            Role::Servo => servo,
            Role::Metal => 0xc9ccd1,
            Role::Visor => 0x101318,
            Role::Glass => 0x05080f,
            Role::Rubber => 0x17181a,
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

impl Mesh {
    fn corner(&mut self, p: Vec3d, n: Vec3d, open: f64) -> u32 {
        let narrow = |v: Vec3d, k: f64| [(v.x * k) as f32, (v.y * k) as f32, (v.z * k) as f32];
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

fn ball(middle: Vec3d, radii: Vec3d) -> Form {
    let least = radii.x.min(radii.y).min(radii.z);
    func(move |p| {
        let d = p - middle;
        let near = v(d.x / radii.x, d.y / radii.y, d.z / radii.z);
        let k = near.length();
        // Close to the surface its distance, to the first order; around the middle, where that has no
        // value, something well inside.
        if k < 0.3 { (k - 1.) * least } else { k * (k - 1.) / v(near.x / radii.x, near.y / radii.y, near.z / radii.z).length() }
    })
}

fn block(low: Vec3d, high: Vec3d, round: f64) -> Form {
    form(SdfRoundedBox::new((low + high) * 0.5, high - low, round))
}

fn cone(a: Vec3d, b: Vec3d, ra: f64, rb: f64) -> Form {
    form(SdfRoundedCone::new(a, b, ra, rb))
}

/// What is under the plane through `at` with that normal.
fn under(at: Vec3d, normal: Vec3d) -> Form {
    let normal = normal.normalize();
    func(move |p| (p - at).dot(normal))
}

impl Form {
    /// Both, blended over about `k` mm; sharp at 0.
    fn and(self, other: Form, k: f64) -> Form {
        form(SdfSmoothUnion::new(self, other, k))
    }

    fn less(self, other: Form, k: f64) -> Form {
        form(SdfSmoothDifference::new(self, other, k))
    }

    fn within(self, other: Form, k: f64) -> Form {
        form(SdfSmoothIntersection::new(self, other, k))
    }

    /// The same on the other side of the middle plane as well.
    fn both(self) -> Form {
        func(move |p| self.distance(v(p.x, p.y.abs(), p.z)))
    }

    /// Nose up by `rad` about the line through `about` along y.
    fn tilted(self, about: Vec3d, rad: f64) -> Form {
        let (s, c) = rad.sin_cos();
        func(move |p| {
            let d = p - about;
            self.distance(about + v(d.x * c + d.z * s, d.y, d.z * c - d.x * s))
        })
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

/// A slot along the middle of an arm, from `from` to `to` of its length.
fn slot(a: [f64; 2], b: [f64; 2], from: f64, to: f64, radius: f64) -> impl Fn(f64, f64) -> f64 + Send + Sync + Copy {
    let at = move |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    arm(at(from), at(to), radius, radius, 0.)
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
            if area.length() < 1e-6 {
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
/// The lamp in the face and the red light beside the camera, in the head's frame, mm.
pub const LAMP: [f64; 3] = [54.2, -15.5, 8.5];
pub const RECORDING: [f64; 3] = [54.0, -15.5, 18.5];
/// The middle of the jaw's root, in the head's frame, mm: from beside the hinge to the bill.
const JAW_ROOT: [Vec3d; 2] = [Vec3d { x: 18., y: 0., z: -2. }, Vec3d { x: 46., y: 0., z: -12.8 }];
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

/// A foot without its pad: three toes with a web between them, a heel, and the two ears that hold the
/// ankle's servo.
fn foot() -> Form {
    let toe = |tip: Vec3d| cone(v(-4., 0., -14.), tip, 7., 4.8);
    let ears = plate(11.4, 14.8, 1., arm([0., 0.], [1., -16.], 8.6, 11., 0.)).and(plate(-15.6, -12.4, 1., arm([0., 0.], [1., -16.], 8.6, 11., 0.)), 0.);
    toe(v(42., 0., -17.)).and(toe(v(33.5, 18.5, -17.)).both(), 3.)
        .and(ball(v(14., 0., -19.), v(23., 17.5, 3.6)), 4.)
        .and(ball(v(-14., 0., -15.5), v(15., 14.5, 7.5)), 7.)
        .and(ears, 5.)
}

/// The face's window: a bar towards x from `from` on, its outline a rounded rectangle, `half` wide to
/// either side.
fn window(half: f64, from: f64) -> Form {
    const ROUND: f64 = 11.;
    func(move |p| {
        let (y, z) = (p.y.abs() - half + ROUND, (p.z - 13.).abs() - (half - 9.6) + ROUND);
        (y.max(z).min(0.) + y.max(0.).hypot(z.max(0.)) - ROUND).max(from - p.x)
    })
}

/// All solids but the turned ones. The lathe's are in [`turned`].
fn casts() -> Vec<Cast> {
    let mut out = Vec::new();
    let mut cast = |name, role, low: [f64; 3], high: [f64; 3], cell, form| {
        out.push(Cast { name, role, form: Arc::new(form), low: v(low[0], low[1], low[2]), high: v(high[0], high[1], high[2]), cell });
    };

    // The body: a pear lying down, its breast forward and its tail up. Round the hips it gives way to
    // the thighs, and on top to the neck's servo.
    let hips = func(|p| ((p.x - 4.).hypot(p.z + 14.) - 26.).max(25.5 - p.y.abs()));
    let torso = ball(v(-8., 0., 21.), v(50., 40., 31.))
        .and(ball(v(22., 0., 17.), v(35., 36., 32.)), 16.)
        .and(ball(v(-54., 0., 43.), v(27., 16., 7.5)).tilted(v(-54., 0., 43.), -0.62), 17.)
        .less(hips, 5.)
        .less(block(v(-17., -29., -60.), v(37., 29., -5.5), 4.), 3.)
        .less(block(v(8.5, -19., 17.), v(44., 19., 90.), 14.), 3.)
        .less(block(v(-70., -5.6, 12.4), v(-52., 5.6, 17.6), 2.), 0.6)
        .seam(3.2, 0.9, |p| p.z - 13. + p.x * 0.10);
    cast("torso", Role::Shell, [-86., -44., -18.], [60., 44., 70.], 0.7, torso);
    let chassis = block(v(-15., -25., -7.), v(35., 25., 16.), 3.5).less(block(v(-3., -40., -9.), v(12., 40., -4.5), 1.), 0.5);
    cast("chassis", Role::Servo, [-16., -26., -8.], [36., 26., 17.], 1.3, chassis);
    cast("charge_port", Role::Visor, [-58., -6., 11.], [-50., 6., 19.], 0.4, block(v(-57., -4.6, 13.4), v(-51., 4.6, 16.6), 1.5).less(block(v(-60., -3.6, 14.2), v(-55., 3.6, 15.8), 0.7), 0.));

    // The hip's bracket hangs the roll servo under the yaw axis.
    let hanger = block(v(-9., -11.5, -3.6), v(15.4, 11.5, -0.6), 1.2).and(block(v(-11.6, -9., -24.), v(-8.4, 9., -0.6), 1.2), 2.5);
    cast("left_hip_hanger", Role::Accent, [-13., -13., -26.], [17., 13., 1.], 0.9, hanger);
    // From the roll horn round the corner into the side of the hip's servo.
    let corner = func(|p| {
        let (x, y) = ((p.x - 1.7).abs() - 1.7, (p.y - 11.).abs() - 21.);
        let z = p.z.hypot((p.y.min(0.)) * 1.) - (9.4 - 0.13 * p.y.max(0.));
        rounded(rounded(y, z, 1.4), x, 1.4)
    });
    let corner = corner.and(block(v(-10.5, 16., -4.6), v(3.2, 30.6, 4.6), 1.6), 3.);
    cast("left_hip_corner", Role::Accent, [-13., -13., -12.], [5., 34., 12.], 0.7, corner);
    // The thigh: a cheek on either side, from the hip to the knee.
    let (hip, knee) = ([0., 0.], [-35.77, -22.]);
    let cheek = |low, high| plate(low, high, 1.1, arm(hip, knee, 11.5, 11., 3.5)).less(plate(low - 9., high + 9., 0., slot(hip, knee, 0.36, 0.64, 3.4)), 0.8);
    cast("left_thigh", Role::Accent, [-49., -16., -35.], [13., 16., 13.], 0.95, cheek(11.3, 14.4).and(cheek(-14.4, -11.3), 0.));
    // The shin: slim beside the knee, a sculpted calf round the ankle's servo.
    let (top, ankle) = ([0., 0.], [0., -42.]);
    let shin = plate(14.7, 18.2, 1.2, arm(top, ankle, 11., 11., 3.)).less(plate(0., 40., 0., slot(top, ankle, 0.34, 0.50, 2.8)), 0.8)
        .and(plate(15., 38.6, 2.4, |x, z| rounded(x.abs() - 12.4, (z + 25.5).abs() - 4., 2.)), 3.);
    cast("left_shin", Role::Accent, [-15., 13., -55.], [15., 41., 13.], 0.75, shin);

    // The feet stand on their pads, whose lower side is the robot's sole.
    let nail = under(v(0., 0., -20.3), v(0., 0., -1.));
    cast("left_foot", Role::Beak, [-33., -27., -21.], [50., 27., 11.], 0.9, foot().within(nail, 0.8));
    let print = foot();
    let pad = func(move |p| rounded(print.distance(v(p.x, p.y, -18.4)) + 1.5, (p.z + 20.9).abs() - 1.1, 0.4));
    // Three grooves across it.
    let pad = func(move |p| pad.distance(p).max(1.1 - [-8., 8., 24.].map(|x| (p.x - x).hypot(p.z + 22.)).into_iter().fold(f64::MAX, f64::min)));
    cast("left_sole", Role::Rubber, [-33., -27., -23.], [50., 27., -19.], 1.0, pad);

    // The neck: cheeks from the chest's servo to the head's, in a slim sleeve of the shell's colour.
    let (low, high) = ([0., 0.], [0., 50.02]);
    let neck = |a: f64, b: f64| plate(a - 14.5, b - 14.5, 1., arm(low, high, 10.5, 10.5, 1.));
    cast("neck_cheeks", Role::Accent, [-13., -31., -12.], [13., 2., 63.], 0.7, neck(11.3, 14.2).and(neck(-14.2, -11.3), 0.));
    let sleeve = func(|p| {
        // Widest at the shoulders, slim at the throat.
        let slim = 1.16 - 0.20 * ((p.z - 4.) / 26.).clamp(0., 1.).powi(2) * (3. - 2. * ((p.z - 4.) / 26.).clamp(0., 1.));
        let (x, y) = (p.x / (14.5 * slim), (p.y + 14.5) / (17.4 * slim));
        let round = ((x.abs().powf(2.7) + y.abs().powf(2.7)).powf(1. / 2.7) - 1.) * 14.5;
        rounded(round, (p.z - 19.).abs() - 20., 3.)
    });
    cast("neck_sleeve", Role::Shell, [-19., -37., -3.], [19., 8., 41.], 1.0, sleeve);
    let yoke = |a: f64, b: f64| plate(a - 14.5, b - 14.5, 1., arm(low, [0., 12.], 9., 9., 0.));
    let yoke = yoke(14.6, 17.4).and(yoke(-17.4, -14.6), 0.).and(block(v(-9., -31.9, 12.6), v(9., 2.9, 16.4), 1.2), 2.);
    cast("head_yoke", Role::Accent, [-11., -34., -11.], [11., 5., 23.], 0.7, yoke.within(under(v(0., 0., 16.2), v(0., 0., 1.)), 1.5));

    // The head: a round skull over full cheeks, a little crest, and a flat face with a window in it.
    let skull = ball(v(17., 0., 13.), v(41., 38., 30.))
        .and(ball(v(27., 0., 1.), v(34., 40., 20.)), 13.)
        .and(cone(v(-4., 0., 38.), v(-23., 0., 45.), 7., 2.6), 11.)
        .within(under(v(57.5, 0., 12.), v(1., 0., 0.10)), 9.)
        .within(under(v(0., 0., -16.5), v(0., 0., -1.)), 7.)
        .less(window(24.8, 52.5), 2.4)
        .less(func(|p| v(p.x - 31., (p.y.abs() - 41.) * 1., p.z - 17.).length() - 11.2), 1.2)
        .seam(2.4, 1.0, |p| p.x + 3. + p.z * 0.25);
    cast("head", Role::Shell, [-30., -44., -20.], [62., 44., 52.], 0.8, skull);
    let pane = window(24.4, 48.5);
    let visor = func(move |p| rounded(pane.distance(p), p.x - 53.9, 1.6));
    cast("visor", Role::Visor, [48., -26., -4.], [55., 26., 30.], 0.6, visor);
    cast("range_window", Role::Glass, [52., 9., 5.], [56., 21., 20.], 0.6, block(v(52., 11.3, 8.), v(54.5, 19.7, 16.4), 1.2));

    // The bill: broad and flat at its end, a ridge down its middle, and hollow underneath.
    let bill = ball(v(49., 0., -7.5), v(17., 24., 9.))
        .and(ball(v(70., 0., -8.8), v(18.5, 23., 5.4)), 10.)
        .and(cone(v(50., 0., -5.), v(75., 0., -7.6), 7.5, 3.4), 9.)
        .less(ball(v(59.5, 6.5, 0.2), v(3.4, 1.5, 2.)).both(), 1.)
        .within(under(v(60., 0., -11.), v(-0.04, 0., -1.)), 1.6)
        .less(ball(v(64., 0., -12.6), v(19., 17., 3.4)), 1.);
    cast("beak_upper", Role::Beak, [30., -27., -14.], [91., 27., 6.], 0.75, bill);
    let jaw = ball(v(50., 0., -13.2), v(15., 19.5, 5.2)).and(ball(v(67., 0., -12.8), v(17., 20.5, 4.4)), 8.)
        .within(under(v(60., 0., -11.7), v(0.03, 0., 1.)), 2.4)
        .less(ball(v(62., 0., -10.6), v(17., 14.5, 3.2)), 1.);
    // Its root reaches back to the hinge, inside the head, and shows as a throat when the bill opens.
    let root = cone(JAW_ROOT[0], JAW_ROOT[1], 6.5, 4.6);
    let jaw = jaw.and(func(move |p| root.distance(v(p.x, p.y * 0.6, p.z))), 2.);
    cast("beak_lower", Role::Beak, [9., -23., -20.], [87., 23., 6.], 0.6, jaw);

    // An XL330, about: 20 x 34 x 26 mm, its horn towards z and the axis near its end.
    let housing = block(v(-10., -24.5, -DEEP), v(10., 9.5, DEEP), 1.4)
        .seam(1.6, 0.6, |p| p.z - 3.6)
        .seam(1.6, 0.6, |p| p.z + 6.8)
        .less(func(|p| ((p.x.abs() - 10.4).abs() - 1.1).max(((p.y + 12.) / 4. - ((p.y + 12.) / 4.).round()).abs() * 4. - 1.).max((p.y + 12.).abs() - 9.).max((p.z + 1.6).abs() - 3.2)), 0.8)
        .less(func(|p| (((p.x.abs() - 7.4).hypot(p.y + 21.8) - 1.5).min((p.x.abs() - 7.4).hypot(p.y - 6.8) - 1.5)).max(DEEP - 1.4 - p.z.abs())), 0.);
    cast("servo", Role::Servo, [-11., -26., -12.], [11., 11., 12.], 0.5, housing);
    out
}

/// The turned parts, their axis z.
fn turned() -> Vec<NamedMesh> {
    let dome = |r: f64, bottom: f64, tall: f64| (0..=10).map(move |i| (i as f64 * TAU / 40.).sin_cos()).map(move |(s, c)| [r * c, bottom + tall * s]);
    let with = |start: &[[f64; 2]], round: &mut dyn Iterator<Item = [f64; 2]>| start.iter().copied().chain(round).collect::<Vec<_>>();
    let part = |name: &str, role, profile: &[[f64; 2]]| NamedMesh { name: String::from(name), role, mesh: lathe(profile) };
    vec![
        // From the servo's face: a splined disc with a bolt in its middle.
        part("horn", Role::Metal, &[[8.2, 0.], [8.2, 3.6], [7.5, 4.3], [5.2, 4.3], [4.8, 3.7], [3.3, 3.7], [3.3, 4.9], [2.9, 5.3], [1.5, 5.3], [1.5, 4.3], [0., 4.3]]),
        // Round the camera, its middle at the eye.
        part("bezel", Role::Metal, &[[11.4, -5.], [11.4, -0.4], [10.5, 0.5], [9.3, 0.5], [8.4, -0.4], [7.4, -2.6]]),
        part("lens", Role::Glass, &with(&[], &mut dome(8., -3.2, 3.1))),
        part("eye", Role::Glass, &with(&[[8.6, -5.]], &mut dome(8.6, -1., 5.2))),
        part("eye_rim", Role::Metal, &[[10.9, -6.], [10.9, 0.], [10.3, 0.7], [9.5, 0.7], [8.5, -0.4]]),
        part("lamp_rim", Role::Metal, &[[4.9, -2.], [4.9, 0.3], [4.4, 0.8], [3.8, 0.8], [3.4, 0.2]]),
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
        ("neck_cheeks", pose(Joint::NeckPitch)), ("neck_sleeve", pose(Joint::NeckPitch)), ("head_yoke", pose(Joint::HeadPitch)),
        ("head", head), ("visor", head), ("range_window", head), ("beak_upper", head), ("beak_lower", BEAK_LINK),
    ];
    still_ones.into_iter().for_each(|(name, pose)| put(name, pose, still));

    let body = alpha::body();
    let next = |joint: Joint| { let [x, y, z] = body.joints[joint as usize + 1].origin_m; v(x, y, z) * 1e3 };
    for (first, side) in [(Joint::LeftHipYaw, 1.), (Joint::RightHipYaw, -1.)] {
        let [yaw, roll, pitch, knee, ankle] = std::array::from_fn(|i| Joint::ALL[first as usize + i]);
        for (left, joint) in [("left_hip_hanger", yaw), ("left_hip_corner", roll), ("left_thigh", pitch), ("left_shin", knee), ("left_foot", ankle), ("left_sole", ankle)] {
            put(if side > 0. { left } else { right_name(left).unwrap_or(left) }, pose(joint), still);
        }
        let out = y * side;
        // The yaw horn under the chassis; the roll servo, its horn to the front.
        put("horn", pose(yaw), place(v(0., 0., 2.4), z * -1., x));
        put("servo", pose(yaw), place(next(yaw) - x * (DEEP + 3.5), x, z));
        put("horn", pose(roll), place(v(-4.2, 0., 0.), x, z));
        put("horn", pose(roll), place(v(1.6, 0., 0.), x, z));
        // The hip's servo stands up into the body's arch, the knee's lies along the thigh and the ankle's
        // stands in the shin.
        put("servo", pose(roll), place(next(roll), out, z * -1.));
        put("servo", pose(pitch), place(next(pitch), out, next(pitch)));
        put("servo", pose(knee), place(next(knee), out, z * -1.));
        // The horns show on the outside of what they turn, their idlers inside.
        put("horn", pose(pitch), place(out * 12., out, z));
        put("horn", pose(pitch), place(out * -12., out * -1., z));
        put("horn", pose(pitch), place(next(pitch) - out * 12., out * -1., z));
        put("horn", pose(knee), place(out * 15.8, out, z));
        put("horn", pose(ankle), place(out * 12.4, out, z));
        put("horn", pose(ankle), place(out * -13.2, out * -1., z));
        let (eye, tilt) = (v(31., 34.2 * side, 17.), v(0.30, side, 0.10));
        put("eye", head, place(eye, tilt, z));
        put("eye_rim", head, place(eye, tilt, z));
    }
    let middle = v(0., body.joints[Joint::NeckPitch as usize].origin_m[1] * -1e3, 0.);
    let [neck_x, neck_y, neck_z] = body.joints[Joint::NeckPitch as usize].origin_m;
    put("servo", 0, place(v(neck_x, neck_y, neck_z) * 1e3 + middle, y, z));
    put("servo", pose(Joint::NeckPitch), place(next(Joint::NeckPitch) + middle, y, z));
    for side in [1., -1.] {
        let out = y * side;
        put("horn", pose(Joint::NeckPitch), place(middle + out * 11.9, out, z));
        put("horn", pose(Joint::HeadPitch), place(middle + out * 15., out, z));
    }
    put("collar", pose(Joint::HeadYaw), still);
    let eye = v(EYE[0], EYE[1], EYE[2]);
    put("bezel", head, place(eye, x, z));
    put("lens", head, place(eye, x, z));
    put("lamp_rim", head, place(v(LAMP[0], LAMP[1], LAMP[2]), x, z));
    whole.then_some(placed)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let (head, jaw, hinge) = (solid("head"), solid("beak_lower"), body.beak);
        let axis = v(hinge.origin_m[0], hinge.origin_m[1], hinge.origin_m[2]) * 1e3;
        for i in 0..=20 {
            let (s, c) = (hinge.max_rad * f64::from(i) / 20.).sin_cos();
            let d = JAW_ROOT[0] - axis;
            let turned = axis + v(d.x * c + d.z * s, d.y, d.z * c - d.x * s);
            assert!(head.form.distance(turned) < -5., "the jaw leaves the head at step {i}");
            let along = JAW_ROOT[0] + (JAW_ROOT[1] - JAW_ROOT[0]) * (f64::from(i) / 20.);
            assert!(jaw.form.distance(along) < -2., "the jaw's root is thin at step {i}");
        }
        // Closed, no root shows under the head.
        let jaw = &sculpture.meshes.iter().find(|part| part.name == "beak_lower").unwrap().mesh;
        for p in jaw.positions.iter().map(|p| v(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])) * 1e3).filter(|p| p.x < 31.) {
            assert!(head.form.distance(p) < 0., "the jaw's root shows at {p:?}");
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
    }

    #[test]
    fn colorways_differ_in_their_shells() {
        let shells = Colorway::ALL.map(|colors| colors.color(Role::Shell));
        for (i, a) in shells.iter().enumerate() {
            assert!(shells[..i].iter().all(|b| a != b));
        }
        assert_eq!(Colorway::default().color(Role::Shell), rgb(0xf2efe9));
    }
}
