//! Power lines as things standing in the scene: the lattice transmission tower of the "barrel" type (a double circuit
//! on three levels of cross-arms, the common tower of a high-voltage line across open country) and the conductors and
//! earth wire it carries to the towers either side, all made in code.
//!
//! A tower is first a list of members, each with its two ends, its flange width, its kind (leg, chord, brace,
//! horizontal, lacing, plan bracing, redundant) and the side its angle section opens to, plus the gusset plates at its
//! joints, the insulator strings and the concrete stubs it stands on. How it is drawn is chosen apart from that:
//! - near (`Tower::prototype`): every member an angle bar of two flanges, the plates as flat faces, the strings as
//!   round rods, the stubs as blocks: a mesh the scene casts, so the tower shades itself and casts its shadow;
//! - far (`Tower::lines`): every member a thin line its true width (the redundant members left out from
//!   FAR_LINES_M, the plan bracing, the horizontals and the arms' lacing as well from FARTHEST_M), drawn by its area.
//! The wires (`span`) are always thin lines: catenaries cut into straight pieces.
//!
//! The members' surface is galvanised steel worked out per hit (`surface`): dull zinc grey, each member a little
//! lighter or darker and a few with a rust bloom, the whole tower warmer as it weathers, darker within a hand's width
//! of its joints (the bolts, the gussets' overlap, the dirt that collects there), with a little rust at the bolts and
//! a soil stain at its feet.
use makepad_draw::*;

use super::mesh_build::Builder;
use super::mesh_scene::{Instance, Prototype, Surface, SurfacePoint, ThinLine};
use super::noise::{hash_u32, value3};

/// The materials a tower and its wires are marked with (`surface`); after the props' own (props.rs).
pub const STEEL: u8 = 3;
pub const PLATE: u8 = 4;
pub const GLASS: u8 = 5;
pub const STUB: u8 = 6;
pub const CONDUCTOR: u8 = 7;
pub const EARTH_WIRE: u8 = 8;

/// From this far from the camera (metres) a tower is drawn as thin lines, not as its mesh: its bracing is a tenth of a
/// texel of a 2048 map there, which a lookup's rays would meet only by chance.
pub const FAR_LINES_M: f32 = 150.0;
/// From this far its plan bracing, its horizontals and its arms' lacing are left out too: the outline is what reads.
pub const FARTHEST_M: f32 = 700.0;
/// A bundle of conductors is drawn as its sub-conductors on a span passing nearer than this; farther, one line as wide
/// as the bundle carries it.
const BUNDLE_NEAR_M: f32 = 120.0;

/// A seeded stream of numbers in [0, 1).
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Rng {
        Rng(hash_u32(seed ^ 0x9e37_79b9))
    }

    fn next(&mut self) -> f32 {
        self.0 = hash_u32(self.0.wrapping_add(0x6d2b_79f5));
        (self.0 >> 8) as f32 / 16_777_216.0
    }

    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

/// What a member is in the tower (how a far drawing keeps or leaves it).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Leg,
    Chord,
    Brace,
    Horizontal,
    Lace,
    Plan,
    Redundant,
}

/// One member: its ends, its flange width, its kind, the side its section opens to and whether its heel lies on its
/// line (a leg at a corner, an arm's chord).
#[derive(Clone, Copy, Debug)]
struct Member {
    a: Vec3f,
    b: Vec3f,
    flange: f32,
    kind: Kind,
    inward: Vec3f,
    heel: bool,
}

/// Where a tower's conductors hang, in its own frame: for each circuit's side (-1, +1) and arm level, the point the span
/// toward -z attaches to and the point toward +z (one point for a suspension string).
#[derive(Clone, Copy, Debug)]
struct Attach {
    side: i32,
    level: usize,
    ends: [Vec3f; 2],
}

/// A lattice tower in its own frame (metres, y up, standing on y = 0 at the origin; its line runs along z and its arms
/// reach along x).
pub struct Tower {
    pub height: f32,
    pub tension: bool,
    /// The tower's weathering, 0 fresh zinc to 1 dull and warm.
    pub weather: f32,
    members: Vec<Member>,
    plates: Vec<([Vec3f; 4], Vec3f)>,
    strings: Vec<(Vec3f, Vec3f)>,
    jumpers: Vec<Vec<Vec3f>>,
    stubs: Vec<(Vec3f, f32, f32)>,
    attach: Vec<Attach>,
    earth: Vec3f,
    /// The sub-conductors of a bundle, across the line (x, y) from the attach point.
    bundle: Vec<(f32, f32)>,
}

/// The tower's half-width at height `y` (its legs' corners at +-this in x and in z): the taper from the feet to the
/// body at `yw`, the body narrowing a little to the top arm, then to the earth-wire peak.
fn half_width(h: f32, yw: f32, b0: f32, bw: f32, bt: f32, y: f32) -> f32 {
    let knots = [(0.0, b0), (yw, bw), (0.9 * h, bt), (h, 0.012 * h)];
    for k in 0..3 {
        let ((y0, w0), (y1, w1)) = (knots[k], knots[k + 1]);
        if y <= y1 || k == 2 {
            let t = ((y - y0) / (y1 - y0).max(1.0e-6)).clamp(0.0, 1.0);
            return w0 + (w1 - w0) * t;
        }
    }
    b0
}

/// Joints from `y0` to `y1` on panels about `ratio` times the face's width tall, evened out by the width so the last
/// panel is no stub.
fn panel_levels(y0: f32, y1: f32, width_at: &dyn Fn(f32) -> f32, ratio: f32) -> Vec<f32> {
    let mut out = vec![y0];
    let mut y = y0;
    loop {
        let step = (ratio * width_at(y)).max(0.6);
        if y + step >= y1 - 0.35 * step {
            break;
        }
        y += step;
        out.push(y);
    }
    out.push(y1);
    let n = out.len() - 1;
    if n > 1 {
        let widths: Vec<f32> = out[..n].iter().map(|&v| width_at(v)).collect();
        let total: f32 = widths.iter().sum();
        let mut acc = 0.0;
        for (i, w) in widths.iter().enumerate() {
            out[i] = y0 + (y1 - y0) * acc / total;
            acc += w;
        }
        out[n] = y1;
    }
    out
}

fn unit(v: Vec3f) -> Vec3f {
    let l = v.length();
    if l > 1.0e-12 { v * (1.0 / l) } else { v }
}

impl Tower {
    /// A barrel tower from its seed: `height` metres (32 to 54 from the seed when None), a tension tower (its strings
    /// along the line either side of each arm, a jumper loop hung between them) or a suspension one (one string
    /// hanging from each arm). The seed sets its proportions within the type's, its panels, its weathering, each
    /// member's tone and its stubs.
    pub fn barrel(seed: u32, height: Option<f32>, tension: bool) -> Tower {
        let mut r = Rng::new(seed);
        let roll = r.next();
        let h = height.unwrap_or(32.0 + 22.0 * roll);
        // the voltage from the height: the strings' length and the bundle
        let (ls, bundle) = if h < 36.0 {
            (1.4, vec![(0.0, 0.0)])
        } else if h < 46.0 {
            (2.5, vec![(-0.2, 0.0), (0.2, 0.0)])
        } else {
            (4.0, vec![(-0.2, 0.2), (0.2, 0.2), (-0.2, -0.2), (0.2, -0.2)])
        };
        let b0 = (if tension { 0.15 } else { 0.11 }) * h * r.range(0.95, 1.05);
        let yw = r.range(0.48, 0.55) * h;
        let bw = r.range(0.032, 0.038) * h;
        let bt = bw * r.range(0.82, 0.9);
        let arms = [(0.63 * h, 0.18 * h), (0.765 * h, 0.22 * h), (0.90 * h, 0.16 * h)];
        let leg_f = (0.0055 * h).clamp(0.13, 0.25);
        let taper_panels = 4 + (r.next() * 2.0) as usize;
        let weather = weathering(seed);
        let hw = |y: f32| half_width(h, yw, b0, bw, bt, y);
        let signs = [(1.0f32, 1.0f32), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)];
        let corner = |i: usize, y: f32| vec3f(signs[i].0 * hw(y), y, signs[i].1 * hw(y));
        let (f_ch, f_br, f_red) = (0.6 * leg_f, 0.42 * leg_f, 0.3 * leg_f);
        let mut members: Vec<Member> = Vec::new();
        let mut plates = Vec::new();
        let mut add = |a: Vec3f, b: Vec3f, flange: f32, kind: Kind, inward: Vec3f, heel: bool| members.push(Member { a, b, flange, kind, inward, heel });

        // the joints: taper panels shrinking upward (a geometric run), then the body's panels landing on the arms'
        // chords, then the peak's two
        let q = 0.8f32;
        let wsum: f32 = (0..taper_panels).map(|k| q.powi(k as i32)).sum();
        let mut levels: Vec<f32> = Vec::new();
        let mut acc = 0.0;
        for k in 0..taper_panels {
            levels.push(yw * acc / wsum);
            acc += q.powi(k as i32);
        }
        let depth = (0.065 * h).clamp(1.4, 3.2);
        let mut keys = vec![yw];
        for &(ay, _) in &arms {
            keys.push(ay - depth);
            keys.push(ay);
        }
        keys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        keys.dedup_by(|a, b| (*a - *b).abs() < 1.0e-4);
        levels.push(keys[0]);
        for pair in keys.windows(2) {
            let body = panel_levels(pair[0], pair[1], &|y| 2.0 * hw(y), 1.1);
            levels.extend_from_slice(&body[1..]);
        }
        let top_arm = arms[2].0;
        levels.push(top_arm + 0.55 * (h - top_arm));
        levels.push(h - 0.6);
        levels.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        levels.dedup_by(|a, b| (*a - *b).abs() < 1.0e-4);

        // the legs, joint to joint, heel out at each corner
        for i in 0..4 {
            for pair in levels.windows(2) {
                let (c0, c1) = (corner(i, pair[0]), corner(i, pair[1]));
                add(c0, c1, if pair[1] <= yw + 1.0e-4 { leg_f } else { leg_f * 0.8 }, Kind::Leg, vec3f(-c0.x, 0.0, -c0.z), true);
            }
        }
        // each face of each panel: an X from corner to corner, a horizontal at its top joint, gusset plates where they
        // meet the legs, and in the wide taper panels the redundant members (and a horizontal through the crossing)
        for i in 0..4 {
            let j = (i + 1) % 4;
            for pair in levels.windows(2) {
                let (y0, y1) = (pair[0], pair[1]);
                let (a0, b0_, a1, b1) = (corner(i, y0), corner(j, y0), corner(i, y1), corner(j, y1));
                let mid = (a0 + b0_ + a1 + b1) * 0.25;
                let inward = vec3f(-mid.x, 0.0, -mid.z);
                add(a0, b1, f_br, Kind::Brace, inward, false);
                add(b0_, a1, f_br, Kind::Brace, inward, false);
                let g = 6.0 * f_br;
                for (joint, up, diag, across) in [(a0, a1, b1, b0_), (b0_, b1, a1, a0), (a1, a0, b0_, b1), (b1, b0_, a0, a1)] {
                    let (lu, dd, hz) = (unit(up - joint), unit(diag - joint), unit(across - joint));
                    plates.push(([joint, joint + lu * g, joint + dd * g, joint + hz * (g * 0.8)], unit(-inward)));
                }
                add(a1, b1, f_br * 0.9, Kind::Horizontal, inward, false);
                let (w0, w1) = ((b0_ - a0).length(), (b1 - a1).length());
                if y1 <= yw + 1.0e-4 && w0 > 3.0 {
                    // the diagonals cross this far up the trapezoid
                    let t = w0 / (w0 + w1);
                    let (ax, bx) = (a0 + (a1 - a0) * t, b0_ + (b1 - b0_) * t);
                    if w0 > 7.0 {
                        add(ax, bx, f_red, Kind::Redundant, inward, false);
                    }
                    for (l0, l1, d0, d1) in [(a0, a1, b1, b0_), (b0_, b1, a1, a0)] {
                        let lx = l0 + (l1 - l0) * t;
                        let (lo, hi) = ((l0 + lx) * 0.5, (lx + l1) * 0.5);
                        add(lo, l0 + (d0 - l0) * (0.5 * t), f_red, Kind::Redundant, inward, false);
                        add(hi, l1 + (d1 - l1) * (0.5 * (1.0 - t)), f_red, Kind::Redundant, inward, false);
                    }
                }
            }
        }
        // plan bracing (an X across the square) at the waist and at every arm's top and bottom chords
        let mut plan_at = vec![yw];
        for &(ay, _) in &arms {
            plan_at.push(ay);
            plan_at.push(ay - depth);
        }
        for y in plan_at {
            add(corner(0, y), corner(2, y), f_red, Kind::Plan, vec3f(0.0, 1.0, 0.0), false);
            add(corner(1, y), corner(3, y), f_red, Kind::Plan, vec3f(0.0, 1.0, 0.0), false);
        }
        // the earth-wire peak: four short legs to the point at the top
        let top = vec3f(0.0, h, 0.0);
        for (i, s) in signs.iter().enumerate() {
            add(corner(i, h - 0.6), top + vec3f(s.0 * 0.12, 0.0, s.1 * 0.12), leg_f * 0.6, Kind::Leg, vec3f(-s.0, 0.0, -s.1), true);
        }

        // the cross-arms: four chords (the top two level, the bottom two rising to the tip), Warren lacing on the front
        // and back, zigzag lacing on the top and bottom, a vertical at the tip; then the strings and the conductors'
        // points
        let mut rj = Rng::new(seed.wrapping_add(5));
        let mut strings = Vec::new();
        let mut jumpers = Vec::new();
        let mut attach = Vec::new();
        for (level, &(ay, reach)) in arms.iter().enumerate() {
            for side in [1.0f32, -1.0] {
                let root_t = [1.0f32, -1.0].map(|z| vec3f(side * hw(ay), ay, z * hw(ay)));
                let root_b = [1.0f32, -1.0].map(|z| vec3f(side * hw(ay - depth), ay - depth, z * hw(ay - depth)));
                let (tip_d, tip_z) = (0.45, 0.22);
                let tip_t = [1.0f32, -1.0].map(|z| vec3f(side * reach, ay, z * tip_z));
                let tip_b = [1.0f32, -1.0].map(|z| vec3f(side * reach, ay - tip_d, z * tip_z));
                let axis_in = |p: Vec3f| vec3f(0.0, (ay - depth * 0.5) - p.y, -p.z);
                for k in 0..2 {
                    add(root_t[k], tip_t[k], f_ch, Kind::Chord, axis_in(root_t[k]), true);
                    add(root_b[k], tip_b[k], f_ch, Kind::Chord, axis_in(root_b[k]), true);
                }
                let length = reach - hw(ay);
                let panels = ((length / (0.9 * depth).max(0.8)).round() as usize).max(2);
                let at = |ends: &[Vec3f; 2], roots: &[Vec3f; 2], t: f32| [0, 1].map(|z| roots[z] + (ends[z] - roots[z]) * t);
                for k in 1..=panels {
                    let (t0, t1) = ((k - 1) as f32 / panels as f32, k as f32 / panels as f32);
                    let (qt, qb, pt, pb) = (at(&tip_t, &root_t, t0), at(&tip_b, &root_b, t0), at(&tip_t, &root_t, t1), at(&tip_b, &root_b, t1));
                    for z in 0..2 {
                        let (a, b) = if k % 2 == 1 { (qt[z], pb[z]) } else { (qb[z], pt[z]) };
                        add(a, b, f_br * 0.85, Kind::Lace, vec3f(0.0, 0.0, if a.z > 0.0 { -1.0 } else { 1.0 }), false);
                    }
                    let (a, b) = if k % 2 == 1 { (qt[0], pt[1]) } else { (qt[1], pt[0]) };
                    add(a, b, f_red, Kind::Lace, vec3f(0.0, -1.0, 0.0), false);
                    let (a, b) = if k % 2 == 1 { (qb[1], pb[0]) } else { (qb[0], pb[1]) };
                    add(a, b, f_red, Kind::Lace, vec3f(0.0, 1.0, 0.0), false);
                    if k == panels {
                        for z in 0..2 {
                            add(pt[z], pb[z], f_br, Kind::Lace, vec3f(0.0, 0.0, if pt[z].z > 0.0 { -1.0 } else { 1.0 }), false);
                        }
                    }
                }
                let hang = vec3f(side * (reach - 0.15), ay - tip_d, 0.0);
                if !tension {
                    let low = hang - vec3f(0.0, ls, 0.0);
                    strings.push((hang, low));
                    attach.push(Attach { side: side as i32, level, ends: [low, low] });
                } else {
                    // two strings along the line, drooping a little under the pull, and the jumper loop hung between
                    // their ends, swung a little out
                    let mut ends = [Vec3f::default(); 2];
                    for (e, z) in [-1.0f32, 1.0].iter().enumerate() {
                        let a = hang + vec3f(0.0, -0.15, z * 0.25);
                        let b = a + vec3f(0.0, -0.1 * ls, z * (ls + 0.6));
                        strings.push((a, b));
                        ends[e] = b;
                    }
                    let sag = rj.range(1.5, 2.2) + 0.3 * ls;
                    let mut loop_pts = catenary(ends[0], ends[1], sag, 14);
                    let n = loop_pts.len();
                    for (i, p) in loop_pts.iter_mut().enumerate() {
                        p.x += side * 0.4 * (std::f32::consts::PI * i as f32 / (n - 1) as f32).sin();
                    }
                    jumpers.push(loop_pts);
                    attach.push(Attach { side: side as i32, level, ends });
                }
            }
        }
        // the stubs: a concrete block at each foot standing a little out of the ground
        let mut rs = Rng::new(seed.wrapping_add(9));
        let stubs = (0..4).map(|i| (corner(i, 0.0), rs.range(0.55, 0.8), rs.range(0.1, 0.3))).collect();
        Tower { height: h, tension, weather, members, plates, strings, jumpers, stubs, attach, earth: top + vec3f(0.0, 0.05, 0.0), bundle }
    }

    /// The tower as a mesh in its own frame: the members angle bars (each marked with its distances from its two ends,
    /// so its surface knows its joints), the gusset plates, the strings round rods, the stubs blocks. The jumper loops
    /// are wires (`lines`).
    pub fn prototype(&self) -> Prototype {
        let mut b = Builder::default();
        for m in &self.members {
            b.mark_along(STEEL, m.a, m.b);
            b.angle(m.a, m.b, m.flange, m.inward, m.heel);
        }
        b.mark(PLATE, [0.0; 4]);
        for (corners, normal) in &self.plates {
            b.quad(*corners, *normal);
        }
        for &(a, c) in &self.strings {
            b.mark_along(GLASS, a, c);
            // (open at its ends: a flat glass end would mirror the sun as no string of discs does)
            b.rod(a, c, 0.11, 8, false);
        }
        b.mark(STUB, [0.0; 4]);
        for &(p, side, up) in &self.stubs {
            b.block(vec3f(p.x, -0.3, p.z), vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), [-0.5 * side, 0.5 * side], 0.5 * side, [0.0, up + 0.3], (0.0, 0.0), 0.0);
        }
        b.into_prototype()
    }

    /// The tower's thin lines set down as `inst`: with `mesh` the jumper loops alone (the mesh carries the rest),
    /// otherwise every member (but the redundant ones; from FARTHEST_M the plan bracing, the horizontals and the arms'
    /// lacing too) and the strings as well. Each line its own id from `next_id`.
    pub fn lines(&self, inst: &Instance, mesh: bool, farthest: bool, next_id: &mut u32, out: &mut Vec<ThinLine>) {
        let push = |a: Vec3f, b: Vec3f, wide: f32, material: u8, id: u32, out: &mut Vec<ThinLine>| {
            let len = (b - a).length();
            out.push(ThinLine { a: inst.to_world(a), b: inst.to_world(b), wide: wide * inst.size(), material, params: [0.5 * len, 0.5 * len], seed: inst.seed, id });
        };
        for loop_pts in &self.jumpers {
            for pair in loop_pts.windows(2) {
                push(pair[0], pair[1], 0.03, CONDUCTOR, *next_id, out);
            }
            *next_id += 1;
        }
        if mesh {
            return;
        }
        for m in &self.members {
            let keep = match m.kind {
                Kind::Redundant => false,
                Kind::Plan | Kind::Horizontal | Kind::Lace => !farthest,
                _ => true,
            };
            if keep {
                // an angle bar seen from any side is about a flange and a quarter across
                push(m.a, m.b, m.flange * 1.25, STEEL, *next_id, out);
                *next_id += 1;
            }
        }
        for &(a, c) in &self.strings {
            push(a, c, 0.2, GLASS, *next_id, out);
            *next_id += 1;
        }
    }

    /// The points a span's conductors hang from, set down as `inst`: (side, level, the point toward -z, toward +z).
    fn attach_world(&self, inst: &Instance) -> Vec<(i32, usize, [Vec3f; 2])> {
        self.attach.iter().map(|a| (a.side, a.level, a.ends.map(|p| inst.to_world(p)))).collect()
    }
}

/// `n` + 1 points of a chain hung from `p` to `q` sagging `sag` metres under the straight line between them at its
/// middle: a catenary (cosh) solved for that sag, tilted onto the line between the two heights.
pub fn catenary(p: Vec3f, q: Vec3f, sag: f32, n: usize) -> Vec<Vec3f> {
    let level = vec3f(q.x - p.x, 0.0, q.z - p.z).length().max(1.0e-3);
    // the parameter a of a(cosh(x/a) - 1) that sags `sag` at the middle of a span `level` long (bisection on a log
    // scale: the sag falls as a grows)
    let (mut lo, mut hi) = (level * 1.0e-3, level * 1.0e4);
    let drop = |a: f32| a * ((0.5 * level / a).cosh() - 1.0);
    if sag > 0.0 {
        for _ in 0..60 {
            let mid = (lo * hi).sqrt();
            if drop(mid) > sag {
                lo = mid;
            } else {
                hi = mid;
            }
        }
    }
    let a = (lo * hi).sqrt();
    (0..=n)
        .map(|i| {
            let s = i as f32 / n as f32;
            let chord = p + (q - p) * s;
            let x = (s - 0.5) * level;
            let below = if sag > 0.0 { drop(a) - a * ((x / a).cosh() - 1.0) } else { 0.0 };
            chord - vec3f(0.0, below, 0.0)
        })
        .collect()
}

/// One span's wires from `from` to `to` (their towers set down as `fi`, `ti`; `to` the next along +z of `from`): each
/// conductor (matched by its side and arm level) from `from`'s +z point to `to`'s -z point, and the earth wire from
/// peak to peak, sagging `sag_share` of the span (the earth wire 0.85 of it). A bundle is its sub-conductors where the
/// span passes within BUNDLE_NEAR_M of the camera, one line as wide as the bundle beyond. Each wire its own id.
#[allow(clippy::too_many_arguments)]
pub fn span(from: &Tower, fi: &Instance, to: &Tower, ti: &Instance, sag_share: f32, seed: u32, next_id: &mut u32, out: &mut Vec<ThinLine>) {
    let (pa, pb) = (from.attach_world(fi), to.attach_world(ti));
    let mut wire = |p: Vec3f, q: Vec3f, sag: f32, wide: f32, material: u8, out: &mut Vec<ThinLine>| {
        let level = vec3f(q.x - p.x, 0.0, q.z - p.z).length();
        let pieces = ((level / 6.0) as usize).clamp(24, 90);
        let pts = catenary(p, q, sag, pieces);
        for pair in pts.windows(2) {
            out.push(ThinLine { a: pair[0], b: pair[1], wide, material, params: [0.0, 0.0], seed, id: *next_id });
        }
        *next_id += 1;
    };
    // the camera's nearest approach to the straight line between two points
    let near = |p: Vec3f, q: Vec3f| {
        let u = q - p;
        let t = (-p.dot(u) / u.dot(u).max(1.0e-6)).clamp(0.0, 1.0);
        (p + u * t).length()
    };
    for &(side, level, ends) in &pa {
        let Some(&(_, _, other)) = pb.iter().find(|b| b.0 == side && b.1 == level) else { continue };
        let (p, q) = (ends[1], other[0]);
        let length = vec3f(q.x - p.x, 0.0, q.z - p.z).length();
        let sag = sag_share * length;
        if from.bundle.len() > 1 && near(p, q) < BUNDLE_NEAR_M {
            let across = fi.dir_to_world(vec3f(1.0, 0.0, 0.0));
            for &(bx, by) in &from.bundle {
                let off = across * bx + vec3f(0.0, by, 0.0);
                wire(p + off, q + off, sag, 0.03, CONDUCTOR, out);
            }
        } else {
            wire(p, q, sag, if from.bundle.len() > 1 { 0.03 * 1.6 } else { 0.03 }, CONDUCTOR, out);
        }
    }
    let (pe, qe) = (fi.to_world(from.earth), ti.to_world(to.earth));
    let length = vec3f(qe.x - pe.x, 0.0, qe.z - pe.z).length();
    wire(pe, qe, 0.85 * sag_share * length, 0.018, EARTH_WIRE, out);
}

/// A tower's weathering from its seed: 0 fresh zinc to 1 dull and warm, most towers well on the way.
pub fn weathering(seed: u32) -> f32 {
    Rng::new(seed ^ 0x5bd1_e995).next().powf(0.7)
}

/// A tower's and its wires' surface at a hit (or a thin line's point): galvanised steel weathered as its tower's seed
/// says (`weathering`), the glass of the strings, the concrete of the stubs, the conductors' weathered aluminium and
/// the earth wire's zinc.
pub fn surface(at: &SurfacePoint) -> Surface {
    let fade = |scale: f32| 1.0 - ((at.footprint / scale) - 0.5).clamp(0.0, 1.0);
    let smooth = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let p = at.local;
    match at.material {
        STEEL | PLATE => {
            let w = weathering(at.seed);
            // the zinc of a tower some decades up: its spangle long gone under a dull grey film, a little bluish where
            // it is youngest, weathered toward a darker, slightly warm grey (the rust is apart: at the bolts, on a few
            // members, at the feet)
            let zinc = vec3f(0.2, 0.205, 0.21);
            let old = vec3f(0.15, 0.143, 0.133);
            let mut c = zinc + (old - zinc) * w;
            // each member its own tone: its length (the two parameters summed) and where it stands
            let len = at.params[0] + at.params[1];
            let h = hash_u32((len * 977.0) as u32 ^ at.seed.wrapping_mul(0x2c1b_3c6d));
            let tone = 0.84 + 0.26 * ((h & 0xffff) as f32 / 65536.0);
            c = c * tone;
            if (h >> 16) % 100 < 12 {
                c = vec3f(c.x * 1.1, c.y * 0.95, c.z * 0.8);
            }
            // the zinc's mottle, faded where a lookup is coarser than it
            let mottle = (value3(p.x * 1.7, p.y * 1.7, p.z * 1.7, at.seed.wrapping_add(31)) - 0.5) * 0.16 * fade(0.3) + (value3(p.x * 9.0, p.y * 9.0, p.z * 9.0, at.seed.wrapping_add(37)) - 0.5) * 0.1 * fade(0.06);
            c = c * (1.0 + mottle);
            // darker near the joints (bolts, the gussets' overlap, dirt) and a little rust at the bolts
            let joint = if at.material == PLATE { 0.0 } else { at.params[0].min(at.params[1]) };
            let near_joint = 1.0 - smooth(0.04, 0.35, joint);
            let dark = if at.material == PLATE { 0.92 } else { 1.0 - 0.15 * near_joint };
            c = c * dark;
            // rust: blooms at the bolts, and a stain run down a member from its joints (water stands in a joint and
            // runs off down the steel; below a joint more than above, by the member's own slope), a few members more
            let spots = value3(p.x * 40.0, p.y * 40.0, p.z * 40.0, at.seed.wrapping_add(41));
            let blotch = value3(p.x * 6.0, p.y * 2.0, p.z * 6.0, at.seed.wrapping_add(43));
            let run = 1.0 - smooth(0.05, 0.9, joint);
            let rust = (near_joint * smooth(0.5, 0.78, spots) * fade(0.02) + (0.25 * near_joint + 0.35 * run * smooth(0.45, 0.8, blotch)) * (0.3 + 0.7 * w) + if (h >> 8) % 100 < 6 { 0.3 * blotch } else { 0.0 }).min(1.0);
            c = c + (vec3f(0.2, 0.1, 0.05) - c) * (0.55 * rust);
            // the soil the rain splashes on the lowest metre
            let foot = 1.0 - smooth(0.0, 1.2, p.y);
            c = c + (vec3f(0.2, 0.16, 0.12) - c) * (0.55 * foot * foot);
            // (dull: the film and its dirt scatter what fresh zinc would mirror)
            Surface { albedo: c, normal: at.n, rough: 0.75, specular: 0.035, translucent: Vec3f::default() }
        }
        GLASS => {
            // toughened glass discs, pale green-grey from a few metres off (the light inside them and the sky on their
            // glaze); their sheds 146 mm apart darken the string between them where the lookup is fine enough to
            // see them
            let shed = (at.params[0] / 0.146 * std::f32::consts::TAU).cos();
            let a = 1.0 + 0.25 * shed * fade(0.05);
            Surface { albedo: vec3f(0.22, 0.29, 0.26) * a, normal: at.n, rough: 0.35, specular: 0.06, translucent: Vec3f::default() }
        }
        STUB => {
            let m = (value3(p.x * 5.0, p.y * 5.0, p.z * 5.0, at.seed.wrapping_add(53)) - 0.5) * fade(0.2);
            let a = (0.33 + 0.06 * m) * (0.75 + 0.25 * smooth(-0.05, 0.25, p.y));
            Surface { albedo: vec3f(a, a * 0.97, a * 0.92), normal: at.n, rough: 0.9, specular: 0.03, translucent: Vec3f::default() }
        }
        CONDUCTOR => Surface { albedo: Vec3f::all(0.13), normal: at.n, rough: 0.4, specular: 0.1, translucent: Vec3f::default() },
        _ => Surface { albedo: Vec3f::all(0.2), normal: at.n, rough: 0.4, specular: 0.08, translucent: Vec3f::default() },
    }
}

/// The towers either side of a line's own tower, along its heading each way (their spans reach past 2.5 km).
const LINE_EACH_WAY: i32 = 7;

/// A line of towers through one: its own prototypes (the towers near enough to stand as meshes, numbered from
/// `first_prototype` on), their instances, and the thin lines (the far towers, the jumper loops, every wire).
pub struct PylonLine {
    pub prototypes: Vec<Prototype>,
    pub instances: Vec<Instance>,
    pub lines: Vec<ThinLine>,
}

/// The line through a tower standing at `foot` (the map's frame, metres from the camera), its line along the heading
/// `yaw` (radians, as `Instance::standing` turns: 0 along z), `height` metres tall (None: from its seed), a tension
/// tower or a suspension one, with LINE_EACH_WAY suspension towers each way at spans of 320 to 400 m, each a little off
/// the line and turned a little, a little taller or shorter, and the wires between them sagging 3.2 to 4 % of the
/// span, each standing on the ground at its place (`ground(x, z)`: its height in the map's frame). A tower nearer the
/// camera than FAR_LINES_M is a mesh, the rest thin lines.
pub fn pylon_line(seed: u32, height: Option<f32>, tension: bool, foot: Vec3f, yaw: f32, ground: &dyn Fn(f32, f32) -> f32, first_prototype: u32, next_id: &mut u32) -> PylonLine {
    let mut r = Rng::new(seed.wrapping_mul(0x9e37_79b9).wrapping_add(17));
    let main = Tower::barrel(seed, height, tension);
    let sag_share = r.range(0.032, 0.040);
    let along = vec3f(yaw.sin(), 0.0, yaw.cos());
    let across = vec3f(yaw.cos(), 0.0, -yaw.sin());
    // the towers in order along +z of the line: (tower, where it stands, its turn, its seed)
    let mut placed: Vec<(Tower, Vec3f, f32, u32)> = Vec::new();
    for dir in [-1i32, 1] {
        let mut at = foot;
        for k in 1..=LINE_EACH_WAY {
            at = at + along * (dir as f32 * r.range(320.0, 400.0));
            let off = across * ((r.next() - 0.5) * 3.0);
            let s = hash_u32(seed ^ ((k * dir + 64) as u32).wrapping_mul(0x85eb_ca6b));
            let h = main.height * r.range(0.97, 1.03);
            let stand = at + off;
            placed.push((Tower::barrel(s, Some(h), false), vec3f(stand.x, ground(stand.x, stand.z), stand.z), yaw + (r.next() - 0.5) * 0.02, s));
        }
    }
    placed.push((main, foot, yaw, seed));
    placed.sort_by(|a, b| (a.1 - foot).dot(along).partial_cmp(&(b.1 - foot).dot(along)).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = PylonLine { prototypes: Vec::new(), instances: Vec::new(), lines: Vec::new() };
    let mut set: Vec<Instance> = Vec::with_capacity(placed.len());
    for (tower, at, turn, s) in &placed {
        let mesh = (*at + vec3f(0.0, 0.5 * tower.height, 0.0)).length() < FAR_LINES_M;
        let proto = first_prototype + out.prototypes.len() as u32;
        let inst = Instance::standing(proto, *at, *turn, 0.0, 0.0, 1.0, *s);
        if mesh {
            out.prototypes.push(tower.prototype());
            out.instances.push(inst);
        }
        let farthest = (*at + vec3f(0.0, 0.5 * tower.height, 0.0)).length() >= FARTHEST_M;
        tower.lines(&inst, mesh, farthest, next_id, &mut out.lines);
        set.push(inst);
    }
    for k in 0..placed.len() - 1 {
        span(&placed[k].0, &set[k], &placed[k + 1].0, &set[k + 1], sag_share, seed, next_id, &mut out.lines);
    }
    out
}
