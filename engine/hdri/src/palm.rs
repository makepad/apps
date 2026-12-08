//! The coconut palm (Cocos nucifera) as a thing standing in the scene, made in code from its seed.
//!
//! - The trunk is built ring by ring: it leans and bows its own way (a bow leaning hard at the foot and easing upright,
//!   a nearly straight lean, or an S), its rings' scars a thin ridge each tilted a little, the section a little lumpy,
//!   swollen at the foot into a root boss whose short roots dive into the sand within a hand's breadth.
//! - The crown: 25 to 35 fronds of every age, set round the top by the golden angle: upright spears, young fronds
//!   rising, mature ones arching out wide and bending down, old ones hanging; each a rachis with two rows of leaflets
//!   that open in a V (closing and turning down as the frond ages), clump in torn groups, hang by their own weight
//!   (longer ones more), lose some and break toward the tip, and are bent downwind by the trade wind. A few dead
//!   fronds hang against the trunk. Fibre sheaths and a knob of fibre at the crown's heart, flower stalks arcing out
//!   from the axils with their nuts packed round their ends.
//! - Three levels of detail (`coconut`'s `lod`): 0 near (every leaflet, every ring), 1 at middle distance (leaflets
//!   pooled two to one, wider by as much), 2 far (three to one, no sheaths or nuts).
//!
//! Its surfaces are worked out per hit (`surface`) from what each vertex carries: the bark's place up the trunk and
//! round it (weathered grey with rain streaks and lichen, darker scars, browner at the top, sand-dusted at the foot),
//! a leaflet's place along it, its colour age and a number of its own (the olive greens of the crown by frond age,
//! straw for the dying, brown tips), the stalks, the nuts and the fibre.
use makepad_draw::*;

use super::mesh_build::{turn_toward, Builder, Ribbon};
use super::mesh_scene::{Instance, Prototype, Surface, SurfacePoint};
use super::noise::{hash_u32, value2, value3};

/// The materials a palm is marked with (`surface`); after the pylon's (power.rs).
pub const BARK: u8 = 16;
pub const LEAF: u8 = 17;
pub const STALK: u8 = 18;
pub const DRY: u8 = 19;
pub const NUT: u8 = 20;
pub const FIBRE: u8 = 21;
/// A dead frond's rachis: solid, as a live one's (STALK), while its dry leaflets (DRY) are sheets; a material is a
/// sheet or not as a whole (`Builder::mark_sheet`), so the two need their own.
pub const DEAD: u8 = 22;
/// The last of them.
pub const LAST: u8 = DEAD;

/// A seeded stream of numbers (shared by the plants and the beach's things).
pub(crate) struct Rng(u32);

impl Rng {
    pub(crate) fn new(seed: u32) -> Rng {
        Rng(hash_u32(seed ^ 0x2545_f491))
    }

    /// The next number in [0, 1).
    pub(crate) fn next(&mut self) -> f32 {
        self.0 = hash_u32(self.0.wrapping_add(0x6d2b_79f5));
        (self.0 >> 8) as f32 / 16_777_216.0
    }

    pub(crate) fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }

    /// A whole number from `a` up to `b` (not included).
    pub(crate) fn int(&mut self, a: i32, b: i32) -> i32 {
        (a + (self.next() * (b - a) as f32) as i32).min(b - 1)
    }

    /// A number from a normal spread of `sd` round `mean`.
    pub(crate) fn normal(&mut self, mean: f32, sd: f32) -> f32 {
        let u = self.next().max(1.0e-7);
        let v = self.next();
        mean + sd * (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }

    /// A direction from a normal spread round nothing (each axis drawn alone).
    pub(crate) fn normal3(&mut self, sd: f32) -> Vec3f {
        vec3f(self.normal(0.0, sd), self.normal(0.0, sd), self.normal(0.0, sd))
    }
}

pub(crate) const UP: Vec3f = Vec3f { x: 0.0, y: 1.0, z: 0.0 };
pub(crate) const DOWN: Vec3f = Vec3f { x: 0.0, y: -1.0, z: 0.0 };

/// The level direction of azimuth `az` degrees (0 toward -z, 90 toward +x).
pub(crate) fn hdir(az: f32) -> Vec3f {
    let a = az.to_radians();
    vec3f(a.sin(), 0.0, -a.cos())
}

pub(crate) fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `x` looked up in the piecewise line through (`xs`, `ys`), held at its ends.
pub(crate) fn interp(x: f32, xs: &[f32], ys: &[f32]) -> f32 {
    if x <= xs[0] {
        return ys[0];
    }
    for i in 1..xs.len() {
        if x <= xs[i] {
            let t = (x - xs[i - 1]) / (xs[i] - xs[i - 1]).max(1.0e-9);
            return ys[i - 1] + (ys[i] - ys[i - 1]) * t;
        }
    }
    ys[ys.len() - 1]
}

pub(crate) fn unit(v: Vec3f) -> Vec3f {
    let l = v.length();
    if l > 1.0e-12 { v * (1.0 / l) } else { vec3f(0.0, 1.0, 0.0) }
}

/// A frame at a point: its y along `y`, its x as near `x` as fits (z = x cross y); the frame's own point `p` placed.
pub(crate) fn frame(origin: Vec3f, x: Vec3f, y: Vec3f, scale: Vec3f) -> impl Fn(Vec3f) -> Vec3f {
    let y = unit(y);
    let x0 = x - y * x.dot(y);
    let x = if x0.length() > 1.0e-6 { x0.normalize() } else { Builder::square_to(y) };
    let z = Vec3f::cross(x, y);
    move |p: Vec3f| origin + x * (p.x * scale.x) + y * (p.y * scale.y) + z * (p.z * scale.z)
}

/// The same frame's turn for normals (the inverse of the scale: square to the stretched faces).
pub(crate) fn frame_turn(x: Vec3f, y: Vec3f, scale: Vec3f) -> impl Fn(Vec3f) -> Vec3f {
    let y = unit(y);
    let x0 = x - y * x.dot(y);
    let x = if x0.length() > 1.0e-6 { x0.normalize() } else { Builder::square_to(y) };
    let z = Vec3f::cross(x, y);
    move |n: Vec3f| x * (n.x / scale.x) + y * (n.y / scale.y) + z * (n.z / scale.z)
}

/// A leaflet's stations (place along it, width there) at each level of detail: fewer as it is farther.
pub(crate) const STATIONS: [&[(f32, f32)]; 3] = [
    &[(0.0, 0.3), (0.1, 0.85), (0.28, 1.0), (0.5, 0.92), (0.74, 0.55), (1.0, 0.0)],
    &[(0.0, 0.5), (0.3, 1.0), (0.68, 0.65), (1.0, 0.0)],
    &[(0.0, 0.7), (0.45, 1.0), (1.0, 0.0)],
];

/// The frond's colour by its age (0 a spear, 1 dead): olive, not lawn green (salt and sun bleach a crown; a real one
/// is r/g about 0.87), the old fronds yellower, the dead straw.
const AGE_X: [f32; 7] = [0.0, 0.12, 0.45, 0.72, 0.84, 0.92, 1.0];
const AGE_C: [[f32; 3]; 7] = [[0.20, 0.22, 0.085], [0.13, 0.155, 0.06], [0.12, 0.148, 0.058], [0.14, 0.15, 0.058], [0.17, 0.155, 0.055], [0.27, 0.20, 0.08], [0.27, 0.23, 0.17]];
const TIP_BROWN: Vec3f = Vec3f { x: 0.33, y: 0.26, z: 0.14 };

fn age_colour(age: f32) -> Vec3f {
    let a = age.clamp(0.0, 1.0);
    vec3f(interp(a, &AGE_X, &AGE_C.map(|c| c[0])), interp(a, &AGE_X, &AGE_C.map(|c| c[1])), interp(a, &AGE_X, &AGE_C.map(|c| c[2])))
}

/// The points along a path of `n` points interpolated at `at` (0..1 along, the points evenly spread).
fn along(points: &[Vec3f], at: f32) -> Vec3f {
    let n = points.len();
    let f = (at.clamp(0.0, 1.0) * (n - 1) as f32).min((n - 1) as f32 - 1.0e-4);
    let i = f as usize;
    let t = f - i as f32;
    points[i] + (points[(i + 1).min(n - 1)] - points[i]) * t
}

/// A frond's rachis: its points from `origin` leaving at azimuth `az` (degrees), `elev` radians up, bending down by
/// `bend` toward its tip (more toward the tip), kinked where it broke, turned downwind toward its tip, curling a
/// little, and the lamina's frame along it (across, and up off the lamina) rolled about the rachis toward the tip.
struct Rachis {
    s: Vec<f32>,
    p: Vec<Vec3f>,
    t: Vec<Vec3f>,
    x: Vec<Vec3f>,
    u: Vec<Vec3f>,
}

#[allow(clippy::too_many_arguments)]
fn rachis(origin: Vec3f, az: f32, elev: f32, length: f32, bend: f32, roll: f32, kink: Option<(f32, f32)>, wind: Option<Vec3f>, wind_amt: f32, curl: f32) -> Rachis {
    let n = 40;
    let mut r = Rachis { s: Vec::with_capacity(n), p: Vec::with_capacity(n), t: Vec::with_capacity(n), x: Vec::with_capacity(n), u: Vec::with_capacity(n) };
    let mut at = origin;
    for i in 0..n {
        let s = i as f32 / (n - 1) as f32;
        let mut th = elev - bend * s.powf(1.5);
        if let Some((k0, k1)) = kink {
            if s > k0 {
                th -= k1 * smooth(k0, k0 + 0.05, s);
            }
        }
        let th = th.max(-1.5);
        let mut ph = az.to_radians() + curl * s.powf(1.5);
        if let Some(w) = wind {
            // the trade wind turns the outer frond downwind
            let wa = w.x.atan2(-w.z);
            let d = (wa - ph + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            ph += d * wind_amt * s.powf(1.5);
        }
        let h = vec3f(ph.sin(), 0.0, -ph.cos());
        let t = h * th.cos() + UP * th.sin();
        if i > 0 {
            at += (r.t[i - 1] + t) * (0.5 * length / (n - 1) as f32);
        }
        let x = unit(vec3f(ph.cos(), 0.0, ph.sin()));
        let u0 = unit(Vec3f::cross(x, t));
        let rl = roll * s.powf(1.6);
        r.s.push(s);
        r.p.push(at);
        r.t.push(t);
        r.x.push(x * rl.cos() + u0 * rl.sin());
        r.u.push(u0 * rl.cos() - x * rl.sin());
    }
    r
}

/// One frond of `age` (0 a spear .. 1 dead) from `origin`: its rachis (a flattened tapering tube) and its two rows of
/// leaflets.
#[allow(clippy::too_many_arguments)]
fn frond(r: &mut Rng, b: &mut Builder, origin: Vec3f, az: f32, elev: f32, length: f32, bend: f32, age: f32, lod: usize, kink: Option<(f32, f32)>, wind: Option<Vec3f>, wind_amt: f32, dead: bool) {
    let roll = r.range(-1.0, 1.0) * (0.5 + 0.9 * age);
    let curl = r.normal(0.0, 0.25);
    let ra = rachis(origin, az, elev, length, bend, roll, kink, wind, wind_amt, curl);
    let pf = r.range(0.2, 0.27);
    // the rachis: thick at its foot, tapering, a little flattened
    let picks = [14usize, 8, 5][lod];
    let idx: Vec<usize> = (0..picks).map(|k| ((k as f32 * 39.0 / (picks - 1) as f32).round() as usize).min(39)).collect();
    let path: Vec<Vec3f> = idx.iter().map(|&i| ra.p[i]).collect();
    let rad: Vec<f32> = idx
        .iter()
        .map(|&i| {
            let s = ra.s[i];
            (0.05 * (1.0 - 0.88 * s.powf(0.7)) + 0.004) * (1.0 + 0.9 * (1.0 - smooth(0.0, 0.07, s)))
        })
        .collect();
    let jit = r.next();
    let ss: Vec<f32> = idx.iter().map(|&i| ra.s[i]).collect();
    b.tube(&path, &rad, [1.25, 0.8], [5, 4, 3][lod], if dead { DEAD } else { STALK }, &|k| [ss[k], 2.0, age, jit], false);
    let spear = age < 0.06;
    let nl = (r.range(95.0, 120.0) * if spear { 0.55 } else { 1.0 }) as usize;
    let stations = STATIONS[lod];
    let wk = if wind.is_some() { 0.25 * (1.0 + age) } else { 0.0 };
    let windv = wind.unwrap_or(UP);
    let material = if dead || age > 0.9 { DRY } else { LEAF };
    for side in [-1.0f32, 1.0] {
        // torn groups: runs of 1..gmax leaflets pulled together; a few whole groups gone on old fronds
        let gmax = if spear { 1 } else { 3 + (5.0 * age) as i32 };
        let mut gid = Vec::with_capacity(nl);
        let mut g = 0;
        while gid.len() < nl {
            let m = r.int(1, gmax + 1);
            for _ in 0..m {
                gid.push(g);
            }
            g += 1;
        }
        gid.truncate(nl);
        let miss = 0.03 + 0.12 * smooth(0.6, 1.0, age);
        let gone: Vec<bool> = (0..g).map(|_| r.next() < 0.06 * smooth(0.5, 1.0, age)).collect();
        struct L {
            u: f32,
            group: usize,
            a: f32,
            v: f32,
            k: f32,
        }
        let mut ls: Vec<L> = Vec::with_capacity(nl);
        for i in 0..nl {
            let u = (i as f32 + 0.5 + r.range(-0.35, 0.35)) / nl as f32;
            let keep = r.next() > miss && !gone[gid[i] as usize];
            if !keep {
                continue;
            }
            // the angle to the rachis: wide at the lamina's base, narrow toward the tip; the two rows' V opening up,
            // closing and turning down as the frond ages
            let (a, v) = if spear {
                (r.range(6.0, 14.0).to_radians(), r.range(20.0, 50.0).to_radians())
            } else {
                ((interp(u, &[0.0, 0.5, 1.0], &[72.0, 58.0, 32.0]) + r.normal(0.0, 9.0)).to_radians(), (interp(age, &[0.0, 0.3, 0.7, 1.0], &[40.0, 26.0, 8.0, -32.0]) + r.normal(0.0, 12.0)).to_radians())
            };
            ls.push(L { u, group: gid[i] as usize, a, v, k: 0.0 });
        }
        if ls.is_empty() {
            continue;
        }
        // the group's pull: every member takes most of its group's mean angle
        let pull = 0.35 + 0.5 * age;
        let mut sum = vec![(0.0f32, 0.0f32, 0.0f32); g as usize];
        for l in &ls {
            sum[l.group].0 += l.a;
            sum[l.group].1 += l.v;
            sum[l.group].2 += 1.0;
        }
        for l in &mut ls {
            let s = sum[l.group];
            l.a = l.a * (1.0 - pull) + s.0 / s.2 * pull;
            l.v = l.v * (1.0 - pull) + s.1 / s.2 * pull;
        }
        // lengths and droops (the droop pulled toward the group's as well)
        let mut lens = Vec::with_capacity(ls.len());
        for l in &mut ls {
            let prof = interp(l.u, &[0.0, 0.12, 0.4, 0.75, 0.92, 1.0], &[0.45, 0.8, 1.0, 0.92, 0.7, 0.4]);
            let mut len = 1.05 * (length / 5.2).powf(0.6) * prof * r.range(0.88, 1.12);
            if r.next() < 0.03 + 0.15 * age {
                len *= r.range(0.35, 0.75);
            }
            if spear {
                len *= 0.65;
            }
            l.k = interp(age, &[0.0, 0.1, 0.35, 0.7, 1.0], &[0.2, 0.8, 1.05, 1.75, 3.0]) * (len / 0.9).powf(1.5) * r.range(0.7, 1.3);
            lens.push(len);
        }
        let mut ksum = vec![(0.0f32, 0.0f32); g as usize];
        for l in &ls {
            ksum[l.group].0 += l.k;
            ksum[l.group].1 += 1.0;
        }
        let step = [1usize, 2, 3][lod];
        for (i, l) in ls.iter().enumerate() {
            // (a far frond pools its neighbours: one leaflet for two or three, wider by as much)
            let twist = r.normal(0.0, 0.6) + 0.5 * age * r.normal(0.0, 1.0);
            let colour_age = if r.next() < 0.02 + 0.25 * smooth(0.55, 0.95, age) { r.range(0.86, 1.0) } else { (age + r.normal(0.0, 0.035)).clamp(0.0, 1.0) };
            let own = r.next();
            let hw = 0.025 * interp(l.u, &[0.0, 0.4, 1.0], &[0.8, 1.0, 0.6]) * r.range(0.85, 1.15);
            if i % step != 0 {
                continue;
            }
            let sl = pf + (1.0 - pf) * l.u;
            let base = along(&ra.p, sl);
            let t = unit(along(&ra.t, sl));
            let x = unit(along(&ra.x, sl));
            let u = unit(along(&ra.u, sl));
            let dir = unit(t * l.a.cos() + (x * (side * l.v.cos()) + u * l.v.sin()) * l.a.sin());
            let k = 0.5 * l.k + 0.5 * ksum[l.group].0 / ksum[l.group].1;
            let ribbon = Ribbon { base, dir, width_axis: t, len: lens[i], half_wide: hw * step as f32, droop: k, twist, fold: 0.56, wind: windv, wind_turn: wk };
            b.ribbon(&ribbon, stations, material, true, [colour_age, own]);
        }
    }
}

/// The trunk's centre line from its foot to the crown's heart (`trunk`'s first draws from `r`, which it goes on
/// drawing from), its direction at each point and its length along it.
fn trunk_line(r: &mut Rng, height: f32, lean: f32) -> (Vec<Vec3f>, Vec<Vec3f>, f32) {
    let n = 80;
    let lean = lean.to_radians();
    let kind = r.next();
    let (w1, w2) = (r.range(-3.0, 3.0).to_radians(), r.range(1.5, 3.0));
    let w3 = r.range(0.0, 6.0);
    let (s1, s2, s3) = (r.range(-8.0, 8.0).to_radians(), r.range(0.7, 1.4), r.range(0.0, 3.0));
    let h = vec3f(1.0, 0.0, 0.0);
    let x = Vec3f::cross(UP, h);
    let dirs: Vec<Vec3f> = (0..n)
        .map(|i| {
            let u = i as f32 / (n - 1) as f32;
            let mut ang = if kind < 0.5 {
                // a bow: leaning hard at the foot, easing upright
                lean * (1.25 - 0.85 * smooth(0.0, 0.7, u))
            } else if kind < 0.8 {
                // nearly straight, leaning all the way
                lean * (1.0 - 0.25 * u)
            } else {
                // an S: leans, rights itself, leans again near the top
                lean * (1.1 - 1.0 * smooth(0.0, 0.45, u) + 0.6 * smooth(0.55, 1.0, u))
            };
            ang += w1 * (std::f32::consts::PI * u * w2 + w3).sin();
            let side = s1 * (std::f32::consts::PI * u * s2 + s3).sin();
            unit(UP * ang.cos() + h * ang.sin() + x * side.sin())
        })
        .collect();
    let length = height / (dirs.iter().map(|d| d.y).sum::<f32>() / n as f32);
    let mut centre = vec![vec3f(0.0, -0.25, 0.0)];
    for i in 1..n {
        let next = centre[i - 1] + (dirs[i - 1] + dirs[i]) * (0.5 * length / (n - 1) as f32);
        centre.push(next);
    }
    (centre, dirs, length)
}

/// The trunk of `height` metres leaning `lean` degrees toward +x, its foot sunk 0.25 m below its origin (the sand);
/// returns its top and its direction there.
fn trunk(r: &mut Rng, b: &mut Builder, height: f32, lean: f32, lod: usize) -> (Vec3f, Vec3f) {
    let (centre, dirs, length) = trunk_line(r, height, lean);
    let n = centre.len();
    // the stations: two a ring near (the scar's thin ridge and the body above it), evenly fewer farther
    let mut stations: Vec<(f32, bool)> = Vec::new();
    if lod == 0 {
        let mut at = 0.0;
        while at < length {
            stations.push((at, true));
            stations.push(((at + 0.012).min(length), false));
            at += r.range(0.05, 0.11) * (1.0 - 0.3 * at / length);
        }
        stations.push((length, false));
    } else {
        let k = [0usize, 70, 18][lod];
        for i in 0..k {
            stations.push((length * i as f32 / (k - 1) as f32, false));
        }
    }
    let sides = [14usize, 8, 5][lod];
    let r0 = r.range(0.14, 0.17);
    let wobble = r.range(8.0, 14.0);
    // the stations' centres and frames (carried along without turning)
    let m = stations.len();
    let mut tx = Builder::square_to(dirs[0]);
    let first = b.positions.len() as u32;
    let mut tilt = (0.0f32, 0.0f32);
    for (k, &(st, scar)) in stations.iter().enumerate() {
        let su = st / length;
        let c = along(&centre, su);
        let t = unit(along(&dirs, su));
        let t1 = tx - t * tx.dot(t);
        tx = if t1.length() > 1.0e-6 { t1.normalize() } else { Builder::square_to(t) };
        let ty = Vec3f::cross(t, tx);
        let mut rad = r0 * (1.0 - 0.15 * su) + 0.09 * (1.0 - smooth(0.0, 0.06, su)).powi(2) + 0.008 * (su * wobble).sin() + 0.04 * smooth(0.97, 1.0, su);
        if scar {
            rad *= 1.012;
        }
        // a ring's scar is tilted a little: it dips on one side (the body just above it the same)
        if lod == 0 && (scar || k == 0) {
            tilt = (r.normal(0.0, 0.012), r.range(0.0, std::f32::consts::TAU));
        }
        let (tl, tph) = if lod == 0 { tilt } else { (0.0, 0.0) };
        for j in 0..=sides {
            let phi = std::f32::consts::TAU * j as f32 / sides as f32;
            let radial = tx * phi.cos() + ty * phi.sin();
            // a slightly lumpy section (two harmonics drifting up the trunk), not a lathe's circle
            let lump = 1.0 + 0.035 * (2.0 * phi + su * 7.0).sin() + 0.02 * (3.0 * phi + 1.3 + su * 11.0).sin();
            let p = c + radial * (rad * lump) + t * (tl * (phi - tph).cos());
            b.vertex(p, radial, BARK, [st, if scar { 1.0 } else { 0.0 }, j as f32 / sides as f32, length - st], false);
        }
    }
    let row = sides as u32 + 1;
    for i in 0..m as u32 - 1 {
        for j in 0..sides as u32 {
            let (a, c) = (first + i * row + j, first + (i + 1) * row + j);
            b.triangle(a, c, c + 1);
            b.triangle(a, c + 1, a + 1);
        }
    }
    let (keep_finest, keep_solid) = (b.finest, b.solid_finest);
    if lod == 0 {
        // the root boss: many short roots leave the swollen foot's lowest 18 cm and dive steeply into the sand within
        // a hand's breadth: a dense dark beard, thicker at the bottom
        let foot = centre[0];
        for _ in 0..r.int(50, 90) {
            let hgt = r.next().powi(3) * 0.18;
            let a0 = r.range(0.0, std::f32::consts::TAU);
            let d = vec3f(a0.cos(), 0.0, a0.sin());
            let rb = interp(hgt / 0.18, &[0.0, 1.0], &[0.24, 0.20]) - 0.01;
            let dive = r.range(55.0, 80.0).to_radians();
            let len = (hgt + 0.03) / dive.sin() + r.range(0.0, 0.02);
            let out = len * dive.cos();
            let p0 = vec3f(foot.x, 0.0, foot.z) + d * rb + UP * hgt;
            let pts = [p0, p0 + d * (out * 0.55) - UP * ((hgt + 0.03) * 0.45) + r.normal3(0.01), p0 + d * out - UP * (hgt + 0.06)];
            let k = r.range(0.7, 1.4);
            let variant = if r.next() < 0.7 { 0.0 } else { 1.0 };
            let jit = r.range(0.8, 1.15);
            b.tube(&pts, &[0.009 * k, 0.008 * k, 0.006 * k], [1.0, 1.0], 4, FIBRE, &|_| [variant, jit, 0.0, 0.0], false);
        }
        // (the roots are a mass under the bole: as fine as a lookup must be for the trunk, not for each root)
        b.finest = keep_finest;
        b.solid_finest = keep_solid;
    }
    (centre[n - 1], unit(dirs[n - 1]))
}

/// The nut's profile (radius, height) about its long axis.
const NUT_PROFILE: [(f32, f32); 8] = [(0.0, -0.14), (0.07, -0.125), (0.115, -0.07), (0.125, 0.0), (0.11, 0.07), (0.07, 0.12), (0.02, 0.145), (0.0, 0.15)];

/// A flower stalk from a leaf's axil at `base`: arcing out and down; its nuts packed round its end, hanging.
fn bunch(r: &mut Rng, b: &mut Builder, base: Vec3f, out: Vec3f, lod: usize) {
    let len = r.range(0.6, 1.0);
    let mut pts = vec![base];
    let mut d = unit(out + UP * 0.25);
    for _ in 0..5 {
        d = turn_toward(d, DOWN, 0.38);
        let next = *pts.last().unwrap() + d * (len / 5.0);
        pts.push(next);
    }
    let rad: Vec<f32> = (0..pts.len()).map(|i| 0.03 - 0.015 * i as f32 / (pts.len() - 1) as f32).collect();
    let jit = r.next();
    b.tube(&pts, &rad, [1.0, 1.0], [5, 4, 3][lod], STALK, &|k| [k as f32 / 5.0, 3.0, 0.5, jit], false);
    let end = pts[pts.len() - 1];
    let k = r.int(4, 13) as usize;
    let mut placed: Vec<Vec3f> = Vec::new();
    let mut tries = 0;
    while placed.len() < k && tries < 200 {
        tries += 1;
        let c = end + unit(r.normal3(1.0) + DOWN * 0.8 + out * 0.3) * r.range(0.05, 0.3);
        if placed.iter().any(|p| (c - *p).length() < 0.21) {
            continue;
        }
        placed.push(c);
    }
    let variant = r.int(0, 3) as f32;
    for c in placed {
        let ax = unit(c - end + DOWN * 0.5 + r.normal3(0.2));
        let sc = r.range(0.85, 1.1);
        let xr = r.normal3(1.0);
        let jit = r.range(0.85, 1.12);
        let s = Vec3f::all(sc);
        b.lathe(&NUT_PROFILE, [8, 6, 4][lod], NUT, [variant, jit, 0.0, 0.0], &frame(c, xr, ax, s), &frame_turn(xr, ax, s));
    }
}

/// Brown fibre sheaths wrapped round the crown's base: `n` ragged curved strips.
fn sheaths(r: &mut Rng, b: &mut Builder, top: Vec3f, axis: Vec3f, n: i32) {
    let x = Builder::square_to(axis);
    let y = Vec3f::cross(axis, x);
    for _ in 0..n {
        let a0 = r.range(0.0, std::f32::consts::TAU);
        let span = r.range(1.6, 2.6);
        let y0 = -r.range(0.1, 0.9);
        let hgt = r.range(0.35, 0.6);
        let m = 7u32;
        let rad = 0.21 + 0.03 * r.next();
        let jit = r.range(0.8, 1.2);
        let first = b.positions.len() as u32;
        let rings: Vec<Vec3f> = (0..m)
            .map(|i| {
                let ph = a0 - 0.5 * span + span * i as f32 / (m - 1) as f32;
                x * ph.cos() + y * ph.sin()
            })
            .collect();
        for ring in &rings {
            // its lower edge ragged
            let lo = top + axis * y0 + *ring * (rad + 0.01) - axis * r.range(0.0, 0.12);
            b.vertex(lo, *ring, FIBRE, [2.0, jit, 0.0, 0.0], false);
        }
        for ring in &rings {
            b.vertex(top + axis * (y0 + hgt) + *ring * (rad - 0.02), *ring, FIBRE, [2.0, jit, 0.0, 0.0], false);
        }
        for i in 0..m - 1 {
            b.triangle(first + i, first + i + 1, first + m + i + 1);
            b.triangle(first + i, first + m + i + 1, first + m + i);
        }
    }
}

/// A coconut palm of `seed` at level of detail `lod` (0 near, 1 middle, 2 far), standing on its own origin (the sand
/// at y = 0), leaning toward +x: 12 to 20 m tall, leaning 8 to 32 degrees, 25 to 35 fronds, the trade wind from +x
/// bending its crown back over it a little (each seed a little off that). Returns the builder (its prototype by
/// `Builder::into_prototype`).
pub fn coconut(seed: u32, lod: usize) -> Builder {
    let lod = lod.min(2);
    let mut r = Rng::new(seed.wrapping_mul(0x9e37_79b9).wrapping_add(101));
    let mut b = Builder::default();
    let height = r.range(12.0, 20.0);
    let lean = r.range(8.0, 32.0);
    let fullness = r.range(0.75, 1.1);
    let nf = ((r.int(30, 39) as f32) * fullness).round() as i32;
    let wind = hdir(270.0 + r.normal(0.0, 20.0));
    // (the trunk, the sheaths and the crown each draw from their own stream, so the levels of detail of one seed
    // share their shape though the nearer ones draw more)
    let mut tr = Rng::new(seed ^ 0x68e3_1da4);
    let (top, tdir) = trunk(&mut tr, &mut b, height, lean, lod);
    let axis = unit(tdir * 0.5 + UP * 0.5);
    // the crown's heart: a knob of sheath fibre
    if lod <= 1 {
        let prof = [(0.19, -0.9), (0.24, -0.4), (0.25, 0.0), (0.2, 0.35), (0.1, 0.6), (0.0, 0.7)];
        let xr = Vec3f::cross(axis, vec3f(0.0, 0.0, 1.0)) + Vec3f::all(1.0e-6);
        b.lathe(&prof, [10, 6][lod], FIBRE, [3.0, 1.0, 0.0, 0.0], &frame(top, xr, axis, Vec3f::all(1.0)), &frame_turn(xr, axis, Vec3f::all(1.0)));
    }
    if lod <= 1 {
        let mut sr = Rng::new(seed ^ 0x1b56_c4e9);
        let n = sr.int(6, 12);
        sheaths(&mut sr, &mut b, top, axis, n);
    }
    let az0 = r.range(0.0, 360.0);
    let wind_amt = r.range(0.15, 0.45);
    for i in 0..nf {
        let age = ((i as f32 + 0.5) / nf as f32 * 0.94 + r.normal(0.0, 0.025)).clamp(0.0, 0.95);
        let az = az0 + 137.5 * i as f32 + r.normal(0.0, 9.0);
        let origin = top + axis * (0.55 - 0.85 * age) + hdir(az) * 0.16;
        // the mature fronds leave flatter and arch out wide before they bend down (a fountain wider than tall); the
        // old ones hang
        let ages = [0.0, 0.1, 0.3, 0.55, 0.8, 0.95];
        let elev = (interp(age, &ages, &[72.0, 50.0, 30.0, 12.0, -10.0, -38.0]) + r.normal(0.0, 7.0)).to_radians();
        let bend = (interp(age, &ages, &[5.0, 30.0, 55.0, 64.0, 72.0, 55.0]) * r.range(0.75, 1.25)).to_radians();
        let len = interp(age, &[0.0, 0.08, 0.3, 1.0], &[2.3, 4.0, 6.0, 6.0]) * r.range(0.85, 1.12) * (height / 16.0).powf(0.15);
        let kink = if age > 0.35 && age < 0.95 && r.next() < 0.1 { Some((r.range(0.3, 0.7), r.range(0.5, 1.2))) } else { None };
        frond(&mut r, &mut b, origin, az, elev, len, bend, age, lod, kink, Some(wind), wind_amt, false);
    }
    // dead fronds hanging against the trunk, broken at the petiole
    for _ in 0..r.int(0, 5) {
        let az = r.range(0.0, 360.0);
        let origin = top - axis * r.range(0.6, 1.0) + hdir(az) * 0.2;
        let len = r.range(3.5, 5.0);
        let elev = r.range(-60.0, -30.0).to_radians();
        let bend = r.range(10.0, 30.0).to_radians();
        let kink = Some((0.08, r.range(0.3, 0.7)));
        frond(&mut r, &mut b, origin, az, elev, len, bend, 1.0, lod, kink, None, 0.0, true);
    }
    if lod <= 1 {
        for _ in 0..r.int(2, 6) {
            let az = az0 + r.range(0.0, 360.0);
            let base = top - axis * r.range(0.15, 0.55) + hdir(az) * 0.22;
            bunch(&mut r, &mut b, base, hdir(az), lod);
        }
    }
    b
}

/// Where the trunk of `coconut(seed, ..)` ends (the crown's heart), in its own frame.
pub fn crown_of(seed: u32) -> Vec3f {
    let line = trunk_of(seed);
    line[line.len() - 1]
}

/// The centre line of the trunk of `coconut(seed, ..)` from its foot to the crown's heart, in its own frame.
pub fn trunk_of(seed: u32) -> Vec<Vec3f> {
    let mut r = Rng::new(seed.wrapping_mul(0x9e37_79b9).wrapping_add(101));
    let height = r.range(12.0, 20.0);
    let lean = r.range(8.0, 32.0);
    let mut tr = Rng::new(seed ^ 0x68e3_1da4);
    trunk_line(&mut tr, height, lean).0
}

/// The prototype of `coconut`.
pub fn coconut_prototype(seed: u32, lod: usize) -> Prototype {
    coconut(seed, lod).into_prototype()
}

/// A value noise round a circle: `turns` (0..1 round) at `cells` cells round, wrapping.
fn round_noise(turns: f32, cells: u32, seed: u32) -> f32 {
    let x = turns.rem_euclid(1.0) * cells as f32;
    let i = x.floor() as u32;
    let f = x - i as f32;
    let f = f * f * (3.0 - 2.0 * f);
    let g = |k: u32| (hash_u32((k % cells) ^ seed.wrapping_mul(0x9e37_79b9)) >> 8) as f32 / 16_777_216.0;
    g(i) * (1.0 - f) + g(i + 1) * f
}

/// A number of a leaflet's own (0..1) spread into three more.
fn split(own: f32) -> (f32, f32, f32) {
    let h = hash_u32((own * 16_777_216.0) as u32 ^ 0x51ed_270b);
    ((h & 0x3ff) as f32 / 1023.0, ((h >> 10) & 0x3ff) as f32 / 1023.0, ((h >> 20) & 0x3ff) as f32 / 1023.0)
}

/// The light a leaf passes from its back to its front, `share` of it, each channel by its pass on the leaf's albedo
/// (`LIVE_PASS`, `DRY_PASS`). A coconut leaflet is thick and waxy: about 8 % in green passes (share 0.3); the rest of a
/// crown's darkness inside is its own leaves', which the scene casts through its leaf grid.
fn through(albedo: Vec3f, share: f32, pass: Vec3f) -> Vec3f {
    let t = |a: f32, k: f32| (a * k).clamp(0.0, 1.0).powf(0.8) * share;
    vec3f(t(albedo.x, pass.x), t(albedo.y, pass.y), t(albedo.z, pass.z))
}

/// A live leaflet's pass by channel: its chlorophyll eats red as well as blue, so it passes about twice as much green as
/// red and little blue (a mature leaflet at share 0.3: 0.046 / 0.078 / 0.021, green over red 1.7, blue over red 0.45).
/// Against the sun a frond glows green, not yellow; under a covered sky the leaf's own light (its front and its back)
/// is the real coconut leaflet's green over red, 1.22, where a red-heavy pass made it 1.07 (build 7 D2).
const LIVE_PASS: Vec3f = Vec3f { x: 0.80, y: 1.25, z: 0.61 };
/// A dead leaflet's: its pigment gone, it passes its own straw colour, yellow (a yellowing frond and a browned tip
/// move toward it: `surface`).
const DRY_PASS: Vec3f = Vec3f { x: 1.35, y: 1.25, z: 0.45 };
/// A live leaflet's waxy coat at normal incidence: a cuticle's wax (index about 1.5) mirrors 0.04, a little more with
/// its dust, and at its roughness an edge-on leaflet still mirrors little (`mesh_pass::mirrored`), so the crowns take no
/// silvery rims. Under a covered sky its sheen as drawn is 0.020 of the grey card against the real coconut leaflet's
/// 0.024-0.033 at Zanzibar, but the drawn sheen takes the crown's openness straight up (`MeshScene::sky_open`), and
/// by looks along each mirror direction a leaf sees 0.56-0.66 of that: the coat is not what the sheen lacks.
const LIVE_SPECULAR: f32 = 0.05;

/// A palm's surface at a hit, from its material and what its vertices carry.
pub fn surface(at: &SurfacePoint) -> Surface {
    let fade = |scale: f32| 1.0 - ((at.footprint / scale) - 0.5).clamp(0.0, 1.0);
    let q = at.params;
    let seed = at.seed;
    match at.material {
        BARK => {
            // [metres up the trunk, scar, turns round it, metres to its top]
            let (s, scar, turns, to_top) = (q[0], q[1], q[2], q[3]);
            let length = (s + to_top).max(0.1);
            let su = s / length;
            // rain streaks run down it (round its circumference), blotches of weathering and lichen
            let streak = round_noise(turns, 14, seed ^ 0x3c6e_f372);
            let blot = value2(s / 0.35 + turns * std::f32::consts::TAU * 3.1, 0.37, seed ^ 0x1b87_3593);
            let tone = (0.86 + 0.22 * streak) * (0.9 + 0.2 * blot);
            let mut c = vec3f(0.23, 0.215, 0.195) * tone;
            if blot > 0.72 {
                c = vec3f(c.x * 1.15, c.y * 1.15, c.z * 1.08);
            }
            // finer weathering, faded where the lookup is coarser than it
            let p = at.local;
            c = c * (1.0 + 0.12 * (value3(p.x * 9.0, p.y * 3.0, p.z * 9.0, seed ^ 0x2f) - 0.5) * fade(0.08));
            let top = smooth(0.88, 1.0, su);
            c = c * (1.0 - top) + vec3f(0.27, 0.22, 0.15) * top;
            let foot = 1.0 - smooth(0.0, 0.05, su);
            c = c * (1.0 - 0.35 * foot) + vec3f(0.24, 0.20, 0.15) * (0.35 * foot);
            c = c * (1.0 - scar * (0.2 - 0.15 * (1.0 - smooth(0.0, 0.08, su))));
            // sand blown and splashed onto the lowest half metre, patchy round the trunk
            let dust = (1.0 - smooth(0.0, 0.55, s)) * (0.45 + 0.55 * blot) * 0.7;
            c = c * (1.0 - dust) + vec3f(0.52, 0.45, 0.34) * dust;
            Surface { albedo: c, normal: at.n, rough: 0.9, specular: 0.02, translucent: Vec3f::default() }
        }
        LEAF | DRY if q[1] < 1.5 => {
            // a leaflet: [along, side, colour age, its own number]
            let (t, age) = (q[0], q[2]);
            let (j, g, tb) = split(q[3]);
            let jit = 0.88 + 0.24 * j;
            let base = age_colour(age);
            let col = vec3f(base.x * jit, base.y * jit * (0.97 + 0.06 * g), base.z * jit);
            let tb = (0.35 * tb + 0.6 * smooth(0.5, 0.95, age)).clamp(0.0, 1.0);
            let tip = col * (1.0 - tb) + TIP_BROWN * tb;
            let m = ((t - 0.5) / 0.5).clamp(0.0, 1.0);
            let albedo = col * (1.0 - m) + tip * m;
            if at.material == LEAF {
                // (only green tissue passes green: a frond yellowing with age (`AGE_C` from 0.72) loses its chlorophyll
                // toward the dead leaflet's straw pass it takes at 0.9, and its browned tip passes as the dead do)
                let dry = 1.0 - (1.0 - smooth(0.72, 0.9, age)) * (1.0 - tb * m);
                let pass = LIVE_PASS * (1.0 - dry) + DRY_PASS * dry;
                Surface { albedo, normal: at.n, rough: 0.35, specular: LIVE_SPECULAR, translucent: through(albedo, 0.3, pass) }
            } else {
                Surface { albedo, normal: at.n, rough: 0.6, specular: 0.02, translucent: through(albedo, 0.1, DRY_PASS) }
            }
        }
        STALK | DEAD => {
            // a rachis (its colour from its frond's age: pale yellow-green to straw) or a flower stalk
            let jit = 0.92 + 0.16 * q[3];
            let c = if q[1] > 2.5 { vec3f(0.30, 0.26, 0.13) } else { Vec3f::min_componentwise(age_colour(q[2]) * vec3f(1.7, 1.5, 1.6) + Vec3f::all(0.03), Vec3f::all(0.6)) };
            let (rough, specular) = if at.material == DEAD { (0.6, 0.02) } else { (0.45, 0.04) };
            Surface { albedo: c * jit, normal: at.n, rough, specular, translucent: Vec3f::default() }
        }
        NUT => {
            let c = [vec3f(0.12, 0.17, 0.035), vec3f(0.33, 0.22, 0.05), vec3f(0.20, 0.11, 0.05)][(q[0] as usize).min(2)];
            Surface { albedo: c * q[1], normal: at.n, rough: 0.3, specular: 0.2, translucent: Vec3f::default() }
        }
        _ => {
            // fibre: the roots (dark, or rusty), the sheaths and the crown's knob, streaked
            let c = [vec3f(0.20, 0.17, 0.14), vec3f(0.30, 0.18, 0.10), vec3f(0.24, 0.17, 0.10), vec3f(0.25, 0.19, 0.11)][(q[0] as usize).min(3)];
            let p = at.local;
            let streak = 1.0 + 0.25 * (value3(p.x * 30.0, p.y * 4.0, p.z * 30.0, seed ^ 0x77) - 0.5) * fade(0.02);
            Surface { albedo: c * (q[1] * streak), normal: at.n, rough: 0.9, specular: 0.02, translucent: Vec3f::default() }
        }
    }
}

/// How many seeds a group's palms are drawn from: each palm is one of them, turned, leaning and sized its own way.
pub const VARIANTS: u32 = 8;
/// No palm of a group stands nearer the camera than this (metres), nor leans its trunk nearer it, nor throws its
/// trunk's shadow nearer where the eye stands.
pub const EYE_CLEAR_M: f32 = 3.0;
/// Nearer than this (metres from the camera) a palm is drawn at level 0, nearer than FAR_M at level 1, past it at 2.
pub const NEAR_M: f32 = 22.0;
pub const FAR_M: f32 = 60.0;

/// A group of palms: the prototypes it needs (numbered from the first it was given) and its instances.
pub struct Group {
    pub prototypes: Vec<Prototype>,
    pub instances: Vec<Instance>,
    /// Each palm's crown heart (the map's frame), in its instance's order.
    pub tops: Vec<Vec3f>,
}

/// Where a group's palms stand (`layout`): the prototypes they need (a variant and a level of detail each) and per palm
/// its prototype among them, its foot, its turn, its size and its own seed. Cheap to make: a scene is built from it
/// (`group`) only when it differs from the one built last (`key`).
pub struct Layout {
    seed: u32,
    wanted: Vec<(u32, usize)>,
    placed: Vec<(usize, Vec3f, f32, f32, u32)>,
}

impl Layout {
    /// The layout as text: two layouts with the same text build the same group.
    pub fn key(&self) -> String {
        let mut key = format!("{}:", self.seed);
        for &(k, foot, turn, scale, own) in &self.placed {
            let (variant, lod) = self.wanted[k];
            key += &format!("{variant},{lod},{:x},{:x},{:x},{:x},{:x},{own};", foot.x.to_bits(), foot.y.to_bits(), foot.z.to_bits(), turn.to_bits(), scale.to_bits());
        }
        key
    }
}

/// `count` palms in a band along a line `length` metres long through `centre` (the map's frame) at the heading `yaw`
/// (radians, as `Instance::standing` turns: 0 runs along z), spaced unevenly, some in clumps of two or three, standing
/// up to 9 m behind the line and leaning out over it toward the side the heading turns right to (+x for a line along
/// z), each its own way within 25 degrees, each one of VARIANTS seeds of `seed`, a little taller or shorter; none
/// within EYE_CLEAR_M of the camera nor leaning over it, and, when the sun (`sun`, unit) is up, no crown in the line
/// from the eye to it and no trunk between it and the eye's surroundings; a palm slid off its place for them keeps a
/// clump's gap from the others. Each stands on `ground(x, z)`; its level of detail by its distance.
pub fn layout(seed: u32, count: usize, length: f32, centre: Vec3f, yaw: f32, sun: Option<Vec3f>, ground: &dyn Fn(f32, f32) -> f32) -> Layout {
    let mut r = Rng::new(seed.wrapping_mul(0x2c1b_3c6d).wrapping_add(7));
    let along = vec3f(yaw.sin(), 0.0, yaw.cos());
    let across = vec3f(yaw.cos(), 0.0, -yaw.sin());
    let count = count.max(1);
    let length = length.max(1.0);
    // places along the line: uneven gaps, a clump now and then
    let mut at = Vec::with_capacity(count);
    let gap = length / count as f32;
    let mut u = -0.5 * length + r.range(0.0, 0.5) * gap;
    for _ in 0..count {
        at.push(u);
        u += if r.next() < 0.3 { r.range(1.2, 2.6) } else { r.range(0.6, 1.6) * gap };
    }
    // (spread back over the line's length when the gaps ran past it)
    let span = (at[count - 1] - at[0]).max(1.0e-3);
    let fit = if span > length { length / span } else { 1.0 };
    let mut wanted: Vec<(u32, usize)> = Vec::new();
    let mut placed = Vec::with_capacity(count);
    // (each palm's foot as placed, and whether it slid off its place)
    let mut stood: Vec<(Vec3f, bool)> = Vec::with_capacity(count);
    let apart = 1.2 * fit;
    for &a in &at {
        let a = -0.5 * length + (a - at[0]) * fit;
        let mut foot = centre + along * a - across * r.range(0.0, 9.0);
        let flat = vec3f(foot.x, 0.0, foot.z);
        if flat.length() < EYE_CLEAR_M {
            foot += along * (EYE_CLEAR_M - flat.length() + 1.0);
        }
        let lean = 25.0f32.to_radians() * r.range(-1.0, 1.0);
        let dir = across * lean.cos() + along * lean.sin();
        let turn = (-dir.z).atan2(dir.x);
        let variant = hash_u32(seed ^ (placed.len() as u32).wrapping_mul(0x85eb_ca6b)) % VARIANTS;
        let scale = r.range(0.85, 1.15);
        // the eye's surroundings are kept clear and the sun's line from the eye open: a palm whose trunk passes
        // within EYE_CLEAR_M of the camera (leaning over it), whose crown stands in the line to the sun (a ball round
        // its heart as wide as its fronds reach: a map whose sun is hidden behind fronds lights nothing) or whose trunk
        // stands between the sun and the eye's surroundings (its shadow on the ground within EYE_CLEAR_M of where the
        // eye stands: the crown above it clears the line, but the trunk rises in front of the sun and its shadow runs
        // across the eye's feet, a dark band round the map's foot) slides along the line, a step either way and
        // farther, until it stands clear
        let line = trunk_of(seed.wrapping_mul(31).wrapping_add(variant));
        let heart = line[line.len() - 1];
        let reach = 6.5 * scale;
        let floor = ground(0.0, 0.0);
        let sun = sun.filter(|s| s.y > 0.0);
        // how far a foot `f` breaks each rule, more than 0 where it does: its trunk's nearest pass by the camera; its
        // nearness to the palms placed before it, if it or that palm slid (the layout's own smallest gap, a clump's,
        // so a palm slid off its place never stands in another's trunk); and the sun's line and the trunk's shadow
        let breaks = |f: Vec3f, slid: bool| -> [f32; 3] {
            let at = Instance::standing(0, vec3f(f.x, ground(f.x, f.z), f.z), turn, 0.0, 0.0, scale, 0);
            let eye = EYE_CLEAR_M - nearest(line.iter().map(|&p| at.to_world(p)));
            let crowd = stood.iter().filter(|&&(_, other)| slid || other).map(|(p, _)| apart - vec3f(f.x - p.x, 0.0, f.z - p.z).length()).fold(f32::NEG_INFINITY, f32::max);
            let Some(sun) = sun else { return [eye, crowd, f32::NEG_INFINITY] };
            let c = at.to_world(heart);
            let t = c.dot(sun).max(0.0);
            // (the trunk's centre line cast along the sun onto the level of the eye's foot)
            let shadow = nearest(line.iter().map(|&p| {
                let p = at.to_world(p);
                let t = (p.y - floor) / sun.y;
                vec3f(p.x - sun.x * t, 0.0, p.z - sun.z * t)
            }));
            [eye, crowd, (reach - (c - sun * t).length()).max(EYE_CLEAR_M - shadow)]
        };
        let clear = |b: &[f32; 3]| b.iter().all(|v| !(*v > 0.0));
        let worse = |b: &[f32; 3]| b.map(|v| v.max(0.0));
        let mut step = 0;
        let base = foot;
        let mut seen = breaks(foot, false);
        let mut least = (foot, seen);
        while !clear(&seen) && step < 2 * (length as i32 / 3 + 4) {
            step += 1;
            let k = (step + 1) / 2;
            foot = base + along * (3.0 * k as f32 * if step % 2 == 1 { 1.0 } else { -1.0 });
            seen = breaks(foot, true);
            if worse(&seen) < worse(&least.1) {
                least = (foot, seen);
            }
        }
        // no place on its line is clear: it stands where it breaks the rules least, the camera's first, then the
        // spacing, then the sun's
        if !clear(&seen) {
            let [eye, crowd, sky] = worse(&least.1);
            log!("hdri props: palm {} of group {seed} has no clear place on its line; it stands {:.1} m from its own, {eye:.2} m in the camera's clearance, {crowd:.2} m in another palm's, {sky:.2} m in the sun's line or its shadow's", placed.len(), (least.0 - base).length());
            foot = least.0;
        }
        stood.push((foot, foot != base));
        let dist = vec3f(foot.x, 0.0, foot.z).length();
        let lod = if dist < NEAR_M { 0 } else if dist < FAR_M { 1 } else { 2 };
        let key = (variant, lod);
        let k = wanted.iter().position(|w| *w == key).unwrap_or_else(|| {
            wanted.push(key);
            wanted.len() - 1
        });
        let own = hash_u32(seed.wrapping_add(placed.len() as u32 * 7919));
        placed.push((k, vec3f(foot.x, ground(foot.x, foot.z), foot.z), turn, scale, own));
    }
    Layout { seed, wanted, placed }
}

/// How near the line through `points` passes the origin (the camera); infinite for no points.
fn nearest(mut points: impl Iterator<Item = Vec3f>) -> f32 {
    let Some(mut a) = points.next() else { return f32::INFINITY };
    let mut near = a.length();
    for b in points {
        let ab = b - a;
        let s = (-a.dot(ab) / ab.dot(ab).max(1.0e-9)).clamp(0.0, 1.0);
        near = near.min((a + ab * s).length());
        a = b;
    }
    near
}

/// The group of palms `layout` places, its prototypes numbered from `first_prototype` and made over `run`'s workers;
/// None once `cancelled`.
pub fn group(layout: Layout, first_prototype: u32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Group> {
    let Layout { seed, wanted, placed } = layout;
    // the prototypes, a worker each
    let slots: Vec<std::sync::Mutex<Option<Prototype>>> = wanted.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let make = |i: usize| {
        let (variant, lod) = wanted[i];
        let made = coconut_prototype(seed.wrapping_mul(31).wrapping_add(variant), lod);
        if let Ok(mut slot) = slots[i].lock() {
            *slot = Some(made);
        }
    };
    run(wanted.len(), &make);
    let mut prototypes = Vec::with_capacity(wanted.len());
    for (i, slot) in slots.iter().enumerate() {
        // (one a worker skipped is made here, unless the build was called off)
        let made = slot.lock().ok().and_then(|mut s| s.take());
        prototypes.push(match made {
            Some(p) => p,
            None if cancelled() => return None,
            None => {
                let (variant, lod) = wanted[i];
                coconut_prototype(seed.wrapping_mul(31).wrapping_add(variant), lod)
            }
        });
    }
    let instances: Vec<Instance> = placed.into_iter().map(|(k, foot, turn, scale, own)| Instance::standing(first_prototype + k as u32, foot, turn, 0.0, 0.0, scale, own)).collect();
    let tops = instances.iter().map(|i| i.to_world(crown_of(seed.wrapping_mul(31).wrapping_add(wanted[(i.prototype - first_prototype) as usize].0)))).collect();
    Some(Group { prototypes, instances, tops })
}
