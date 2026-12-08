//! The settled heap along the chapel's walls and its top soil (the proof's fall5 `apron_h`, fall6 `apron_mesh6`,
//! r6/u3 soil_u3 `relief`; OWNER.md U3 and his stage-2 points 3 and 5: "no smooth plane may show"): what fell and
//! washed off the walls in a century lies against both faces as a low bank, highest at the foot (a share of the height
//! the wall lost there, at most about 0.18 m), falling at about the angle of rest and fading over 1 to 3 m, lumpy in
//! both directions; where the wall is gone to its footing the bank runs over its line. Its soil is CLODS, not a sheet:
//! two cell sizes (11 and 4 cm), each clod its own height and a rounded crown, cracks along the cell borders, a quarter
//! settled flat, over a 10-40 cm unevenness; the 11 cm clods are the mesh's own form, the 4 cm ones the shading normal
//! (rock.rs `soil`), and the turf's share of each vertex is carried to the soil's colour.
use makepad_draw::*;

use super::bedrock::{bedrock5, mesh_sp, snow_dent, Field, OUTER_M, RUIN};
use super::chapel::{Chapel, T_WALL};
use super::noise::{bits, fbm, smooth, worley};
use crate::mesh_scene::{Prototype, VertexAttr};

/// How far round the ruin's box the heap is looked for (metres).
pub const PAD: f32 = 3.2;
/// The heap mesh's spacing (fall6.py `apron_mesh6` res).
const RES: f32 = 0.02;

/// One wall's frame and what it lost along its line, sampled.
struct Line {
    o: (f32, f32),
    eu: (f32, f32),
    en: (f32, f32),
    lo: f32,
    hi: f32,
    lost_out: Vec<f32>,
    lost_in: Vec<f32>,
    gone: Vec<f32>,
    stand: Vec<f32>,
}

fn interp(t: &[f32], lo: f32, hi: f32, u: f32) -> f32 {
    let f = ((u - lo) / (hi - lo).max(1.0e-6)).clamp(0.0, 1.0) * (t.len() - 1) as f32;
    let i = (f.floor() as usize).min(t.len() - 2);
    let a = f - i as f32;
    t[i] * (1.0 - a) + t[i + 1] * a
}

/// The heap along the chapel's walls.
pub struct Apron {
    lines: Vec<Line>,
}

impl Apron {
    pub fn new(ch: &Chapel) -> Apron {
        let lines = ch
            .walls
            .iter()
            .map(|w| {
                let (lo, hi) = (w.u0 - w.ext.0, w.u1 + w.ext.1);
                let us: Vec<f32> = (0..80).map(|k| lo + (hi - lo) * k as f32 / 79.0).collect();
                Line {
                    o: w.o,
                    eu: w.eu,
                    en: w.en,
                    lo,
                    hi,
                    lost_out: us.iter().map(|&u| ch.lost(w, u, 1.0)).collect(),
                    lost_in: us.iter().map(|&u| ch.lost(w, u, -1.0)).collect(),
                    gone: us.iter().map(|&u| if w.profile(u, 1.0) < 0.15 { 1.0 } else { 0.0 }).collect(),
                    stand: us.iter().map(|&u| w.profile(u, 1.0).min(w.profile(u, -1.0))).collect(),
                }
            })
            .collect();
        Apron { lines }
    }

    /// The heap's height over the ground at (x, z) (fall5.py `apron_h`).
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let mut h = 0.0f32;
        let mut stump = 0.0f32;
        for l in &self.lines {
            let (dx, dz) = (x - l.o.0, z - l.o.1);
            let u = dx * l.eu.0 + dz * l.eu.1;
            let n = dx * l.en.0 + dz * l.en.1;
            let uc = u.clamp(l.lo, l.hi);
            let endfade = (1.0 - (u - uc).abs() / 0.6).clamp(0.0, 1.0);
            if endfade <= 0.0 {
                continue;
            }
            let lost = interp(if n >= 0.0 { &l.lost_out } else { &l.lost_in }, l.lo, l.hi, uc);
            let h0 = (0.03 + 0.05 * lost.powf(0.85)).min(0.18);
            let dn = (n.abs() - T_WALL / 2.0).max(0.0);
            let lw = 0.3 + 1.6 * h0;
            // the heap leans on the face and does not cover the wall's own line, except where the wall is gone
            let inslab = (1.0 + (n.abs() - T_WALL / 2.0) / 0.1).clamp(0.0, 1.0).max(interp(&l.gone, l.lo, l.hi, uc));
            h = h.max(h0 * (-dn / lw).exp() * endfade * inslab);
            // a wall cut down to its lowest courses is a ragged heap of them in lime and turf (OWNER.md T2): the bank
            // runs over the stump, its top stones peeping out (stage 3: the lowest course lay bare as brown loaves)
            let over = ((T_WALL / 2.0 + 0.15 - n.abs()) / 0.15).clamp(0.0, 1.0);
            if over > 0.0 {
                let st = interp(&l.stand, l.lo, l.hi, uc);
                if st < 0.6 {
                    let cover = (st + 0.13) * (0.7 + 0.4 * fbm(x, 0.0, z, 5.0, 2, 813)) * smooth(0.6, 0.35, st);
                    stump = stump.max(cover * over * endfade);
                }
            }
        }
        if h <= 0.0 && stump <= 0.0 {
            return 0.0;
        }
        let sw = 0.5 + 0.5 * fbm(x, 0.0, z, 0.8, 3, 811);
        let hm = fbm(x, 0.0, z, 3.5, 3, 812);
        h = (h * (0.55 + 0.9 * sw) + 0.02 * hm * (h / 0.1).clamp(0.0, 1.0)).max(stump);
        // the eye's own spot stays clear bedrock
        let r = (x * x + z * z).sqrt();
        h *= ((r - 0.7) / 1.2).clamp(0.0, 1.0).powi(2);
        h.max(0.0)
    }
}

/// The turf's share over the heap at (x, z) with the heap `ah` high there (fall6.py `apron_mesh6`): more where the heap
/// is old and thin (its edges, the lee), less on the steep fresh fall at the wall foot.
pub fn turf(x: f32, z: f32, ah: f32) -> f32 {
    let t = (0.5 + 0.9 * fbm(x, 0.0, z, 0.9, 3, 823) + 0.35 * fbm(x, 0.0, z, 3.2, 3, 824)).clamp(0.0, 1.0);
    (t * (0.55 + 0.6 * (1.0 - ah / 0.15).clamp(0.0, 1.0))).clamp(0.0, 1.0) * (ah / 0.012).clamp(0.0, 1.0)
}

/// One clod layer (soil_u3.py `relief`): cells of `cell` metres, each `amp` high at most with a rounded crown, a quarter
/// settled flat; (height, crack share 0..1 along the cell borders).
pub fn clod_layer(x: f32, z: f32, cell: f32, amp: f32, seed: i32) -> (f32, f32) {
    let (f1, f2, hh) = worley(x / cell, 0.37 * seed as f32, z / cell, seed);
    let t = (0.5 * (f2 - f1) / 0.32).clamp(0.0, 1.0);
    let dome = t * t * (3.0 - 2.0 * t);
    let mut a = amp * (0.35 + 0.65 * bits(hh, 2, 1023));
    if bits(hh, 12, 1023) < 0.25 {
        a *= 0.25;
    }
    (a * dome, (1.0 - dome) * (a / amp))
}

/// The coarse clods and the unevenness a heap's vertex carries (the 11 cm clods, 18 mm; 10 mm of 25 cm unevenness),
/// lowered under turf: (height, crack share).
pub fn coarse_relief(x: f32, z: f32, turf: f32) -> (f32, f32) {
    let (h, crack) = clod_layer(x, z, 0.11, 0.018, 12);
    let h = h * (1.0 - 0.45 * turf) + 0.010 * fbm(x, 0.0, z, 4.0, 3, 21) - 0.006;
    (h, crack)
}

/// The top of what is seen at (x, z) where the heap lies: the heap's mesh with its sod and clods, or the ground mesh
/// where the heap's thin rim dips under it; elsewhere `field.ground`. What lies on the heap is set on this.
pub fn top(field: &Field, x: f32, z: f32) -> f32 {
    // exact, as the meshes are drawn (the field's 10 cm grid misses the rock's finer relief under a thin soil, and a
    // pebble set on it lay a centimetre under the soil it should lie on)
    let r = (x * x + z * z).sqrt();
    let sp = mesh_sp(r);
    if r > OUTER_M - 1.0 {
        return field.ground(x, z);
    }
    let gm = field.soiled(x, z, bedrock5(x, z, sp).h).0 - snow_dent(x, z);
    let ah = field.apron(x, z);
    if ah <= 0.0 {
        return gm;
    }
    let ga = if sp <= RES * 1.01 { gm } else { field.soiled(x, z, bedrock5(x, z, RES).h).0 - snow_dent(x, z) };
    let tf = turf(x, z, ah);
    let sod = 0.006 * fbm(x, 0.0, z, 9.0, 3, 821) + 0.003 * fbm(x, 0.0, z, 26.0, 3, 822);
    let (rel, _) = coarse_relief(x, z, tf);
    let k = (ah / 0.03).clamp(0.0, 1.0);
    gm.max(ga + ah - 0.008 + (sod + rel) * k)
}

/// The heap as a mesh at 2 cm over the ruin's box grown by PAD, in the summit's frame: each vertex marked `material`
/// with [crack share, turf share, heap height, 0]. Its rim dips under the ground mesh so the two meet without a seam.
pub fn mesh(field: &Field, apron: &Apron, material: u8, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Prototype {
    let (x0, x1, z0, z1) = RUIN;
    let (ax0, az0) = (x0 - PAD, z0 - PAD);
    let nx = ((x1 - x0 + 2.0 * PAD) / RES).round() as usize + 1;
    let nz = ((z1 - z0 + 2.0 * PAD) / RES).round() as usize + 1;
    // each row: per vertex the heap height and the vertex (point, crack, turf)
    let rows: Vec<std::sync::Mutex<Vec<(f32, Vec3f, f32, f32)>>> = (0..nz).map(|_| std::sync::Mutex::new(Vec::new())).collect();
    run(nz, &|i| {
        let z = az0 + i as f32 * RES;
        let row: Vec<(f32, Vec3f, f32, f32)> = (0..nx)
            .map(|j| {
                let x = ax0 + j as f32 * RES;
                let ah = apron.height(x, z);
                if ah <= 0.0 {
                    return (0.0, Vec3f::default(), 0.0, 0.0);
                }
                let g = field.soiled(x, z, bedrock5(x, z, RES).h).0 - snow_dent(x, z);
                let tf = turf(x, z, ah);
                let sod = 0.006 * fbm(x, 0.0, z, 9.0, 3, 821) + 0.003 * fbm(x, 0.0, z, 26.0, 3, 822);
                let (rel, crack) = coarse_relief(x, z, tf);
                let k = (ah / 0.03).clamp(0.0, 1.0);
                (ah, vec3f(x, g + ah - 0.008 + (sod + rel) * k, z), crack * k, tf)
            })
            .collect();
        if let Ok(mut r) = rows[i].lock() {
            *r = row;
        }
    });
    let grid: Vec<(f32, Vec3f, f32, f32)> = rows.into_iter().flat_map(|r| r.into_inner().unwrap_or_default()).collect();
    let mut remap = vec![u32::MAX; nx * nz];
    let mut points = Vec::new();
    let mut attrs = Vec::new();
    let mut idx = Vec::new();
    let mut vert = |k: usize, points: &mut Vec<Vec3f>, attrs: &mut Vec<VertexAttr>| -> u32 {
        if remap[k] == u32::MAX {
            remap[k] = points.len() as u32;
            let (ah, p, crack, tf) = grid[k];
            points.push(p);
            attrs.push(VertexAttr { material, params: [crack, tf, ah, 0.0] });
        }
        remap[k]
    };
    for i in 0..nz - 1 {
        for j in 0..nx - 1 {
            let (a, b, c, d) = (i * nx + j, i * nx + j + 1, (i + 1) * nx + j, (i + 1) * nx + j + 1);
            let some = [a, b, c, d].iter().any(|&k| grid[k].0 > 0.004);
            let all = [a, b, c, d].iter().all(|&k| grid[k].0 > 0.0);
            if !(some && all) {
                continue;
            }
            let (va, vb, vc, vd) = (vert(a, &mut points, &mut attrs), vert(b, &mut points, &mut attrs), vert(c, &mut points, &mut attrs), vert(d, &mut points, &mut attrs));
            idx.extend_from_slice(&[va, vc, vd, va, vd, vb]);
        }
    }
    for t in idx.chunks_mut(3) {
        let (a, b, c) = (points[t[0] as usize], points[t[1] as usize], points[t[2] as usize]);
        if Vec3f::cross(b - a, c - a).y < 0.0 {
            t.swap(1, 2);
        }
    }
    let normals = super::vertex_normals(&points, &idx);
    log!("hdri summit: the apron, {} triangles", idx.len() / 3);
    Prototype::new(points, normals, attrs, idx, 0.004)
}
