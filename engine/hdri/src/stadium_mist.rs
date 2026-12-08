//! The damp night air over the stadium, lit by its floodlights (plan hdri-stadium T4; the lane's rig, r1 mist.py):
//! single scattering in a thin homogeneous mist, made once per stadium, never sampled at random.
//!
//! Each look from the eye gathers, along its length up to what it meets (or 600 m for the sky), the light each
//! cluster of fittings sends to each point, its intensity toward that point over the distance squared, times the
//! mist's phase for the turn from the light's way to the look back to the eye, times the cluster's visibility there
//! (the roofs shade the air under them), times the transmittance both ways; what the look meets is dimmed by the
//! transmittance to it. There is no sprite and no lens: the halo round a bank is the forward scattering near the line
//! to it, falling off with the angle as the phase does; the faint glow over the bowl is the beams crossing the air;
//! the far stands are veiled by the mist between.
//!
//! - Per cluster the integral is equiangular (Kulla and Fajardo 2012): fixed nodes t = D + h tan(theta), so the
//!   1/r^2 peak near the source is integrated exactly and the result is a smooth function of the look; the nodes are
//!   spaced by the logarithm of the angle from the eye's end, where the phase's forward peak lies (`gather`); the
//!   source is softened by a radius `SOFT` times the cluster's spread (a bank's quarter is a few metres across).
//! - A cluster's intensity by direction is a table summed once from its fittings' beams; its visibility from the air a
//!   2 m volume of the roofs' shadows.
//! - The looks from the eye are tabled: a sphere at about a degree (`COARSE`) and, round each corner mast's bank, a
//!   finer patch (`PATCH`) where the halo's core needs it; each entry holds the light gathered up to seven depths
//!   (`CUTS`), and a texel takes it at its own depth (logarithmically between them). Per texel: a table read, no
//!   march.
//!
//! Units: the stadium light's (its lux times how lit). Frame: the stadium's (x across, y up, z along).

use super::stadium_light::{Fitting, LightSet};

/// The extinction per metre at `mist` 0.5 (Mezokovesd's damp night: 2.2 per km, a visibility near 1.8 km), and the
/// share of it that scatters. Measured with the gather's nodes where the forward peak lies (`gather`): the air at the
/// top of the photograph's frame over the bowl and the glow 15 to 35 degrees from its bank, as profiles by angle from
/// the bank beside the photograph's (the rig's 0.87 per km was fitted with even nodes, which took a half to a third of
/// the halo's light 2 to 15 degrees out).
const SIGMA_HALF: f32 = 0.0022;
const ALBEDO: f32 = 0.95;
/// The mist's phase (g, weight): the droplets' narrow diffraction peak and their forward lobe (the bank's compact
/// core), the night haze's broad forward lobe and a broad part (the beams seen from their side: the glow falling from a
/// bank toward the pitch, the faint air over the bowl). With the droplets' lobes alone (0.93 and 0.985: 95 % of it, as
/// before) a beam crossing the look at 30 degrees scattered a hundredth of what the look along it did, so every bank
/// wore a round ball whatever its beams did.
const LOBES: [(f32, f32); 4] = [(0.985, 0.10), (0.93, 0.50), (0.7, 0.30), (0.3, 0.10)];
/// The farthest the sky's looks gather, metres.
const SKY_M: f32 = 600.0;
/// The depths each tabled look holds the gathered light up to.
const CUTS: [f32; 7] = [3.0, 8.0, 20.0, 45.0, 100.0, 220.0, SKY_M];
const NC: usize = CUTS.len();
/// Nodes per cluster along a look: the sphere's table's, and a bank's patch's (its halo's core).
const NODES: usize = 16;
const NODES_FINE: usize = 24;
/// The least angle (radians) the nodes' spacing grows from (`gather`): the diffraction peak's width.
const WARP_MIN: f32 = 0.01;
/// A source's soft radius, as a share of its cluster's spread.
const SOFT: f32 = 0.6;
/// The sphere's table (azimuth by elevation) and a patch's side.
const COARSE: [usize; 2] = [384, 192];
const PATCH: usize = 160;
/// A cluster's intensity table (azimuth by elevation from its centre).
const ITAB: [usize; 2] = [256, 128];
/// The visibility volume: its first corner, cell and cells (x, y, z).
const VOL_O: [f32; 3] = [-110.0, 0.0, -120.0];
const VOL_CELL: f32 = 2.0;
const VOL_N: [usize; 3] = [110, 34, 120];

type Gathered = [[f32; 3]; NC];

struct Cluster {
    c: [f32; 3],
    soft: f32,
    /// Its intensity (scene units, rgb) toward each direction from `c`.
    tab: Vec<[f32; 3]>,
    /// Its visibility per cell of the volume, 0..255.
    vis: Vec<u8>,
}

/// A finer table round one bank: its centre's direction and the tangent plane's axes, its half side in tangent units;
/// per cell what the bank's own clusters add there beyond the sphere's table's bilinear read of them.
struct Patch {
    c: [f32; 3],
    e1: [f32; 3],
    e2: [f32; 3],
    half: f32,
    cells: Vec<Gathered>,
}

pub(crate) struct Mist {
    sigma_t: f32,
    coarse: Vec<Gathered>,
    /// The sphere's table's mean over azimuth, per row of elevation (`at_unplaced`).
    rows: Vec<Gathered>,
    patches: Vec<Patch>,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1.0e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn hg(g: f32, c: f32) -> f32 {
    let d = 1.0 + g * g - 2.0 * g * c;
    (1.0 - g * g) / (4.0 * std::f32::consts::PI * d * d.sqrt())
}

/// A unit direction's place in an equirect table w x h (azimuth about +y from -z, elevation): its two columns and rows
/// and their weights.
fn equirect(v: [f32; 3], w: usize, h: usize) -> (usize, usize, f32, usize, usize, f32) {
    let az = v[0].atan2(-v[2]);
    let el = v[1].clamp(-1.0, 1.0).asin();
    let fx = (az / std::f32::consts::TAU + 0.5) * w as f32 - 0.5;
    let fy = ((0.5 - el / std::f32::consts::PI) * h as f32 - 0.5).clamp(0.0, h as f32 - 1.001);
    let ix = fx.floor();
    let ax = fx - ix;
    let iy = fy.floor();
    let ay = fy - iy;
    let i0 = (ix as i32).rem_euclid(w as i32) as usize;
    let i1 = (i0 + 1) % w;
    (i0, i1, ax, iy as usize, iy as usize + 1, ay)
}

fn equirect_dir(ix: usize, iy: usize, w: usize, h: usize) -> [f32; 3] {
    let az = ((ix as f32 + 0.5) / w as f32 - 0.5) * std::f32::consts::TAU;
    let el = (0.5 - (iy as f32 + 0.5) / h as f32) * std::f32::consts::PI;
    [az.sin() * el.cos(), el.sin(), -az.cos() * el.cos()]
}

impl Cluster {
    fn intensity(&self, v: [f32; 3]) -> [f32; 3] {
        let (i0, i1, ax, j0, j1, ay) = equirect(v, ITAB[0], ITAB[1]);
        let at = |i: usize, j: usize| self.tab[j * ITAB[0] + i];
        let (a, b, c, d) = (at(i0, j0), at(i1, j0), at(i0, j1), at(i1, j1));
        [0, 1, 2].map(|k| (a[k] * (1.0 - ax) + b[k] * ax) * (1.0 - ay) + (c[k] * (1.0 - ax) + d[k] * ax) * ay)
    }

    fn visible(&self, p: [f32; 3]) -> f32 {
        let f = [0, 1, 2].map(|k| (p[k] - VOL_O[k]) / VOL_CELL - 0.5);
        if f[0] < 0.0 || f[2] < 0.0 || f[0] > VOL_N[0] as f32 - 1.0 || f[2] > VOL_N[2] as f32 - 1.0 || f[1] > VOL_N[1] as f32 - 1.0 {
            return 1.0;
        }
        let f = [f[0], f[1].max(0.0), f[2]];
        let i = [0, 1, 2].map(|k| (f[k] as usize).min(VOL_N[k] - 2));
        let a = [0, 1, 2].map(|k| f[k] - i[k] as f32);
        let at = |x: usize, y: usize, z: usize| self.vis[(z * VOL_N[1] + y) * VOL_N[0] + x] as f32;
        let lx = |y: usize, z: usize| at(i[0], y, z) * (1.0 - a[0]) + at(i[0] + 1, y, z) * a[0];
        let lz = |y: usize| lx(y, i[2]) * (1.0 - a[2]) + lx(y, i[2] + 1) * a[2];
        (lz(i[1]) * (1.0 - a[1]) + lz(i[1] + 1) * a[1]) * (1.0 / 255.0)
    }
}

impl Mist {
    /// The mist of `lights` (how lit `lit`, its density `mist` 0..1, after dusk by `night` 0..1) seen from `eye`;
    /// `banks` the corner masts' bank centres (a finer patch round each), `blocked(a, b)` whether a roof stands
    /// between two points. Some(None) where there is nothing to light or no mist. Spread over `run`; None when a newer
    /// request overtook it (`stadium::par`).
    pub fn new(
        lights: &LightSet,
        lit: f32,
        mist: f32,
        night: f32,
        eye: [f32; 3],
        banks: &[([f32; 3], f32, Vec<u16>)],
        blocked: &(dyn Fn([f32; 3], [f32; 3]) -> bool + Sync),
        cancelled: &dyn Fn() -> bool,
        run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)),
    ) -> Option<Option<Mist>> {
        let sigma_t = SIGMA_HALF * 2.0 * mist * night;
        if !(sigma_t > 0.0) || !(lit > 0.0) || lights.fittings.is_empty() {
            return Some(None);
        }
        let scale = lights.lux * lit;
        // the clusters: their fittings, centres and spreads
        let ncl = lights.fittings.iter().map(|f| f.cluster as usize + 1).max().unwrap_or(0);
        let mut members: Vec<Vec<&Fitting>> = vec![Vec::new(); ncl];
        for f in &lights.fittings {
            members[f.cluster as usize].push(f);
        }
        let kept: Vec<u16> = (0..ncl).filter(|&k| !members[k].is_empty()).map(|k| k as u16).collect();
        let members: Vec<Vec<&Fitting>> = members.into_iter().filter(|m| !m.is_empty()).collect();
        let centres: Vec<([f32; 3], f32)> = members
            .iter()
            .map(|m| {
                let n = m.len() as f32;
                let c = [0, 1, 2].map(|k| m.iter().map(|f| f.pos[k]).sum::<f32>() / n);
                let s2 = m.iter().map(|f| (0..3).map(|k| (f.pos[k] - c[k]).powi(2)).sum::<f32>()).sum::<f32>() / n;
                (c, s2.sqrt().max(1.0))
            })
            .collect();
        let tabs = super::stadium::par(members.len() * ITAB[1], run, cancelled, &|i| {
            let (k, iy) = (i / ITAB[1], i % ITAB[1]);
            (0..ITAB[0])
                .map(|ix| {
                    let v = equirect_dir(ix, iy, ITAB[0], ITAB[1]);
                    let mut s = [0.0f32; 3];
                    for f in &members[k] {
                        let e = f.intensity(v) * scale;
                        for (ch, sv) in s.iter_mut().enumerate() {
                            *sv += e * f.colour[ch];
                        }
                    }
                    s
                })
                .collect::<Vec<_>>()
        })?;
        let cells = VOL_N[0] * VOL_N[1];
        let vis = super::stadium::par(centres.len() * VOL_N[2], run, cancelled, &|i| {
            let (k, iz) = (i / VOL_N[2], i % VOL_N[2]);
            let c = centres[k].0;
            (0..cells)
                .map(|j| {
                    let (iy, ix) = (j / VOL_N[0], j % VOL_N[0]);
                    let p = [VOL_O[0] + (ix as f32 + 0.5) * VOL_CELL, VOL_O[1] + (iy as f32 + 0.5) * VOL_CELL, VOL_O[2] + (iz as f32 + 0.5) * VOL_CELL];
                    if blocked(p, c) { 0u8 } else { 255u8 }
                })
                .collect::<Vec<_>>()
        })?;
        let clusters: Vec<Cluster> = centres
            .iter()
            .enumerate()
            .map(|(k, &(c, s))| Cluster {
                c,
                soft: SOFT * s,
                tab: tabs[k * ITAB[1]..(k + 1) * ITAB[1]].iter().flatten().copied().collect(),
                vis: vis[k * VOL_N[2]..(k + 1) * VOL_N[2]].iter().flatten().copied().collect(),
            })
            .collect();
        let all: Vec<usize> = (0..clusters.len()).collect();
        let (cw, chh) = (COARSE[0], COARSE[1]);
        let coarse = super::stadium::par(cw * chh, run, cancelled, &|i| gather(&clusters, &all, eye, equirect_dir(i % cw, i / cw, cw, chh), sigma_t, NODES))?;
        // a patch round each bank, wide enough that its halo's core is inside: the bank's own clusters gathered finely
        // there, less what the sphere's table holds of them (so the patch adds only what that table cannot resolve)
        let mut patches = Vec::new();
        for (b, radius, ids) in banks {
            let own: Vec<usize> = ids.iter().filter_map(|id| kept.iter().position(|k| k == id)).collect();
            if own.is_empty() {
                continue;
            }
            let v = [b[0] - eye[0], b[1] - eye[1], b[2] - eye[2]];
            let dist = dot(v, v).sqrt().max(1.0);
            let c = norm(v);
            let e1 = norm(super::stadium_light::cross([0.0, 1.0, 0.0], c));
            let e1 = if dot(e1, e1) > 0.5 { e1 } else { [1.0, 0.0, 0.0] };
            let e2 = super::stadium_light::cross(c, e1);
            let half = (2.2 * radius / dist).clamp(0.14, 1.0);
            let dir = |i: usize| {
                let (x, y) = ((2.0 * ((i % PATCH) as f32 + 0.5) / PATCH as f32 - 1.0) * half, (2.0 * ((i / PATCH) as f32 + 0.5) / PATCH as f32 - 1.0) * half);
                norm([0, 1, 2].map(|k| c[k] + e1[k] * x + e2[k] * y))
            };
            // the sphere's cells the patch's looks read, and the bank's own share of them
            let mut near: Vec<usize> = (0..PATCH * PATCH)
                .flat_map(|i| {
                    let (i0, i1, _, j0, j1, _) = equirect(dir(i), cw, chh);
                    [j0 * cw + i0, j0 * cw + i1, j1 * cw + i0, j1 * cw + i1]
                })
                .collect();
            near.sort_unstable();
            near.dedup();
            let near_own = super::stadium::par(near.len(), run, cancelled, &|k| gather(&clusters, &own, eye, equirect_dir(near[k] % cw, near[k] / cw, cw, chh), sigma_t, NODES))?;
            let cells = super::stadium::par(PATCH * PATCH, run, cancelled, &|i| {
                let d = dir(i);
                let fine = gather(&clusters, &own, eye, d, sigma_t, NODES_FINE);
                let (i0, i1, ax, j0, j1, ay) = equirect(d, cw, chh);
                let at = |cell: usize| &near_own[near.binary_search(&cell).unwrap_or(0)];
                let held = blend4([at(j0 * cw + i0), at(j0 * cw + i1), at(j1 * cw + i0), at(j1 * cw + i1)], ax, ay);
                let mut out = fine;
                for (o, h) in out.iter_mut().zip(held.iter()) {
                    for ch in 0..3 {
                        o[ch] -= h[ch];
                    }
                }
                out
            })?;
            patches.push(Patch { c, e1, e2, half, cells });
        }
        let rows = (0..chh)
            .map(|j| {
                let mut g = [[0.0f32; 3]; NC];
                for cell in &coarse[j * cw..(j + 1) * cw] {
                    for (gk, ck) in g.iter_mut().zip(cell.iter()) {
                        for ch in 0..3 {
                            gk[ch] += ck[ch] / cw as f32;
                        }
                    }
                }
                g
            })
            .collect();
        Some(Some(Mist { sigma_t, coarse, rows, patches }))
    }

    /// The light the mist adds along the unit `d` (stadium frame) from the eye up to `t` metres (infinity: the sky),
    /// and the share of what lies there that passes.
    pub fn at(&self, d: [f32; 3], t: f32) -> ([f32; 3], f32) {
        let t = t.min(SKY_M);
        let (i0, i1, ax, j0, j1, ay) = equirect(d, COARSE[0], COARSE[1]);
        let at = |i: usize, j: usize| &self.coarse[j * COARSE[0] + i];
        let mut g = blend4([at(i0, j0), at(i1, j0), at(i0, j1), at(i1, j1)], ax, ay);
        for p in &self.patches {
            let cz = dot(d, p.c);
            if cz <= 0.0 {
                continue;
            }
            let (x, y) = (dot(d, p.e1) / cz / p.half, dot(d, p.e2) / cz / p.half);
            let m = x.abs().max(y.abs());
            if m >= 1.0 {
                continue;
            }
            let fx = ((x + 1.0) * 0.5 * PATCH as f32 - 0.5).clamp(0.0, PATCH as f32 - 1.001);
            let fy = ((y + 1.0) * 0.5 * PATCH as f32 - 0.5).clamp(0.0, PATCH as f32 - 1.001);
            let (ix, iy) = (fx as usize, fy as usize);
            let pa = |i: usize, j: usize| &p.cells[j * PATCH + i];
            let fine = blend4([pa(ix, iy), pa(ix + 1, iy), pa(ix, iy + 1), pa(ix + 1, iy + 1)], fx - ix as f32, fy - iy as f32);
            // (what the sphere's table cannot resolve of this bank, faded out over the patch's outer quarter)
            let w = 1.0 - super::stadium::smooth(0.75, 1.0, m);
            // (each patch adds its own clusters' share only, so where patches overlap, a roof's edge row's, each adds
            // its own)
            for (gk, fk) in g.iter_mut().zip(fine.iter()) {
                for ch in 0..3 {
                    gk[ch] = (gk[ch] + fk[ch] * w).max(0.0);
                }
            }
        }
        (at_depth(&g, t), (-self.sigma_t * t).exp())
    }

    /// `at` for a look that does not start at the eye (a pane's mirrored look): the tables are the eye's, and their
    /// halos lie where the eye sees the banks, not where the pane would, so only the mean the air gives at the look's
    /// elevation (the sphere's table over azimuth, no patch): a pane shows the glow's level by height, never a halo out
    /// of place.
    pub fn at_unplaced(&self, d: [f32; 3], t: f32) -> ([f32; 3], f32) {
        let t = t.min(SKY_M);
        let fy = ((0.5 - d[1].clamp(-1.0, 1.0).asin() / std::f32::consts::PI) * COARSE[1] as f32 - 0.5).clamp(0.0, COARSE[1] as f32 - 1.001);
        let j = fy as usize;
        let g = blend4([&self.rows[j], &self.rows[j], &self.rows[j + 1], &self.rows[j + 1]], 0.0, fy - j as f32);
        (at_depth(&g, t), (-self.sigma_t * t).exp())
    }
}

/// The light gathered at depth `t` along a tabled look, logarithmically between the cuts.
fn at_depth(g: &Gathered, t: f32) -> [f32; 3] {
    if t <= CUTS[0] {
        return g[0].map(|v| v * (t / CUTS[0]).max(0.0));
    }
    let k = CUTS.partition_point(|&c| c <= t).min(NC - 1);
    if k == 0 || t >= SKY_M {
        g[NC - 1]
    } else {
        let f = (t / CUTS[k - 1]).ln() / (CUTS[k] / CUTS[k - 1]).ln();
        [0, 1, 2].map(|ch| g[k - 1][ch] + (g[k][ch] - g[k - 1][ch]) * f)
    }
}

fn blend4(q: [&Gathered; 4], ax: f32, ay: f32) -> Gathered {
    let mut g = [[0.0f32; 3]; NC];
    let w = [(1.0 - ax) * (1.0 - ay), ax * (1.0 - ay), (1.0 - ax) * ay, ax * ay];
    for (qi, wi) in q.iter().zip(w) {
        for (gk, qk) in g.iter_mut().zip(qi.iter()) {
            for ch in 0..3 {
                gk[ch] += qk[ch] * wi;
            }
        }
    }
    g
}

/// The light the clusters `sel` scatter into the look `d` from `o`, gathered up to each of the cuts.
fn gather(clusters: &[Cluster], sel: &[usize], o: [f32; 3], d: [f32; 3], sigma_t: f32, nodes: usize) -> Gathered {
    let mut g = [[0.0f32; 3]; NC];
    let sigma_s = ALBEDO * sigma_t;
    // (each cut's angle per cluster, filled per cluster)
    let mut cut_th = [0.0f32; NC];
    // (each node added whole to the first cut past it and so to every later one: a running sum)
    let mut step = [[0.0f32; 3]; NC];
    for cl in sel.iter().map(|&k| &clusters[k]) {
        let cv = [cl.c[0] - o[0], cl.c[1] - o[1], cl.c[2] - o[2]];
        let dd = dot(cv, d);
        let h2 = (dot(cv, cv) - dd * dd).max(0.0);
        let he = (h2 + cl.soft * cl.soft).sqrt();
        let ta = (-dd).atan2(he);
        let tb = (SKY_M - dd).atan2(he);
        for (ct, cut) in cut_th.iter_mut().zip(CUTS) {
            *ct = (cut - dd).atan2(he);
        }
        // the nodes even in ln(a + theta - ta), a the look's angle off the cluster (no less than WARP_MIN): the forward
        // peak lies at the eye's end (theta = ta: the light there travels nearly along the look), over an angle about
        // a, so they are dense there and sparse toward the source's far side. Even in theta (as before) the first node
        // stood half a step (about 5 degrees at 16 nodes) past the peak and the gather took 0.42 to 0.55 of the halo
        // 2 to 11 degrees out; this way 16 nodes are within half a percent of 1024 from 0.25 to 40 degrees off every
        // bank, from the corner flag and from a seat in the stands alike
        let a0 = he.atan2(dd.abs()).max(WARP_MIN);
        let x0 = a0.ln();
        let dx = ((a0 + tb - ta).ln() - x0) / nodes as f32;
        for j in 0..nodes {
            let e = (x0 + (j as f32 + 0.5) * dx).exp();
            let th = ta + e - a0;
            let dth = e * dx;
            let f = sigma_s * dth / he;
            let t = dd + he * th.tan();
            let p = [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
            let l = [p[0] - cl.c[0], p[1] - cl.c[1], p[2] - cl.c[2]];
            let r = dot(l, l).sqrt().max(1.0e-6);
            let l = [l[0] / r, l[1] / r, l[2] / r];
            let vis = cl.visible(p);
            if vis <= 0.0 {
                continue;
            }
            let cs = -dot(l, d);
            let ph: f32 = LOBES.iter().map(|&(gg, w)| w * hg(gg, cs)).sum();
            let w = ph * vis * (-sigma_t * (t + r)).exp() * f;
            let i = cl.intensity(l);
            // (this node's share below each cut: its interval in angle, linearly; whole for the cuts past it, which the
            // running sum below adds once)
            let (lo, hi) = (ta + (x0 + j as f32 * dx).exp() - a0, ta + (x0 + (j + 1) as f32 * dx).exp() - a0);
            let dth = hi - lo;
            let whole = cut_th.partition_point(|&ct| ct < hi);
            for k in cut_th.partition_point(|&ct| ct <= lo)..whole {
                let share = (cut_th[k] - lo) / dth;
                for ch in 0..3 {
                    g[k][ch] += w * i[ch] * share;
                }
            }
            if whole < NC {
                for ch in 0..3 {
                    step[whole][ch] += w * i[ch];
                }
            }
        }
    }
    let mut run = [0.0f32; 3];
    for (gk, sk) in g.iter_mut().zip(step.iter()) {
        for ch in 0..3 {
            run[ch] += sk[ch];
            gk[ch] += run[ch];
        }
    }
    g
}
