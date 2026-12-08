//! The summit's stones (the proof's fracstone.py: "FRACTURED STONE WHOSE EDGES ARE WORN", his words of 2026-11-15:
//! "neither a crisp cube nor an egg"): a body of its own proportions (slab, flat, block, wedge) cut by a few random
//! fracture planes with rough ridged hackle and broken steps, its old faces weathered and lumpy, chips nicking corners,
//! the planes joined by a smooth maximum whose radius is the arris's own and grows with exposure (worn on top, its
//! foot keeping its breaks). The surface is the zero set of that field, found along rays from the body's centre
//! through an icosphere's directions spread over the body's proportions, so each face is a real rough plane and each
//! arris a real worn edge.
//!
//! The loose stone on the rock (debris5/debris6: boulders, cobbles, pebbles and gravel in the hollows, graded many
//! small to few large, each laid on one of its stable faces on the local plane and sunk 25-60 %, his "stones don't
//! stack like that"), and the rubble the chapel shed (fall6, chapel.rs) are instances of a library of these, made
//! once per summit from its seed.
use makepad_draw::*;

use super::bedrock::Field;
use super::noise::{fbm, vnoise, Rng};
use crate::mesh_scene::{Instance, Prototype, VertexAttr};

/// One plane of a stone's body: its outward normal, offset, relief amplitude and frequency, the arris radius it meets
/// the others with, its bend (a faint dome), its noise seed, and whether it is a fracture (1), an old face (0) or a
/// crack (-1).
#[derive(Clone, Copy)]
struct Plane {
    n: Vec3f,
    off: f32,
    amp: f32,
    freq: f32,
    k: f32,
    bend: f32,
    seed: i32,
    rough: f32,
}

fn smax(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1.0e-9 {
        return a.max(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.max(b) + h * h * k * 0.25
}

/// The signed field of the worn, fractured body (negative inside): fracstone.py `_field`.
fn field(p: Vec3f, planes: &[Plane], up: Vec3f, wear: f32) -> f32 {
    let mut f = -1.0e9f32;
    let ek = 1.0 + wear * p.dot(up).clamp(-1.0, 1.0);
    for (i, pl) in planes.iter().enumerate() {
        let dn = p.dot(pl.n);
        let r2 = p.dot(p) - dn * dn;
        if pl.rough < -0.5 {
            let w = pl.off * (0.6 + 0.8 * (0.5 + vnoise(p.x * 9.0, p.y * 9.0, p.z * 9.0, pl.seed)).clamp(0.0, 1.0));
            let run = (1.0 - r2.sqrt() / pl.bend).max(0.0);
            let g = (1.0 - dn.abs() / w).max(0.0) * (run * 3.0).min(1.0);
            f += pl.amp * g * g;
            continue;
        }
        let mut d = dn - pl.off - pl.bend * (1.0 - r2);
        if pl.amp > 0.0 {
            let fq = pl.freq;
            if pl.rough > 0.5 {
                let h1 = 1.0 - vnoise(p.x * fq, p.y * fq, p.z * fq, pl.seed).abs();
                let h2 = 1.0 - vnoise(p.x * fq * 2.3 + 3.1, p.y * fq * 2.3, p.z * fq * 2.3, pl.seed + 7).abs();
                let h3 = vnoise(p.x * fq * 5.9, p.y * fq * 5.9 + 1.7, p.z * fq * 5.9, pl.seed + 13);
                d -= pl.amp * (0.55 * h1 * h1 + 0.3 * h2 * h2 + 0.15 * h3 - 0.45);
                let sv = 1.6 * fbm(p.x, p.y, p.z, fq * 0.45, 2, pl.seed + 41);
                let fl = sv.floor();
                let st = fl + ((sv - fl - 0.8) / 0.2).clamp(0.0, 1.0);
                d -= pl.amp * 1.4 * st;
            } else {
                d -= pl.amp * (2.2 * fbm(p.x, p.y, p.z, fq, 3, pl.seed) + 1.2 * fbm(p.x, p.y, p.z, fq * 3.1, 2, pl.seed + 3));
            }
        }
        if i == 0 {
            f = d;
        } else {
            let kv = pl.k * ek * (0.55 + 0.9 * (0.5 + 0.8 * vnoise(p.x * 4.3, p.y * 4.3, p.z * 4.3, pl.seed + 31)).clamp(0.0, 1.0));
            f = smax(f, d, kv);
        }
    }
    f
}

/// An icosphere of `level` subdivisions: unit directions and triangles.
pub fn icosphere(level: u32) -> (Vec<Vec3f>, Vec<u32>) {
    let t = (1.0 + 5.0f32.sqrt()) / 2.0;
    let mut v: Vec<Vec3f> = [(-1.0, t, 0.0), (1.0, t, 0.0), (-1.0, -t, 0.0), (1.0, -t, 0.0), (0.0, -1.0, t), (0.0, 1.0, t), (0.0, -1.0, -t), (0.0, 1.0, -t), (t, 0.0, -1.0), (t, 0.0, 1.0), (-t, 0.0, -1.0), (-t, 0.0, 1.0)]
        .iter()
        .map(|&(x, y, z)| vec3f(x, y, z).normalize())
        .collect();
    let mut f: Vec<[u32; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..level {
        let mut cache = std::collections::HashMap::new();
        let mut mid = |a: u32, b: u32, v: &mut Vec<Vec3f>| -> u32 {
            let key = (a.min(b), a.max(b));
            *cache.entry(key).or_insert_with(|| {
                v.push((v[a as usize] + v[b as usize]).normalize());
                (v.len() - 1) as u32
            })
        };
        let mut nf = Vec::with_capacity(f.len() * 4);
        for [a, b, c] in f {
            let ab = mid(a, b, &mut v);
            let bc = mid(b, c, &mut v);
            let ca = mid(c, a, &mut v);
            nf.extend_from_slice(&[[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        f = nf;
    }
    (v, f.into_iter().flatten().collect())
}

fn unit(v: Vec3f) -> Vec3f {
    v.normalize()
}

fn normal3(r: &mut Rng) -> Vec3f {
    vec3f(r.normal(), r.normal(), r.normal())
}

/// The kinds of a stone's body.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Slab,
    Flat,
    Block,
    Wedge,
}

/// How a stone is cut: its arris radii (old, fracture), fracture and chip counts, relief amplitudes, squareness and
/// whether it was dressed (quoins, jambs, voussoirs, fallen face stones).
#[derive(Clone, Copy)]
pub struct Cut {
    pub old_k: (f32, f32),
    pub frac_k: (f32, f32),
    pub nfrac: Option<usize>,
    pub nchip: Option<usize>,
    pub old_amp: (f32, f32),
    pub frac_amp: (f32, f32),
    pub square: f32,
    pub dressed: bool,
    pub chip_cut: (f32, f32),
    pub cut: (f32, f32),
    pub ncrack: Option<usize>,
}

impl Default for Cut {
    fn default() -> Cut {
        Cut { old_k: (0.025, 0.055), frac_k: (0.008, 0.022), nfrac: None, nchip: None, old_amp: (0.008, 0.016), frac_amp: (0.025, 0.045), square: 0.12, dressed: false, chip_cut: (0.06, 0.2), cut: (0.10, 0.48), ncrack: None }
    }
}

/// The planes of one stone (fracstone.py `body_planes`).
fn body_planes(r: &mut Rng, kind: Kind, ext: Option<Vec3f>, c: &Cut) -> (Vec3f, Vec<Plane>) {
    let ext = ext.unwrap_or_else(|| match kind {
        Kind::Slab => vec3f(1.0, r.range(0.17, 0.34), r.range(0.5, 0.9)),
        Kind::Flat | Kind::Wedge => vec3f(1.0, r.range(0.32, 0.5), r.range(0.55, 0.95)),
        Kind::Block => vec3f(1.0, r.range(0.45, 0.78), r.range(0.55, 0.95)),
    });
    let e = [ext.x, ext.y, ext.z];
    let mut pl = Vec::new();
    let seed0 = r.int(1, 1 << 20);
    for ax in 0..3 {
        for sg in [-1.0f32, 1.0] {
            let mut n = [0.0f32; 3];
            n[ax] = sg;
            let n = unit(vec3f(n[0], n[1], n[2]) + normal3(r) * c.square);
            let off = e[ax] * r.range(0.93, 1.0);
            let amp = r.range(c.old_amp.0, c.old_amp.1);
            let bend = r.range(0.0, if c.dressed { 0.012 } else { 0.02 });
            let freq = r.range(1.6, 3.2);
            let k = r.range(c.old_k.0, c.old_k.1);
            pl.push(Plane { n, off, amp, freq, k, bend, seed: seed0 + 11 * pl.len() as i32, rough: 0.0 });
        }
    }
    if kind == Kind::Wedge {
        let a = r.range(22.0, 45.0).to_radians() * if r.f() < 0.5 { -1.0 } else { 1.0 };
        let n = unit(vec3f(a.sin(), a.cos(), r.normal() * 0.1));
        let off = e[1] * r.range(0.75, 0.95);
        pl.push(Plane { n, off, amp: r.range(c.frac_amp.0, c.frac_amp.1), freq: r.range(3.5, 7.0), k: r.range(c.frac_k.0, c.frac_k.1), bend: r.range(-0.02, 0.03), seed: seed0 + 501, rough: 1.0 });
    }
    let nfrac = c.nfrac.unwrap_or_else(|| [2, 3, 3, 4, 4, 5][r.int(0, 6) as usize]);
    let corners: Vec<Vec3f> = (0..8).map(|i| vec3f(if i & 1 == 0 { -e[0] } else { e[0] }, if i & 2 == 0 { -e[1] } else { e[1] }, if i & 4 == 0 { -e[2] } else { e[2] })).collect();
    let reach = |n: Vec3f| corners.iter().map(|c| c.dot(n)).fold(f32::MIN, f32::max);
    for q in 0..nfrac {
        let g = normal3(r);
        let n = unit(vec3f(g.x, g.y * 0.55, g.z));
        let h = reach(n);
        let cq = r.range(c.cut.0, c.cut.1);
        let off = (h * (1.0 - cq)).max(0.3 * h);
        pl.push(Plane { n, off, amp: r.range(c.frac_amp.0, c.frac_amp.1), freq: r.range(2.5, 5.0), k: r.range(c.frac_k.0, c.frac_k.1), bend: r.range(-0.03, 0.03), seed: seed0 + 601 + 7 * q as i32, rough: 1.0 });
    }
    let nchip = c.nchip.unwrap_or_else(|| [0, 1, 1, 2, 3][r.int(0, 5) as usize]);
    for q in 0..nchip {
        let mut cc = corners[r.int(0, 8) as usize];
        cc = vec3f(cc.x * r.range(0.7, 1.0), cc.y * r.range(0.7, 1.0), cc.z * r.range(0.7, 1.0));
        if r.f() < 0.5 {
            match r.int(0, 3) {
                0 => cc.x *= r.range(-0.6, 0.6),
                1 => cc.y *= r.range(-0.6, 0.6),
                _ => cc.z *= r.range(-0.6, 0.6),
            }
        }
        let n = unit(unit(cc) + normal3(r) * 0.25);
        let h = reach(n);
        let off = h - r.range(c.chip_cut.0, c.chip_cut.1) * h;
        pl.push(Plane { n, off, amp: r.range(c.frac_amp.0, c.frac_amp.1) * 0.8, freq: r.range(5.0, 10.0), k: r.range(c.frac_k.0, c.frac_k.1) * 0.8, bend: 0.0, seed: seed0 + 901 + 5 * q as i32, rough: 1.0 });
    }
    let ncrack = c.ncrack.unwrap_or_else(|| [0, 0, 1, 1, 2][r.int(0, 5) as usize]);
    for q in 0..ncrack {
        let g = normal3(r);
        let n = unit(vec3f(g.x, g.y * 0.3, g.z));
        pl.push(Plane { n, off: r.range(0.005, 0.011), amp: r.range(0.02, 0.045), freq: 0.0, k: 0.0, bend: r.range(0.5, 1.1), seed: seed0 + 1201 + 3 * q as i32, rough: -1.0 });
    }
    (ext, pl)
}

/// The surface along the icosphere's directions spread over `ext` (a march then a bisection), in the body's frame.
fn mesh_from_planes(ext: Vec3f, planes: &[Plane], level: u32, up: Vec3f, wear: f32) -> (Vec<Vec3f>, Vec<u32>) {
    let (dirs, idx) = icosphere(level);
    let tmax = 2.0 * ext.x.max(ext.y).max(ext.z) + 0.2;
    let pts = dirs
        .iter()
        .map(|d0| {
            let d = vec3f(d0.x * ext.x, d0.y * ext.y, d0.z * ext.z).normalize();
            let step = tmax / 90.0;
            let (mut lo, mut hi) = (0.0f32, tmax);
            let mut found = false;
            for s in 0..90 {
                let t = (s + 1) as f32 * step;
                if field(d * t, planes, up, wear) > 0.0 {
                    lo = t - step;
                    hi = t;
                    found = true;
                    break;
                }
            }
            if !found {
                return d * tmax;
            }
            for _ in 0..22 {
                let m = 0.5 * (lo + hi);
                if field(d * m, planes, up, wear) > 0.0 {
                    hi = m;
                } else {
                    lo = m;
                }
            }
            d * (0.5 * (lo + hi))
        })
        .collect();
    (pts, idx)
}

/// A stone mesh: its points, normals and triangles, and per vertex how far it stands out of its neighbours (edge wear).
pub struct Stone {
    pub p: Vec<Vec3f>,
    pub n: Vec<Vec3f>,
    pub idx: Vec<u32>,
    pub convex: Vec<f32>,
}

fn finish(p: Vec<Vec3f>, idx: Vec<u32>) -> Stone {
    let n = super::vertex_normals(&p, &idx);
    let mut sum = vec![Vec3f::default(); p.len()];
    let mut cnt = vec![0.0f32; p.len()];
    for t in idx.chunks(3) {
        for (a, b) in [(0, 1), (1, 2), (2, 0), (1, 0), (2, 1), (0, 2)] {
            sum[t[a] as usize] += p[t[b] as usize];
            cnt[t[a] as usize] += 1.0;
        }
    }
    let convex = (0..p.len()).map(|i| if cnt[i] > 0.0 { (p[i] - sum[i] / cnt[i]).dot(n[i]) } else { 0.0 }).collect();
    Stone { p, n, idx, convex }
}

/// One fractured, worn loose stone (fracstone.py `frac_stone`), laid on one of its broad faces (the plane whose face
/// is largest for its height over the centre, likelier), its lowest point at y 0 and its longest half-axis 1.
pub fn frac_stone(r: &mut Rng, kind: Option<Kind>, level: u32, wear: (f32, f32), cut: &Cut) -> Stone {
    let kind = kind.unwrap_or_else(|| [Kind::Slab, Kind::Slab, Kind::Slab, Kind::Flat, Kind::Flat, Kind::Block, Kind::Wedge, Kind::Wedge][r.int(0, 8) as usize]);
    let (ext, planes) = body_planes(r, kind, None, cut);
    let w = r.range(wear.0, wear.1);
    // the seat: one of the body's six old faces, weighted by its face's area squared over its height (the broad, low
    // faces; fall5.py `seat_pose` over the hull's stable faces)
    let e = [ext.x, ext.y, ext.z];
    let weights: Vec<f32> = planes[..6].iter().enumerate().map(|(i, pl)| {
        let ax = i / 2;
        let area = e[(ax + 1) % 3] * e[(ax + 2) % 3];
        (area / pl.off.max(1.0e-3)).powi(2)
    }).collect();
    let total: f32 = weights.iter().sum();
    let mut pick = r.f() * total;
    let mut k = 0;
    for (i, w) in weights.iter().enumerate() {
        if pick < *w {
            k = i;
            break;
        }
        pick -= w;
    }
    let down = planes[k].n;
    // the turn taking `down` to -y, and the world's up in the body's frame (the exposure)
    let rot = rot_to(down, vec3f(0.0, -1.0, 0.0));
    let up_body = rot_t(&rot, vec3f(0.0, 1.0, 0.0));
    let (p, idx) = mesh_from_planes(ext, &planes, level, up_body, w);
    let mut p: Vec<Vec3f> = p.into_iter().map(|q| rot_apply(&rot, q)).collect();
    let c = p.iter().fold(Vec3f::default(), |a, b| a + *b) / p.len() as f32;
    let mut most = 0.0f32;
    for q in p.iter_mut() {
        *q -= c;
        most = most.max(q.x.abs()).max(q.y.abs()).max(q.z.abs());
    }
    let low = p.iter().map(|q| q.y).fold(f32::MAX, f32::min);
    for q in p.iter_mut() {
        *q = vec3f(q.x, q.y - low, q.z) / most;
    }
    finish(p, idx)
}

/// A squared building stone a century old (fracstone.py `dressed_block`): a box of half-extents `half` (metres; its
/// longest scaled to 1 here, the instance stretches it back), flat tooled faces with a faint dome, arrises worn 1.8-4.5
/// cm (more with `expo`), chips, an end broken off now and then (`broken` the chance). Centred, in its own frame, each
/// half-extent scaled to 1 (an instance stretched by `half` gives the stone).
pub fn dressed_block(r: &mut Rng, half: Vec3f, expo: f32, broken: f32, level: u32) -> Stone {
    let s = half.x.max(half.y).max(half.z) * 2.0;
    let ext = half / s;
    let mn = ext.x.min(ext.y).min(ext.z);
    let cut = Cut {
        old_k: ((0.018 * expo).min(0.3 * mn * s) / s, (0.045 * expo).min(0.42 * mn * s) / s),
        frac_k: (0.008 / s, 0.018 / s),
        nfrac: Some(if r.f() < broken { 1 } else { 0 }),
        nchip: Some([1, 1, 2, 2, 3, 4][r.int(0, 6) as usize]),
        old_amp: (0.006 / s, 0.012 / s),
        frac_amp: (0.006 / s, 0.012 / s),
        square: 0.02,
        dressed: true,
        chip_cut: (0.03, 0.09),
        cut: (0.08, 0.2),
        ncrack: Some(0),
    };
    let (ext, mut planes) = body_planes(r, Kind::Block, Some(ext), &cut);
    for pl in planes.iter_mut() {
        if pl.rough < 0.5 {
            pl.bend = r.range(0.002 / s, 0.008 / s);
        }
    }
    let (p, idx) = mesh_from_planes(ext, &planes, level, vec3f(0.0, 1.0, 0.0), 0.4);
    // each axis to -1..1 of its own half-extent
    let p = p.into_iter().map(|q| vec3f(q.x / ext.x, q.y / ext.y, q.z / ext.z)).collect();
    finish(p, idx)
}

/// A rubble stone for a wall's face (masonry5's packed stones, worn and irregular): a fractured body of a block's
/// proportions with old faces lumpy and its arrises worn 6-12 % (a century's weather), centred and each axis scaled to
/// -1..1 (an instance stretched to the stone's half-extents gives it).
pub fn rubble_block(r: &mut Rng, level: u32) -> Stone {
    let ext = vec3f(1.0, r.range(0.55, 0.85), r.range(0.6, 0.9));
    let cut = Cut { old_k: (0.10, 0.22), frac_k: (0.04, 0.09), nfrac: Some([1, 2, 2, 3][r.int(0, 4) as usize]), cut: (0.06, 0.22), old_amp: (0.012, 0.025), square: 0.08, ..Cut::default() };
    let (ext, planes) = body_planes(r, Kind::Block, Some(ext), &cut);
    let (p, idx) = mesh_from_planes(ext, &planes, level, vec3f(0.0, 1.0, 0.0), 0.5);
    let (mut lo, mut hi) = (Vec3f::all(f32::MAX), Vec3f::all(f32::MIN));
    for q in &p {
        lo = Vec3f::min_componentwise(lo, *q);
        hi = Vec3f::max_componentwise(hi, *q);
    }
    let c = (lo + hi) * 0.5;
    let h = (hi - lo) * 0.5;
    let p = p.into_iter().map(|q| vec3f((q.x - c.x) / h.x, (q.y - c.y) / h.y, (q.z - c.z) / h.z)).collect();
    finish(p, idx)
}

type Mat3 = [Vec3f; 3];

/// The rotation (as its rows) taking unit `a` to unit `b`.
fn rot_to(a: Vec3f, b: Vec3f) -> Mat3 {
    let v = Vec3f::cross(a, b);
    let c = a.dot(b);
    if c < -0.9999 {
        // half a turn about any axis square to a
        let ax = if a.x.abs() < 0.9 { vec3f(1.0, 0.0, 0.0) } else { vec3f(0.0, 1.0, 0.0) };
        let ax = Vec3f::cross(a, ax).normalize();
        return rot_axis(ax, std::f32::consts::PI);
    }
    let k = 1.0 / (1.0 + c);
    [
        vec3f(v.x * v.x * k + c, v.x * v.y * k - v.z, v.x * v.z * k + v.y),
        vec3f(v.y * v.x * k + v.z, v.y * v.y * k + c, v.y * v.z * k - v.x),
        vec3f(v.z * v.x * k - v.y, v.z * v.y * k + v.x, v.z * v.z * k + c),
    ]
}

/// The rotation (as its rows) by `ang` about unit `ax`.
pub fn rot_axis(ax: Vec3f, ang: f32) -> Mat3 {
    let (s, c) = ang.sin_cos();
    let t = 1.0 - c;
    [
        vec3f(t * ax.x * ax.x + c, t * ax.x * ax.y - s * ax.z, t * ax.x * ax.z + s * ax.y),
        vec3f(t * ax.x * ax.y + s * ax.z, t * ax.y * ax.y + c, t * ax.y * ax.z - s * ax.x),
        vec3f(t * ax.x * ax.z - s * ax.y, t * ax.y * ax.z + s * ax.x, t * ax.z * ax.z + c),
    ]
}

pub fn rot_apply(m: &Mat3, v: Vec3f) -> Vec3f {
    vec3f(m[0].dot(v), m[1].dot(v), m[2].dot(v))
}

fn rot_t(m: &Mat3, v: Vec3f) -> Vec3f {
    m[0] * v.x + m[1] * v.y + m[2] * v.z
}

pub fn rot_mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let col = |j: usize| vec3f(b[0].v()[j], b[1].v()[j], b[2].v()[j]);
    let cols = [col(0), col(1), col(2)];
    [vec3f(a[0].dot(cols[0]), a[0].dot(cols[1]), a[0].dot(cols[2])), vec3f(a[1].dot(cols[0]), a[1].dot(cols[1]), a[1].dot(cols[2])), vec3f(a[2].dot(cols[0]), a[2].dot(cols[1]), a[2].dot(cols[2]))]
}

trait V3 {
    fn v(&self) -> [f32; 3];
}
impl V3 for Vec3f {
    fn v(&self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

/// The library prototypes of one material: each stone's vertices marked `material`, params [edge wear, 0, 0, 0].
pub fn prototype(s: &Stone, material: u8, finest: f32) -> Prototype {
    let attrs = s.convex.iter().map(|c| VertexAttr { material, params: [*c, 0.0, 0.0, 0.0] }).collect();
    Prototype::new(s.p.clone(), s.n.clone(), attrs, s.idx.clone(), finest)
}

/// A library of seated loose stones: its prototypes' low points (for resting them) and the meshes.
pub struct Library {
    pub stones: Vec<Stone>,
    /// Each stone's points in the lowest 35 % of its height (a sample of them).
    pub low: Vec<Vec<Vec3f>>,
}

impl Library {
    pub fn new(stones: Vec<Stone>) -> Library {
        let low = stones
            .iter()
            .map(|s| {
                let (lo, hi) = s.p.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.y), b.max(q.y)));
                let cut = lo + 0.35 * (hi - lo);
                let pts: Vec<Vec3f> = s.p.iter().copied().filter(|q| q.y < cut).collect();
                let step = (pts.len() / 48).max(1);
                pts.into_iter().step_by(step).collect()
            })
            .collect();
        Library { stones, low }
    }
}

/// A stone of `lib` (index `k`) laid at (x, z) on `ground` (summit frame): `size` its longest half-axis (metres), turned
/// `yaw`, tilted `tilt` about a random level axis and leaning with the ground's slope (0.8 of it), resting on its
/// highest contact and sunk `sink` of its height (rocks.py `place`). Returns its foot and axes (an instance's turn) in
/// the summit's frame.
#[allow(clippy::too_many_arguments)]
pub fn place(lib: &Library, k: usize, size: f32, x: f32, z: f32, yaw: f32, tilt: f32, sink: f32, ground: &dyn Fn(f32, f32) -> f32, r: &mut Rng) -> (Vec3f, Mat3) {
    let ry = rot_axis(vec3f(0.0, 1.0, 0.0), yaw);
    let ta = r.range(0.0, std::f32::consts::TAU);
    let mut m = rot_mul(&rot_axis(vec3f(ta.cos(), 0.0, ta.sin()), tilt), &ry);
    let e = size.max(0.05);
    let hx = (ground(x + e, z) - ground(x - e, z)) / (2.0 * e);
    let hz = (ground(x, z + e) - ground(x, z - e)) / (2.0 * e);
    let gn = vec3f(-hx, 1.0, -hz).normalize();
    let ax = Vec3f::cross(vec3f(0.0, 1.0, 0.0), gn);
    let ang = ax.length().min(1.0).asin();
    if ang > 1.0e-4 {
        m = rot_mul(&rot_axis(ax.normalize(), ang * 0.8), &m);
    }
    let s = &lib.stones[k];
    let (lo, hi) = s.p.iter().fold((f32::MAX, f32::MIN), |(a, b), q| {
        let y = rot_apply(&m, *q).y;
        (a.min(y), b.max(y))
    });
    let mut y0 = f32::MIN;
    for q in &lib.low[k] {
        let w = rot_apply(&m, *q) * size;
        y0 = y0.max(ground(x + w.x, z + w.z) - w.y);
    }
    y0 -= sink * (hi - lo) * size;
    (vec3f(x, y0, z), m)
}

/// An instance of prototype `proto` at `foot` turned by `m` (rows), scaled `size`; the seed carries its size in mm
/// (the top 12 bits: the surface's footprint is in the prototype's units) and its own stone seed.
pub fn instance(proto: u32, foot: Vec3f, m: &Mat3, scale: Vec3f, sseed: u32) -> Instance {
    // the prototype's axes in the world: the columns of m
    let axes = [vec3f(m[0].x, m[1].x, m[2].x), vec3f(m[0].y, m[1].y, m[2].y), vec3f(m[0].z, m[1].z, m[2].z)];
    let mm = ((scale.x.max(scale.y).max(scale.z) * 1000.0) as u32).min(4095);
    Instance { prototype: proto, foot, axes, scale, seed: (mm << 20) | (sseed & 0xF_FFFF) }
}

/// The size in metres an instance's seed carries (`instance`).
pub fn seed_size(seed: u32) -> f32 {
    (seed >> 20) as f32 / 1000.0
}

/// The summit's loose stone outside the ruin (debris5/debris6 at their counts): boulders, cobbles, pebbles round the
/// bigger stones, gravel and grit in clusters in the hollows; each a library stone resting on its broad face and sunk.
/// `avoid(x, z, r)` is true where nothing may lie (the walls, the ruin's floor, the snow). Returns instances of the
/// library prototypes numbered from `first` (the library's order: boulders, cobbles, pebbles, gravel).
#[allow(clippy::too_many_arguments)]
pub fn scatter(field: &Field, libs: &[(&Library, u32); 4], lift: Vec3f, avoid: &dyn Fn(f32, f32, f32) -> bool, seed: u32, out: &mut Vec<Instance>, occupied: &mut Vec<(f32, f32, f32)>) {
    let mut r = Rng::new(seed as u64 * 7919 + 17);
    let ground = |x: f32, z: f32| field.ground(x, z);
    let hollow = |x: f32, z: f32| field.cavity(x, z);
    let scale = 0.25;
    let sample = |r: &mut Rng, n: usize, rmax: f32, rmin: f32, prob: &dyn Fn(f32, f32) -> f32| -> Vec<(f32, f32)> {
        let mut pts = Vec::new();
        let mut tries = 0;
        while pts.len() < n && tries < n * 200 + 1000 {
            tries += 1;
            let rr = r.range(rmin * rmin, rmax * rmax).sqrt();
            let a = r.range(0.0, std::f32::consts::TAU);
            let (x, z) = (rr * a.sin(), -rr * a.cos());
            if r.f() < prob(x, z) {
                pts.push((x, z));
            }
        }
        pts
    };
    let taken = |occ: &Vec<(f32, f32, f32)>, x: f32, z: f32, s: f32| occ.iter().any(|&(ox, oz, os)| (x - ox).powi(2) + (z - oz).powi(2) < (0.8 * (s + os)).powi(2));
    let put = |r: &mut Rng, cls: usize, size: f32, x: f32, z: f32, tilt: f32, sink: f32, out: &mut Vec<Instance>| {
        let (lib, first) = libs[cls];
        let k = r.int(0, lib.stones.len() as i32) as usize;
        let (foot, m) = place(lib, k, size, x, z, r.range(0.0, 6.3), tilt, sink, &ground, r);
        out.push(instance(first + k as u32, foot + lift, &m, Vec3f::all(size), r.next_u32()));
    };
    // boulders over a metre (debris5: tilt at most 0.05, sunk 18-35 % and 17 % more)
    for (x, z) in sample(&mut r, (14.0 * scale) as usize, 38.0, 4.5, &|x, z| 0.05 + 0.3 * hollow(x, z)) {
        if avoid(x, z, 1.5) {
            continue;
        }
        let size = r.range(0.55, 1.15);
        let sink = (r.range(0.18, 0.35) + 0.17).min(0.62);
        let tilt = r.range(0.0, 0.05);
        put(&mut r, 0, size, x, z, tilt, sink, out);
        occupied.push((x, z, size));
    }
    // cobbles 0.1-0.4 m
    for (x, z) in sample(&mut r, (800.0 * scale) as usize, 34.0, 1.2, &|x, z| 0.06 + 0.9 * hollow(x, z)) {
        let size = r.range(0.1, 0.4);
        if avoid(x, z, size) || taken(occupied, x, z, size) {
            continue;
        }
        let sink = (r.range(0.18, 0.35) + 0.17).min(0.62);
        let tilt = r.range(0.0, 0.05);
        put(&mut r, 1, size, x, z, tilt, sink, out);
        occupied.push((x, z, size));
    }
    let big: Vec<(f32, f32, f32)> = occupied.clone();
    // pebbles 2.5-10 cm, half of them round the feet of the bigger stones
    let n3 = (7000.0 * scale) as usize;
    let mut pts = sample(&mut r, n3 / 2, 20.0, 0.6, &|x, z| 0.05 + 0.95 * hollow(x, z).powf(0.7));
    if !big.is_empty() {
        for _ in 0..n3 / 2 {
            let (bx, bz, bs) = big[r.int(0, big.len() as i32) as usize];
            let a = r.range(0.0, std::f32::consts::TAU);
            let d = bs * (1.0 - 0.8 * r.f().max(1.0e-6).ln());
            let (x, z) = (bx + d * a.sin(), bz + d * a.cos());
            if (x * x + z * z).sqrt() < 22.0 {
                pts.push((x, z));
            }
        }
    }
    for (x, z) in pts {
        let size = (r.range(0.025f32.ln(), 0.1f32.ln())).exp();
        if avoid(x, z, size) || taken(occupied, x, z, size * 0.5) {
            continue;
        }
        let sink = (r.range(0.1, 0.4).max(0.25) + 0.17).min(0.62);
        let tilt = r.range(0.0, 0.2);
        put(&mut r, 2, size, x, z, tilt, sink, out);
    }
    // gravel and grit 0.6-3 cm in clusters in the hollows within 9 m, and a thin sprinkle
    let mut pts = Vec::new();
    for (cx, cz) in sample(&mut r, (260.0 * scale) as usize, 9.0, 0.4, &|x, z| 0.01 + hollow(x, z).powf(1.5)) {
        let rad = r.range(0.12, 0.6);
        let n = (r.range(30.0, 140.0) * rad / 0.4) as usize;
        let hc = hollow(cx, cz);
        let mut got = 0;
        for _ in 0..n * 2 {
            let (x, z) = (cx + r.normal() * rad * 0.5, cz + r.normal() * rad * 0.5);
            if hollow(x, z) > 0.35 * hc {
                pts.push((x, z));
                got += 1;
                if got >= n {
                    break;
                }
            }
        }
    }
    pts.extend(sample(&mut r, (3000.0 * scale) as usize, 8.0, 0.3, &|x, z| 0.02 + 0.3 * hollow(x, z)));
    for (x, z) in pts {
        let size = (r.range(0.006f32.ln(), 0.03f32.ln())).exp();
        if avoid(x, z, size) || taken(occupied, x, z, 0.2) {
            continue;
        }
        let sink = (r.range(0.15, 0.45) + 0.17).min(0.62);
        let tilt = r.range(0.0, 0.8);
        put(&mut r, 3, size, x, z, tilt, sink, out);
    }
}
