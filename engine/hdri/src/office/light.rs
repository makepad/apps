//! The office's own light. A point's irradiance is:
//!
//! - From each ceiling panel and each window, an area light: the exact form factor of its rectangle (room.rs
//!   `Opening::on`, Lambert's polygon formula) times its radiance, times its visibility: eight beams from the point
//!   to points spread over the light, each covered smoothly by the silhouettes of the primitives it passes (scene.rs
//!   `Scene::seen`, closed form for boxes and capsules). That gives a penumbra with no grain and no steps, and a thin
//!   desk top shades wholly what lies under it. A window's radiance is the outside (composited once, as seen from
//!   the room's middle at 1.6 m) blurred to the size a window's half looks, along the way from the point to the
//!   half's middle, so the ceiling sees the ground and the floor the sky; each window is bays of two lights, its
//!   upper and lower half, cut to what its reveal lets the point see (a point in the reveal sees its whole glass).
//!   A rack face's status lights are aimed (scene.rs `Panel::beam`): most of its light falls off as a power of the
//!   cosine from its normal, a share (`HALO`) leaves evenly, the same light sent out, read in closed form too
//!   (`beamed_on`, Arvo's double-axis moment).
//!   A row or grid of identical lights (a ceiling's fittings, a pendant row, a rack row's faces, the bays of the
//!   windows in a wall: one plane, size and turn) is read as one bundle of beams: one area light where the point
//!   gets the row's light from, the parts of its lamps the point sees weighted by the light each gives it (their
//!   middle and their spread), so a point under a panel reads that panel and one far off the whole row. A lamp is
//!   read from 4 % of the point's light or a quarter of the strongest lamp's (the lower), faded in from half that,
//!   and a row as strongly as its strongest lamp; the light not read takes the mean visibility of what is.
//!   A window's beams meet the low things (desks, chairs, what stands on them) only within `SPLIT` of the point and
//!   the tall ones (`TALL`: shelves, rack rows, partitions, columns) wherever they stand (scene.rs `Depth::Within`):
//!   a low thing further toward the glass shades the point as softly as a light a metre and more across makes it,
//!   and a grid of about 0.5 m holds that share of each window's light seen, on each of its corners' six faces
//!   (`Far`, `Depth::Beyond`), worked out once. The window is the key light by day: its beams no longer test the
//!   whole floor's furniture for every texel.
//!   The server room's lights that face across it (the racks' faces, the strip) are read in groups of a few metres
//!   (`GROUP`); a group further than `NEAR` from the point gives it its light from the same grid, held there on six
//!   faces as each corner sees the group (rays to points over its lamps), so a texel reads only the groups near it.
//! - From the sun: one ray out through the window at each of four points of its disc (its frame and bars cut them:
//!   their shadow steps in quarters) and beams over its disc through the furniture.
//! - The bounce: ambient cubes at probes on a grid of about 0.5 m, filled once on the workers from 96 rays each,
//!   three bounces from one set of casts; the rays' finds share their direct light by patches of 0.25 m (`PATCH`),
//!   each worked out once. A probe inside the furniture is left out, and a probe behind the point's
//!   surface counts little, so the light over a desk does not leak under it.
//! - Contact: taps of the distance field within 10 cm of the surface, along the normal and four directions about it,
//!   darken the bounce by the part of the sky something too near for the probes covers: under a chair's legs and
//!   castors, at the foot of a pedestal, in a corner.
//!
//! A texel casts its centre ray; where that falls on an edge (scene.rs `Hit::edge`) it casts four more on a rotated
//! grid inside the texel and averages them, lighting each surface they meet once. The satin finishes show each
//! lamp's lobe as far as the point sees the lamp; the glossy screens and the whiteboard mirror the room along one
//! ray.
//!
//! `truth` is a brute-force path tracer of the same scene and the same materials, for diagnosing the levels: never
//! the look.
use makepad_draw::*;
use std::f32::consts::PI;
use std::cell::RefCell;
use std::ops::Range;
use std::sync::Mutex;

use super::material::{look, Look, Mat};
use super::outside::{lum, Outside};
use super::scene::{Depth, Hit, Scene, What, BEAMS, BEAM_AT, BLIND_PASS};
use crate::patterns::{edge, gl, smooth};
use super::{Kind, Settings};
use crate::room::Opening;

/// Which terms of the light are drawn (`office_look ... only=panels,bounce`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Only(pub u32);

impl Only {
    pub const PANELS: u32 = 1;
    pub const WINDOWS: u32 = 2;
    pub const SUN: u32 = 4;
    pub const BOUNCE: u32 = 8;
    pub const AO: u32 = 16;
    pub const SHADOW: u32 = 32;
    pub const EDGES: u32 = 64;
    pub const MIRROR: u32 = 128;
    pub const ALL: Only = Only(255);
    const NAMES: [(&'static str, u32); 8] = [
        ("panels", Self::PANELS),
        ("windows", Self::WINDOWS),
        ("sun", Self::SUN),
        ("bounce", Self::BOUNCE),
        ("ao", Self::AO),
        ("shadow", Self::SHADOW),
        ("edges", Self::EDGES),
        ("mirror", Self::MIRROR),
    ];

    pub fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }

    /// A comma list of term names; "all" for every one, "-name" to take one out of all.
    pub fn parse(s: &str) -> Only {
        let mut bits = if s.split(',').all(|w| w.starts_with('-')) { Self::ALL.0 } else { 0 };
        for w in s.split(',') {
            if w == "all" {
                bits = Self::ALL.0;
            } else if let Some(name) = w.strip_prefix('-') {
                bits &= !Self::NAMES.iter().find(|(n, _)| *n == name).map_or(0, |(_, b)| *b);
            } else {
                bits |= Self::NAMES.iter().find(|(n, _)| *n == w).map_or(0, |(_, b)| *b);
            }
        }
        Only(bits)
    }
}

/// An area light: a panel (of `radiance`), or one half of a bay of a window (whose radiance is the outside seen
/// through its glass, `share`, where its blind is up, and the blind's fabric glowing evenly over the `covered` share).
struct Lamp {
    open: Opening,
    window: bool,
    share: f32,
    covered: f32,
    radiance: Vec3f,
    /// How a panel's light leaves its face (scene.rs `Panel::beam`): 0 evenly, `m` as the cosine's m-th power.
    beam: u32,
    /// A window's mouth in the room's face of the wall (x and y ranges): its glass lies back in the reveal, and a
    /// point sees only the part of it the mouth leaves open.
    mouth: Option<(Vec2f, Vec2f)>,
}

impl Lamp {
    /// The part of the lamp a point `p` sees (a window's glass as far as its mouth shows it), or None. A point in the
    /// window's own recess (its reveal, its frame's sides) sees the whole of the glass in front of it; one in another
    /// window's recess sees none of this one.
    fn seen_from(&self, p: Vec3f) -> Option<Opening> {
        let Some((lo, hi)) = self.mouth else { return Some(self.open) };
        let back = -self.open.center.z;
        if p.z <= 1.0e-4 {
            let m = 2.0e-3;
            let inside = p.z > -back + 1.0e-4 && p.x > lo.x - m && p.x < hi.x + m && p.y > lo.y - m && p.y < hi.y + m;
            return inside.then_some(self.open);
        }
        // the mouth cast from p onto the glass's plane, cut with this half of the glass
        let s = (p.z + back) / p.z;
        let at = |q: Vec2f| vec2f(p.x + (q.x - p.x) * s, p.y + (q.y - p.y) * s);
        let (mlo, mhi) = (at(lo), at(hi));
        let (c, h) = (self.open.center, self.open.half);
        let (x0, x1) = ((c.x - h.x).max(mlo.x), (c.x + h.x).min(mhi.x));
        let (y0, y1) = ((c.y - h.y).max(mlo.y), (c.y + h.y).min(mhi.y));
        if x1 - x0 < 1.0e-4 || y1 - y0 < 1.0e-4 {
            return None;
        }
        Some(Opening { center: vec3f(0.5 * (x0 + x1), 0.5 * (y0 + y1), c.z), half: vec2f(0.5 * (x1 - x0), 0.5 * (y1 - y0)), ..self.open })
    }
}

/// Where the beams to a lamp's part `open` end (offsets from its middle, `Scene::seen`) and how soft each beam's edge
/// is there (m).
fn beams_of(open: &Opening) -> ([Vec3f; BEAMS], f32) {
    let (u, v, h) = (open.u, open.v, open.half);
    (BEAM_AT.map(|(a, b)| u * (a * h.x) + v * (b * h.y)), 0.6 * (4.0 * h.x * h.y / BEAMS as f32).sqrt())
}

/// A beam's power as every path reads it (`lobe`, `beamed_on`, the sheen, the path tracer): even, at most 8, as
/// `beamed_on`'s closed form takes it.
fn even_beam(m: u32) -> u32 {
    m.min(8) & !1
}

/// The share of a beamed face's light that leaves it evenly, as a diffuser's: an indicator's lens and light pipe
/// scatter part of what they aim, so a light seen far off its axis (down an aisle) is a dim point, not nothing (the
/// photographs of dark server rooms: lights 60-70 degrees off still show). Seen head on such a face is 2.5 times as
/// bright as a diffuser of its power, 80 degrees off a quarter of it.
const HALO: f32 = 0.25;

/// A blackout blind's room side: a coated fabric, light grey (its albedo; chosen, not measured: a dark room's racks
/// light it a little, as they do the walls).
const BLACKOUT: f32 = 0.5;

/// A beamed face's radiance along a way `c` (the cosine from its normal) against its mean: of its light `HALO` evenly,
/// the rest `(m + 2) / 2` times the cosine's m-th power (`even_beam`); each part sends out the light a face as bright
/// evenly would.
pub(super) fn lobe(m: u32, c: f32) -> f32 {
    let m = even_beam(m);
    if c <= 0.0 {
        return 0.0;
    }
    if m == 0 { 1.0 } else { HALO + (1.0 - HALO) * 0.5 * (m + 2) as f32 * c.powi(m as i32) }
}

/// The irradiance per unit of its radiance on a surface at `x` facing `n` from the rectangle `open` whose light
/// leaves it as `lobe(m, ..)` (m even, at most 8): Arvo's double-axis moment of the rectangle seen from `x`, cut
/// to the half-space `n` faces (as `Opening::on` cuts it), in closed form. With `a` the face's axis (against its
/// normal) and `u` a way toward it, the integral of (a.u)^m (n.u) over its solid angle is
/// (m (a.n) I(m-1) + sum over the edges of (n.e) F(m)) / (m + 2), where `e` is an edge's plane normal, F(k) the
/// integral of (a.u)^k along the edge (a recurrence from F(0), its angle, and F(1)), and I(k) the integral of
/// (a.u)^k over the solid angle ((k - 1) I(k - 2) + sum of (a.e) F(k - 1)) / (k + 1), from I(1) Lambert's. A few
/// more products an edge than Lambert's formula, no loop over the face. The `HALO` part is Lambert's own formula
/// (the edges' sum of (n.e) times their angle), read in the same loop.
fn beamed_on(open: &Opening, x: Vec3f, n: Vec3f, m: u32) -> f32 {
    const M: usize = 9;
    let m = even_beam(m) as usize;
    let a = -open.normal;
    let (du, dv) = (open.u * open.half.x, open.v * open.half.y);
    let c = open.center - x;
    let corners = [c - du - dv, c + du - dv, c + du + dv, c - du + dv];
    let mut poly = [Vec3f::default(); 5];
    let mut count = 0;
    for i in 0..4 {
        let (p, q) = (corners[i], corners[(i + 1) % 4]);
        let (dp, dq) = (n.dot(p), n.dot(q));
        if dp >= 0.0 {
            poly[count] = p;
            count += 1;
        }
        if (dp >= 0.0) != (dq >= 0.0) {
            poly[count] = p + (q - p) * (dp / (dp - dq));
            count += 1;
        }
    }
    if count < 3 {
        return 0.0;
    }
    // sa[k]: the sum over the edges of (a.e) F(k); sb: of (n.e) F(m); s0: of (n.e) F(0), Lambert's
    let (mut sa, mut sb, mut s0) = ([0.0f32; M], 0.0f32, 0.0f32);
    for i in 0..count {
        let (p, q) = (poly[i], poly[(i + 1) % count]);
        let (lp, lq) = (p.length(), q.length());
        if !(lp > 1.0e-6 && lq > 1.0e-6) {
            continue;
        }
        let (p, q) = (p / lp, q / lq);
        let cross = Vec3f::cross(p, q);
        let len = cross.length();
        if len <= 1.0e-9 {
            continue;
        }
        let e = cross / len;
        // (p and q are unit: the edge's angle's sine and cosine are |p x q| and p.q)
        let (sn, cs) = (len, p.dot(q));
        let theta = sn.atan2(cs);
        let t = Vec3f::cross(e, p);
        let (ca, cb) = (a.dot(p), a.dot(t));
        let (end, slope) = (ca * cs + cb * sn, cb * cs - ca * sn);
        let r2 = ca * ca + cb * cb;
        let (ae, ne) = (a.dot(e), n.dot(e));
        // the even F(k) only, each from the one before: F(k) = ((k - 1) r2 F(k - 2) - [c^(k-1) c'] from 0 to the
        // edge's angle) / k, with c = a.u along the edge
        sa[0] += ae * theta;
        s0 += ne * theta;
        let (mut f, mut pe, mut pa) = (theta, end, ca);
        let mut k = 2;
        while k <= m {
            f = ((k - 1) as f32 * r2 * f - (pe * slope - pa * cb)) / k as f32;
            if k < m {
                sa[k] += ae * f;
            }
            (pe, pa) = (pe * end * end, pa * ca * ca);
            k += 2;
        }
        sb += ne * f;
    }
    // the edges' turn: the light comes from in front of the face, so the integral of a.u is positive
    let sign = if sa[0] < 0.0 { -1.0 } else { 1.0 };
    let mut i = 0.5 * sign * sa[0];
    let mut k = 3;
    while k < m {
        i = ((k - 1) as f32 * i + sign * sa[k - 1]) / (k + 1) as f32;
        k += 2;
    }
    let lambert = 0.5 * sign * s0;
    if m == 0 {
        return lambert.max(0.0);
    }
    let j = (m as f32 * a.dot(n) * i + sign * sb) / (m + 2) as f32;
    (HALO * lambert + (1.0 - HALO) * 0.5 * (m + 2) as f32 * j).max(0.0)
}

/// Ambient cubes at the probes of a grid over the room: each the irradiance on the six axis faces from the bounce.
struct Probes {
    n: [usize; 3],
    step: Vec3f,
    cube: Vec<[Vec3f; 6]>,
    ok: Vec<bool>,
}

const PROBE_RAYS: usize = 96;
/// The surfaces a texel's rays light at once (in front, behind the first pane, behind the second) and the slots of
/// each lamp's visibility per thread: one for each, one read as soon as it is written, one never read.
const LITS: usize = 3;
const VIS_NOW: usize = LITS;
const VIS_NONE: usize = LITS + 1;
thread_local! {
    /// Per thread, kept from texel to texel (grown to the room's lamps once, nothing allocated a texel): each lamp's
    /// light at the point `direct_seen` lights, the share of each lamp it sees, in its slot, and each row's near share
    /// there (`NEAR`; below 0 for a row that gives the point nothing).
    static HELD: RefCell<(Vec<Vec3f>, Vec<f32>, Vec<f32>)> = const { RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
}
/// The widest bay a window's light is read in (m): a curtain wall is a row of bays, each with its own view of the sky
/// and its own beams.
const BAY: f32 = 2.5;

/// Where a texel's four rays fall inside it (texel units from its middle, a rotated grid), as the harness lays a
/// texel's `sub` rays out.
const SUB: [(f32, f32); 4] = [(0.125, 0.375), (-0.375, 0.125), (-0.125, -0.375), (0.375, -0.125)];

/// A satin finish's lobe (radians, a Gaussian's width in the mirrored direction: `Light::sheen`).
const SHEEN_LOBE: f32 = 0.22;

/// What a window's glass mirrors head on: the faces of its two panes and their coating (double glazing reflects 10-15 %
/// of the light; the share rises toward a graze). By day the outside drowns it; at dusk the room shows in the glass.
const WINDOW_MIRROR: f32 = 0.1;

/// A standing eye's height (m), where the camera's white is read (`daylight_share`), on a grid of `METER` (m) over
/// the floor, each point's surfaces seen at a footprint of `METER_FOOT` (m).
const EYE: f32 = 1.6;
const METER: f32 = 1.0;
const METER_FOOT: f32 = 0.05;

/// The server room's lamps that face across the room (its racks' faces, the strip low along its walls) stand in rows
/// through the whole room. Their rows are cut into groups of their lamps' middles in cubes of `GROUP` (m), each group
/// read as one bundle, and a group further than `NEAR` from a point (the gap to its box: wholly near within the first,
/// wholly far past the second, smoothly between) gives the point that part of its light from the far grid (`Far`: on
/// the six faces of each corner the light of every group as far from it, each seen as the corner sees it) instead of
/// its own beams. A texel then works out the few groups near it, not every face in the room, and no group's bundle
/// changes shape as the point moves (a whole row's did, as its lamps faded out one by one: S-shaped shadow edges).
/// From afar such a face lights the room at a graze, softly; the ceiling's fittings, which throw the racks' crisp
/// shadows on the floor under them, keep their whole rows read at every point, as the offices' lamps do (under a
/// ceiling of panels every row is near, and their deep shelves and cubbies need each panel's own beams).
const GROUP: f32 = 3.0;
const NEAR: (f32, f32) = (1.5, 3.0);

impl Probes {
    fn empty() -> Probes {
        Probes { n: [1, 1, 1], step: vec3f(1.0, 1.0, 1.0), cube: vec![[Vec3f::default(); 6]], ok: vec![false] }
    }

    fn pos(&self, i: usize, j: usize, k: usize) -> Vec3f {
        vec3f((i as f32 + 0.5) * self.step.x, (j as f32 + 0.5) * self.step.y, (k as f32 + 0.5) * self.step.z)
    }

    fn eval(c: &[Vec3f; 6], n: Vec3f) -> Vec3f {
        let (x2, y2, z2) = (n.x * n.x, n.y * n.y, n.z * n.z);
        c[if n.x > 0.0 { 0 } else { 1 }] * x2 + c[if n.y > 0.0 { 2 } else { 3 }] * y2 + c[if n.z > 0.0 { 4 } else { 5 }] * z2
    }

    /// The bounce's irradiance on a surface at `p` facing `n`: the eight probes round it, each by its trilinear
    /// share, left out inside the furniture, and counting little behind the surface.
    fn at(&self, p: Vec3f, n: Vec3f) -> Vec3f {
        let q = p + n * 0.05;
        let g = vec3f(q.x / self.step.x - 0.5, q.y / self.step.y - 0.5, q.z / self.step.z - 0.5);
        let base = [g.x.floor(), g.y.floor(), g.z.floor()];
        let f = [g.x - base[0], g.y - base[1], g.z - base[2]];
        let (mut sum, mut wsum) = (Vec3f::default(), 0.0f32);
        for corner in 0..8 {
            let idx = [(corner & 1), (corner >> 1) & 1, (corner >> 2) & 1];
            let mut w = 1.0f32;
            let mut ijk = [0usize; 3];
            for a in 0..3 {
                let c = (base[a] as i32 + idx[a] as i32).clamp(0, self.n[a] as i32 - 1);
                ijk[a] = c as usize;
                w *= if idx[a] == 1 { f[a] } else { 1.0 - f[a] };
            }
            let i = (ijk[2] * self.n[1] + ijk[1]) * self.n[0] + ijk[0];
            if !self.ok[i] {
                continue;
            }
            let dir = self.pos(ijk[0], ijk[1], ijk[2]) - p;
            let len = dir.length().max(1.0e-4);
            let back = 0.5 * (dir.dot(n) / len + 1.0);
            let w = w * (back * back + 0.02);
            sum += Self::eval(&self.cube[i], n) * w;
            wsum += w;
        }
        if wsum > 1.0e-6 { sum / wsum } else { Vec3f::default() }
    }
}

/// The far grid: at the corners of a grid of about 0.5 m over the room (its outer corners in the shell's planes, so
/// the floor, the ceiling and a wall read it in their own plane), the share of each window's light seen past the low
/// things further than `SPLIT` toward it, and the far light of the server room's groups of lamps (`GROUP`).
struct Far {
    n: [usize; 3],
    step: Vec3f,
    /// Each corner's windows' shares on its six axis faces (each as a point facing that way reads the window),
    /// `windows` a corner (in their rows' order).
    beyond: Vec<[f32; 6]>,
    windows: usize,
    /// The far light of the lamps' groups (`GROUP`, `NEAR`) on each corner's six axis faces, each group's light as
    /// far as it lies from the corner, times the share of it the corner sees (`Light::sampled_seen`); and that share
    /// of each group (`groups` a corner, in their rows' order), which a satin's lobes of a far group's lamps take
    /// (-1 where the corner did not read the group).
    glow: Vec<[Vec3f; 6]>,
    seen: Vec<f32>,
    groups: usize,
    ok: Vec<bool>,
}

/// A point's corners of the far grid and their weights, summing to one (none where no corner stands clear).
#[derive(Clone, Copy)]
struct Corners {
    at: [usize; 8],
    w: [f32; 8],
    count: usize,
}

impl Far {
    fn empty() -> Far {
        Far { n: [2, 2, 2], step: vec3f(1.0, 1.0, 1.0), beyond: Vec::new(), windows: 0, glow: Vec::new(), seen: Vec::new(), groups: 0, ok: vec![false; 8] }
    }

    /// Corner `i`'s share of window `k` on a surface facing `n` (its faces by the squares of `n`, as an ambient cube).
    fn at(&self, i: usize, k: usize, n: Vec3f) -> f32 {
        let c = &self.beyond[i * self.windows + k];
        let (x2, y2, z2) = (n.x * n.x, n.y * n.y, n.z * n.z);
        c[if n.x > 0.0 { 0 } else { 1 }] * x2 + c[if n.y > 0.0 { 2 } else { 3 }] * y2 + c[if n.z > 0.0 { 4 } else { 5 }] * z2
    }

    fn pos(&self, i: usize) -> Vec3f {
        let n = self.n;
        vec3f((i % n[0]) as f32 * self.step.x, ((i / n[0]) % n[1]) as f32 * self.step.y, (i / (n[0] * n[1])) as f32 * self.step.z)
    }

    /// The corners round a surface at `p` facing `n` by their trilinear shares, left out inside the furniture and
    /// behind the surface's plane (a desk top does not read the corner under it).
    fn corners(&self, p: Vec3f, n: Vec3f) -> Corners {
        let mut c = Corners { at: [0; 8], w: [0.0; 8], count: 0 };
        if self.windows == 0 && self.groups == 0 {
            return c;
        }
        let g = [p.x / self.step.x, p.y / self.step.y, p.z / self.step.z];
        let (mut base, mut f) = ([0usize; 3], [0.0f32; 3]);
        for a in 0..3 {
            let b = g[a].floor().clamp(0.0, (self.n[a] - 2) as f32);
            base[a] = b as usize;
            f[a] = (g[a] - b).clamp(0.0, 1.0);
        }
        let mut wsum = 0.0f32;
        for corner in 0..8 {
            let idx = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
            let i = ((base[2] + idx[2]) * self.n[1] + base[1] + idx[1]) * self.n[0] + base[0] + idx[0];
            if !self.ok[i] {
                continue;
            }
            let mut w = smooth(-0.05, 0.0, (self.pos(i) - p).dot(n)) + 1.0e-3;
            for a in 0..3 {
                w *= if idx[a] == 1 { f[a] } else { 1.0 - f[a] };
            }
            if w > 0.0 {
                (c.at[c.count], c.w[c.count]) = (i, w);
                c.count += 1;
                wsum += w;
            }
        }
        for w in &mut c.w[..c.count] {
            *w /= wsum;
        }
        c
    }

    /// The share of window `k`'s light seen past the low things further than `SPLIT` toward it, at the corners `c`,
    /// on a surface facing `n`.
    fn window(&self, c: &Corners, k: usize, n: Vec3f) -> f32 {
        if c.count == 0 {
            return 1.0;
        }
        (0..c.count).map(|j| self.at(c.at[j], k, n) * c.w[j]).sum()
    }

    /// The far light of the lamps' groups on a surface facing `n` at the corners `c` (each corner's faces by the
    /// squares of `n`, as an ambient cube: exact for a surface facing along an axis).
    fn glow_at(&self, c: &Corners, n: Vec3f) -> Vec3f {
        (0..c.count).fold(Vec3f::default(), |e, j| e + Probes::eval(&self.glow[c.at[j]], n) * c.w[j])
    }

    /// Gives each corner inside the furniture the mean of its clear neighbours' (and so on inward, pass by pass), so a
    /// point blends its corners continuously across the cells' faces. Left out, a corner made the blend jump where a
    /// cell's face had no clear corner: a lit band with a stepped edge on the floor past a row of racks' end.
    fn dilate(&mut self) {
        let n = self.n;
        let (nw, ng) = (self.windows, self.groups);
        loop {
            let mut found: Vec<(usize, Vec<[f32; 6]>, [Vec3f; 6], Vec<f32>)> = Vec::new();
            for i in (0..self.ok.len()).filter(|&i| !self.ok[i]) {
                let (x, y, z) = ((i % n[0]) as i32, ((i / n[0]) % n[1]) as i32, (i / (n[0] * n[1])) as i32);
                let (mut beyond, mut glow, mut seen, mut count) = (vec![[0.0f32; 6]; nw], [Vec3f::default(); 6], vec![(0.0f32, 0.0f32); ng], 0.0f32);
                for k in 0..27 {
                    let (a, b, c) = (x + k % 3 - 1, y + (k / 3) % 3 - 1, z + k / 9 - 1);
                    if a < 0 || b < 0 || c < 0 || a >= n[0] as i32 || b >= n[1] as i32 || c >= n[2] as i32 {
                        continue;
                    }
                    let j = (c as usize * n[1] + b as usize) * n[0] + a as usize;
                    if !self.ok[j] {
                        continue;
                    }
                    for (o, v) in beyond.iter_mut().zip(&self.beyond[j * nw..(j + 1) * nw]) {
                        for f in 0..6 {
                            o[f] += v[f];
                        }
                    }
                    for (o, v) in glow.iter_mut().zip(&self.glow[j]) {
                        *o += *v;
                    }
                    for (o, &v) in seen.iter_mut().zip(&self.seen[j * ng..(j + 1) * ng]) {
                        if v >= 0.0 {
                            *o = (o.0 + v, o.1 + 1.0);
                        }
                    }
                    count += 1.0;
                }
                if count > 0.0 {
                    let r = 1.0 / count;
                    found.push((i, beyond.into_iter().map(|v| v.map(|f| f * r)).collect(), glow.map(|v| v * r), seen.into_iter().map(|(v, k)| if k > 0.0 { v / k } else { -1.0 }).collect()));
                }
            }
            if found.is_empty() {
                return;
            }
            for (i, beyond, glow, seen) in found {
                self.beyond[i * nw..(i + 1) * nw].copy_from_slice(&beyond);
                self.glow[i] = glow;
                self.seen[i * ng..(i + 1) * ng].copy_from_slice(&seen);
                self.ok[i] = true;
            }
        }
    }

    /// The share of group `g` seen from the corners `c` that read it (those where it is near hold none: a point in
    /// the band reads the far part of it from its far corners).
    fn seen_at(&self, c: &Corners, g: usize) -> f32 {
        let (mut v, mut w) = (0.0f32, 0.0f32);
        for j in 0..c.count {
            let s = self.seen[c.at[j] * self.groups + g];
            if s >= 0.0 {
                (v, w) = (v + s * c.w[j], w + c.w[j]);
            }
        }
        if w > 0.0 { v / w } else { 1.0 }
    }
}

/// What a probe's ray found: a surface point, its normal, what it is, its mean albedo, what it gives off, its direct
/// light, and what the panes on the way let through.
#[derive(Clone, Copy)]
struct Found {
    p: Vec3f,
    n: Vec3f,
    what: What,
    albedo: Vec3f,
    emit: Vec3f,
    direct: Vec3f,
    pass: Vec3f,
}

/// The patch of surface whose direct light the probes' rays share (m): a ray's find takes the direct light worked
/// out at the first find (in the probes' order) on the same surface, facing about the same way, in the same cube of
/// this size. The probes stand 0.5 m apart and each sums 96 rays, so the bounce they hold is no sharper than this.
const PATCH: f32 = 0.25;

impl Found {
    /// Its patch: what it lies on, its normal to a half, its cube of PATCH.
    fn patch(&self) -> [i32; 8] {
        let what = match self.what {
            What::Prim(i) => 16 + i as i32,
            What::Floor => 0,
            What::Ceiling => 1,
            What::Wall(w) => 2 + w as i32,
            What::Frame(i, _) => -1 - i as i32,
            What::Pane(..) | What::Panel(_) => i32::MIN,
        };
        let q = |v: f32, s: f32| (v / s).floor() as i32;
        [what, q(self.n.x, 0.5), q(self.n.y, 0.5), q(self.n.z, 0.5), q(self.p.x, PATCH), q(self.p.y, PATCH), q(self.p.z, PATCH), 0]
    }
}

/// A texel's radiance, what its centre ray met (0 the shell, 1 furniture, 2 a window, 3 a panel) and whether it took
/// the edge's four rays.
#[derive(Clone, Copy, Debug)]
pub struct Texel {
    pub rgb: Vec3f,
    pub kind: u8,
    pub edge: bool,
}

/// The light of a surface a texel's ray met: what it was, its normal and its irradiance (how much of each lamp it
/// sees is in its slot of HELD: its place among the texel's LITS).
struct Lit {
    what: What,
    n: Vec3f,
    e: Vec3f,
}

pub struct Light {
    lamps: Vec<Lamp>,
    /// The lamps' rows (runs of `lamps`): one plane, size and turn each, their visibility read as one bundle.
    rows: Vec<Range<usize>>,
    /// Each row's reach, for leaving out at once a row that gives a point nothing (`Reach::dark`).
    reach: Vec<Reach>,
    /// Each row's place among the windows' rows (the far grid's), None for a row of lamps.
    window: Vec<Option<usize>>,
    /// Each row's place among the lamps' groups (`GROUP`: the server room's), None for a window's or a whole row.
    group: Vec<Option<usize>>,
    /// A drawn blind's fabric: the outside diffused through it (its glass's share apart).
    blind: Vec3f,
    pub outside: Outside,
    probes: Probes,
    far: Far,
    pub only: Only,
    monitor: Vec3f,
    seed: u32,
}

/// Where a row's lamps lie: the box round their faces, and where every lamp faces one way (the same normal), that
/// normal and the nearest of their planes along it.
struct Reach {
    lo: Vec3f,
    hi: Vec3f,
    plane: Option<(Vec3f, f32)>,
}

impl Reach {
    fn of(lamps: &[Lamp]) -> Reach {
        let n0 = lamps[0].open.normal;
        let (mut lo, mut hi, mut near, mut same) = (vec3f(f32::INFINITY, f32::INFINITY, f32::INFINITY), -vec3f(f32::INFINITY, f32::INFINITY, f32::INFINITY), f32::INFINITY, true);
        for l in lamps {
            let o = &l.open;
            let (du, dv) = (o.u * o.half.x, o.v * o.half.y);
            for c in [o.center - du - dv, o.center + du - dv, o.center + du + dv, o.center - du + dv] {
                lo = vec3f(lo.x.min(c.x), lo.y.min(c.y), lo.z.min(c.z));
                hi = vec3f(hi.x.max(c.x), hi.y.max(c.y), hi.z.max(c.z));
            }
            same &= o.normal == n0;
            near = near.min(o.center.dot(n0));
        }
        Reach { lo, hi, plane: same.then_some((n0, near)) }
    }

    /// Whether no lamp of the row lights a surface at `p` facing `n`: all of them lie under its horizon, or the
    /// point lies behind all their faces (each by a millimetre, so `lamp_light`'s own tests agree to the last bit).
    fn dark(&self, p: Vec3f, n: Vec3f) -> bool {
        const BY: f32 = 1.0e-3;
        let (c, h) = ((self.lo + self.hi) * 0.5 - p, (self.hi - self.lo) * 0.5);
        if n.dot(c) + n.x.abs() * h.x + n.y.abs() * h.y + n.z.abs() * h.z < -BY {
            return true;
        }
        self.plane.is_some_and(|(m, near)| near - p.dot(m) > BY)
    }

    /// The share of a group's light at `p` that is its near part (`NEAR`), by the gap from `p` to its box.
    fn near(&self, p: Vec3f) -> f32 {
        let (a, b) = (self.lo - p, p - self.hi);
        let gap = vec3f(a.x.max(b.x).max(0.0), a.y.max(b.y).max(0.0), a.z.max(b.z).max(0.0)).length();
        1.0 - smooth(NEAR.0, NEAR.1, gap)
    }
}

/// `PROBE_RAYS` directions spread evenly over the sphere (a Fibonacci lattice).
fn sphere_dirs(n: usize) -> Vec<Vec3f> {
    let ga = PI * (3.0 - 5.0f32.sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let a = ga * i as f32;
            vec3f(r * a.cos(), y, r * a.sin())
        })
        .collect()
}

impl Light {
    /// The lamps of `scene` under `outside` (its windows' far grid and its probes not yet filled: `fill`).
    pub fn lamps(scene: &Scene, s: &Settings, outside: Outside) -> Light {
        let mut lamps = Vec::new();
        // the lamps switched on (u x v is a face's normal)
        for p in scene.panels.iter().filter(|p| lum(p.radiance) > 0.0) {
            let u = vec3f(p.u.x, 0.0, p.u.y);
            let open = Opening { center: p.center, normal: p.normal, u, v: Vec3f::cross(p.normal, u), half: p.half, glass: 1.0, arch: None };
            lamps.push(Lamp { open, window: false, share: 1.0, covered: 0.0, radiance: p.radiance, beam: p.beam, mouth: None });
        }
        for w in &scene.windows {
            // its bays, each two halves at the glass facing into the room, all seen through the window's mouth
            let z = -w.styled.glass_w;
            let bays = (2.0 * w.half.x / BAY).ceil().max(1.0);
            let bw = w.half.x / bays;
            let mouth = Some((vec2f(w.center.x - w.half.x, w.center.y - w.half.y), vec2f(w.center.x + w.half.x, w.center.y + w.half.y)));
            for k in 0..bays as usize {
                let x = w.center.x - w.half.x + (2 * k + 1) as f32 * bw;
                for sy in [-0.5f32, 0.5] {
                    let half = vec2f(bw, 0.5 * w.half.y);
                    let center = vec3f(x, w.center.y + sy * w.half.y, z);
                    let (y0, y1) = (center.y - half.y, center.y + half.y);
                    let covered = ((y1 - w.blind.max(y0)) / (y1 - y0)).clamp(0.0, 1.0);
                    // (a half wholly behind a blackout blind gives the room nothing)
                    if covered >= 1.0 && w.fabric == 0.0 {
                        continue;
                    }
                    let open = Opening { center, normal: vec3f(0.0, 0.0, 1.0), u: vec3f(1.0, 0.0, 0.0), v: vec3f(0.0, 1.0, 0.0), half, glass: w.styled.share, arch: None };
                    lamps.push(Lamp { open, window: true, share: w.styled.share, covered, radiance: Vec3f::default(), beam: 0, mouth });
                }
            }
        }
        // the rows: lamps of one plane, size and turn, in the order their first lamp came; a window's bays are a row
        // of their own (one bundle over two windows would aim at the wall between them); the server room's lamps
        // that face across the room in groups, by the cube of `GROUP` their middles lie in, and so its windows'
        // halves behind a blind drawn over them (the fabric's even glow: from afar the far grid holds it as well as
        // beams would read it, and a dark room reads it over most of its floor)
        let grouped = |l: &Lamp| s.kind == Kind::Server && if l.window { l.covered >= 1.0 } else { l.open.normal.y.abs() < 0.5 || l.open.center.y < 0.5 };
        let key = |l: &Lamp| {
            let (o, x) = (&l.open, l.mouth.map_or(0.0, |m| m.0.x));
            let cube = if grouped(l) { vec3f((o.center.x / GROUP).floor(), (o.center.y / GROUP).floor(), (o.center.z / GROUP).floor()) } else { Vec3f::default() };
            [o.normal.x, o.normal.y, o.normal.z, o.center.dot(o.normal), o.half.x, o.half.y, o.u.x, o.u.z, l.window as u32 as f32, x, cube.x, cube.y, cube.z].map(|v| (v * 100.0).round() as i32)
        };
        let mut keys = Vec::new();
        let mut keyed: Vec<(usize, Lamp)> = lamps
            .into_iter()
            .map(|l| {
                let k = key(&l);
                let g = keys.iter().position(|q| *q == k).unwrap_or_else(|| {
                    keys.push(k);
                    keys.len() - 1
                });
                (g, l)
            })
            .collect();
        keyed.sort_by_key(|(g, _)| *g);
        let rows: Vec<Range<usize>> = (0..keys.len()).map(|g| keyed.partition_point(|(h, _)| *h < g)..keyed.partition_point(|(h, _)| *h <= g)).collect();
        let lamps: Vec<Lamp> = keyed.into_iter().map(|(_, l)| l).collect();
        let reach = rows.iter().map(|r: &Range<usize>| Reach::of(&lamps[r.clone()])).collect();
        let mut nw = 0;
        let window = rows
            .iter()
            .map(|r: &Range<usize>| {
                nw += lamps[r.start].window as usize;
                lamps[r.start].window.then(|| nw - 1)
            })
            .collect();
        let mut ng = 0;
        let group = rows
            .iter()
            .map(|r: &Range<usize>| {
                ng += grouped(&lamps[r.start]) as usize;
                grouped(&lamps[r.start]).then(|| ng - 1)
            })
            .collect();
        let blind = outside.diffused(vec3f(0.0, 0.0, -1.0)) * if s.blackout { 0.0 } else { BLIND_PASS };
        Light { lamps, rows, reach, window, group, blind, outside, probes: Probes::empty(), far: Far::empty(), only: s.only, monitor: s.monitor, seed: s.seed }
    }

    /// The windows' far grid and the probes (`run` spreads them over the workers).
    pub fn fill(&mut self, scene: &Scene, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) {
        self.far = self.fill_far(scene, run);
        if self.only.has(Only::BOUNCE) {
            self.probes = self.fill_probes(scene, run);
        }
    }

    /// The daylight's share of the room's light as a photographer's meter reads it: a grey card at a standing eye's
    /// height takes the light from the whole sphere round it (`PROBE_RAYS` rays, `sphere_dirs`), over a grid of
    /// `METER` (m) on the floor (the points clear of the furniture). Along each ray, the outside or a drawn blind seen
    /// through a window is daylight and a face that gives light (a fitting, a pendant, the strip, a rack's face, a
    /// monitor) is the lamps'; a surface met sends its albedo times the light it gets straight from the lamps and from
    /// the windows and the sun, each as shadowed as the look draws it (`direct_seen`): the first bounce, which the later
    /// ones split about as it does. So the sun counts by the floor and walls it lights as the eye sees them, not by its
    /// beam on the faces of the points near the glass. The meter reads every term (`Office::build` sets `only` to all
    /// for it): the camera's white is the same for every term drawn.
    pub fn daylight_share(&self, scene: &Scene, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> f32 {
        let s = scene.size;
        let n = [(s.x / METER).ceil().max(1.0) as usize, (s.z / METER).ceil().max(1.0) as usize];
        let step = vec2f(s.x / n[0] as f32, s.z / n[1] as f32);
        let count = n[0] * n[1];
        let eye = EYE.min(0.6 * s.y);
        let dirs = sphere_dirs(PROBE_RAYS);
        let nl = self.lamps.len();
        let sums: Vec<Mutex<(f32, f32)>> = (0..count).map(|_| Mutex::new((0.0, 0.0))).collect();
        run(count, &|i| {
            let q = vec3f(((i % n[0]) as f32 + 0.5) * step.x, eye, ((i / n[0]) as f32 + 0.5) * step.y);
            if scene.dist(q) <= 0.02 {
                return;
            }
            let (mut day, mut room) = (0.0f32, 0.0f32);
            for &d in &dirs {
                let (hit, pass) = scene.cast_past_glass(q, d);
                let pass = lum(pass);
                if let What::Pane(w, _) = hit.what {
                    // (a blackout blind's face gives back the room's light)
                    let v = lum(self.shade(scene, &hit, d, METER_FOOT, true, false, &mut [])) * pass;
                    if scene.windows[w as usize].blacked(hit.p.y) {
                        room += v;
                    } else {
                        day += v;
                    }
                    continue;
                }
                // (a rack's face with its status lights as the eye sees them, over the meter's footprint: the room's
                // light from the racks is their faces' panels', which no ray meets)
                let lk = look(scene, &hit, d, METER_FOOT, 0.0, self.monitor, self.seed, true);
                room += lum(lk.emit) * pass;
                let albedo = lum(lk.albedo);
                if albedo <= 0.0 {
                    continue;
                }
                let e = lum(self.direct_seen(scene, hit.p, hit.n, own(&hit), VIS_NOW, true));
                let lamps = HELD.with_borrow(|(held, all, _)| {
                    let vis = &all[VIS_NOW * nl..(VIS_NOW + 1) * nl];
                    self.lamps.iter().zip(held.iter()).zip(vis).filter(|((l, _), _)| !l.window).map(|((_, h), v)| lum(*h) * v).sum::<f32>()
                });
                let k = albedo / PI * pass;
                room += lamps.min(e) * k;
                day += (e - lamps).max(0.0) * k;
            }
            *sums[i].lock().unwrap() = (day, room);
        });
        let (day, room) = sums.into_iter().map(|m| m.into_inner().unwrap()).fold((0.0f64, 0.0f64), |(d, r), (a, b)| (d + a as f64, r + b as f64));
        if day + room > 0.0 { (day / (day + room)) as f32 } else { 0.0 }
    }

    /// The far grid: at each corner clear of the furniture, each window's light seen past the low things further than
    /// `SPLIT` toward it, on each axis face (its bundle as a point facing that way reads it); and the lamps' groups'
    /// far light on each face, each group's times the share of it the corner sees, and that share. With groups, the
    /// corners inside the furniture take their clear neighbours' (`Far::dilate`).
    fn fill_far(&self, scene: &Scene, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Far {
        let s = scene.size;
        let cells = [(s.x / 0.5).ceil().max(1.0), (s.y / 0.5).ceil().max(1.0), (s.z / 0.5).ceil().max(1.0)];
        let n = cells.map(|c| c as usize + 1);
        let step = vec3f(s.x / cells[0], s.y / cells[1], s.z / cells[2]);
        let count = n[0] * n[1] * n[2];
        let windows: Vec<Range<usize>> = self.rows.iter().filter(|r| self.lamps[r.start].window).cloned().collect();
        let nw = windows.len();
        let groups: Vec<usize> = (0..self.rows.len()).filter(|&k| self.group[k].is_some()).collect();
        let ng = groups.len();
        let mut far = Far { n, step, beyond: vec![[1.0; 6]; count * nw], windows: nw, glow: vec![[Vec3f::default(); 6]; count * (ng > 0) as usize], seen: vec![-1.0; count * ng], groups: ng, ok: vec![false; count] };
        if nw == 0 && ng == 0 {
            return far;
        }
        type Lit = (Vec<[f32; 6]>, [Vec3f; 6], Vec<f32>);
        let lit: Vec<Mutex<Option<Lit>>> = (0..count).map(|_| Mutex::new(None)).collect();
        let shadows = self.only.has(Only::SHADOW) && self.only.has(Only::WINDOWS);
        let lamp_shadows = self.only.has(Only::SHADOW);
        let longest = windows.iter().chain(groups.iter().map(|&k| &self.rows[k])).map(|r| r.len()).max().unwrap_or(0);
        run(count, &|i| {
            let q = far.pos(i);
            if scene.dist(q) <= 0.02 {
                return;
            }
            // a row's (or a group's) lamps' light on a face, worked out once a face
            let mut light = vec![0.0f32; longest];
            let beyond = windows
                .iter()
                .map(|r| {
                    let mut faces = [1.0f32; 6];
                    if !shadows {
                        return faces;
                    }
                    let (mut lit, mut sum, mut whole) = ([false; 6], 0.0f32, 0.0f32);
                    for a in 0..6 {
                        for (e, k) in light.iter_mut().zip(r.clone()) {
                            *e = lum(self.lamp_light(&self.lamps[k], q, unit_axis(a)).0);
                        }
                        let e = light[..r.len()].iter().sum::<f32>();
                        if e > 0.0 {
                            let (open, beams, sigma) = self.bundle(r, q, &|k| light[k - r.start]);
                            faces[a] = scene.seen(q, open.center, &beams, sigma, u32::MAX, Some(open.normal), Depth::Beyond);
                            (lit[a], sum, whole) = (true, sum + e * faces[a], whole + e);
                        }
                    }
                    // a face the window does not light reads as the faces it lights do, by their light (a surface
                    // facing between a lit face and an unlit one reads part of each)
                    if whole > 0.0 {
                        for a in 0..6 {
                            if !lit[a] {
                                faces[a] = sum / whole;
                            }
                        }
                    }
                    faces
                })
                .collect();
            // the lamps' groups as far as they lie from the corner: each group's light on the six faces, times the
            // share of it the corner sees (left -1, not read, where the group is near or gives it no light)
            let (mut glow, mut seen) = ([Vec3f::default(); 6], vec![-1.0f32; ng]);
            for (g, &k) in groups.iter().enumerate() {
                let (r, reach) = (&self.rows[k], &self.reach[k]);
                let w = 1.0 - reach.near(q);
                if w <= 0.0 || !self.lamp_on(&self.lamps[r.start]) {
                    continue;
                }
                // (a window behind its blind: on each face the part of it the corner sees past everything, as a
                // point's beams would read it: the row's bundle as that face takes its light, each lamp's share of it
                // kept in `light` as the face's light is summed; its glass lies back in the reveal, which the beams'
                // bundle, cut to the mouth, sees past)
                let window = self.lamps[r.start].window;
                let (mut faces, mut vis) = ([Vec3f::default(); 6], [1.0f32; 6]);
                for (a, f) in faces.iter_mut().enumerate() {
                    for (e, j) in light.iter_mut().zip(r.clone()) {
                        let l = self.lamp_light(&self.lamps[j], q, unit_axis(a)).0;
                        *f += l;
                        *e = lum(l);
                    }
                    if window && lamp_shadows && lum(*f) > 0.0 {
                        let (open, beams, sigma) = self.bundle(r, q, &|j| light[j - r.start]);
                        vis[a] = scene.seen(q, open.center, &beams, sigma, u32::MAX, Some(open.normal), Depth::All);
                    }
                }
                if faces.iter().all(|&e| lum(e) <= 0.0) {
                    continue;
                }
                if window {
                    let (mut sum, mut whole) = (0.0f32, 0.0f32);
                    for (f, v) in faces.iter_mut().zip(vis) {
                        let e = lum(*f);
                        if e <= 0.0 || !lamp_shadows {
                            (sum, whole) = (sum + e, whole + e);
                            continue;
                        }
                        *f = *f * v;
                        (sum, whole) = (sum + e * v, whole + e);
                    }
                    seen[g] = if whole > 0.0 { sum / whole } else { 1.0 };
                    for (o, f) in glow.iter_mut().zip(faces) {
                        *o += f * w;
                    }
                    continue;
                }
                seen[g] = if lamp_shadows { self.sampled_seen(scene, q, r) } else { 1.0 };
                for (o, f) in glow.iter_mut().zip(faces) {
                    *o += f * (w * seen[g]);
                }
            }
            *lit[i].lock().unwrap() = Some((beyond, glow, seen));
        });
        for (i, m) in lit.into_iter().enumerate() {
            if let Some((beyond, glow, seen)) = m.into_inner().unwrap() {
                far.ok[i] = true;
                far.beyond[i * nw..(i + 1) * nw].copy_from_slice(&beyond);
                if ng > 0 {
                    far.glow[i] = glow;
                    far.seen[i * ng..(i + 1) * ng].copy_from_slice(&seen);
                }
            }
        }
        if ng > 0 {
            far.dilate();
        }
        far
    }

    /// The share of the lamps `r` a point `q` of the far grid sees: rays to a grid of points over each lamp, each
    /// weighted by the light it sends that way (the path tracer's test, its points fixed), a point every `ARC` of the
    /// lamp as `q` sees it along each of its sides, up to `SAMPLES` (a far lamp, or the strip across its width, one:
    /// 16 rays to every lamp made the build grow with the floor's area squared, a room twice as large each way 21x; a
    /// point every quarter radian left the ceiling over the rows' tops 0.05 st darker against the path tracer, a tenth
    /// of one does not). The grid's corners need no soft edge to read smoothly (a point reads them blended), and none that would grow with the
    /// way: a texel's bundle's soft edges widen toward the light, and the light that reaches the ceiling over the rows'
    /// tops from far along the room grazes them, so its beams' edges took a fifth of it.
    fn sampled_seen(&self, scene: &Scene, q: Vec3f, r: &Range<usize>) -> f32 {
        const SAMPLES: usize = 4;
        const ARC: f32 = 0.1;
        let (mut num, mut den) = (0.0f32, 0.0f32);
        for l in &self.lamps[r.clone()] {
            let o = &l.open;
            let far = (o.center - q).length().max(1.0e-3) * ARC;
            let [nu, nv] = [o.half.x, o.half.y].map(|h| ((2.0 * h / far).ceil() as usize).clamp(1, SAMPLES));
            for k in 0..nu * nv {
                let (a, b) = (((k % nu) as f32 + 0.5) / nu as f32 * 2.0 - 1.0, ((k / nu) as f32 + 0.5) / nv as f32 * 2.0 - 1.0);
                let x = o.center + o.u * (a * o.half.x) + o.v * (b * o.half.y) + o.normal * 1.0e-4;
                let to = x - q;
                let dist = to.length();
                let dir = to / dist;
                let cl = -dir.dot(o.normal);
                if cl <= 0.0 {
                    continue;
                }
                let w = (if l.beam > 0 { lobe(l.beam, cl) } else { 1.0 }) * cl / (dist * dist);
                let (hit, pass) = scene.cast_past_glass(q, dir);
                if hit.t >= dist - 2.0e-3 {
                    num += w * lum(pass);
                }
                den += w;
            }
        }
        if den > 0.0 { num / den } else { 1.0 }
    }

    /// The probes: what each ray of each probe finds (cast once), then three bounces over those finds.
    fn fill_probes(&self, scene: &Scene, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Probes {
        let s = scene.size;
        let n = [(s.x / 0.5).ceil() as usize, (s.y / 0.5).ceil() as usize, (s.z / 0.5).ceil() as usize];
        let step = vec3f(s.x / n[0] as f32, s.y / n[1] as f32, s.z / n[2] as f32);
        let mut probes = Probes { n, step, cube: vec![[Vec3f::default(); 6]; n[0] * n[1] * n[2]], ok: vec![false; n[0] * n[1] * n[2]] };
        let count = n[0] * n[1] * n[2];
        let dirs = sphere_dirs(PROBE_RAYS);
        let found: Vec<Mutex<Option<(bool, Vec<Option<Found>>)>>> = (0..count).map(|_| Mutex::new(None)).collect();
        run(count, &|i| {
            let (ii, jj, kk) = (i % n[0], (i / n[0]) % n[1], i / (n[0] * n[1]));
            let q = probes.pos(ii, jj, kk);
            let ok = scene.dist(q) > 0.02;
            let mut list = Vec::with_capacity(PROBE_RAYS);
            if ok {
                for &d in &dirs {
                    let (hit, pass) = scene.cast_past_glass(q, d);
                    // (a rack's own light is its faces' panels', below: not drawn)
                    let lk = look(scene, &hit, d, 0.05, 0.0, self.monitor, self.seed, false);
                    // the lamps' faces are the direct light's (a fitting's face too); a blackout blind's room side is
                    // a matte face the room lights (BLACKOUT), as `shade` draws it
                    list.push(match hit.what {
                        What::Pane(w, _) if scene.windows[w as usize].blacked(hit.p.y) => {
                            let n = vec3f(0.0, 0.0, 1.0);
                            Some(Found { p: hit.p + n * 1.0e-3, n, what: hit.what, albedo: Vec3f::all(BLACKOUT), emit: Vec3f::default(), direct: Vec3f::default(), pass })
                        }
                        What::Pane(..) | What::Panel(_) => None,
                        What::Prim(i) if scene.prims[i as usize].mat == Mat::Lamp && lum(lk.emit) > 0.0 => None,
                        // a rack's status lights are its faces' panels' light (stuff.rs `server`): its door bounces
                        _ => {
                            let emit = if matches!(hit.what, What::Prim(i) if scene.prims[i as usize].mat == Mat::Rack) { Vec3f::default() } else { lk.emit };
                            Some(Found { p: hit.p, n: hit.n, what: hit.what, albedo: lk.albedo, emit, direct: Vec3f::default(), pass })
                        }
                    });
                }
            }
            *found[i].lock().unwrap() = Some((ok, list));
        });
        let mut found: Vec<(bool, Vec<Option<Found>>)> = found.into_iter().map(|m| m.into_inner().unwrap().unwrap()).collect();
        for (i, f) in found.iter().enumerate() {
            probes.ok[i] = f.0;
        }
        // the direct light once a patch: the finds sorted by patch (then by their order), the first of each run lit
        let mut keyed: Vec<([i32; 8], u32, u32)> = Vec::new();
        for (i, f) in found.iter().enumerate() {
            for (k, x) in f.1.iter().enumerate() {
                if let Some(x) = x {
                    keyed.push((x.patch(), i as u32, k as u32));
                }
            }
        }
        keyed.sort_unstable();
        let firsts: Vec<usize> = (0..keyed.len()).filter(|&j| j == 0 || keyed[j].0 != keyed[j - 1].0).collect();
        let lit: Vec<Mutex<Vec3f>> = (0..firsts.len()).map(|_| Mutex::new(Vec3f::default())).collect();
        run(firsts.len(), &|g| {
            let (_, i, k) = keyed[firsts[g]];
            let f = found[i as usize].1[k as usize].as_ref().unwrap();
            let skip = if let What::Prim(pi) = f.what { pi } else { u32::MAX };
            *lit[g].lock().unwrap() = self.direct(scene, f.p, f.n, skip);
        });
        let mut g = 0;
        for (j, &(_, i, k)) in keyed.iter().enumerate() {
            if g + 1 < firsts.len() && firsts[g + 1] == j {
                g += 1;
            }
            found[i as usize].1[k as usize].as_mut().unwrap().direct = *lit[g].lock().unwrap();
        }
        let dw = 4.0 * PI / PROBE_RAYS as f32;
        for _ in 0..3 {
            let next: Vec<Mutex<[Vec3f; 6]>> = (0..count).map(|_| Mutex::new([Vec3f::default(); 6])).collect();
            let prev = &probes;
            run(count, &|i| {
                let mut c = [Vec3f::default(); 6];
                for (k, f) in found[i].1.iter().enumerate() {
                    let Some(f) = f else { continue };
                    let lo = (f.albedo * ((f.direct + prev.at(f.p, f.n)) / PI) + f.emit) * f.pass;
                    let d = dirs[k];
                    for (a, v) in [d.x, -d.x, d.y, -d.y, d.z, -d.z].into_iter().enumerate() {
                        if v > 0.0 {
                            c[a] += lo * (v * dw);
                        }
                    }
                }
                *next[i].lock().unwrap() = c;
            });
            probes.cube = next.into_iter().map(|m| m.into_inner().unwrap()).collect();
        }
        probes
    }

    /// One lamp's unshadowed irradiance at `p` facing `n`, and the part of it seen: the exact form factor near it,
    /// a point's far off (when the whole rectangle is above the surface's horizon, 6 of its sizes away: within 3 %).
    /// A beamed face's is always exact (`beamed_on`): as a point its lobe's slope across the face errs by up to 16 %
    /// at 6 sizes for the fourth power, 5 % at 12, a seam round each face.
    fn lamp_light(&self, lamp: &Lamp, p: Vec3f, n: Vec3f) -> (Vec3f, Option<Opening>) {
        let Some(open) = lamp.seen_from(p) else { return (Vec3f::default(), None) };
        let to = open.center - p;
        // a face lights only what lies in front of it (a pendant's face not the ceiling over it)
        if to.dot(open.normal) >= 0.0 {
            return (Vec3f::default(), None);
        }
        let d2 = to.length_squared();
        let reach = open.half.length();
        let far = d2 > 36.0 * reach * reach && n.dot(to) > reach;
        if lamp.beam > 0 {
            // a beamed face's light at the point already holds its lobe
            let ff = beamed_on(&open, p, n, lamp.beam);
            return if ff > 0.0 { (lamp.radiance * ff, Some(open)) } else { (Vec3f::default(), None) };
        }
        let ff = if far {
            let d = d2.sqrt();
            let cos_l = (-to.dot(open.normal) / d).max(0.0);
            4.0 * open.half.x * open.half.y * cos_l * n.dot(to) / (d * d2)
        } else {
            open.on(p, n)
        };
        if ff <= 0.0 {
            return (Vec3f::default(), None);
        }
        (self.radiance(lamp, to / d2.sqrt()) * ff, Some(open))
    }

    /// A lamp's radiance along `dir` toward it: a panel's own; a window's outside through its glass where its blind
    /// is up, and the blind's even glow where it is down.
    fn radiance(&self, lamp: &Lamp, dir: Vec3f) -> Vec3f {
        if !lamp.window {
            return if lamp.beam > 0 { lamp.radiance * lobe(lamp.beam, -dir.dot(lamp.open.normal)) } else { lamp.radiance };
        }
        let open = if lamp.covered < 1.0 { self.outside.soft_sky(dir) * (1.0 - lamp.covered) } else { Vec3f::default() };
        (open + self.blind * lamp.covered) * lamp.share
    }

    fn lamp_on(&self, lamp: &Lamp) -> bool {
        if lamp.window { self.only.has(Only::WINDOWS) } else { self.only.has(Only::PANELS) }
    }

    /// The light straight from the panels, the windows and the sun on a surface at `p` facing `n`.
    pub fn direct(&self, scene: &Scene, p: Vec3f, n: Vec3f, skip: u32) -> Vec3f {
        self.direct_seen(scene, p, n, skip, VIS_NONE, self.only.has(Only::SHADOW))
    }

    /// `direct`, and in visibility slot `slot` the share of each lamp the point sees (0 for one it gets no light
    /// from). Each lamp's light is worked out once and held; a row with a lamp strong enough is read through the
    /// furniture as one bundle (`Scene::seen`, `bundle`; a window's through the low things within `SPLIT` of the
    /// point and the tall ones, times the far grid's share past them); the rest take the mean visibility of those
    /// read. Without `shadows` every lamp is seen whole.
    fn direct_seen(&self, scene: &Scene, p: Vec3f, n: Vec3f, skip: u32, slot: usize, shadows: bool) -> Vec3f {
        HELD.with_borrow_mut(|(held, all, near)| {
            let nl = self.lamps.len();
            if held.len() < nl {
                held.resize(nl, Vec3f::default());
            }
            if all.len() < (VIS_NONE + 1) * nl {
                all.resize((VIS_NONE + 1) * nl, 0.0);
            }
            if near.len() < self.rows.len() {
                near.resize(self.rows.len(), 0.0);
            }
            // the lamps' groups' far light from the grid's corners round the point (where none stands clear, every
            // group is the point's own)
            let grid = (self.far.groups > 0).then(|| self.far.corners(p, n)).filter(|c| c.count > 0);
            let far = grid.as_ref().map_or(Vec3f::default(), |c| self.far.glow_at(c, n));
            for (k, (r, reach)) in self.rows.iter().zip(&self.reach).enumerate() {
                let w = if reach.dark(p, n) {
                    -1.0
                } else if grid.is_some() && self.group[k].is_some() {
                    reach.near(p)
                } else {
                    1.0
                };
                near[k] = w;
                for i in r.clone() {
                    let lamp = &self.lamps[i];
                    held[i] = if self.lamp_on(lamp) && w > 0.0 { self.lamp_light(lamp, p, n).0 * w } else { Vec3f::default() };
                }
            }
            let vis = &mut all[slot * nl..(slot + 1) * nl];
            let e = self.direct_held(scene, p, n, skip, &held[..nl], vis, shadows, grid, far);
            // a group's lamps are seen (a satin's lobes of them) as its near part's beams see them and its far part
            // as the grid's corners see the group, blended by the near share (a jump where a group turns wholly far
            // drew its lobes' edge across a glossy floor)
            if let Some(c) = &grid {
                for (k, r) in self.rows.iter().enumerate() {
                    if let (Some(g), true) = (self.group[k], (0.0..1.0).contains(&near[k])) {
                        let (v, w) = (if shadows { self.far.seen_at(c, g) } else { 1.0 }, near[k]);
                        for i in r.clone() {
                            vis[i] = vis[i] * w + v * (1.0 - w);
                        }
                    }
                }
            }
            e
        })
    }

    /// `direct_seen` with each lamp's light at the point in `held` (a group's near part of it), the far grid's
    /// corners round the point if they are read for the groups (`grid`) and the groups' far light there (`far`).
    #[allow(clippy::too_many_arguments)]
    fn direct_held(&self, scene: &Scene, p: Vec3f, n: Vec3f, skip: u32, held: &[Vec3f], vis: &mut [f32], shadows: bool, grid: Option<Corners>, far: Vec3f) -> Vec3f {
        let o = p + n * 2.0e-3;
        // (the far grid's corners, read once a window is)
        let mut corners: Option<Corners> = grid;
        let light_of = |i: usize| held[i];
        let row_light = |r: &Range<usize>| r.clone().fold(Vec3f::default(), |e, i| e + light_of(i));
        // (the groups' far light counts in the whole a lamp is read against)
        let (mut total, mut most) = (lum(far), 0.0f32);
        for i in 0..self.lamps.len() {
            let l = lum(light_of(i));
            total += l;
            most = most.max(l);
        }
        // how strongly a lamp is read: from 4 % of the whole or a quarter of the strongest, faded in from half of
        // that (nothing jumps where it starts to be read); a row as strongly as its strongest lamp
        let th = (0.04 * total).min(0.25 * most);
        let read = |i: usize| smooth(0.5 * th, th, lum(light_of(i)));
        let strong = |i: usize| lum(light_of(i)) * read(i);
        let mut put = |r: &Range<usize>, v: f32| {
            for i in r.clone() {
                vis[i] = if lum(held[i]) > 0.0 { v } else { 0.0 };
            }
        };
        let (mut sum, mut faint) = (Vec3f::default(), Vec3f::default());
        let (mut vis_num, mut vis_den) = (0.0f32, 0.0f32);
        for (r, window) in self.rows.iter().zip(&self.window) {
            let e = row_light(r);
            let l = lum(e);
            if l <= 0.0 || !shadows {
                put(r, (l > 0.0) as u32 as f32);
                sum += e;
                continue;
            }
            // the rest of a row read in part, and a row not read, take the mean visibility of the rows read
            let k = r.clone().map(read).fold(0.0f32, f32::max);
            faint += e * (1.0 - k);
            if k <= 0.0 {
                continue;
            }
            let (open, beams, sigma) = self.bundle(r, p, &strong);
            let v = match window {
                Some(k) => {
                    let c = corners.get_or_insert_with(|| self.far.corners(p, n));
                    scene.seen(o, open.center, &beams, sigma, skip, Some(open.normal), Depth::Within) * self.far.window(c, *k, n)
                }
                None => scene.seen(o, open.center, &beams, sigma, skip, Some(open.normal), Depth::All),
            };
            put(r, v);
            sum += e * (v * k);
            vis_num += l * v * k;
            vis_den += l * k;
        }
        if lum(faint) > 0.0 {
            let mean = if vis_den > 0.0 { vis_num / vis_den } else { 1.0 };
            sum += faint * mean;
            for r in &self.rows {
                if lum(row_light(r)) > 0.0 && r.clone().all(|i| read(i) <= 0.0) {
                    put(r, mean);
                }
            }
        }
        if lum(far) > 0.0 {
            sum += far;
        }
        if self.only.has(Only::SUN) {
            sum += self.sun_light(scene, o, n, skip, shadows);
        }
        sum
    }

    /// Where row `r` lights `p` from, as one area light, and its bundle of beams (`beams_of`): a rectangle in the
    /// row's plane about the middle of the parts its lamps show the point, each weighted by the light it gives as far
    /// as it is read (`weight`), as wide each way as their spread (their middles' and their own widths'); one lamp
    /// read is the part of it the point sees.
    fn bundle(&self, r: &Range<usize>, p: Vec3f, weight: &dyn Fn(usize) -> f32) -> (Opening, [Vec3f; BEAMS], f32) {
        let first = self.lamps[r.start].open;
        let (u, v, at) = (first.u, first.v, first.center);
        // the weights' sum; along u and along v their first and second moments (a part's own spread h²/3 in it)
        let mut m = [0.0f32; 5];
        for i in r.clone() {
            let w = weight(i);
            let Some(part) = self.lamps[i].seen_from(p).filter(|_| w > 0.0) else { continue };
            let (a, b) = ((part.center - at).dot(u), (part.center - at).dot(v));
            for (k, x) in [1.0, a, a * a + part.half.x * part.half.x / 3.0, b, b * b + part.half.y * part.half.y / 3.0].into_iter().enumerate() {
                m[k] += w * x;
            }
        }
        let w = m[0].max(1.0e-20);
        let (a, b) = (m[1] / w, m[3] / w);
        let half = vec2f((3.0 * (m[2] / w - a * a)).max(1.0e-6).sqrt(), (3.0 * (m[4] / w - b * b)).max(1.0e-6).sqrt());
        let open = Opening { center: at + u * a + v * b, half, ..first };
        let (beams, sigma) = beams_of(&open);
        (open, beams, sigma)
    }

    /// The sun's irradiance at `o` facing `n`: through a window (its frame and bars read at four points of the disc,
    /// a little wider for the glass's spread) and past the furniture (beams over the disc, `Scene::seen`).
    fn sun_light(&self, scene: &Scene, o: Vec3f, n: Vec3f, skip: u32, shadows: bool) -> Vec3f {
        let Some(sun) = self.outside.sun else { return Vec3f::default() };
        let c = n.dot(sun.dir);
        if c <= 0.0 {
            return Vec3f::default();
        }
        let radius = (1.0 - sun.cos_radius * sun.cos_radius).max(0.0).sqrt() + 0.004;
        let helper = if sun.dir.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let a = Vec3f::cross(helper, sun.dir).normalize();
        let b = Vec3f::cross(sun.dir, a);
        let mut through = 0.0;
        for (x, y) in [(0.25f32, 0.75f32), (-0.75, 0.25), (-0.25, -0.75), (0.75, -0.25)] {
            let d = (sun.dir + (a * x + b * y) * radius).normalize();
            if let Some(pass) = scene.out_through(o, d) {
                through += 0.25 * pass;
            }
        }
        if through <= 0.0 {
            return Vec3f::default();
        }
        let v = if shadows {
            // the disc's beams 20 m out, its edge as soft as the disc is wide over the beams
            let beams = BEAM_AT.map(|(x, y)| (a * x + b * y) * (radius * 20.0 * 0.71));
            scene.seen(o, o + sun.dir * 20.0, &beams, 0.6 * radius * 20.0 * (PI / BEAMS as f32).sqrt(), skip, None, Depth::All)
        } else {
            1.0
        };
        let omega = 2.0 * PI * (1.0 - sun.cos_radius);
        sun.radiance * (omega * c * through * v)
    }

    /// What a satin surface at `p` shows along its mirrored direction `r`: each lamp's light spread over the
    /// finish's lobe (SHEEN_LOBE radians, a Gaussian): its radiance times the share of the lobe its disc fills, faded
    /// by how far it lies from `r` against the lobe and the disc together. Smooth by construction: no ray, no edge.
    /// The rest of the room it would mirror is about as bright as the surface itself and is left to the diffuse.
    /// Each lamp's lobe is shadowed by the share of it the point sees (`vis`, from `direct_seen`): a lamp behind a
    /// monitor shines on the desk in front of it no more than it lights it.
    /// `lobe` the finish's (SHEEN_LOBE a satin's). `glossy`: a blurred mirror's, whose lobe is far narrower than
    /// a lamp: each lamp's face is mirrored where the ray `r` meets its plane, its rectangle blurred by the lobe's
    /// width there (longer the way the ray slants across it), so a batten mirrors as a bar and a panel as a square;
    /// the racks' faces (beamed) are left out, their lights mirrored one by one by the caller.
    fn sheen(&self, p: Vec3f, r: Vec3f, slot: usize, lobe: f32, glossy: bool) -> Vec3f {
        HELD.with_borrow(|(_, all, _)| {
            let nl = self.lamps.len();
            self.sheen_seen(p, r, &all[slot * nl..(slot + 1) * nl], lobe, glossy)
        })
    }

    fn sheen_seen(&self, p: Vec3f, r: Vec3f, vis: &[f32], lobe: f32, glossy: bool) -> Vec3f {
        let mut sum = Vec3f::default();
        for (i, lamp) in self.lamps.iter().enumerate() {
            let seen = vis[i];
            if !self.lamp_on(lamp) || seen <= 0.0 || (glossy && lamp.beam > 0) {
                continue;
            }
            if glossy {
                let o = &lamp.open;
                let dn = r.dot(o.normal);
                let t = (o.center - p).dot(o.normal) / dn.min(-1.0e-4);
                if dn >= -1.0e-4 || t <= 0.0 {
                    continue;
                }
                let q = p + r * t - o.center;
                // (the lobe's cone meets the plane in an ellipse 1 / |dn| longer along the ray's slant; its widths
                // along u and v, and a tent as wide at half its height)
                let (ru, rv) = (r.dot(o.u), r.dot(o.v));
                let slant = (1.0 / (dn * dn) - 1.0) / (ru * ru + rv * rv).max(1.0e-6);
                let w = lobe * t;
                let (wu, wv) = (w * (1.0 + slant * ru * ru).sqrt(), w * (1.0 + slant * rv * rv).sqrt());
                let tent = |a: f32, b: f32, h: f32| {
                    let c = |x: f32| {
                        let x = x.clamp(-h, h) / h;
                        if x < 0.0 { 0.5 * (1.0 + x) * (1.0 + x) } else { 1.0 - 0.5 * (1.0 - x) * (1.0 - x) }
                    };
                    c(b) - c(a)
                };
                let (a, b) = (q.dot(o.u), q.dot(o.v));
                let cover = tent(-o.half.x - a, o.half.x - a, wu) * tent(-o.half.y - b, o.half.y - b, wv);
                if cover > 0.0 {
                    sum += self.radiance(lamp, r) * (seen * cover);
                }
                continue;
            }
            let to = lamp.open.center - p;
            let d2 = to.length_squared();
            let dir = to / d2.sqrt();
            let facing = -dir.dot(lamp.open.normal);
            if facing <= 0.0 {
                continue;
            }
            let disc2 = 4.0 * lamp.open.half.x * lamp.open.half.y * facing / (PI * d2);
            let spread = lobe * lobe + disc2;
            let cos = r.dot(dir).clamp(-1.0, 1.0);
            let theta2 = 2.0 * (1.0 - cos);
            let share = disc2 / spread;
            sum += self.radiance(lamp, dir) * (seen * share * (-theta2 / spread).exp());
        }
        sum
    }

    /// The contact term: the share of the sky over the surface that something nearer than the probes can hold
    /// covers (what they hold, a desk over the floor, is theirs alone). The sky is a square CONTACT across at CONTACT
    /// over the point (about the middle half of its cosine-weighted light), read as an area light is: beams to it
    /// covered smoothly by the silhouettes of what stands within that reach (`Scene::seen`), so a thin leg over a
    /// point takes the part of the sky it covers and no more, and the darkening has no grain and no steps.
    fn occlusion(scene: &Scene, p: Vec3f, n: Vec3f, skip: u32) -> f32 {
        const CONTACT: f32 = 0.2;
        let helper = if n.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let a = Vec3f::cross(helper, n).normalize();
        let b = Vec3f::cross(n, a);
        let beams = BEAM_AT.map(|(x, y)| (a * x + b * y) * CONTACT);
        let sigma = 0.6 * CONTACT * (4.0 / BEAMS as f32).sqrt();
        let o = p + n * 2.0e-3;
        scene.seen(o, o + n * CONTACT, &beams, sigma, skip, None, Depth::All)
    }

    /// A surface's whole irradiance: direct, and the bounce under its contact term; in visibility slot `slot` the
    /// share of each lamp it sees. `seen_in_glass`: for what a pane or a whiteboard mirrors at a few per cent, the
    /// near lamps unshadowed and no contact term (no beams cast); the server room's far groups come from the far grid
    /// as it holds them, shadowed (a smooth change over `NEAR`, under a few per cent of the mirror).
    fn irradiance(&self, scene: &Scene, p: Vec3f, n: Vec3f, skip: u32, slot: usize, seen_in_glass: bool) -> Vec3f {
        let mut e = self.direct_seen(scene, p, n, skip, slot, self.only.has(Only::SHADOW) && !seen_in_glass);
        if self.only.has(Only::BOUNCE) {
            let ao = if self.only.has(Only::AO) && !seen_in_glass { Self::occlusion(scene, p, n, skip) } else { 1.0 };
            e += self.probes.at(p, n) * ao;
        }
        e
    }

    /// The radiance along `d` from what `hit` met; `pix` the texel's angular size; `deep` for a mirrored ray (no
    /// mirror again, lit as `irradiance` lights what glass mirrors); `whole` for a ray that stands for the whole texel
    /// (its centre ray off an edge), whose window glass mirrors the room along four rays. `lits` hold the light of the
    /// surfaces a texel's last ray met, the first in front, the next behind the first pane, and so on: a ray on the
    /// same surface (the same primitive or plane, facing the same way) within the texel takes it again.
    #[allow(clippy::too_many_arguments)]
    fn shade(&self, scene: &Scene, hit: &Hit, d: Vec3f, pix: f32, deep: bool, whole: bool, lits: &mut [Option<Lit>]) -> Vec3f {
        // where its lamps' visibility is held: its place among the texel's surfaces, or read at once
        let slot = if lits.is_empty() { VIS_NOW } else { LITS - lits.len() };
        let mut none = None;
        let (lit, behind) = match lits.split_first_mut() {
            Some((first, rest)) => (first, rest),
            None => (&mut none, &mut [][..]),
        };
        if let What::Pane(i, g) = hit.what {
            let w = &scene.windows[i as usize];
            // a roller blind: its fabric glowing with the light through it, a fine weave, its bottom rail; a blackout
            // blind passes none and is lit by the room as a matte face (BLACKOUT); where it covers the texel whole,
            // neither the outside nor the room in the glass is looked up
            let blind = (w.blind < w.center.y + w.half.y).then(|| {
                let foot = hit.t * pix / hit.n.dot(d).abs().max(0.15);
                let down = edge(w.blind - hit.p.y, foot, 1.0e6, 0.0);
                let rail = edge((hit.p.y - w.blind - 0.012).abs() - 0.012, foot, 1.0e6, 0.0);
                let weave = 1.0 + 0.06 * gl(hit.p.x, hit.p.y, 0.004, foot, 7);
                let fabric = if w.fabric > 0.0 {
                    self.blind * w.styled.share
                } else {
                    let n = vec3f(0.0, 0.0, 1.0);
                    self.irradiance(scene, hit.p + n * 1.0e-3, n, u32::MAX, VIS_NOW, deep) * (BLACKOUT / PI)
                };
                (down, fabric * (weave * (1.0 - 0.7 * rail)))
            });
            if let Some((_, fabric)) = blind.filter(|b| b.0 >= 1.0) {
                return fabric;
            }
            let mut out = self.outside.view(hit.p, d, pix) * (1.0 - 0.12 * g);
            if g > 0.0 && !deep && self.only.has(Only::MIRROR) {
                // the glass mirrors the room faintly, as a partition's pane does (lit as `irradiance` lights what
                // glass mirrors, its footprint grown over the whole path); what it passes head on is what its glass
                // passes (the windows' light), less toward a graze as the mirror takes more. The room in the glass
                // is sampled as the texel samples the room: where this ray stands for the whole texel, four mirrored
                // rays on the texel's rotated grid (the mirrored panels' and frames' outlines without steps)
                let c = hit.n.dot(-d).clamp(0.0, 1.0);
                let f = WINDOW_MIRROR + (1.0 - WINDOW_MIRROR) * (1.0 - c).powi(5);
                let r = d - hit.n * (2.0 * d.dot(hit.n));
                let from = hit.p + hit.n * 1.0e-3;
                // (the four light a surface they share once: its light held in one slot of their own, read by no
                // later ray, as a whole texel's is the last)
                let mirrored = |r: Vec3f, lit: &mut [Option<Lit>]| {
                    let mut mh = scene.cast_on(from, r, 0.0, pix, hit.t);
                    mh.t += hit.t;
                    self.shade(scene, &mh, r, pix, true, false, lit)
                };
                let seen = if whole && self.only.has(Only::EDGES) {
                    let helper = if r.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
                    let a = Vec3f::cross(helper, r).normalize();
                    let b = Vec3f::cross(r, a);
                    let mut lit = [None];
                    SUB.iter().fold(Vec3f::default(), |sum, &(x, y)| sum + mirrored((r + (a * x + b * y) * pix).normalize(), &mut lit)) * 0.25
                } else {
                    mirrored(r, &mut [])
                };
                out = out * ((1.0 - f) / (1.0 - WINDOW_MIRROR)) + seen * f;
            }
            return match blind {
                Some((down, fabric)) => out + (fabric - out) * down,
                None => out,
            };
        }
        let cos = hit.n.dot(d).abs().max(0.15);
        let foot = hit.t * pix / cos;
        let lk: Look = look(scene, hit, d, foot, 0.0, self.monitor, self.seed, true);
        let mut l = lk.emit;
        let matte = lk.albedo.x + lk.albedo.y + lk.albedo.z > 0.0;
        let satin = lk.sheen > 0.0 && !deep && self.only.has(Only::MIRROR);
        if matte || satin {
            // (a relief's tilt lights the point as a surface facing that way)
            let n = if lk.bend == Vec3f::default() { hit.n } else { (hit.n + lk.bend).normalize() };
            let same = lit.as_ref().is_some_and(|c| c.what == hit.what && c.n.dot(n) > 0.99);
            if !same {
                let mut e = self.irradiance(scene, hit.p, n, own(hit), slot, deep);
                if lk.both {
                    // a film lit from both sides glows with the mean of the two
                    e = (e + self.irradiance(scene, hit.p, -n, own(hit), VIS_NONE, deep)) * 0.5;
                }
                *lit = Some(Lit { what: hit.what, n, e });
            }
            let c = lit.as_ref().unwrap();
            l += lk.albedo * (c.e / PI);
            if satin {
                let cs = n.dot(-d).clamp(0.0, 1.0);
                let f = lk.sheen + (1.0 - lk.sheen) * 0.35 * (1.0 - cs).powi(5);
                let r = d - n * (2.0 * d.dot(n));
                l = l * (1.0 - f) + self.sheen(hit.p, r, slot, SHEEN_LOBE, false) * f;
            }
        }
        let mut f = 0.0;
        if lk.blur > 0.0 && !deep && self.only.has(Only::MIRROR) {
            // a glossy floor, a blurred mirror: as a satin it shows the lamps' lobes, at its own spread (a tilt turns
            // the mirrored ray twice as far); and the racks' status lights along the mirrored ray, at the footprint
            // the spread gives where it meets a rack: twice it along the way the eye looks, and twice it times the
            // cosine across, where a tilt turns the ray that much less, so a light mirrors as a streak toward the
            // eye. The rest of the room it mirrors, its walls, ceiling and racks as they light it, is the bounce's
            // light round the mirrored ray (the probes' irradiance on a surface facing it, over pi): toward a graze
            // the Fresnel takes much of the diffuse, and gives it back as the room
            let c = hit.n.dot(-d).clamp(0.0, 1.0);
            f = lk.mirror + (1.0 - lk.mirror) * (1.0 - c).powi(5);
            let r = d - hit.n * (2.0 * d.dot(hit.n));
            let mut seen = self.sheen(hit.p, r, slot, 2.0 * lk.blur, true);
            if self.only.has(Only::BOUNCE) {
                seen += self.probes.at(hit.p, r) * (1.0 / PI);
            }
            let mut mh = scene.cast_on(hit.p + hit.n * 1.0e-3, r, 0.0, pix, hit.t);
            if matches!(mh.what, What::Prim(i) if scene.prims[i as usize].mat == Mat::Rack) {
                let spread = vec2f(2.0 * lk.blur * c, 2.0 * lk.blur) * mh.t;
                mh.t += hit.t;
                let foot = (mh.t * pix + spread.x) / mh.n.dot(r).abs().max(0.15);
                seen += look(scene, &mh, r, foot, spread.y, self.monitor, self.seed, true).emit;
            }
            l = l * (1.0 - f) + seen * f;
            f = 0.0;
        } else if lk.mirror > 0.0 && !deep && self.only.has(Only::MIRROR) {
            let c = hit.n.dot(-d).clamp(0.0, 1.0);
            f = lk.mirror + (1.0 - lk.mirror) * (1.0 - c).powi(5);
            let r = d - hit.n * (2.0 * d.dot(hit.n));
            // (its footprint grows over the whole path, so a lamp's outline in it is filtered as wide)
            let mut mh = scene.cast_on(hit.p + hit.n * 1.0e-3, r, 0.0, pix, hit.t);
            mh.t += hit.t;
            l = l * (1.0 - f) + self.shade(scene, &mh, r, pix, true, false, &mut []) * f;
        }
        // a pane: what lies behind it, met from its far face (its footprint from the eye)
        if let (What::Prim(i), true) = (hit.what, lk.pass.x + lk.pass.y + lk.pass.z > 0.0) {
            let go = scene.prims[i as usize].exit(hit.p, d).max(0.0) + 1.0e-4;
            let mut far = scene.cast_on(hit.p + d * go, d, 0.0, pix, hit.t + go);
            far.t += hit.t + go;
            l += self.shade(scene, &far, d, pix, deep, whole, behind) * lk.pass * (1.0 - f);
        }
        l
    }

    /// One texel seen from `o`: its centre ray along `d`, or where that lies on an edge the mean of the four `sub`
    /// rays (those on one surface lit once). The four find the edge at half the texel's width but see the surfaces
    /// at the texel's own footprint, as the texels round them do: a pattern near the size where it fades to its mean
    /// (a rack door's holes) would show in the edge's texels alone, a dotted line along the edge.
    pub fn texel(&self, scene: &Scene, o: Vec3f, d: Vec3f, sub: &[Vec3f; 4], pix: f32) -> Texel {
        let hit = scene.cast(o, d, pix);
        let kind = match hit.what {
            What::Prim(_) => 1,
            What::Pane(..) | What::Frame(..) => 2,
            What::Panel(_) => 3,
            _ => 0,
        };
        // the surfaces lit last: in front, behind one pane, behind two
        let mut lits: [Option<Lit>; LITS] = [None, None, None];
        if hit.edge && self.only.has(Only::EDGES) {
            let mut sum = Vec3f::default();
            for &sd in sub {
                let h = scene.cast(o, sd, 0.5 * pix);
                sum += self.shade(scene, &h, sd, pix, false, false, &mut lits);
            }
            return Texel { rgb: sum * 0.25, kind, edge: true };
        }
        Texel { rgb: self.shade(scene, &hit, d, pix, false, true, &mut lits), kind, edge: false }
    }

    /// The brute-force reference of the same scene: `spp` paths through the texel (its centre and four sub rays in
    /// turn), each lighting every surface it meets by the panels (one shadowed point on each) and the sun (one
    /// shadowed direction in its disc), and gathering the windows' light where a bounce leaves through the glass.
    /// Materials at a fine footprint, no mirrors.
    pub fn truth(&self, scene: &Scene, o: Vec3f, d: Vec3f, sub: &[Vec3f; 4], spp: u32, seed: u32) -> Vec3f {
        let mut rng = seed.wrapping_mul(0x9E37_79B9) | 1;
        let mut rnd = move || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng >> 8) as f32 / 16777216.0
        };
        let mut total = Vec3f::default();
        for s in 0..spp {
            let mut dir = if s % 5 == 0 { d } else { sub[(s % 5 - 1) as usize] };
            let mut org = o;
            let mut thr = vec3f(1.0, 1.0, 1.0);
            let mut l = Vec3f::default();
            for bounce in 0..8 {
                let (hit, pass) = scene.cast_past_glass(org, dir);
                thr = thr * pass;
                // (a blackout blind's room side is a matte face, BLACKOUT, the path goes on from)
                let blacked = matches!(hit.what, What::Pane(i, _) if scene.windows[i as usize].blacked(hit.p.y));
                match hit.what {
                    What::Pane(i, g) if !blacked => {
                        if bounce == 0 || self.only.has(Only::WINDOWS) {
                            l += thr * self.window_seen(scene, i, hit.p, dir, g);
                        }
                        break;
                    }
                    What::Panel(_) if bounce > 0 => break,
                    _ => {}
                }
                let mut lk = look(scene, &hit, dir, 0.002, 0.0, self.monitor, self.seed, bounce == 0);
                let hit = if blacked {
                    lk = Look { albedo: Vec3f::all(BLACKOUT), emit: Vec3f::default(), bend: Vec3f::default(), ..lk };
                    Hit { n: vec3f(0.0, 0.0, 1.0), ..hit }
                } else {
                    hit
                };
                // a lamp's face past the first bounce is the panels' sampling's (a fitting's too)
                let fitting = matches!(hit.what, What::Prim(i) if matches!(scene.prims[i as usize].mat, Mat::Lamp | Mat::Rack));
                if bounce == 0 || !(fitting || matches!(hit.what, What::Panel(_))) {
                    l += thr * lk.emit;
                }
                // (a relief's tilt lights the point as `shade` lights it: as a surface facing that way)
                let (p, n) = (hit.p, if lk.bend == Vec3f::default() { hit.n } else { (hit.n + lk.bend).normalize() });
                let po = p + hit.n * 1.0e-3;
                let brdf = lk.albedo / PI;
                // the panels, one point on each
                if self.only.has(Only::PANELS) {
                    for (i, pnl) in scene.panels.iter().enumerate() {
                        let (a, b) = ((rnd() - 0.5) * 2.0 * pnl.half.x, (rnd() - 0.5) * 2.0 * pnl.half.y);
                        let u = vec3f(pnl.u.x, 0.0, pnl.u.y);
                        let q = pnl.center + u * a + Vec3f::cross(pnl.normal, u) * b + pnl.normal * 1.0e-4;
                        let w = q - po;
                        let dist = w.length();
                        let wd = w / dist;
                        let (cp, cl) = (n.dot(wd), -wd.dot(pnl.normal));
                        if cp <= 0.0 || cl <= 0.0 {
                            continue;
                        }
                        let (sh, sp) = scene.cast_past_glass(po, wd);
                        if sh.what == What::Panel(i as u16) || sh.t >= dist - 2.0e-3 {
                            let area = 4.0 * pnl.half.x * pnl.half.y;
                            let beam = if pnl.beam > 0 { lobe(pnl.beam, cl) } else { 1.0 };
                            l += thr * brdf * pnl.radiance * sp * (beam * cp * cl * area / (dist * dist));
                        }
                    }
                }
                // the sun, one direction in its disc
                if self.only.has(Only::SUN) {
                    if let Some(sun) = self.outside.sun {
                        let radius = (1.0 - sun.cos_radius * sun.cos_radius).max(0.0).sqrt();
                        let helper = if sun.dir.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
                        let a = Vec3f::cross(helper, sun.dir).normalize();
                        let b = Vec3f::cross(sun.dir, a);
                        let (r, t) = (rnd().sqrt() * radius, rnd() * 2.0 * PI);
                        let sd = (sun.dir + (a * t.cos() + b * t.sin()) * r).normalize();
                        let c = n.dot(sd);
                        if c > 0.0 {
                            let (sh, sp) = scene.cast_past_glass(po, sd);
                            if let What::Pane(i, g) = sh.what {
                                let through = scene.windows[i as usize].pass_at(sh.p.y, g);
                                l += thr * brdf * sun.radiance * sp * (2.0 * PI * (1.0 - sun.cos_radius) * c * through);
                            }
                        }
                    }
                }
                if !self.only.has(Only::BOUNCE) && !self.only.has(Only::WINDOWS) {
                    break;
                }
                // the next bounce, cosine weighted; past the third, by Russian roulette
                thr = thr * lk.albedo;
                if bounce >= 2 {
                    let q = thr.x.max(thr.y).max(thr.z).min(0.95);
                    if rnd() > q {
                        break;
                    }
                    thr = thr / q;
                }
                if !self.only.has(Only::BOUNCE) {
                    // windows only: let the first bounce gather the window, no further
                    let (r1, r2) = (rnd(), rnd());
                    dir = cosine(n, r1, r2);
                    org = po;
                    let (h2, sp) = scene.cast_past_glass(org, dir);
                    if let What::Pane(i, g) = h2.what {
                        l += thr * sp * self.window_seen(scene, i, h2.p, dir, g);
                    }
                    break;
                }
                let (r1, r2) = (rnd(), rnd());
                dir = cosine(n, r1, r2);
                org = po;
            }
            total += l;
        }
        total / spp as f32
    }
}

impl Light {
    /// What a path sees at point `p` of window `i`'s glass (`g` of it) along `d`: the outside, or where its blind is
    /// down the blind's glow.
    fn window_seen(&self, scene: &Scene, i: u8, p: Vec3f, d: Vec3f, g: f32) -> Vec3f {
        let w = &scene.windows[i as usize];
        if p.y > w.blind { self.blind * w.styled.share } else { self.outside.view(p, d, 0.002) * (1.0 - 0.12 * g) }
    }
}

/// The primitive a hit lies on (for its own shadow to be left out), u32::MAX for none.
fn own(hit: &Hit) -> u32 {
    if let What::Prim(i) = hit.what { i } else { u32::MAX }
}

/// The normal of an ambient cube's face `a` (+x, -x, +y, -y, +z, -z).
fn unit_axis(a: usize) -> Vec3f {
    let s = if a % 2 == 0 { 1.0 } else { -1.0 };
    match a / 2 {
        0 => vec3f(s, 0.0, 0.0),
        1 => vec3f(0.0, s, 0.0),
        _ => vec3f(0.0, 0.0, s),
    }
}

/// A cosine-weighted direction about `n` from two uniforms.
fn cosine(n: Vec3f, r1: f32, r2: f32) -> Vec3f {
    let helper = if n.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
    let a = Vec3f::cross(helper, n).normalize();
    let b = Vec3f::cross(n, a);
    let (r, t) = (r1.sqrt(), 2.0 * PI * r2);
    (a * (r * t.cos()) + b * (r * t.sin()) + n * (1.0 - r1).max(0.0).sqrt()).normalize()
}
