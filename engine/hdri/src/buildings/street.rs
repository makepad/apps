//! The ground between the blocks, seen from above: each street cut into strips by the measured numbers (`Profile`:
//! pavement of 30 cm slabs, tree strip, chamfered kerb round each corner, bike lane, parking lane, lanes 3.5 m line
//! centre to line centre, a median on wide streets); at each end a zebra set back, a stop line or shark teeth, arrows,
//! the bike crossing in red. The road is the floor's Road (`FloorModel::recipe`); yards inside the blocks. Every line
//! is box-filtered over the footprint, so the far street is its mean. What stands on it is life.rs's.
use makepad_draw::*;

use super::facade::{pulse, span};
use super::lots::{City, Use, Yard};
use crate::floor::FloorModel;
use crate::params::FloorKind;
use crate::noise::hash3_u32;
use crate::patterns::{fbm, gl, h01, lod, smooth};

fn rgb(c: [f32; 3]) -> Vec3f {
    vec3f(c[0], c[1], c[2])
}

/// Planted beds seen from above: dark masses of shrubs, lumpy, their edge soft, `k` the share of the bed.
fn shrubs(x: f32, z: f32, k: f32, foot: f32, seed: u32) -> Vec3f {
    let lump = fbm(x, z, 0.9, 3, foot, seed ^ 5);
    let dark = vec3f(0.028, 0.042, 0.022) * (1.0 + 0.6 * lump) + vec3f(0.01, 0.012, 0.004) * (0.5 + gl(x, z, 2.5, foot, seed ^ 8));
    dark * k + vec3f(0.07, 0.065, 0.05) * (1.0 - k)
}

/// An open piece of a block by its use, at (x, z) at footprints `fx`, `fz`: a car park's bays (5 m by 2.5 m, worn
/// lines, oil), gravel with tyre tracks, stains and weeds, a lawn with beds and a path, a court's slabs, a drive's
/// asphalt. `c`: the Road's asphalt and paint, the Plaza's slab.
#[allow(clippy::too_many_arguments)]
fn yard(y: &Yard, x: f32, z: f32, fx: f32, fz: f32, foot: f32, (asphalt, paint, slab): (Vec3f, Vec3f, Vec3f), wear: f32) -> Vec3f {
    let (w, d) = (y.hi.0 - y.lo.0, y.hi.1 - y.lo.1);
    let (lx, lz) = (x - y.lo.0, z - y.lo.1);
    // across the yard's short side (a) and along its long one (s), with their footprints
    let (a, s, fa, fs, wa, ws) = if w >= d { (lz, lx, fz, fx, d, w) } else { (lx, lz, fx, fz, w, d) };
    let edge = a.min(wa - a).min(s).min(ws - s);
    let seed = y.seed;
    match y.kind {
        Use::Parking => {
            // modules of bays, aisle, bays (16.5 m) across from a metre in; a line every 2.5 m along each band of
            // bays and one at their backs
            let m = (a - 1.0).rem_euclid(16.5);
            let band = pulse(a - 1.0, 0.0, 5.0, 16.5, fa) + pulse(a - 1.0, 11.5, 16.5, 16.5, fa);
            let inside = span(a, 1.0, wa - 1.0, fa) * span(s, 1.0, ws - 1.0, fs);
            let lines = (pulse(s - 1.0, 0.0, 0.1, 2.5, fs) * band + pulse(a - 1.0, 0.0, 0.1, 16.5, fa) + pulse(a - 1.0, 16.4, 16.5, 16.5, fa)).min(1.0) * inside;
            let worn = 1.0 - (0.2 + 0.4 * wear) * (0.5 + 0.5 * fbm(x, z, 1.2, 3, foot, seed ^ 17)).clamp(0.0, 1.0);
            // oil in each bay's middle, a darker oval
            let bay = ((s - 1.0) / 2.5).floor();
            let mid_a = if m < 8.25 { 2.5 } else { 14.0 };
            let oil = (1.0 - ((s - 1.0 - (bay + 0.5) * 2.5).powi(2) / 0.36 + (m - mid_a).powi(2) / 2.0).min(1.0)) * h01(hash3_u32(bay as i32, ((a - 1.0) / 8.25).floor() as i32, 5, seed), 1) * lod(1.2, foot);
            let tar = asphalt * (1.1 + 0.12 * fbm(x, z, 8.0, 3, foot, seed ^ 13)) * (1.0 - 0.35 * oil * band);
            let p = lines * worn;
            tar * (1.0 - p) + paint * p
        }
        Use::Gravel => {
            let g = vec3f(0.33, 0.31, 0.27) * (1.0 + 0.15 * fbm(x, z, 3.0, 3, foot, seed ^ 3) + 0.12 * lod(0.1, foot) * gl(x, z, 0.08, foot, seed ^ 4));
            // tyre tracks: two ruts 1.6 m apart along a bending path across the plot
            let ang = 6.28 * h01(seed, 5);
            let (u, v) = (lx * ang.cos() + lz * ang.sin(), -lx * ang.sin() + lz * ang.cos() - 0.5 * (w + d) * (h01(seed, 6) - 0.5));
            let dl = v + 2.5 * (u / 9.0).sin();
            let ruts = (span(dl, -0.95, -0.6, foot) + span(dl, 0.6, 0.95, foot)).min(1.0);
            let puddle = ((fbm(x, z, 5.0, 2, foot, seed ^ 7) - 0.3) * 4.0).clamp(0.0, 1.0);
            let weeds = (1.0 - smooth(0.3, 2.0, edge)) * ((fbm(x, z, 1.5, 3, foot, seed ^ 9) + 0.2) * 2.5).clamp(0.0, 1.0);
            let c = g * (1.0 - 0.3 * ruts) * (1.0 - 0.35 * puddle);
            c * (1.0 - weeds) + shrubs(x, z, 0.6, foot, seed) * weeds
        }
        Use::Garden => {
            let lawn = vec3f(0.075, 0.1, 0.045) * (1.0 + 0.15 * fbm(x, z, 4.0, 3, foot, seed ^ 11));
            // shrub masses scattered over it and a hedge of uneven width along its edges
            let clumps = ((fbm(x, z, 3.5, 3, foot, seed ^ 12) - 0.12) * 5.0).clamp(0.0, 1.0);
            let bw = 1.2 + 0.8 * (0.5 + fbm(x, z, 2.5, 2, foot, seed ^ 13));
            let beds = clumps.max(1.0 - smooth(bw - 0.3 - foot, bw + 0.3 + foot, edge));
            let path = span(a, 0.5 * wa - 0.6, 0.5 * wa + 0.6, fa);
            let c = lawn * (1.0 - beds) + shrubs(x, z, 1.0, foot, seed) * beds;
            c * (1.0 - path) + slab * (0.9 * path)
        }
        Use::Court => {
            let joints = 1.0 - 0.2 * (1.0 - (1.0 - pulse(x, 0.0, 0.012, 0.6, fx)) * (1.0 - pulse(z, 0.0, 0.012, 0.6, fz)));
            let paving = slab * joints * (0.9 + 0.08 * gl(x, z, 3.0, foot, seed ^ 11)) * (1.0 - 0.15 * wear * fbm(x, z, 2.0, 2, foot, seed ^ 2).abs());
            // planted beds along two of its sides, their inner edge irregular
            let bw = 1.2 + 1.0 * h01(seed, 14) + 0.6 * fbm(x, z, 3.0, 2, foot, seed ^ 15);
            let (e1, e2) = if h01(seed, 16) < 0.5 { (a, s) } else { (wa - a, ws - s) };
            let bed = (span(e1, -1.0, bw, fa) + span(e2, -1.0, bw, fs)).min(1.0);
            paving * (1.0 - bed) + shrubs(x, z, 1.0, foot, seed) * bed
        }
        Use::Drive => asphalt * (1.15 + 0.1 * fbm(x, z, 4.0, 2, foot, seed ^ 21)),
    }
}

/// A street's cross-section by the measured numbers (The Roads Must Roll's, as a reference): from each building line
/// a pavement (`walk`), a tree strip (`strip`), the kerb at `kerb` (a chamfered stone 0.18 m); on the road a bike lane
/// (`bike`, 2.7 m), a parking lane (`park`), 0.5 m to the outer line, `lanes` lanes 3.5 m apart (half each way), a
/// median on a wide street. The road's numbers are fixed; the width left goes to the pavements and strips.
#[derive(Clone, Copy, Debug, Default)]
pub struct Profile {
    pub walk: f32,
    pub strip: f32,
    pub kerb: f32,
    pub bike: f32,
    pub park: f32,
    pub lanes: u32,
    pub median: f32,
    /// The kerb's return round a block's corner (m), and how far from the cross street's building line a zebra starts.
    pub radius: f32,
    pub zebra: f32,
}

/// A lane, line centre to line centre; the asphalt outside the outer line; a zebra's width along the street (m).
pub const LANE_M: f32 = 3.5;
pub const EDGE_M: f32 = 0.5;
pub const ZEBRA_M: f32 = 4.0;
pub const KERB_M: f32 = 0.18;

impl Profile {
    /// The cross-section of a street `w` wide (building line to building line), with bike lanes or not.
    pub fn new(w: f32, bikes: bool) -> Profile {
        let side = if w >= 18.0 { 3.0 + 1.6 } else { (0.22 * w).clamp(2.0, 3.0) };
        let b = w - 2.0 * side;
        let mut lanes = if b >= 2.0 * LANE_M + 2.0 * EDGE_M { 2 } else { 1 };
        let mut r = b - LANE_M * lanes as f32 - 2.0 * EDGE_M;
        let mut bike = 0.0;
        if bikes && r >= 5.4 {
            bike = 2.7;
            r -= 5.4;
        }
        let park = if r >= 4.4 { 2.2 } else { 0.0 };
        r -= 2.0 * park;
        while lanes >= 2 && lanes < 6 && r >= 2.0 * LANE_M {
            lanes += 2;
            r -= 2.0 * LANE_M;
        }
        let median = if lanes >= 4 && r >= 2.0 { r.min(6.0) } else { 0.0 };
        r = (r - median).max(0.0) * 0.5;
        // (what is left: the pavements to 3.5 m, the tree strips to 3 m, the pavements the rest)
        let (mut walk, mut strip) = if w >= 18.0 { (3.0, 1.6) } else { (side, 0.0) };
        let k = r.min(3.5 - walk).max(0.0);
        walk += k;
        r -= k;
        if strip > 0.0 {
            let k = r.min(3.0 - strip);
            strip += k;
            r -= k;
        }
        walk += r;
        let kerb = walk + strip;
        let radius = (kerb + 1.5).clamp(3.0, 9.0);
        Profile { walk, strip, kerb, bike, park, lanes, median, radius, zebra: 1.0 + (radius - kerb).max(0.0) }
    }

    /// The outer lines' centres from the low building line (and `w` less it on the far side).
    pub fn edge(&self) -> f32 {
        self.kerb + self.bike + self.park + EDGE_M
    }

    /// How far from the cross street's building line the stop line stands (its near edge).
    pub fn stop(&self) -> f32 {
        self.zebra + ZEBRA_M + 1.5
    }

    /// The centre of lane `k` (0 nearest the low side) from the low building line, on a street `w` wide.
    pub fn lane(&self, k: u32, w: f32) -> f32 {
        if self.lanes == 1 {
            return 0.5 * w;
        }
        let half = self.lanes / 2;
        let e = self.edge() + LANE_M * (k as f32 + 0.5);
        if k >= half { e + self.median } else { e }
    }
}

/// Where traffic toward the far end (s rising) drives, right-hand: on a street along x (s east) the high side across
/// (south), on one along z (s south) the low side (west).
pub fn toward_far_high(along_x: bool) -> bool {
    along_x
}

/// A street tree's spot along a side of a segment: its index's place (m from the segment's start), None where the
/// tree is missing; `first`, `step` from `trees`.
pub fn tree_at(h: u32, k: i32, first: f32, step: f32) -> Option<f32> {
    let hk = hash3_u32(h as i32, k, 83, 0x7a3);
    (h01(hk, 1) >= 0.08).then(|| first + k as f32 * step + (h01(hk, 2) - 0.5) * 0.8)
}

/// The street trees along one side of a segment `len` long (`h` its side's hash): whether it has them, the first
/// one's place, the step (10-14 m), the last index; clear of the crossings at both ends.
pub fn trees(p: &Profile, h: u32, len: f32, median: bool) -> Option<(f32, f32, i32)> {
    let has = if median { p.median >= 2.0 } else { p.strip > 0.0 && h01(h, 7) < 0.85 };
    let clear = p.stop() + 2.5;
    let room = len - 2.0 * clear;
    if !has || room < 2.0 {
        return None;
    }
    let step = 10.0 + 4.0 * h01(h, 8);
    let n = (room / step).floor() as i32;
    Some((clear + 0.5 * (room - n as f32 * step), step, n))
}

/// The segment of street at (x, z) between two crossings: along x or z, across it from its low building line (a,
/// 0..street), along it from its start (s, 0..len), its hash; None in a block or a crossing.
pub struct Seg {
    pub along_x: bool,
    pub a: f32,
    pub s: f32,
    pub len: f32,
    pub h: u32,
}

/// A segment's hash, from its cell and direction.
pub fn seg_hash(city: &City, i: usize, j: usize, along_x: bool) -> u32 {
    hash3_u32(i as i32, j as i32, 70 + along_x as i32, city.seed)
}

/// The kerb's outline at (x, z) in cell (i, j): the signed distance to it (negative on a pavement), each of the four
/// blocks round the cell's streets grown by the pavement and its corners rounded by the kerb's return; and along the
/// nearest block's edge how far its corner is (negative round the corner).
fn kerb(city: &City, i: usize, j: usize, x: f32, z: f32) -> (f32, f32) {
    let (w, p) = (city.street, &city.profile);
    let g = p.kerb - p.radius;
    let mut best = (f32::INFINITY, 0.0f32);
    for (di, dj) in [(0usize, 0usize), (1, 0), (0, 1), (1, 1)] {
        let (ii, jj) = (i + di, j + dj);
        if ii + 1 >= city.xl.len() || jj + 1 >= city.zl.len() {
            continue;
        }
        let (hx, hz) = (0.5 * (city.xl[ii + 1] - w - city.xl[ii]), 0.5 * (city.zl[jj + 1] - w - city.zl[jj]));
        let (dx, dz) = ((x - city.xl[ii] - hx).abs(), (z - city.zl[jj] - hz).abs());
        let (qx, qz) = (dx - hx - g, dz - hz - g);
        let sd = (qx.max(0.0).powi(2) + qz.max(0.0).powi(2)).sqrt() + qx.max(qz).min(0.0) - p.radius;
        if sd < best.0 {
            best = (sd, (hx - dx).max(hz - dz));
        }
    }
    best
}

/// The ground's albedo at (x, z), seen at footprints `fx`, `fz` along x and z (m), `foot` the larger.
pub fn ground(city: &City, x: f32, z: f32, fx: f32, fz: f32, foot: f32) -> Vec3f {
    let road = FloorModel::recipe(FloorKind::Road);
    let plaza = FloorModel::recipe(FloorKind::Plaza);
    let (asphalt, paint, slab) = (rgb(road.albedo), rgb(road.alt), rgb(plaza.albedo));
    let (Some(i), Some(j)) = (city.cell_x(x), city.cell_z(z)) else { return asphalt };
    let w = city.street;
    let (lx, lz) = (x - city.xl[i], z - city.zl[j]);
    let (bx, bz) = (city.xl[i + 1] - city.xl[i] - w, city.zl[j + 1] - city.zl[j] - w);
    let wear = city.wear;
    let seed = city.seed;
    let (ns, ew) = (lx >= bx, lz >= bz);
    if !ns && !ew {
        if let Some(y) = city.yard(i, j, x, z) {
            return yard(y, x, z, fx, fz, foot, (asphalt, paint, slab), wear);
        }
        // the rest inside the block (a forecourt, the viewer's own lot): paving and parking asphalt, here and there a
        // lawn
        let g = ((fbm(x, z, 6.0, 3, foot, seed ^ 31) - 0.12) * 6.0).clamp(0.0, 1.0);
        let k = ((fbm(x, z, 11.0, 2, foot, seed ^ 37) + 0.1) * 5.0).clamp(0.0, 1.0);
        let pave = (slab * 0.85 * k + asphalt * 1.3 * (1.0 - k)) * (1.0 + 0.1 * gl(x, z, 2.0, foot, seed));
        return pave * (1.0 - g) + vec3f(0.075, 0.105, 0.045) * g;
    }
    let p = city.profile;
    // the segment (a street between two crossings) or the crossing itself
    let seg = (ns != ew).then(|| {
        let along_x = ew;
        let (a, s, len) = if ew { (lz - bz, lx, bx) } else { (lx - bx, lz, bz) };
        Seg { along_x, a, s, len, h: seg_hash(city, i, j, along_x) }
    });
    let (fa, fs) = if ew { (fz, fx) } else { (fx, fz) };
    let (sd, along) = kerb(city, i, j, x, z);
    if sd < 0.0 {
        // the pavement: the kerb's stone, the tree strip, the walk's slabs
        let d = -sd;
        let walk = city.paving * (1.0 - 0.3 * (1.0 - (1.0 - pulse(x, 0.0, 0.012, 0.3, fx)) * (1.0 - pulse(z, 0.0, 0.012, 0.3, fz)))) * (1.0 + 0.08 * gl(x, z, 3.0, foot, seed ^ 11) - 0.12 * wear * smooth(0.0, 0.5, fbm(x, z, 1.4, 3, foot, seed ^ 12)));
        let kerb_c = vec3f(0.42, 0.41, 0.39) * (1.0 - 0.3 * span(d, 0.0, 0.05, foot));
        let k = span(d, 0.0, KERB_M, foot.min(0.5));
        let mut c = kerb_c * k + walk * (1.0 - k);
        if let (Some(g), true) = (&seg, p.strip > 0.0 && along > p.radius + 1.0) {
            // the tree strip: grass with soil round each tree, or paving with a pit round each
            let low = g.a < 0.5 * w;
            let h = hash3_u32(g.h as i32, low as i32, 5, 0x51);
            let in_strip = span(d, KERB_M, p.strip, foot) * span(along, p.radius + 1.0, 1.0e6, foot);
            let grass = h01(h, 3) < 0.45;
            let ac = if low { p.kerb - 0.5 * p.strip } else { w - p.kerb + 0.5 * p.strip };
            let mut pit = 0.0f32;
            if let Some((first, step, n)) = trees(&p, h, g.len, false) {
                let k = ((g.s - first) / step).round() as i32;
                for k in (k - 1).max(0)..=(k + 1).min(n) {
                    if let Some(st) = tree_at(h, k, first, step) {
                        let r = if grass { 0.9 } else { 0.65 };
                        pit = pit.max(span(g.s - st, -r, r, fs) * span(g.a - ac, -r, r, fa));
                    }
                }
            }
            let soil = vec3f(0.12, 0.095, 0.07) * (1.0 + 0.3 * gl(x, z, 0.4, foot, seed ^ 41));
            let strip = if grass {
                let lawn = vec3f(0.08, 0.11, 0.045) * (1.0 + 0.25 * fbm(x, z, 1.5, 3, foot, h ^ 3)) + vec3f(0.05, 0.035, 0.0) * smooth(0.0, 0.4, fbm(x, z, 2.5, 2, foot, h ^ 4));
                lawn * (1.0 - pit) + soil * pit
            } else {
                walk * (1.0 - pit) + soil * pit
            };
            c = c * (1.0 - in_strip) + strip * in_strip;
        }
        return c;
    }
    // the road: asphalt with patches, a dusty gutter by each kerb; laid fresh (dark, its paint bright) on some
    // streets, worn grey on others
    let age = h01(seg.as_ref().map_or(hash3_u32(i as i32, j as i32, 77, seed), |g| g.h), 23);
    let tarmac = asphalt * (0.62 + 0.45 * age) * (1.0 + 0.12 * fbm(x, z, 10.0, 3, foot, seed ^ 13) - 0.08 * smooth(0.25, 0.45, fbm(x, z, 6.0, 2, foot, seed ^ 14)) + 0.15 * span(sd, 0.0, 0.4, foot));
    let red = vec3f(0.36, 0.13, 0.1) * (1.0 + 0.1 * fbm(x, z, 5.0, 2, foot, seed ^ 15));
    let worn = 1.0 - (0.05 + 0.45 * wear * age) * (0.5 + 0.5 * fbm(x, z, 1.5, 3, foot, seed ^ 17)).clamp(0.0, 1.0);
    let Some(g) = seg else {
        // the crossing: where a street has bike lanes they run on across it, red, their edges in white blocks
        let mut c = tarmac;
        if p.bike > 0.0 {
            for (a, s, fa, fs) in [(lz - bz, lx - bx, fz, fx), (lx - bx, lz - bz, fx, fz)] {
                let band = span(a, p.kerb, p.kerb + p.bike, fa) + span(a, w - p.kerb - p.bike, w - p.kerb, fa);
                let cross = span(s, p.kerb, w - p.kerb, fs);
                let blocks = (span(a, p.kerb, p.kerb + 0.3, fa) + span(a, p.kerb + p.bike - 0.3, p.kerb + p.bike, fa) + span(a, w - p.kerb - p.bike, w - p.kerb - p.bike + 0.3, fa) + span(a, w - p.kerb - 0.3, w - p.kerb, fa)) * pulse(s, 0.0, 0.5, 1.0, fs);
                c = c * (1.0 - band * cross) + red * (band * cross);
                c = c * (1.0 - blocks * cross * worn) + paint * (blocks * cross * worn);
            }
        }
        return c;
    };
    let (a, s, len) = (g.a, g.s, g.len);
    let near = s.min(len - s);
    let far_end = s > 0.5 * len;
    // the approach to this end's crossing: the half of the road its traffic drives on
    let high = toward_far_high(g.along_x) == far_end;
    let mut c = tarmac;
    // the bike lanes, red, their line on the inner edge
    let mut lines = 0.0f32;
    if p.bike > 0.0 {
        let band = span(a, p.kerb, p.kerb + p.bike, fa) + span(a, w - p.kerb - p.bike, w - p.kerb, fa);
        c = c * (1.0 - band) + red * band;
        lines += span(a, p.kerb + p.bike - 0.12, p.kerb + p.bike, fa) + span(a, w - p.kerb - p.bike, w - p.kerb - p.bike + 0.12, fa);
    }
    // the parking lanes: bays ticked out on some streets (white, or blue where parking is paid)
    let ticks = if p.park > 0.0 && h01(g.h, 21) < 0.5 {
        let (p0, p1) = (p.kerb + p.bike, p.kerb + p.bike + p.park);
        (span(a, p0, p1, fa) + span(a, w - p1, w - p0, fa)) * pulse(s, 0.0, 0.12, 5.5, fs) * span(near, p.stop() + 4.0, 1.0e6, fs)
    } else {
        0.0
    };
    // the outer lines, the lines between lanes (dashed 3 m in 9; the middle one solid by the crossings, double on four
    // lanes or more), none on the crossing's side of the stop line
    let e = p.edge();
    let free = span(near, p.stop(), 1.0e6, fs);
    lines += (span(a, e - 0.06, e + 0.06, fa) + span(a, w - e - 0.06, w - e + 0.06, fa)) * free;
    if p.lanes >= 2 {
        let half = p.lanes / 2;
        for k in 1..p.lanes {
            let c0 = 0.5 * (p.lane(k - 1, w) + p.lane(k, w));
            let l = if k == half {
                if p.median > 0.0 {
                    0.0
                } else if p.lanes >= 4 {
                    span(a, c0 - 0.21, c0 - 0.09, fa) + span(a, c0 + 0.09, c0 + 0.21, fa)
                } else {
                    span(a, c0 - 0.06, c0 + 0.06, fa) * (pulse(s, 0.0, 3.0, 9.0, fs) + span(near, 0.0, p.stop() + 20.0, fs)).min(1.0)
                }
            } else {
                span(a, c0 - 0.06, c0 + 0.06, fa) * pulse(s, 0.0, 3.0, 9.0, fs)
            };
            lines += l * free;
        }
    }
    // at each end: a zebra across the road, behind it the stop line (signals) or shark teeth (give way) across the
    // approach, and an arrow in each lane of it
    let road = span(a, p.kerb + 0.3, w - p.kerb - 0.3, fa);
    lines += span(near, p.zebra, p.zebra + ZEBRA_M, fs) * pulse(a - p.kerb - 0.3, 0.0, 0.5, 1.0, fa) * road;
    let jh = hash3_u32(g.h as i32, far_end as i32, 9, seed);
    let st = p.stop();
    let (as0, as1) = if p.lanes == 1 { (e - 0.3, w - e + 0.3) } else if high { (0.5 * w + 0.5 * p.median, w - e + 0.3) } else { (e - 0.3, 0.5 * w - 0.5 * p.median) };
    let across = span(a, as0, as1, fa);
    if h01(jh, 1) < 0.6 {
        lines += span(near, st, st + 0.3, fs) * across;
    } else {
        // (the teeth point at the traffic coming: 0.5 m wide at the base, 0.6 m long, a metre apart)
        let v = near - st;
        let u = (a - as0).rem_euclid(1.0) - 0.5;
        let hw = 0.25 * (1.0 - v / 0.6).clamp(0.0, 1.0);
        let k = lod(1.0, fa);
        lines += span(v, 0.0, 0.6, fs) * across * (k * span(u, -hw, hw, fa) + (1.0 - k) * 0.15);
    }
    for k in 0..p.lanes {
        let lc = p.lane(k, w);
        if (lc > 0.5 * w) != high && p.lanes > 1 {
            continue;
        }
        // (a straight arrow 5 m long pointing at the crossing: its head 0.9 m wide nearest it, its shaft 15 cm)
        let v = near - st - 4.0;
        let u = a - lc;
        let hw = 0.45 * (v / 1.2).clamp(0.0, 1.0);
        lines += span(v, 1.2, 5.0, fs) * span(u, -0.075, 0.075, fa) + span(v, 0.0, 1.2, fs) * span(u, -hw, hw, fa);
    }
    let share = lines.min(1.0) * worn;
    c = c * (1.0 - share) + paint * share;
    let blue = vec3f(0.12, 0.25, 0.55);
    let tick_c = if h01(g.h, 22) < 0.4 { blue } else { paint };
    c = c * (1.0 - ticks * worn) + tick_c * (ticks * worn);
    // the raised median: kerbed, planted under its trees or paved, its ends round behind the zebras
    if p.median > 0.0 {
        let r = 0.5 * p.median;
        let (qa, qs) = ((a - 0.5 * w).abs() - r, (s - 0.5 * len).abs() - (0.5 * len - st - 1.0 - r));
        let sdm = (qa.max(0.0).powi(2) + qs.max(0.0).powi(2)).sqrt() + qa.max(qs).min(0.0);
        let inside = span(-sdm, 0.0, 1.0e6, foot.min(0.5));
        let kerbm = span(-sdm, 0.0, KERB_M, foot.min(0.5));
        let top = if p.median >= 2.0 { vec3f(0.085, 0.1, 0.05) * (1.0 + 0.3 * fbm(x, z, 1.5, 3, foot, g.h ^ 5)) } else { city.paving };
        c = c * (1.0 - inside) + (vec3f(0.42, 0.41, 0.39) * kerbm + top * (1.0 - kerbm)) * inside;
    }
    c
}

/// The deepest a building's front stands behind its block's edge (m; lots.rs: 0.7 m off the line, set back up to 5 m,
/// a north front's relief up to 2 m deep).
pub const FRONT_BACK_M: f32 = 8.0;

/// Where (x, z) lies in the streets: the directions across each street it stands in toward the blocks' edges (the
/// building lines) and how far each is (m); two on a street, four at a crossing. Inside a block within FRONT_BACK_M
/// of its edge (the forecourt before a front standing back from the line), the direction in from that edge at 0 m.
/// The rest of the four are (0, 0, 0).
pub fn across(city: &City, x: f32, z: f32) -> [(Vec3f, f32); 4] {
    let mut out = [(Vec3f::default(), 0.0); 4];
    let (Some(i), Some(j)) = (city.cell_x(x), city.cell_z(z)) else { return out };
    let w = city.street;
    let (lx, lz) = (x - city.xl[i], z - city.zl[j]);
    let (bx, bz) = (city.xl[i + 1] - city.xl[i] - w, city.zl[j + 1] - city.zl[j] - w);
    if lx < bx && lz < bz {
        let mut k = 0;
        for (near, dir) in [(lx, vec3f(1.0, 0.0, 0.0)), (bx - lx, vec3f(-1.0, 0.0, 0.0)), (lz, vec3f(0.0, 0.0, 1.0)), (bz - lz, vec3f(0.0, 0.0, -1.0))] {
            if near < FRONT_BACK_M {
                out[k] = (dir, 0.0);
                k += 1;
            }
        }
        return out;
    }
    if lx >= bx {
        let a = lx - bx;
        out[0] = (vec3f(-1.0, 0.0, 0.0), a);
        out[1] = (vec3f(1.0, 0.0, 0.0), w - a);
    }
    if lz >= bz {
        let a = lz - bz;
        out[2] = (vec3f(0.0, 0.0, -1.0), a);
        out[3] = (vec3f(0.0, 0.0, 1.0), w - a);
    }
    out
}

/// The irradiance a surface at `p` facing `n` gets from a flat polygon of unit radiance (its corners in order):
/// Lambert's contour sum, exact for any polygon wholly in front of the surface.
pub fn polygon_light(p: Vec3f, n: Vec3f, corners: &[Vec3f]) -> f32 {
    let mut s = 0.0f32;
    for k in 0..corners.len() {
        let (a, b) = ((corners[k] - p).normalize(), (corners[(k + 1) % corners.len()] - p).normalize());
        let c = Vec3f::cross(a, b);
        let cl = c.length();
        if cl > 1.0e-7 {
            s += a.dot(b).clamp(-1.0, 1.0).acos() * n.dot(c) / cl;
        }
    }
    0.5 * s.abs()
}

/// The street lamps on NYC DOT's pole (9.1 m, an arm 2.4 m over the road), every 18.5 m in each row, their intensity
/// below the horizontal (scene units): 6.4 lux on a block's road; a junction's corner lamps 3x, set by NYC DOT's
/// ratio of a junction's light to a road's (1.5-2.0 fc against 0.8-1.0), not by a head: its 110 W against 78 W gives
/// 1.4x. The rows' lamps kept clear of the junction.
pub const LAMP_H: f32 = 9.1;
pub const LAMP_STEP: f32 = 18.5;
pub const LAMP_CD: f32 = 350.0 / 6690.0;

/// The street lamps of the street at lattice line `k` (along z: the street west of xl[k]; along x: north of zl[k]):
/// its two rows, staggered, each as its pole's place across, its luminaire's and its first lamp's place along (m).
pub fn lamp_rows(city: &City, k: usize, along_z: bool) -> [(f32, f32, f32); 2] {
    let (w, p) = (city.street, &city.profile);
    let a0 = if along_z { city.xl[k] } else { city.zl[k] } - w;
    let phase = h01(hash3_u32(k as i32, along_z as i32, 61, city.seed), 1) * LAMP_STEP;
    [(a0 + p.kerb - 0.35, a0 + p.kerb + 2.4, phase), (a0 + w - p.kerb + 0.35, a0 + w - p.kerb - 2.4, phase + 0.5 * LAMP_STEP)]
}

/// Whether a lamp at `s` along a street (world) whose middle runs at `a` across stands where `life::place` puts a
/// post: on a segment 8 m long at least, within the kit's reach, clear of the crossings at its ends (a corner's at them).
pub fn lamp_ok(city: &City, s: f32, a: f32, along_z: bool, corner: bool) -> bool {
    let (lines, cell) = if along_z { (&city.zl, city.cell_z(s)) } else { (&city.xl, city.cell_x(s)) };
    let Some(j) = cell else { return false };
    let clear = if corner { 0.0 } else { city.profile.zebra + ZEBRA_M + 1.0 };
    let (l, len) = (s - lines[j], lines[j + 1] - city.street - lines[j]);
    let m = lines[j] + 0.5 * len;
    len >= 8.0 && (m * m + a * a).sqrt() <= city.reach + 60.0 && l >= clear && l <= len - clear
}

/// The light the street lamps give a surface at `p` facing `n` (at night; irradiance, scene units): the two rows of
/// lamps of every street round `p`'s cell and their corners', each by its distance and the surface's cosine, cut off
/// from 70 to 85 degrees from straight down (none above the lamps' height). No shadows.
pub fn lamp_light(city: &City, p: Vec3f, n: Vec3f) -> f32 {
    if p.y >= LAMP_H - 0.05 {
        return 0.0;
    }
    let (Some(i), Some(j)) = (city.cell_x(p.x), city.cell_z(p.z)) else { return 0.0 };
    let mut e = 0.0f32;
    // the streets along z at the cell's east edge and its west neighbour's, along x at its south edge and its north
    // neighbour's
    for (k, along_z) in [(i + 1, true), (i, true), (j + 1, false), (j, false)] {
        let (s, a, c, lines) = if along_z { (p.z, p.x, j, &city.zl) } else { (p.x, p.z, i, &city.xl) };
        let am = (if along_z { city.xl[k] } else { city.zl[k] } - city.street) + 0.5 * city.street;
        for (r, (_, row, phase)) in lamp_rows(city, k, along_z).into_iter().enumerate() {
            if (a - row).abs() > 40.0 {
                continue;
            }
            let kk = ((s - phase) / LAMP_STEP).round();
            // the five along the row round p, then the row's corner lamps at the junctions either end
            for m in -2..=4 {
                let (ls, g) = if m > 2 { (lines[c + m as usize - 3] + if r > 0 { -city.street - 0.5 } else { 0.5 }, 3.0) } else { (phase + (kk + m as f32) * LAMP_STEP, 1.0) };
                if !lamp_ok(city, ls, am, along_z, g > 2.0) {
                    continue;
                }
                let l = if along_z { vec3f(row, LAMP_H, ls) } else { vec3f(ls, LAMP_H, row) };
                let v = l - p;
                let r2 = v.dot(v);
                let r = r2.sqrt();
                let cn = n.dot(v) / r;
                if cn <= 0.0 {
                    continue;
                }
                e += LAMP_CD * g * smooth(0.087, 0.342, (LAMP_H - p.y) / r) * cn / r2;
            }
        }
    }
    e
}
