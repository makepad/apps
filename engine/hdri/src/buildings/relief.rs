//! Relief on the foreground's faces: balconies (stacks, continuous bands, loggias) with bar, cable, glass or solid
//! fronts; AC boxes; fire escapes on masonry; cornices and string courses with depth.
//!
//! A face with relief has a shell before it. A ray in the shell walks the face's bay-and-storey cells in order and meets
//! each cell's few boxes analytically, else the wall; cornices run the face's length. Railings are a veil shaded
//! through their bars, box-filtered. The relief's sky is what the soffit, wall, dividers and loggia sides leave open.
use makepad_draw::*;
use std::f32::consts::PI;

use super::lots::{mix, pick, Part, Style};
use super::street::polygon_light;
use crate::noise::hash3_u32;
use crate::patterns::{curtain, gl, h01, lod, smooth};

/// How a face's balconies stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Balc {
    None,
    /// Cantilevered in stacks: a balcony over one or two bays of each home's group, storey over storey.
    Stack,
    /// A continuous band along the whole face on every storey, a divider between the homes.
    Band,
    /// Cut into the wall: a recess a group's bays wide behind a railing.
    Loggia,
}

/// A balcony's front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Front {
    Bars,
    Cables,
    Glass,
    Solid,
}

/// A building's relief, drawn from its hash (lots.rs `style`).
#[derive(Clone, Copy, Debug)]
pub struct Relief {
    pub balc: Balc,
    /// A balcony's projection or a loggia's depth (m).
    pub depth: f32,
    /// The bays a home's group spans; a stack's balcony `width` bays of it from bay `offset`; stacks on alternate
    /// storeys (a checker); the share of a face's groups with none.
    pub group: u32,
    pub width: u32,
    pub offset: u32,
    pub stagger: bool,
    pub skip: f32,
    pub front: Front,
    /// The front's colour (the bars', the solid front's), the balcony's floor (tiles, screed).
    pub front_c: Vec3f,
    pub floor_c: Vec3f,
    /// The share of windows with an AC box; a box standing in the window (an old window unit) or hung under it (a
    /// split unit's condenser on its brackets).
    pub ac: f32,
    pub window_unit: bool,
    /// Fire escapes (one per face, two bays wide).
    pub fire: bool,
    /// The cornice's projection (m; a pre-war crown over a bed moulding, or a thin roof edge), the string course's
    /// over the ground storey.
    pub cornice: f32,
    pub bed: bool,
    pub course: f32,
    /// The share of balconies with plants (a planter along the front, a potted plant by the wall), with a chair or two.
    pub green: f32,
    pub chairs: f32,
    /// A colour accent (none: zero): painted on a column of bays up each face (`column`), or on the balconies' slabs,
    /// dividers and solid fronts.
    pub paint: Vec3f,
    pub column: bool,
    /// The dense variant: a second AC box by some windows, cages, pipes and sill planters (`dense_cell`).
    pub dense: bool,
}

impl Relief {
    pub fn none() -> Relief {
        Relief { balc: Balc::None, depth: 0.0, group: 2, width: 1, offset: 0, stagger: false, skip: 0.0, front: Front::Bars, front_c: Vec3f::default(), floor_c: Vec3f::default(), ac: 0.0, window_unit: false, fire: false, cornice: 0.0, bed: false, course: 0.0, green: 0.0, chairs: 0.0, paint: Vec3f::default(), column: false, dense: false }
    }

    /// The accent's share of a face's wall at `u` (m along it from its left end; a face of `nb` bays `bay` wide, seen at
    /// `fu`): a column of one or two bays, its place by the face's hash.
    pub fn column_at(&self, seed: u32, side: u32, nb: f32, bay: f32, u: f32, fu: f32) -> f32 {
        if !self.column || nb < 4.0 {
            return 0.0;
        }
        let w = 1.0 + (h01(seed ^ side, 241) < 0.5) as i32 as f32;
        let k = (h01(seed ^ side, 242) * (nb - w + 1.0)).floor();
        super::facade::span(u, k * bay, (k + w) * bay, fu)
    }

    /// How far the relief stands out of the wall (m): the shell's depth in front of it.
    pub fn reach(&self) -> f32 {
        let mut m = self.cornice.max(self.course);
        if matches!(self.balc, Balc::Stack | Balc::Band) {
            m = m.max(self.depth);
        }
        if self.ac > 0.0 {
            m = m.max(if self.window_unit { 0.4 } else { 0.36 });
        }
        if self.fire {
            m = m.max(FIRE_D);
        }
        if self.dense {
            m = m.max(CAGE_D);
        }
        m
    }

    /// How deep the relief cuts into the wall (m): a loggia's depth.
    pub fn inset(&self) -> f32 {
        if self.balc == Balc::Loggia {
            self.depth
        } else {
            0.0
        }
    }

    pub fn any(&self) -> bool {
        self.reach() > 0.0 || self.inset() > 0.0
    }
}

/// What a ray met in a shell (`Hit::var`'s low four bits; the face's side in the high four).
pub const WALL: u8 = 0;
pub const SLAB: u8 = 1;
pub const FRONT: u8 = 2;
pub const FIN: u8 = 3;
pub const AC: u8 = 4;
pub const FIRE: u8 = 5;
pub const STAIR: u8 = 6;
pub const CORNICE: u8 = 7;
pub const COURSE: u8 = 8;
pub const RECESS: u8 = 9;
/// What lives on a balcony: a plant's foliage, its pot or planter, a chair.
pub const PLANT: u8 = 10;
pub const POT: u8 = 11;
pub const CHAIR: u8 = 12;
/// A balcony's railing, a fire escape's: a veil over what is behind it (the elements from here on).
pub const VEIL: u8 = 13;
pub const FIRE_VEIL: u8 = 14;
/// A fire escape stair's outer side: its handrail and balusters over the stringer.
pub const STAIR_VEIL: u8 = 15;
// (an element's number and its side share a hit's `var`: the number in its low four bits)
const _: () = assert!(STAIR_VEIL < 16);

/// The wear the new city's stains are drawn at in full (the setting's default); under it they fade out with it, so a
/// clean city (wear 0) has none.
pub const WEAR_FULL: f32 = 0.35;

/// How much of the stains a city with `wear` carries (0 at none, 1 from `WEAR_FULL`).
pub fn stained(wear: f32) -> f32 {
    (wear / WEAR_FULL).clamp(0.0, 1.0)
}

/// A fire escape's platforms' depth (m), a cage's deepest, a railing's height, a balcony slab's thickness.
const FIRE_D: f32 = 1.1;
const CAGE_D: f32 = 0.8;
const RAIL_H: f32 = 1.05;
const SLAB_T: f32 = 0.2;
/// The lintel band left over a loggia's opening under the next floor (m).
const LOGGIA_HEAD: f32 = 0.3;

/// A face's frame: its outward normal, the direction along it (to the right seen from outside), where u starts, the
/// plane's place along the normal, its length.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub nw: Vec3f,
    pub ta: Vec3f,
    pub u0: f32,
    pub plane: f32,
    pub len: f32,
}

/// The face of `part` on `side` (facade.rs's count: 1 +x, 2 -x, 3 +z, 4 -z).
#[inline(never)]
pub fn frame(part: &Part, side: u32) -> Frame {
    let nw = match side {
        1 => vec3f(1.0, 0.0, 0.0),
        2 => vec3f(-1.0, 0.0, 0.0),
        3 => vec3f(0.0, 0.0, 1.0),
        _ => vec3f(0.0, 0.0, -1.0),
    };
    let ta = vec3f(nw.z, 0.0, -nw.x);
    let (u0, len) = ends(part, nw);
    let plane = if nw.x + nw.z > 0.0 { part.hi.dot(nw) } else { part.lo.dot(nw) };
    Frame { nw, ta, u0, plane, len }
}

/// Where the face of `part` with normal `n` begins along it (along `(n.z, 0, -n.x)`) and how long it is: a face beside a
/// cut corner (trace::cut) ends where the cut begins; the cut's own face runs between its two ends.
#[inline(never)]
pub fn ends(part: &Part, n: Vec3f) -> (f32, f32) {
    let ta = vec3f(n.z, 0.0, -n.x);
    let (e0, e1) = (part.lo.dot(ta), part.hi.dot(ta));
    let (mut u0, mut len) = (e0.min(e1), (e1 - e0).abs());
    if let Some((cx, cz, ax, az, c)) = super::trace::cut(part) {
        if n.x.abs() < 0.9 && n.z.abs() < 0.9 {
            let (a, b) = (vec3f(cx, 0.0, cz - az * c).dot(ta), vec3f(cx - ax * c, 0.0, cz).dot(ta));
            return (a.min(b), (a - b).abs());
        }
        // (the corner on this face: its end there shortened)
        if n.x * ax > 0.5 || n.z * az > 0.5 {
            let k = vec3f(cx, 0.0, cz).dot(ta);
            if (k - u0).abs() < 0.01 {
                u0 += c;
            }
            len -= c;
        }
    }
    (u0, len)
}

impl Frame {
    /// A point in the face's frame: along, up, out.
    pub fn local(&self, p: Vec3f) -> Vec3f {
        vec3f(p.dot(self.ta) - self.u0, p.y, p.dot(self.nw) - self.plane)
    }

    pub fn dir(&self, d: Vec3f) -> Vec3f {
        vec3f(d.dot(self.ta), d.y, d.dot(self.nw))
    }

    pub fn world_dir(&self, l: Vec3f) -> Vec3f {
        self.ta * l.x + vec3f(0.0, l.y, 0.0) + self.nw * l.z
    }
}

/// The side whose face meets `side`'s at its far end (u = len; facade.rs's count: 1 +x, 2 -x, 3 +z, 4 -z).
pub fn next_side(side: u32) -> u32 {
    match side {
        3 => 1,
        1 => 4,
        4 => 2,
        _ => 3,
    }
}

/// Whether `side`'s bands turn the corner at its far end: the face there carries a shell too.
pub fn corner(part: &Part, r: &Relief, side: u32) -> bool {
    r.cornice.max(r.course) > 0.0 && part.shell & (1 << (next_side(side) - 1)) != 0 && super::trace::cut(part).is_none()
}

/// A face's grid as facade.rs draws it: whole bays, the storeys over the ground storey; the storeys with balconies.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub len: f32,
    pub nb: i32,
    pub bay: f32,
    pub ground: f32,
    pub storey: f32,
    pub first: i32,
    pub last: i32,
    pub top: f32,
}

#[inline(never)]
pub fn grid(part: &Part, st: &Style, len: f32) -> Grid {
    let nb = (len / st.bay).round().max(1.0);
    let roof = part.hi.y - part.parapet;
    let nup = ((roof - st.ground) / st.storey).round() as i32;
    let first = if part.lo.y > 0.5 { ((part.lo.y - st.ground) / st.storey - 0.01).ceil() as i32 } else { 0 };
    Grid { len, nb: nb as i32, bay: len / nb, ground: st.ground, storey: st.storey, first: first.max(0), last: nup - 1, top: part.hi.y }
}

impl Grid {
    fn floor(&self, iv: i32) -> f32 {
        self.ground + iv as f32 * self.storey
    }
}

/// The balcony (or loggia) of storey `iv` over bay `iu`: its span along the face (m).
pub fn balcony(r: &Relief, st: &Style, g: &Grid, side: u32, iu: i32, iv: i32) -> Option<(f32, f32)> {
    if iv < g.first || iv > g.last || iu < 0 || iu >= g.nb {
        return None;
    }
    match r.balc {
        Balc::None => None,
        Balc::Band => Some((0.3, g.len - 0.3)),
        Balc::Stack | Balc::Loggia => {
            let gp = r.group.max(1) as i32;
            let grp = iu.div_euclid(gp);
            let a = grp * gp + r.offset as i32;
            let b = a + r.width.max(1) as i32;
            if iu < a || iu >= b || b > g.nb {
                return None;
            }
            let hc = hash3_u32(grp, 0, side as i32, st.seed ^ 0xba1c);
            if h01(hc, 1) < r.skip || (r.stagger && (iv + grp).rem_euclid(2) != 0) {
                return None;
            }
            let m = if r.balc == Balc::Loggia { 0.3 } else { 0.12 };
            Some((a as f32 * g.bay + m, b as f32 * g.bay - m))
        }
    }
}

/// The slab over storey `iv - 1`'s balcony at bay `iu` (the next storey's balcony, or over the top storey's the roof
/// carried out over it): its span.
fn canopy(r: &Relief, st: &Style, g: &Grid, side: u32, iu: i32, iv: i32) -> Option<(f32, f32)> {
    if !matches!(r.balc, Balc::Stack | Balc::Band) {
        return None;
    }
    if iv == g.last + 1 {
        return balcony(r, st, g, side, iu, g.last);
    }
    balcony(r, st, g, side, iu, iv)
}

/// Whether the window of bay `iu`, storey `iv` opens onto a balcony (it is a door), on a face with relief.
pub fn opens(part: &Part, st: &Style, side: u32, len: f32, iu: i32, iv: i32) -> bool {
    if part.shell & (1 << (side - 1)) == 0 {
        return false;
    }
    let r = &st.relief;
    let g = grid(part, st, len);
    let c = (iu as f32 + 0.5) * g.bay;
    match balcony(r, st, &g, side, iu, iv) {
        Some((a, b)) if c > a && c < b => r.balc != Balc::Band || iu % r.group.max(1) as i32 == 0 || h01(hash3_u32(iu, iv, side as i32, st.seed ^ 0xd0), 1) < 0.4,
        _ => false,
    }
}

/// The fire escape's bays on a face (two bays wide), if it has one.
fn fire_span(r: &Relief, st: &Style, g: &Grid, side: u32) -> Option<(i32, i32)> {
    if !r.fire || g.nb < 3 || g.last < g.first {
        return None;
    }
    let c0 = ((h01(st.seed ^ side, 77) * (g.nb - 1) as f32) as i32).clamp(0, g.nb - 2);
    Some((c0, c0 + 2))
}

/// An AC box at bay `iu`, storey `iv` (u0, u1, y0, y1, n0, n1), if its window has one; `k` 1: the dense variant's
/// second, hung anywhere on the bay's wall.
#[inline(never)]
fn ac_box(r: &Relief, st: &Style, g: &Grid, side: u32, iu: i32, iv: i32, k: u32) -> Option<[f32; 6]> {
    if r.ac <= 0.0 || (k > 0 && !r.dense) || iv < g.first || iv > g.last || iu < 0 || iu >= g.nb {
        return None;
    }
    let h = hash3_u32(iu, iv, side as i32 + 8 * k as i32, st.seed ^ 0xac);
    if h01(h, 1) >= r.ac * (1.0 - 0.45 * k as f32) {
        return None;
    }
    if k > 0 {
        let (x, y) = (iu as f32 * g.bay + 0.1 + (g.bay - 1.04) * h01(h, 4), g.floor(iv) + (st.sill - 0.1 + 1.2 * h01(h, 5)).min(g.storey - 0.9));
        return balcony(r, st, g, side, iu, iv).is_none().then_some([x, x + 0.84, y, y + 0.56, 0.04, 0.34]);
    }
    if let Some((a, b)) = fire_span(r, st, g, side) {
        if iu >= a && iu < b {
            return None;
        }
    }
    let c = (iu as f32 + 0.5) * g.bay;
    let yf = g.floor(iv);
    match balcony(r, st, g, side, iu, iv) {
        // a condenser standing on the balcony's floor against the wall, at the bay's side
        Some((a, b)) if c > a && c < b => {
            if r.balc == Balc::Loggia {
                return None;
            }
            let x = if h01(h, 2) < 0.5 { (iu as f32 * g.bay).max(a) + 0.15 } else { ((iu + 1) as f32 * g.bay).min(b) - 0.95 };
            Some([x, x + 0.8, yf, yf + 0.58, 0.05, 0.36])
        }
        Some(_) => None,
        None if r.window_unit => Some([c - 0.33, c + 0.33, yf + st.sill + 0.02, yf + st.sill + 0.44, 0.0, 0.38]),
        None => {
            let x = c + 0.25 * (h01(h, 3) - 0.5);
            Some([x - 0.42, x + 0.42, yf + st.sill - 0.74, yf + st.sill - 0.18, 0.04, 0.34])
        }
    }
}

/// A home's balcony's own hash (its group of bays, its storey, its face): what lives on it.
fn home(r: &Relief, st: &Style, side: u32, iu: i32, iv: i32) -> u32 {
    hash3_u32(iu.div_euclid(r.group.max(1) as i32), iv, side as i32, st.seed ^ 0x9a7)
}

/// One thing on a balcony: a box (its u, y, n ranges) or a blob of foliage (its centre and radii), its element.
type Thing = ([f32; 6], bool, u8);

/// What lives on the balcony of storey `iv` over bay `iu` (its span along the face `s`; a band's between its home's
/// dividers): a planter along the inside of its front, a potted plant by the wall at one end, a chair or two facing
/// out, each by the home's hash and the building's shares.
fn life(r: &Relief, st: &Style, g: &Grid, side: u32, iu: i32, iv: i32, (s0, s1): (f32, f32)) -> [Option<Thing>; 11] {
    let mut out = [None; 11];
    let h = home(r, st, side, iu, iv);
    let (s0, s1) = if r.balc == Balc::Band {
        let gp = r.group.max(1) as f32 * g.bay;
        let k = iu.div_euclid(r.group.max(1) as i32) as f32;
        (s0.max(k * gp + 0.15), s1.min((k + 1.0) * gp - 0.15))
    } else {
        (s0, s1)
    };
    let loggia = r.balc == Balc::Loggia;
    let solid = r.front == Front::Solid;
    // the inside of the front and the back (the wall, a loggia's back)
    let fr = if loggia { if solid { -0.14 } else { -0.06 } } else { r.depth - if solid { 0.12 } else { 0.05 } };
    let bk = if loggia { -r.depth } else { 0.0 };
    let yf = g.floor(iv);
    let w = s1 - s0;
    // (a plant is a few clumps of foliage of their own sizes, overlapping)
    let z = |k: u32| 0.6 + 0.8 * h01(h, k);
    if h01(h, 1) < r.green {
        let l = mix(0.8, 2.6, h01(h, 2)).min(w - 0.3);
        if l > 0.4 {
            let a = s0 + 0.15 + (w - 0.3 - l) * h01(h, 3);
            out[0] = Some(([a, a + l, yf, yf + 0.34, fr - 0.36, fr - 0.04], false, POT));
            for k in 0..3 {
                // (kept 5 cm inside the balcony's ends)
                let cx = a + l * (0.18 + 0.32 * k as f32);
                let rx = (0.2 * l * z(20 + k) + 0.06).min(cx - s0 - 0.05).min(s1 - 0.05 - cx);
                out[1 + k as usize] = Some(([cx, yf + 0.36 + 0.1 * z(23 + k), fr - 0.2, rx, 0.28 * z(26 + k), 0.2], true, PLANT));
            }
        }
    }
    if h01(h, 5) < 0.7 * r.green && w > 1.2 {
        let rp = 0.3 + 0.25 * h01(h, 6);
        let x = if h01(h, 7) < 0.5 { s0 + 0.15 + rp } else { s1 - 0.15 - rp };
        out[4] = Some(([x - 0.2, x + 0.2, yf, yf + 0.42, bk + 0.08, bk + 0.48], false, POT));
        out[5] = Some(([x, yf + 0.42 + 0.95 * rp, bk + 0.3, rp, 1.25 * rp, 0.3], true, PLANT));
        out[6] = Some(([x + 0.4 * rp * (z(29) - 1.0) * 2.5, yf + 0.42 + 1.9 * rp, bk + 0.32, 0.7 * rp, 0.8 * rp, 0.26], true, PLANT));
    }
    if h01(h, 8) < r.chairs && w > 1.0 {
        let nm = 0.5 * (bk + fr);
        let n = 1 + (h01(h, 10) < 0.5 && w > 2.0) as usize;
        for k in 0..n {
            let x = s0 + 0.4 + (w - 0.8 - 0.65 * (n - 1) as f32) * h01(h, 9) + 0.65 * k as f32;
            out[7 + 2 * k] = Some(([x - 0.23, x + 0.23, yf + 0.4, yf + 0.46, nm - 0.2, nm + 0.25], false, CHAIR));
            out[8 + 2 * k] = Some(([x - 0.23, x + 0.23, yf + 0.46, yf + 0.88, nm - 0.25, nm - 0.2], false, CHAIR));
        }
    }
    out
}

/// A ray's meeting in a shell: the distance, the normal (world), the element and the side (`var`).
#[derive(Clone, Copy, Debug)]
pub struct ShellHit {
    pub t: f32,
    pub n: Vec3f,
    pub var: u8,
}

/// The ray in a face's frame, with the face and the walk's limits.
struct Ray<'a> {
    o: [f32; 3],
    d: [f32; 3],
    inv: [f32; 3],
    r: &'a Relief,
    st: &'a Style,
    g: Grid,
    side: u32,
    veils: bool,
    corner: bool,
}

/// The nearest meeting so far: distance, local normal, element.
type Best = Option<(f32, [f32; 3], u8)>;

impl Ray<'_> {
    fn at(&self, t: f32) -> [f32; 3] {
        [self.o[0] + self.d[0] * t, self.o[1] + self.d[1] * t, self.o[2] + self.d[2] * t]
    }

    fn take(best: &mut Best, t: f32, n: [f32; 3], var: u8) {
        if best.map_or(true, |b| t < b.0) {
            *best = Some((t, n, var));
        }
    }

    /// A box (u, y, n ranges) met from outside within [ta, tb].
    #[inline(never)]
    fn boxed(&self, best: &mut Best, b: [f32; 6], ta: f32, tb: f32, var: u8) {
        let (lo, hi) = ([b[0], b[2], b[4]], [b[1], b[3], b[5]]);
        let (mut tn, mut tf, mut ax, mut sg) = (f32::NEG_INFINITY, f32::INFINITY, 0usize, 0.0f32);
        for k in 0..3 {
            let (a, c) = ((lo[k] - self.o[k]) * self.inv[k], (hi[k] - self.o[k]) * self.inv[k]);
            let (l, h) = if a < c { (a, c) } else { (c, a) };
            if l > tn {
                tn = l;
                ax = k;
                sg = if a < c { -1.0 } else { 1.0 };
            }
            tf = tf.min(h);
        }
        if tn <= tf && tn >= ta && tn <= tb && tn > 1.0e-4 {
            let mut n = [0.0; 3];
            n[ax] = sg;
            Self::take(best, tn, n, var);
        }
    }

    /// A blob (an ellipsoid: its centre and radii) met from outside within [ta, tb].
    #[inline(never)]
    fn blob(&self, best: &mut Best, b: [f32; 6], ta: f32, tb: f32, var: u8) {
        let (mut a, mut bb, mut c) = (0.0f32, 0.0f32, -1.0f32);
        for k in 0..3 {
            let (o, d) = ((self.o[k] - b[k]) / b[k + 3], self.d[k] / b[k + 3]);
            a += d * d;
            bb += o * d;
            c += o * o;
        }
        let disc = bb * bb - a * c;
        if disc < 0.0 {
            return;
        }
        let t = (-bb - disc.sqrt()) / a;
        if t >= ta && t <= tb && t > 1.0e-4 && best.map_or(true, |x| t < x.0) {
            let p = self.at(t);
            let n = [0, 1, 2].map(|k| (p[k] - b[k]) / (b[k + 3] * b[k + 3]));
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1.0e-6);
            Self::take(best, t, n.map(|x| x / l), var);
        }
    }

    /// A rectangle in the plane `axis` = `c` (its other two coordinates in ranges `a`, `b`, in axis order) crossed
    /// within [ta, tb]: a veil (its normal toward the ray).
    #[inline(never)]
    fn plane(&self, best: &mut Best, axis: usize, c: f32, a: (f32, f32), b: (f32, f32), ta: f32, tb: f32, var: u8) {
        let t = (c - self.o[axis]) * self.inv[axis];
        if !(t >= ta && t <= tb && t > 1.0e-4) {
            return;
        }
        let p = self.at(t);
        let (i, j) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        if p[i] >= a.0 && p[i] <= a.1 && p[j] >= b.0 && p[j] <= b.1 {
            let mut n = [0.0; 3];
            n[axis] = -self.d[axis].signum();
            Self::take(best, t, n, var);
        }
    }

    /// The face's whole-length bands: the cornice (a crown over a bed moulding) and the string course.
    fn bands(&self, best: &mut Best, ta: f32, tb: f32) {
        let (r, g) = (self.r, &self.g);
        // (each band's return round the corner as deep as it stands out)
        let to = |c: f32| g.len + if self.corner { c } else { 0.0 };
        if r.cornice > 0.0 {
            let c = r.cornice;
            if r.bed {
                self.boxed(best, [0.0, to(c), g.top - 0.32, g.top, 0.0, c], ta, tb, CORNICE);
                self.boxed(best, [0.0, to(0.5 * c), g.top - 0.62, g.top - 0.32, 0.0, 0.5 * c], ta, tb, CORNICE);
            } else {
                self.boxed(best, [0.0, to(c), g.top - 0.22, g.top, 0.0, c], ta, tb, CORNICE);
            }
        }
        if r.course > 0.0 && g.first == 0 {
            self.boxed(best, [0.0, to(r.course), g.ground - 0.32, g.ground, 0.0, r.course], ta, tb, COURSE);
        }
    }

    /// What stands in cell (iu, iv) (and what reaches into it from the storey below): the balcony, its front, a
    /// band's dividers, a loggia's recess, an AC box, the fire escape; the wall's plane. The solid meeting and the
    /// veil met within [ta, tb].
    fn cell(&self, iu: i32, iv: i32, ta: f32, tb: f32) -> (Best, Best) {
        let (r, st, g) = (self.r, self.st, &self.g);
        let (mut best, mut veil): (Best, Best) = (None, None);
        let (c0, c1) = (iu as f32 * g.bay, (iu + 1) as f32 * g.bay);
        let mut opening: Option<(f32, f32, f32, f32)> = None;
        // (the ground storey, the parapet and what is over the roof hold nothing but the wall, the bands and the top
        // storey's dividers and stair)
        let bal = if iv >= g.first && iv <= g.last { balcony(r, st, g, self.side, iu, iv) } else { None };
        if let Some((u0, u1)) = bal {
            let yf = g.floor(iv);
            let d = r.depth;
            match r.balc {
                Balc::Loggia => {
                    let yc = yf + g.storey - LOGGIA_HEAD;
                    opening = Some((u0, u1, yf, yc));
                    // the recess: the ray leaves it through its floor, ceiling, sides or back (the back is the wall)
                    let (lo, hi) = ([u0, yf, -d], [u1, yc, 0.0]);
                    let (mut tn, mut tf, mut ex, mut nax) = (f32::NEG_INFINITY, f32::INFINITY, 0usize, 0usize);
                    for k in 0..3 {
                        let (a, c) = ((lo[k] - self.o[k]) * self.inv[k], (hi[k] - self.o[k]) * self.inv[k]);
                        let (l, h) = if a < c { (a, c) } else { (c, a) };
                        if l > tn {
                            tn = l;
                            nax = k;
                        }
                        if h < tf {
                            tf = h;
                            ex = k;
                        }
                    }
                    // (only through its opening may a ray come in)
                    let entered = tn < 1.0e-4 || nax == 2;
                    if tn <= tf && entered && tf >= ta && tf <= tb && tf > 1.0e-4 && !(ex == 2 && self.d[2] > 0.0) {
                        let mut n = [0.0; 3];
                        n[ex] = -self.d[ex].signum();
                        Self::take(&mut best, tf, n, if ex == 2 { WALL } else { RECESS });
                    }
                    if r.front == Front::Solid {
                        self.boxed(&mut best, [u0, u1, yf, yf + RAIL_H - 0.05, -0.14, 0.0], ta, tb, FRONT);
                    } else if self.veils {
                        self.plane(&mut veil, 2, -0.06, (u0, u1), (yf, yf + RAIL_H), ta, tb, VEIL);
                    }
                }
                _ => {
                    let ends = r.balc == Balc::Stack || u0 < c1 && u0 > c0 - 0.5 || u1 > c0 && u1 < c1 + 0.5;
                    if r.front == Front::Solid {
                        self.boxed(&mut best, [u0, u1, yf, yf + RAIL_H, d - 0.12, d], ta, tb, FRONT);
                        if ends {
                            self.boxed(&mut best, [u0, u0 + 0.12, yf, yf + RAIL_H, 0.0, d - 0.12], ta, tb, FRONT);
                            self.boxed(&mut best, [u1 - 0.12, u1, yf, yf + RAIL_H, 0.0, d - 0.12], ta, tb, FRONT);
                        }
                    } else if self.veils {
                        self.plane(&mut veil, 2, d - 0.05, (u0, u1), (yf, yf + RAIL_H), ta, tb, VEIL);
                        if ends {
                            self.plane(&mut veil, 0, u0 + 0.05, (yf, yf + RAIL_H), (0.0, d - 0.05), ta, tb, VEIL);
                            self.plane(&mut veil, 0, u1 - 0.05, (yf, yf + RAIL_H), (0.0, d - 0.05), ta, tb, VEIL);
                        }
                    }
                }
            }
            // its plants and chairs
            if r.green + r.chairs > 0.0 {
                for (b, round, var) in life(r, st, g, self.side, iu, iv, (u0, u1)).into_iter().flatten() {
                    if round {
                        self.blob(&mut best, b, ta, tb, var);
                    } else {
                        self.boxed(&mut best, b, ta, tb, var);
                    }
                }
            }
        }
        // a balcony's slab, or the roof carried out over the top storey's
        let over = if iv == g.last + 1 { canopy(r, st, g, self.side, iu, iv) } else if matches!(r.balc, Balc::Stack | Balc::Band) { bal } else { None };
        if let Some((u0, u1)) = over {
            let yf = g.floor(iv);
            self.boxed(&mut best, [u0, u1, yf - SLAB_T, yf, 0.0, r.depth], ta, tb, SLAB);
        }
        // a band's dividers between the homes, at the bay lines a group apart, from this storey and the one below
        if r.balc == Balc::Band {
            let gp = r.group.max(1) as i32;
            for e in [iu, iu + 1] {
                if e > 0 && e < g.nb && e % gp == 0 {
                    let x = e as f32 * g.bay;
                    for k in [iv, iv - 1] {
                        if k >= g.first && k <= g.last {
                            let yf = g.floor(k);
                            self.boxed(&mut best, [x - 0.1, x + 0.1, yf, yf + g.storey - SLAB_T, 0.0, r.depth], ta, tb, FIN);
                        }
                    }
                }
            }
        }
        for k in 0..2 {
            if let Some(b) = ac_box(r, st, g, self.side, iu, iv, k) {
                self.boxed(&mut best, b, ta, tb, AC);
            }
        }
        if r.dense && iv >= g.first && iv <= g.last && bal.is_none() {
            self.dense_cell(&mut best, &mut veil, iu, iv, ta, tb);
        }
        // the fire escape: a platform at each storey's sill, its railings, a stair up to the next platform
        if let Some((a, b)) = fire_span(r, st, g, self.side) {
            if iu >= a && iu < b {
                let (u0, u1) = (a as f32 * g.bay + 0.08, b as f32 * g.bay - 0.08);
                for k in [iv, iv - 1] {
                    if k < g.first || k > g.last {
                        continue;
                    }
                    let yp = g.floor(k) + st.sill - 0.1;
                    if k == iv {
                        self.boxed(&mut best, [u0, u1, yp - 0.07, yp, 0.0, FIRE_D], ta, tb, FIRE);
                        if self.veils {
                            self.plane(&mut veil, 2, FIRE_D - 0.03, (u0, u1), (yp, yp + 0.95), ta, tb, FIRE_VEIL);
                            self.plane(&mut veil, 0, u0 + 0.02, (yp, yp + 0.95), (0.0, FIRE_D), ta, tb, FIRE_VEIL);
                            self.plane(&mut veil, 0, u1 - 0.02, (yp, yp + 0.95), (0.0, FIRE_D), ta, tb, FIRE_VEIL);
                        }
                    }
                    if k < g.last {
                        self.stair(&mut best, &mut veil, (u0, u1), yp, k, ta, tb);
                    }
                }
            }
        }
        // the wall's plane, where the ray comes to it from outside and no loggia opens
        let dn = self.d[2];
        if dn < 0.0 {
            let t = -self.o[2] * self.inv[2];
            if t >= ta && t <= tb && t > 1.0e-4 && best.map_or(true, |b| t < b.0) {
                let p = self.at(t);
                let open = opening.map_or(false, |(u0, u1, y0, y1)| p[0] > u0 && p[0] < u1 && p[1] > y0 && p[1] < y1);
                // (the wall ends where its face does: past it a corner's cut)
                if !open && p[0] >= 0.0 && p[0] <= g.len {
                    best = Some((t, [0.0, 0.0, 1.0], WALL));
                }
            }
        }
        (best, veil)
    }

    /// The dense variant's cell (PBG's Kowloon look) where no balcony stands: a cage of bars over a third of the windows
    /// (a floor and a roof plate, bars at the front and sides), a planter on the sill of some others, a pipe up the pier
    /// at the bay's left on some columns.
    #[inline(never)]
    fn dense_cell(&self, best: &mut Best, veil: &mut Best, iu: i32, iv: i32, ta: f32, tb: f32) {
        let (st, g) = (self.st, &self.g);
        let hc = hash3_u32(iu, iv, self.side as i32, st.seed ^ 0xca9);
        let yf = g.floor(iv);
        let (a, b) = ((iu as f32 + 0.5 - 0.5 * st.win) * g.bay, (iu as f32 + 0.5 + 0.5 * st.win) * g.bay);
        if h01(hc, 1) < 0.35 {
            let (u0, u1, y0, y1) = (a - 0.12, b + 0.12, yf + st.sill - 0.12, (yf + g.storey - st.head + 0.18).min(yf + g.storey - 0.36));
            let d = mix(0.45, CAGE_D, h01(hc, 2));
            self.boxed(best, [u0, u1, y0 - 0.06, y0, 0.0, d], ta, tb, FIRE);
            self.boxed(best, [u0 - 0.05, u1 + 0.05, y1, y1 + 0.06, 0.0, d + 0.05], ta, tb, FIRE);
            if self.veils {
                self.plane(veil, 2, d - 0.02, (u0, u1), (y0, y1), ta, tb, VEIL);
                self.plane(veil, 0, u0 + 0.02, (y0, y1), (0.0, d), ta, tb, VEIL);
                self.plane(veil, 0, u1 - 0.02, (y0, y1), (0.0, d), ta, tb, VEIL);
            }
        } else if h01(hc, 3) < 0.3 {
            let y = yf + st.sill;
            self.boxed(best, [a + 0.05, b - 0.05, y - 0.02, y + 0.2, 0.02, 0.28], ta, tb, POT);
            self.blob(best, [0.5 * (a + b), y + 0.3, 0.16, 0.42 * (b - a), 0.2, 0.15], ta, tb, PLANT);
        }
        if h01(hash3_u32(iu, 0, self.side as i32, st.seed ^ 0x919), 1) < 0.3 {
            let x = iu as f32 * g.bay + 0.18;
            self.boxed(best, [x - 0.06, x + 0.06, yf - 0.3, yf + g.storey - 0.3, 0.03, 0.15], ta, tb, COURSE);
        }
    }

    /// A fire escape's stair from the platform at `yp` (storey `k`) up to the next: its treads a strip 0.55 m wide in
    /// the platform's middle, rising along the face, to the right on even storeys and to the left on odd ones; on its
    /// outer side the stringer (solid, 0.2 m under the treads' line) and over it the handrail and balusters (a veil).
    fn stair(&self, best: &mut Best, veil: &mut Best, (u0, u1): (f32, f32), yp: f32, k: i32, ta: f32, tb: f32) {
        let (ua, slope, run) = stair_line(u0, u1, self.g.storey, k);
        // the outer side's plane
        let t = (STAIR_OUT - self.o[2]) * self.inv[2];
        if t >= ta && t <= tb && t > 1.0e-4 {
            let p = self.at(t);
            let s = (p[0] - ua) * slope.signum();
            if s >= 0.0 && s <= run {
                let y = p[1] - (yp + slope * (p[0] - ua));
                let n = [0.0, 0.0, -self.d[2].signum()];
                if (-0.2..=0.0).contains(&y) {
                    Self::take(best, t, n, STAIR);
                } else if y > 0.0 && y <= 0.95 && self.veils {
                    Self::take(veil, t, n, STAIR_VEIL);
                }
            }
        }
        // y - yp = slope (u - ua)
        let den = self.d[1] - slope * self.d[0];
        if den.abs() < 1.0e-6 {
            return;
        }
        let t = (yp + slope * (self.o[0] - ua) - self.o[1]) / den;
        if !(t >= ta && t <= tb && t > 1.0e-4) {
            return;
        }
        let p = self.at(t);
        let s = (p[0] - ua) * slope.signum();
        if s >= 0.0 && s <= run && p[2] >= 0.22 && p[2] <= 0.77 {
            let l = (slope * slope + 1.0).sqrt();
            let mut n = [-slope / l, 1.0 / l, 0.0];
            if n[0] * self.d[0] + n[1] * self.d[1] > 0.0 {
                n = [-n[0], -n[1], 0.0];
            }
            Self::take(best, t, n, STAIR);
        }
    }
}

/// How far out a fire escape stair's outer side stands (m).
const STAIR_OUT: f32 = 0.77;

/// A fire escape stair's line from the platform of storey `k` (its span along the face u0..u1): where it starts along
/// the face, its slope (rise over run, its sign the way it climbs) and its run.
fn stair_line(u0: f32, u1: f32, storey: f32, k: i32) -> (f32, f32, f32) {
    let run = (u1 - u0 - 0.4).min(2.8);
    if k.rem_euclid(2) == 0 {
        (u0 + 0.15, storey / run, run)
    } else {
        (u1 - 0.15, -storey / run, run)
    }
}

/// A ray against the shell of `part`'s face on `side` (o, d world; d unit) up to `tmax`: the nearest relief or wall
/// met (a veil only with `veils`).
pub fn trace(part: &Part, st: &Style, side: u32, o: Vec3f, d: Vec3f, tmax: f32, veils: bool) -> Option<ShellHit> {
    let r = &st.relief;
    let f = frame(part, side);
    let (ol, dl) = (f.local(o), f.dir(d));
    let (o3, inv) = ([ol.x, ol.y, ol.z], [1.0 / dl.x, 1.0 / dl.y, 1.0 / dl.z]);
    // the shell's box (out to `len_to` along the face)
    let (lo, hi) = ([0.0, part.lo.y, -r.inset()], [f.len, part.hi.y, r.reach()]);
    let span = |len_to: f32| {
        let (mut t0, mut t1) = (0.0f32, tmax);
        for k in 0..3 {
            let h = if k == 0 { len_to } else { hi[k] };
            let (a, c) = ((lo[k] - o3[k]) * inv[k], (h - o3[k]) * inv[k]);
            let (l, h) = if a < c { (a, c) } else { (c, a) };
            t0 = t0.max(l);
            t1 = t1.min(h);
        }
        (t0, t1)
    };
    // (where the face at its far end carries a shell too, the bands turn the corner: their returns fill the square
    // between the two faces' shells, met from this face's)
    let corner = corner(part, r, side);
    let (b0, b1) = span(f.len + if corner { r.cornice.max(r.course) } else { 0.0 });
    if !(b0 <= b1) {
        return None;
    }
    let g = grid(part, st, f.len);
    let ray = Ray { o: o3, d: [dl.x, dl.y, dl.z], inv, r, st, g, side, veils, corner };
    let mut best: Best = None;
    ray.bands(&mut best, b0, b1);
    let out = |b: (f32, [f32; 3], u8)| ShellHit { t: b.0, n: f.world_dir(vec3f(b.1[0], b.1[1], b.1[2])), var: b.2 | (side as u8) << 4 };
    let (t0, t1) = if corner { span(f.len) } else { (b0, b1) };
    if !(t0 <= t1) {
        return best.map(out);
    }
    // the walk over the bays and the storeys (rows from 0.3 m under each floor, so a slab is in its storey's row)
    let ybase = g.ground - 0.3;
    let p = ray.at(t0 + 1.0e-4);
    let mut iu = ((p[0] / g.bay).floor() as i32).clamp(0, g.nb - 1);
    let mut iv = ((p[1] - ybase) / g.storey).floor() as i32;
    let mut t = t0;
    loop {
        let tu = if ray.d[0] > 0.0 { ((iu + 1) as f32 * g.bay - ray.o[0]) * ray.inv[0] } else if ray.d[0] < 0.0 { (iu as f32 * g.bay - ray.o[0]) * ray.inv[0] } else { f32::INFINITY };
        let tv = if ray.d[1] > 0.0 { (ybase + (iv + 1) as f32 * g.storey - ray.o[1]) * ray.inv[1] } else if ray.d[1] < 0.0 { (ybase + iv as f32 * g.storey - ray.o[1]) * ray.inv[1] } else { f32::INFINITY };
        let te = tu.min(tv).min(t1);
        let lim = best.map_or(te, |b| te.min(b.0));
        let (solid, veil) = ray.cell(iu, iv, t, lim);
        if let Some(v) = veil {
            if solid.map_or(true, |s| v.0 < s.0) && best.map_or(true, |b| v.0 < b.0) {
                return Some(out(v));
            }
        }
        if let Some(s) = solid {
            return Some(out(s));
        }
        if let Some(b) = best {
            if b.0 <= te {
                return Some(out(b));
            }
        }
        if te >= t1 {
            return best.map(out);
        }
        if tu < tv {
            iu += if ray.d[0] > 0.0 { 1 } else { -1 };
            if iu < 0 || iu >= g.nb {
                return best.map(out);
            }
        } else {
            iv += if ray.d[1] > 0.0 { 1 } else { -1 };
        }
        t = te;
    }
}

/// What water leaves on a wall with relief at (u along the face, y up; m) seen `fu` wide along it (`patterns::curtain`,
/// the room's streaks): streaks hanging from where the slab over it meets the wall (its ends, a band's dividers), and
/// rust-brown ones under each AC box hung on it. (cover 0..1, the rust's share of it)
#[allow(clippy::too_many_arguments)]
pub fn wall_stain(part: &Part, st: &Style, side: u32, len: f32, u: f32, y: f32, fu: f32, wear: f32) -> (f32, f32) {
    let r = &st.relief;
    let g = grid(part, st, len);
    let s = ((y - g.ground + 0.01) / g.storey).floor() as i32;
    if s < 0 || g.nb < 1 {
        return (0.0, 0.0);
    }
    let iu = ((u / g.bay).floor() as i32).clamp(0, g.nb - 1);
    let fade = stained(wear);
    if fade <= 0.0 {
        return (0.0, 0.0);
    }
    let share = 0.35 * fade + 0.5 * wear;
    let mut cov = 0.0f32;
    // (the slab end nearest, from this bay's canopy and its neighbours': a streak hangs 0.4 m either side of its end,
    // past the bay line)
    let mut c = f32::INFINITY;
    for k in [iu - 1, iu, iu + 1] {
        if let Some((u0, u1)) = canopy(r, st, &g, side, k, s + 1) {
            for e in [u0, u1] {
                if (u - e).abs() < (u - c).abs() {
                    c = e;
                }
            }
        }
    }
    if c.is_finite() {
        let gp = r.group.max(1) as f32 * g.bay;
        let k = (u / gp).round() * gp;
        if r.balc == Balc::Band && k > 0.0 && k < g.len && (u - k).abs() < (u - c).abs() {
            c = k;
        }
        if (u - c).abs() < 0.5 {
            let d = g.floor(s + 1) - SLAB_T - y;
            let reach = (0.8 * g.storey).min(2.4);
            cov = curtain(u, d, fu, 0.3, reach, share, true, st.seed ^ hash3_u32(s, side as i32, (c * 4.0) as i32, 0x57a)).0 * super::facade::span(u, c - 0.4, c + 0.4, fu);
        }
    }
    let mut rust = 0.0f32;
    for (k, j) in [(s, 0), (s + 1, 0), (s, 1), (s + 1, 1)] {
        if let Some(b) = ac_box(r, st, &g, side, iu, k, j).filter(|b| b[4] < 0.045) {
            // (from its drain at one end)
            let hd = hash3_u32(iu, k, side as i32, 0x57b);
            let x = if h01(hd, 1) < 0.5 { b[0] + 0.12 } else { b[1] - 0.12 };
            let d = b[2] - y;
            let wd = 0.07 + 0.05 * d.clamp(0.0, 2.0);
            // (darkest under the drain, thinning to either side and down: the tent across it box filtered over the
            // footprint, its mean once the footprint is wider; the streaks' noise 2.5 times finer along, so filtered
            // at 2.5 times the footprint there)
            let across = tent(u - x, wd, fu);
            let c = (1.6 * curtain(2.5 * u, d, 2.5 * fu, 0.25, 2.2, 0.75 * fade, true, st.seed ^ hd).0 * across * (1.0 - 0.6 * (d / 2.2).clamp(0.0, 1.0))).min(1.0);
            rust = rust.max(c * fade);
        }
    }
    let all = cov.max(rust);
    (all, if all > 0.0 { rust / all } else { 0.0 })
}

/// The tent 1 - |t| / w (0 past w) box filtered over a footprint `f` wide round `t`: its exact mean there.
fn tent(t: f32, w: f32, f: f32) -> f32 {
    if f < 1.0e-5 {
        return (1.0 - t.abs() / w).max(0.0);
    }
    // (its integral from -w to x)
    let prim = |x: f32| {
        let x = x.clamp(-w, w);
        if x < 0.0 {
            (x + w) * (x + w) / (2.0 * w)
        } else {
            w - (w - x) * (w - x) / (2.0 * w)
        }
    };
    (prim(t + 0.5 * f) - prim(t - 0.5 * f)) / f
}

/// The irradiance a rectangle of unit radiance gives `p` facing `n` (both in the face's frame; pi times its view
/// factor): the plane `axis` = `c`, its other two coordinates in ranges `a`, `b` (axis order); clipped to the half
/// space in front of the surface and, with `sky`, to above `p` (the part that hides the sky).
fn rect_ff(p: Vec3f, n: Vec3f, axis: usize, c: f32, a: (f32, f32), b: (f32, f32), sky: bool) -> f32 {
    let pa = [p.x, p.y, p.z];
    let na = [n.x, n.y, n.z];
    let (i, j) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    if na[axis] != 0.0 && (c - pa[axis]) * na[axis] <= 1.0e-4 {
        return 0.0;
    }
    if sky && axis == 1 && c <= pa[1] {
        return 0.0;
    }
    let mut r = [a, b];
    for (m, k) in [i, j].into_iter().enumerate() {
        if na[k] > 0.0 {
            r[m].0 = r[m].0.max(pa[k] + 1.0e-3);
        } else if na[k] < 0.0 {
            r[m].1 = r[m].1.min(pa[k] - 1.0e-3);
        }
        if sky && k == 1 {
            r[m].0 = r[m].0.max(pa[1]);
        }
    }
    if r[0].1 <= r[0].0 || r[1].1 <= r[1].0 {
        return 0.0;
    }
    let pt = |x: f32, y: f32| {
        let mut v = [0.0; 3];
        v[axis] = c;
        v[i] = x;
        v[j] = y;
        vec3f(v[0], v[1], v[2])
    };
    polygon_light(p, n, &[pt(r[0].0, r[1].0), pt(r[0].1, r[1].0), pt(r[0].1, r[1].1), pt(r[0].0, r[1].1)])
}

/// The share of its open sky a relief surface or the wall at `p` (world) facing `n` keeps: one less the view factors
/// of what hides it (the soffit of the balcony over it, the wall behind a balcony's floor, a band's dividers, a
/// loggia's ceiling, sides and back) over the sky's above its horizon (`rect_ff` over pi).
pub fn sky_open(part: &Part, st: &Style, side: u32, p: Vec3f, n: Vec3f) -> f32 {
    let r = &st.relief;
    let f = frame(part, side);
    let (pl, nl) = (f.local(p), f.dir(n));
    let up = 0.5 * (1.0 + nl.y);
    if up < 0.01 {
        return 1.0;
    }
    let g = grid(part, st, f.len);
    let s = ((pl.y - g.ground + 0.01) / g.storey).floor() as i32;
    let iu = ((pl.x / g.bay).floor() as i32).clamp(0, g.nb - 1);
    let mut hid = 0.0f32;
    // a loggia's recess
    if pl.z < -0.02 {
        if let Some((u0, u1)) = balcony(r, st, &g, side, iu, s).filter(|_| r.balc == Balc::Loggia) {
            let (yf, yc, d) = (g.floor(s), g.floor(s) + g.storey - LOGGIA_HEAD, r.depth);
            hid += rect_ff(pl, nl, 1, yc, (u0, u1), (-d, 0.0), true);
            hid += rect_ff(pl, nl, 0, u0, (yf, yc), (-d, 0.0), true);
            hid += rect_ff(pl, nl, 0, u1, (yf, yc), (-d, 0.0), true);
            hid += rect_ff(pl, nl, 2, -d, (u0, u1), (yf, yc), true);
        }
        return (1.0 - hid / (PI * up)).clamp(0.0, 1.0);
    }
    // the soffit of the balcony over the storey, the wall behind up to it
    let over = canopy(r, st, &g, side, iu, s + 1);
    let ys = g.floor(s + 1) - SLAB_T;
    if let Some((u0, u1)) = over {
        hid += rect_ff(pl, nl, 1, ys, (u0, u1), (0.0, r.depth), true);
    }
    if pl.z > 0.02 {
        let top = if over.is_some() { ys } else { pl.y + 30.0 };
        hid += rect_ff(pl, nl, 2, 0.0, (pl.x - 30.0, pl.x + 30.0), (pl.y, top), true);
    }
    // a band's dividers either side
    if r.balc == Balc::Band && s >= g.first && s <= g.last {
        let gp = r.group.max(1) as f32 * g.bay;
        let (xl, xr) = ((pl.x / gp).floor() * gp, ((pl.x / gp).floor() + 1.0) * gp);
        for x in [xl, xr] {
            if x > 0.0 && x < g.len {
                hid += rect_ff(pl, nl, 0, x, (g.floor(s), ys), (0.0, r.depth), true);
            }
        }
    }
    (1.0 - hid / (PI * up)).clamp(0.0, 1.0)
}

/// What a lit window throws on a relief surface at `p` (world) facing `n`: the windows of its storey's bay and the
/// bays either side, each a lit panel (`light`: its rectangle along the face and up, its radiance) by its exact view
/// factor. The windows of a loggia stand at its back.
pub fn window_spill(part: &Part, st: &Style, side: u32, p: Vec3f, n: Vec3f, light: &dyn Fn(i32, i32) -> Option<(f32, f32, f32, f32, Vec3f)>) -> Vec3f {
    let f = frame(part, side);
    let (pl, nl) = (f.local(p), f.dir(n));
    let g = grid(part, st, f.len);
    let s = ((pl.y - g.ground + 0.01) / g.storey).floor() as i32;
    if s < 0 {
        return Vec3f::default();
    }
    let iu = (pl.x / g.bay).floor() as i32;
    let back = if st.relief.balc == Balc::Loggia { -st.relief.depth } else { 0.0 };
    let mut e = Vec3f::default();
    for k in iu - 1..=iu + 1 {
        if let Some((u0, u1, y0, y1, l)) = light(k, s) {
            e += l * rect_ff(pl, nl, 2, back, (u0, u1), (y0, y1), false);
        }
    }
    e
}

/// A veil's bars seen at the footprint (`fu` along it, `fv` up): their cover and colour, and whether it is glass (its
/// cover then the share the glass dims and mirrors). `p` world, `n` the veil's normal.
pub fn veil(part: &Part, st: &Style, side: u32, var: u8, p: Vec3f, n: Vec3f, fu: f32, fv: f32) -> (f32, Vec3f, bool) {
    use super::facade::{pulse, span};
    let r = &st.relief;
    let f = frame(part, side);
    let pl = f.local(p);
    let g = grid(part, st, f.len);
    // along the veil: u on a front, the depth on a side
    let across = if f.dir(n).x.abs() > 0.5 { pl.z } else { pl.x };
    if var == STAIR_VEIL {
        // the handrail along the stair's line 0.9 m over it, balusters every 0.12 m along the face
        let (Some((a, b)), s) = (fire_span(r, st, &g, side), ((pl.y - g.ground + 0.01) / g.storey).floor() as i32) else { return (0.0, Vec3f::default(), false) };
        let (u0, u1) = (a as f32 * g.bay + 0.08, b as f32 * g.bay - 0.08);
        let mut y = 1.0;
        for k in [s, s - 1] {
            let (ua, slope, _) = stair_line(u0, u1, g.storey, k);
            let yl = pl.y - (g.floor(k) + st.sill - 0.1 + slope * (pl.x - ua));
            if (0.0..=0.95).contains(&yl) {
                y = yl;
            }
        }
        let rail = span(y, 0.88, 0.94, fv * 1.3);
        let bars = pulse(pl.x, 0.0, 0.016, 0.12, fu);
        return ((rail + (1.0 - rail) * bars).min(1.0), vec3f(0.05, 0.048, 0.047), false);
    }
    if var == FIRE_VEIL {
        let s = ((pl.y - g.ground + 0.01) / g.storey).floor() as i32;
        let yp = g.floor(s) + st.sill - 0.1;
        let y = pl.y - yp;
        // the rails (top, middle) and the balusters, black paint
        let rails = 1.0 - (1.0 - span(y, 0.9, 0.95, fv)) * (1.0 - span(y, 0.45, 0.49, fv)) * (1.0 - span(y, 0.0, 0.06, fv));
        let bars = pulse(across, 0.0, 0.016, 0.11, fu);
        return ((rails + (1.0 - rails) * bars).min(1.0), vec3f(0.05, 0.048, 0.047), false);
    }
    let s = ((pl.y - g.ground + 0.25) / g.storey).floor() as i32;
    let y = pl.y - g.floor(s);
    let rail = span(y, RAIL_H - 0.05, RAIL_H, fv);
    let base = span(y, 0.0, 0.05, fv);
    let (cov, glass) = match r.front {
        Front::Bars => (pulse(across, 0.0, 0.022, 0.11, fu), false),
        Front::Cables => ((1.0 - pulse(y, 0.0, 0.01, 0.13, fv)) * pulse(across, 0.0, 0.045, 1.2, fu) + pulse(y, 0.0, 0.01, 0.13, fv), false),
        Front::Glass => (0.3, true),
        Front::Solid => (1.0, false),
    };
    let frame_k = 1.0 - (1.0 - rail) * (1.0 - base);
    if glass {
        // the glass's dim and mirror, the handrail and the shoe in the front's colour
        return (cov * (1.0 - frame_k) + frame_k, r.front_c, frame_k < 0.5);
    }
    (cov + (1.0 - cov) * frame_k, r.front_c, false)
}

/// A relief element's albedo at `p` (world) facing `n`, seen at `foot` (m), its building's wall `w0` there, the city's
/// wear: the balconies' slabs and solid fronts stained, what lives on them.
#[allow(clippy::too_many_arguments)]
pub fn albedo(part: &Part, st: &Style, side: u32, var: u8, p: Vec3f, n: Vec3f, foot: f32, w0: Vec3f, wear: f32) -> Vec3f {
    use super::facade::{pulse, span};
    let r = &st.relief;
    let f = frame(part, side);
    let (pl, nl) = (f.local(p), f.dir(n));
    let g = grid(part, st, f.len);
    // the accent's paint on the balconies' slabs, dividers and solid fronts
    let w0 = if r.paint.x > 0.0 && !r.column { r.paint } else { w0 };
    let s = ((pl.y - g.ground + 0.01) / g.storey).floor() as i32;
    let dirt = 0.25 * stained(wear) + 0.9 * wear;
    match var {
        SLAB => {
            if nl.y > 0.5 {
                // the floor: tiles or screed, its joints
                let k = 1.0 - 0.12 * (1.0 - (1.0 - pulse(pl.x, 0.0, 0.006, 0.3, foot)) * (1.0 - pulse(pl.z, 0.0, 0.006, 0.3, foot)));
                r.floor_c * k
            } else if nl.y < -0.5 {
                // its soffit, the dirt water leaves creeping in under the front edge
                let edge = span(pl.z, r.depth - 0.3, r.depth, foot) * (0.6 + 0.4 * gl(pl.x, pl.z, 0.8, foot, st.seed ^ 0x51a));
                w0 * (0.95 - 0.3 * dirt * edge.max(0.0))
            } else {
                // the slab's edge: weathered in long stains of their own strength, its drip line under it
                let yl = pl.y - g.floor(((pl.y - g.ground + 0.25) / g.storey).floor() as i32);
                let stain = smooth(-0.2, 0.5, gl(pl.x, yl + 7.3 * s as f32, 1.6, foot, st.seed ^ 0x5ab)) * (0.55 + 0.45 * gl(pl.x, 3.1 * s as f32, 0.35, foot, st.seed ^ 0x5ac));
                w0 * (1.0 - 0.2 * span(yl, -SLAB_T, -SLAB_T + 0.03, foot)) * (1.0 - 0.35 * dirt * stain.max(0.0))
            }
        }
        FRONT | FIN => {
            if r.front == Front::Solid && var == FRONT {
                // a solid front's outer face: streaks hanging from its top
                let top = g.floor(s) + if r.balc == Balc::Loggia { RAIL_H - 0.05 } else { RAIL_H };
                let out = nl.z > 0.5 || nl.x.abs() > 0.5;
                let (cov, _) = if out { curtain(pl.x + pl.z, top - pl.y, foot, 0.5, 1.1, 0.35 * stained(wear) + 0.5 * wear, false, st.seed ^ hash3_u32(s, side as i32, 5, 0x5f)) } else { (0.0, 0.0) };
                let c = if r.paint.x > 0.0 && !r.column { r.paint } else { r.front_c };
                c * (1.0 - 0.5 * dirt * cov)
            } else {
                w0
            }
        }
        PLANT | POT | CHAIR => {
            let h = home(r, st, side, (pl.x / g.bay).floor() as i32, s);
            match var {
                // foliage: a green of the home's (now and then a bougainvillea's magenta or a geranium's red) in
                // clumps of leaves and the dark between them
                PLANT => {
                    let c = pick(h, 11, &[[0.07, 0.12, 0.04], [0.1, 0.15, 0.05], [0.12, 0.13, 0.06], [0.06, 0.1, 0.05]]);
                    let (x, y) = (pl.x + 0.7 * pl.z, pl.y - 0.4 * pl.z);
                    let clump = smooth(-0.35, 0.45, gl(x, y, 0.16, foot, h) + 0.5 * gl(x, y, 0.06, foot, h ^ 1));
                    let leaf = c * (0.3 + 1.1 * clump);
                    // (a home in four with its plants in flower: a bougainvillea's magenta, a geranium's red, white)
                    if h01(h, 14) < 0.25 {
                        let fl = pick(h, 15, &[[0.5, 0.06, 0.24], [0.5, 0.06, 0.04], [0.62, 0.6, 0.55]]);
                        let kl = lod(0.18, foot);
                        let k = kl * smooth(0.2, 0.45, gl(x, y, 0.09, foot, h ^ 2)) + (1.0 - kl) * 0.2;
                        return leaf * (1.0 - k) + fl * k;
                    }
                    leaf
                }
                POT => pick(h, 12, &[[0.45, 0.22, 0.13], [0.4, 0.4, 0.38], [0.7, 0.7, 0.68], [0.2, 0.2, 0.2]]),
                _ => pick(h, 13, &[[0.78, 0.77, 0.74], [0.08, 0.08, 0.08], [0.35, 0.22, 0.12]]),
            }
        }
        RECESS => {
            if nl.y > 0.5 {
                r.floor_c
            } else {
                w0
            }
        }
        AC => {
            // a condenser's casing (off-white or grey), its fan a dark disc in its front, louvres on a window unit
            // (one colour per unit: the bay and storey it stands in)
            let iu = (pl.x / g.bay).floor() as i32;
            let s = ((pl.y - g.ground + 0.01) / g.storey).floor() as i32;
            let ph = hash3_u32(iu, s, side as i32, st.seed ^ 0xac5);
            let body = pick(ph, 1, &[[0.74, 0.73, 0.70], [0.62, 0.62, 0.6], [0.55, 0.52, 0.46]]);
            if nl.z > 0.5 {
                // (the box met: the one round the point)
                let at = |k| ac_box(r, st, &g, side, iu, s, k).filter(|b| pl.x > b[0] - 0.01 && pl.x < b[1] + 0.01 && pl.y > b[2] - 0.01 && pl.y < b[3] + 0.01);
                match at(0).or_else(|| at(1)) {
                    Some(b) if r.window_unit => {
                        let grille = span(pl.x, b[0] + 0.05, b[1] - 0.05, foot) * span(pl.y, b[2] + 0.06, b[3] - 0.06, foot);
                        body * (1.0 - 0.45 * grille * (0.6 + 0.4 * pulse(pl.y, 0.0, 0.012, 0.03, foot)))
                    }
                    Some(b) => {
                        let (cx, cy, rad) = (b[0] + 0.32, 0.5 * (b[2] + b[3]), 0.21);
                        let d = ((pl.x - cx).powi(2) + (pl.y - cy).powi(2)).sqrt();
                        let fan = (0.5 - (d - rad) / foot.max(1.0e-3)).clamp(0.0, 1.0);
                        body * (1.0 - fan) + vec3f(0.05, 0.05, 0.055) * fan
                    }
                    None => body,
                }
            } else {
                body * if nl.y > 0.5 { 0.9 } else { 0.85 }
            }
        }
        FIRE | STAIR => {
            let rust = h01(st.seed, 78);
            let paint = vec3f(0.05, 0.048, 0.047) * (1.0 - rust) + vec3f(0.13, 0.08, 0.06) * rust;
            if var == STAIR {
                // the treads' edges catch the light
                paint * (1.0 + 1.5 * pulse(pl.x, 0.0, 0.04, 0.25, foot))
            } else {
                paint
            }
        }
        CORNICE => {
            if nl.y < -0.5 {
                // a crown's soffit with the dark gaps between its brackets
                st.trim * (1.0 - 0.5 * pulse(pl.x, 0.0, 0.3, 0.6, foot))
            } else if nl.y > 0.5 {
                // its top: a weathered flashing, dirt and moss on it by wear
                let m = smooth(-0.2, 0.4, gl(pl.x, pl.z, 0.3, foot, st.seed ^ 0x3a) + 0.5 * gl(pl.x, pl.z, 0.1, foot, st.seed ^ 0x3b)) * (0.1 + 0.4 * dirt.min(1.0));
                st.trim * (0.78 * (1.0 - m)) + super::facade::MOSS * m
            } else if r.bed && pl.y < g.top - 0.32 {
                // the bed moulding: a row of dentils (their gaps in shade), the shadow line along its foot
                let dentil = span(pl.y, g.top - 0.5, g.top - 0.36, foot) * pulse(pl.x, 0.09, 0.16, 0.16, foot);
                st.trim * (1.0 - 0.45 * dentil) * (1.0 - 0.3 * span(pl.y, g.top - 0.62, g.top - 0.58, foot))
            } else {
                // the crown's front: the cyma's lip catching the sky over the drip's shadow, the fascia under it with a
                // fine fillet
                let lip = span(pl.y, g.top - 0.06, g.top + 0.01, foot);
                let drip = span(pl.y, g.top - 0.11, g.top - 0.06, foot);
                let fillet = span(pl.y, g.top - 0.21, g.top - 0.19, foot);
                st.trim * (1.0 + 0.12 * lip - 0.4 * drip - 0.15 * fillet)
            }
        }
        COURSE => st.trim,
        _ => w0,
    }
}
