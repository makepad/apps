//! The near carrier: a ray walked through the city's lattice cell by cell (a 2D DDA over the blocks and their
//! streets), meeting each cell's boxes analytically. A flat roof is a box whose top is its parapet's coping: a ray
//! that comes down inside the coping falls into the roof's well and meets its floor or the parapet's inner face.
//! Nothing is allocated; a cell lower than the ray where it crosses it is passed without a test. A face with relief
//! (relief.rs) is met through its shell: what stands before the wall, and the wall itself.
use makepad_draw::*;

use super::lots::{City, Part, Role, Style};
use super::{life, relief};

/// The parapet's wall: how far in from a roof's edge its inner face stands (m).
pub const PARAPET_WALL: f32 = 0.3;

/// Which face of a box a ray met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// A wall facing out.
    Side,
    /// The top of a box: a parapet's coping, or a plain roof.
    Top,
    /// The floor of a roof's well, inside the parapet.
    Roof,
    /// The parapet's inner face.
    Inner,
    /// A tank's stand: its legs and the deck under the tank.
    Leg,
    /// Relief before a face (relief.rs): a balcony, an AC box, a fire escape, a cornice, a railing (`Hit::var`).
    Relief,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub p: Vec3f,
    pub n: Vec3f,
    pub part: u32,
    pub face: Face,
    /// On a face with relief: what was met (relief.rs's elements, the low four bits) and the face's side (the high four).
    pub var: u8,
}

fn axis(v: Vec3f, k: usize) -> f32 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn unit(k: usize, s: f32) -> Vec3f {
    match k {
        0 => vec3f(s, 0.0, 0.0),
        1 => vec3f(0.0, s, 0.0),
        _ => vec3f(0.0, 0.0, s),
    }
}

/// A ray starting inside the part: in its roof's well (a shadow ray from the roof or from the parapet's inner face) it
/// meets the parapet's inner face or the floor unless it leaves over the coping; anywhere else in the part (the
/// viewer's own building seen from its rooms) it passes.
fn from_well(q: &Part, o: Vec3f, d: Vec3f, inv: Vec3f) -> Option<(f32, Vec3f, Face)> {
    let w = PARAPET_WALL;
    let floor = q.hi.y - q.parapet;
    if q.parapet <= 0.0 || o.y < floor - 1.0e-3 || o.y > q.hi.y || o.x <= q.lo.x + w || o.x >= q.hi.x - w || o.z <= q.lo.z + w || o.z >= q.hi.z - w {
        return None;
    }
    let (mut te, mut ex) = (if d.y > 0.0 { (q.hi.y - o.y) * inv.y } else if d.y < 0.0 { (floor - o.y) * inv.y } else { f32::INFINITY }, 1usize);
    for (k, lo, hi) in [(0usize, q.lo.x + w, q.hi.x - w), (2, q.lo.z + w, q.hi.z - w)] {
        let dk = axis(d, k);
        if dk != 0.0 {
            let t = ((if dk > 0.0 { hi } else { lo }) - axis(o, k)) * axis(inv, k);
            if t < te {
                te = t;
                ex = k;
            }
        }
    }
    match ex {
        1 if d.y > 0.0 => None,
        1 => Some((te.max(1.0e-4), vec3f(0.0, 1.0, 0.0), Face::Roof)),
        _ => Some((te.max(1.0e-4), unit(ex, -axis(d, ex).signum()), Face::Inner)),
    }
}

/// A box's slabs along a ray: where it enters (the latest entry, the axis it enters by) and where it leaves.
fn slabs(lo: Vec3f, hi: Vec3f, o: Vec3f, inv: Vec3f) -> (f32, f32, usize) {
    let (mut tn, mut tf, mut ax) = (f32::NEG_INFINITY, f32::INFINITY, 0usize);
    for k in 0..3 {
        let (a, b) = ((axis(lo, k) - axis(o, k)) * axis(inv, k), (axis(hi, k) - axis(o, k)) * axis(inv, k));
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        if lo > tn {
            tn = lo;
            ax = k;
        }
        tf = tf.min(hi);
    }
    (tn, tf, ax)
}

/// A ray against a box from outside it: the distance and the axis-aligned normal.
pub(crate) fn hit_box(lo: Vec3f, hi: Vec3f, o: Vec3f, d: Vec3f, inv: Vec3f) -> Option<(f32, Vec3f)> {
    let (tn, tf, ax) = slabs(lo, hi, o, inv);
    (tn <= tf && tn > 1.0e-4).then(|| (tn, unit(ax, -axis(d, ax).signum())))
}

/// A tank's shape in its part's box: the stand (four legs and a deck) over the lower `TANK_STAND` of its height, the
/// cylinder as wide as the box, a shallow cone over the top `TANK_CONE` of it.
pub const TANK_STAND: f32 = 0.38;
pub const TANK_CONE: f32 = 0.13;

/// A ray against a tank (`Role::Tank`): the nearest of its cylinder, its cone, its deck and its legs.
fn hit_tank(q: &Part, o: Vec3f, d: Vec3f, inv: Vec3f) -> Option<(f32, Vec3f, Face)> {
    let (c, r) = ((q.lo + q.hi) * 0.5, 0.5 * (q.hi.x - q.lo.x));
    let hgt = q.hi.y - q.lo.y;
    let (y0, y1) = (q.lo.y + TANK_STAND * hgt, q.hi.y - TANK_CONE * hgt);
    let mut best: Option<(f32, Vec3f, Face)> = None;
    let mut take = |t: f32, n: Vec3f, f: Face| {
        if t > 1.0e-4 && best.map_or(true, |b| t < b.0) {
            best = Some((t, n, f));
        }
    };
    // the cylinder's side: x^2 + z^2 = r^2 round the axis
    let (ox, oz) = (o.x - c.x, o.z - c.z);
    let a = d.x * d.x + d.z * d.z;
    if a > 1.0e-9 {
        let b = ox * d.x + oz * d.z;
        let disc = b * b - a * (ox * ox + oz * oz - r * r);
        if disc >= 0.0 {
            let t = (-b - disc.sqrt()) / a;
            let y = o.y + d.y * t;
            if y >= y0 && y <= y1 {
                let p = o + d * t;
                take(t, vec3f(p.x - c.x, 0.0, p.z - c.z) / r, Face::Side);
            }
        }
    }
    // the cone from the cylinder's top edge to the apex: its radius k (apex - y), k = r over its height
    let k = r / (q.hi.y - y1).max(1.0e-3);
    let oy = q.hi.y - o.y;
    let (a2, b2, c2) = (a - k * k * d.y * d.y, ox * d.x + oz * d.z + k * k * oy * d.y, ox * ox + oz * oz - k * k * oy * oy);
    if a2.abs() > 1.0e-9 {
        let disc = b2 * b2 - a2 * c2;
        if disc >= 0.0 {
            for t in [(-b2 - disc.sqrt()) / a2, (-b2 + disc.sqrt()) / a2] {
                let p = o + d * t;
                if p.y >= y1 && p.y <= q.hi.y {
                    let (px, pz) = (p.x - c.x, p.z - c.z);
                    let rl = (px * px + pz * pz).sqrt().max(1.0e-4);
                    take(t, vec3f(px / rl, k, pz / rl).normalize(), Face::Top);
                }
            }
        }
    }
    // the deck the tank stands on and the four legs at its corners
    if let Some((t, n)) = hit_box(vec3f(q.lo.x, y0 - 0.25, q.lo.z), vec3f(q.hi.x, y0, q.hi.z), o, d, inv) {
        take(t, n, Face::Leg);
    }
    for (i, j) in [(0.0f32, 0.0f32), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let (x, z) = (q.lo.x + 0.25 + i * (2.0 * r - 0.5), q.lo.z + 0.25 + j * (2.0 * r - 0.5));
        if let Some((t, n)) = hit_box(vec3f(x - 0.12, q.lo.y, z - 0.12), vec3f(x + 0.12, y0 - 0.25, z + 0.12), o, d, inv) {
            take(t, n, Face::Leg);
        }
    }
    best
}

/// Whether the ray from `o` meets the box of `q` before `tmax` (or starts inside it).
fn crosses(q: &Part, o: Vec3f, inv: Vec3f, tmax: f32) -> bool {
    crosses_box(q.lo, q.hi, o, inv, tmax)
}

fn crosses_box(lo: Vec3f, hi: Vec3f, o: Vec3f, inv: Vec3f, tmax: f32) -> bool {
    let (tn, tf, _) = slabs(lo, hi, o, inv);
    tn.max(0.0) <= tf.min(tmax)
}

/// A ray against one part: the distance, the normal, the face and what relief was met (`from_well` for a ray
/// starting inside it). A face with a shell is met through it (relief.rs: the relief before it, the wall itself;
/// railings only with `veils`).
fn hit_part(q: &Part, st: &Style, o: Vec3f, d: Vec3f, inv: Vec3f, tmax: f32, veils: bool) -> Option<(f32, Vec3f, Face, u8)> {
    match q.role {
        Role::Group | Role::Lot => return None,
        Role::Tank => return hit_tank(q, o, d, inv).map(|(t, n, f)| (t, n, f, 0)),
        _ => {}
    }
    if q.shell == 0 {
        return hit_box_part(q, o, d, inv).map(|(t, n, f)| (t, n, f, 0));
    }
    // (most rays pass the part and its relief by: one test of the box the relief can reach)
    let g = st.relief.reach();
    if !crosses_box(q.lo - vec3f(g, 0.0, g), q.hi + vec3f(g, 0.0, g), o, inv, tmax) {
        return None;
    }
    // the box but its shelled faces, then each shell
    let side = |n: Vec3f| if n.x > 0.9 { 1 } else if n.x < -0.9 { 2 } else if n.z > 0.9 { 3 } else if n.z < -0.9 { 4 } else { 0 };
    let mut best = hit_box_part(q, o, d, inv).filter(|(_, n, f)| *f != Face::Side || side(*n) == 0 || q.shell & (1 << (side(*n) - 1)) == 0).map(|(t, n, f)| (t, n, f, 0u8));
    let ins = st.relief.inset();
    for s in 1..=4u32 {
        if q.shell & (1 << (s - 1)) == 0 {
            continue;
        }
        // (the shell's own box in the world first: most rays near the part pass a face's shell by)
        let tm = best.map_or(tmax, |b| b.0);
        let (mut lo, mut hi) = (q.lo, q.hi);
        // (and on round the corner at the face's far end where its bands turn it)
        let c = if relief::corner(q, &st.relief, s) { g } else { 0.0 };
        match s {
            1 => (lo.x, hi.x, lo.z) = (q.hi.x - ins, q.hi.x + g, q.lo.z - c),
            2 => (lo.x, hi.x, hi.z) = (q.lo.x - g, q.lo.x + ins, q.hi.z + c),
            3 => (lo.z, hi.z, hi.x) = (q.hi.z - ins, q.hi.z + g, q.hi.x + c),
            _ => (lo.z, hi.z, lo.x) = (q.lo.z - g, q.lo.z + ins, q.lo.x - c),
        }
        if !crosses_box(lo, hi, o, inv, tm) {
            continue;
        }
        if let Some(h) = relief::trace(q, st, s, o, d, tm, veils) {
            if best.map_or(true, |b| h.t < b.0) {
                best = Some((h.t, h.n, if h.var & 15 == relief::WALL { Face::Side } else { Face::Relief }, h.var));
            }
        }
    }
    best
}

/// A ray against what stands on the street (life.rs): the distance, the normal, the face (a side or a top) and what of
/// it was met.
fn hit_life(q: &Part, o: Vec3f, d: Vec3f, inv: Vec3f, tmax: f32) -> Option<(f32, Vec3f, Face, u8)> {
    // (most rays pass its box by: one test before its shape is worked out)
    if !crosses(q, o, inv, tmax) {
        return None;
    }
    let hb = |lo: Vec3f, hi: Vec3f| hit_box(lo, hi, o, d, inv);
    let h = match q.role {
        Role::Car => life::hit_car(q, hb),
        Role::Lamp => life::hit_lamp(q, o, d),
        _ => hb(q.lo, q.hi).map(|(t, n)| (t, n, 0)),
    };
    h.map(|(t, n, m)| (t, n, if n.y > 0.5 { Face::Top } else { Face::Side }, m))
}

/// A body's street corner cut off at 45 degrees (lots.rs, its `var`): the corner (x, z), the signs of its two faces'
/// normals, how far along each face the cut runs (m). Inside the body ax (x - cx) + az (z - cz) <= -c.
pub fn cut(q: &Part) -> Option<(f32, f32, f32, f32, f32)> {
    if q.role != Role::Body || q.var == 0 {
        return None;
    }
    let (ax, az) = (if q.var & 1 != 0 { 1.0 } else { -1.0 }, if q.var & 2 != 0 { 1.0 } else { -1.0 });
    Some((if ax > 0.0 { q.hi.x } else { q.lo.x }, if az > 0.0 { q.hi.z } else { q.lo.z }, ax, az, (q.var >> 2) as f32 * 0.01))
}

/// A ray against a part's box (its roof's well inside the parapet), its corner cut where it has one.
fn hit_box_part(q: &Part, o: Vec3f, d: Vec3f, inv: Vec3f) -> Option<(f32, Vec3f, Face)> {
    let (mut tn, mut tf, ax) = slabs(q.lo, q.hi, o, inv);
    let w = PARAPET_WALL;
    // (the cut's plane, its value along the ray f0 + t fd, and its normal)
    let cut = cut(q).map(|(cx, cz, ax, az, c)| (move |p: Vec3f, m: f32| ax * (p.x - cx) + az * (p.z - cz) + c + m, ax * d.x + az * d.z, vec3f(ax, 0.0, az) * std::f32::consts::FRAC_1_SQRT_2));
    let mut by_cut = false;
    if let Some((f, fd, _)) = cut {
        let t = -f(o, 0.0) / fd;
        if fd < 0.0 && t > tn {
            (tn, by_cut) = (t, true);
        } else if fd > 0.0 {
            tf = tf.min(t);
        } else if fd == 0.0 && f(o, 0.0) > 0.0 {
            return None;
        }
    }
    // (a ray from outside the cut's plane, inside the box's bounds, leaving: none)
    if !(tn <= tf) || tf <= 0.0 {
        return None;
    }
    if tn <= 1.0e-4 {
        return from_well(q, o, d, inv);
    }
    if let (true, Some((_, _, n))) = (by_cut, cut) {
        return Some((tn, n, Face::Side));
    }
    let n = unit(ax, -axis(d, ax).signum());
    if ax != 1 || n.y < 0.0 || q.parapet <= 0.0 {
        return Some((tn, n, if ax == 1 { Face::Top } else { Face::Side }));
    }
    // the top: the coping, or inside it the roof's well
    let p = o + d * tn;
    let wc = w * std::f32::consts::SQRT_2;
    if p.x < q.lo.x + w || p.x > q.hi.x - w || p.z < q.lo.z + w || p.z > q.hi.z - w || cut.map_or(false, |(f, _, _)| f(p, wc) > 0.0) {
        return Some((tn, n, Face::Top));
    }
    let floor = q.hi.y - q.parapet;
    let (mut te, mut ex) = ((floor - p.y) * inv.y, 1usize);
    for (k, lo, hi) in [(0usize, q.lo.x + w, q.hi.x - w), (2, q.lo.z + w, q.hi.z - w)] {
        let dk = axis(d, k);
        if dk != 0.0 {
            let t = ((if dk > 0.0 { hi } else { lo }) - axis(p, k)) * axis(inv, k);
            if t < te {
                te = t;
                ex = k;
            }
        }
    }
    // (the parapet along the cut)
    if let Some((f, fd, n)) = cut.filter(|c| c.1 > 0.0) {
        let t = -f(p, wc) / fd;
        if t < te {
            return Some((tn + t.max(0.0), -n, Face::Inner));
        }
    }
    if ex == 1 { Some((tn + te.max(0.0), vec3f(0.0, 1.0, 0.0), Face::Roof)) } else { Some((tn + te.max(0.0), unit(ex, -axis(d, ex).signum()), Face::Inner)) }
}

impl City {
    /// Walks the lattice from `o` along `d` (unit) up to `tmax`: the nearest part met, or with `any` the first; the
    /// street's parts only with `life`.
    fn walk(&self, o: Vec3f, d: Vec3f, tmax: f32, any: bool, life: bool) -> Option<Hit> {
        let inv = vec3f(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        // into the lattice's box (in x and z) and below the tallest part
        let (x0, x1, z0, z1) = (self.xl[0], *self.xl.last().unwrap(), self.zl[0], *self.zl.last().unwrap());
        let (mut t0, mut t1) = (0.0f32, tmax);
        for (o, inv, lo, hi) in [(o.x, inv.x, x0, x1), (o.z, inv.z, z0, z1)] {
            let (a, b) = ((lo - o) * inv, (hi - o) * inv);
            let (a, b) = if a < b { (a, b) } else { (b, a) };
            t0 = t0.max(a);
            t1 = t1.min(b);
        }
        if d.y > 0.0 {
            t1 = t1.min((self.top - o.y) * inv.y);
        } else if o.y > self.top && d.y < 0.0 {
            t0 = t0.max((self.top - o.y) * inv.y);
        }
        if !(t0 < t1) {
            return None;
        }
        let ps = o + d * (t0 + 1.0e-4);
        let (Some(mut i), Some(mut j)) = (self.cell_x(ps.x.clamp(x0, x1 - 1.0e-3)), self.cell_z(ps.z.clamp(z0, z1 - 1.0e-3))) else { return None };
        let cols = self.columns();
        let mut t = t0;
        loop {
            let tx = if d.x > 0.0 { (self.xl[i + 1] - o.x) * inv.x } else if d.x < 0.0 { (self.xl[i] - o.x) * inv.x } else { f32::INFINITY };
            let tz = if d.z > 0.0 { (self.zl[j + 1] - o.z) * inv.z } else if d.z < 0.0 { (self.zl[j] - o.z) * inv.z } else { f32::INFINITY };
            let te = tx.min(tz).min(t1);
            let c = self.cells[j * cols + i];
            // the cell's tallest part against the ray's lowest height over it
            let low = (o.y + d.y * t).min(o.y + d.y * te);
            if c.end > c.start && low <= c.top {
                let mut best: Option<Hit> = None;
                let mut next = c.start;
                // (what stands on the streets comes last: passed by whole by a ray higher than all of it)
                let end = if low > c.street_top || !life { c.street } else { c.end };
                while next < end {
                    let k = next;
                    let q = &self.parts[k as usize];
                    next += 1;
                    // (a crane's lattice casts no shadow: its members are thinner than what a shadow ray tests)
                    if any && matches!(q.role, Role::Mast | Role::Jib) {
                        continue;
                    }
                    if matches!(q.role, Role::Group | Role::Lot) {
                        // a lot, a roof's plant: their parts are tested only where the ray passes through their box
                        if !crosses(q, o, inv, best.map_or(tmax, |b| b.t)) {
                            next += q.var;
                        }
                        continue;
                    }
                    let tm = best.map_or(tmax, |b| b.t);
                    let met = if q.role.life() { hit_life(q, o, d, inv, tm) } else { hit_part(q, &self.styles[q.style as usize], o, d, inv, tm, !any) };
                    if let Some((th, n, face, var)) = met {
                        if th < tmax && best.map_or(true, |b| th < b.t) {
                            best = Some(Hit { t: th, p: o + d * th, n, part: k, face, var });
                            if any {
                                return best;
                            }
                        }
                    }
                }
                if best.is_some() {
                    return best;
                }
            }
            if te >= t1 {
                return None;
            }
            if tx < tz {
                if d.x > 0.0 {
                    i += 1;
                    if i >= cols {
                        return None;
                    }
                } else {
                    if i == 0 {
                        return None;
                    }
                    i -= 1;
                }
            } else {
                if d.z > 0.0 {
                    j += 1;
                    if j + 1 >= self.zl.len() {
                        return None;
                    }
                } else {
                    if j == 0 {
                        return None;
                    }
                    j -= 1;
                }
            }
            t = te;
        }
    }

    /// The nearest part along the ray before `tmax`.
    pub fn trace(&self, o: Vec3f, d: Vec3f, tmax: f32) -> Option<Hit> {
        self.walk(o, d, tmax, false, true)
    }

    /// The nearest building along the ray before `tmax` (what stands on the streets passed by).
    pub fn trace_built(&self, o: Vec3f, d: Vec3f, tmax: f32) -> Option<Hit> {
        self.walk(o, d, tmax, false, false)
    }

    /// Where the ray meets the part `part` alone (no walk), if before `tmax`.
    pub fn trace_part(&self, part: u32, o: Vec3f, d: Vec3f, tmax: f32) -> Option<Hit> {
        let inv = vec3f(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let q = &self.parts[part as usize];
        let (t, n, face, var) = if q.role.life() { hit_life(q, o, d, inv, tmax) } else { hit_part(q, &self.styles[q.style as usize], o, d, inv, tmax, true) }?;
        (t < tmax).then(|| Hit { t, p: o + d * t, n, part, face, var })
    }

    /// Whether anything stands between `o` and `tmax` along `d` (the sun's shadow ray; the street trees are the mesh
    /// carrier's, `Buildings::trees_pass`).
    pub fn blocked(&self, o: Vec3f, d: Vec3f, tmax: f32) -> bool {
        self.walk(o, d, tmax, true, true).is_some()
    }

    /// Whether a part is the viewer's own building.
    pub fn is_viewer(&self, part: u32) -> bool {
        self.parts[part as usize].role == Role::Viewer
    }
}
