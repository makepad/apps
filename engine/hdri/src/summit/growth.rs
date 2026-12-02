//! What grows on the summit (the proof's growth6 `grow6`, grass7, shrub7; REFERENCES.md "what grows where"; his
//! 2026-11-20 decision: the HDRI's plants come from bush.rs, so every plant here is a bush.rs `Alpine` form): growth in
//! PATCHES, not single plants. A patch's centre is drawn by the growth potential (the soil and the joints, dilated about
//! 0.3 m as plants overhang their crack, times shelter and a two-scale clumping), then the patch is filled densely and
//! thins toward a lobed edge: tussock meadows, groups of heath cushions with creepers round them, mats of creepers and
//! tufts, and over the ruin's floor and along its walls green herbs and grass. Nothing grows in the snow, under the
//! walls or on a stone.
use makepad_draw::*;

use super::bedrock::Field;
use super::chapel::Chapel;
use super::noise::{fbm, smooth, Rng};
use crate::bush::{alpine, Alpine};
use crate::mesh_scene::{Instance, Prototype};

/// The plants' kinds in the order their prototypes are made: tussocks of five conditions, shoots, heath, forb, creeper;
/// each in SEEDS seeds near and one far.
const SEEDS: u32 = 3;
const KINDS: usize = 13;

fn kind_of(i: usize) -> Alpine {
    match i {
        0..=4 => Alpine::Tussock { dry: i as u8 },
        5 => Alpine::Shoots,
        6 => Alpine::Heath,
        7 => Alpine::Forb,
        8 => Alpine::Creeper,
        _ => Alpine::Sward { dense: (i - 9) as u8 },
    }
}

/// The prototypes: for each kind SEEDS near ones then one far one.
pub fn prototypes(seed: u32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Vec<Prototype> {
    let per = SEEDS as usize + 1;
    let slots: Vec<std::sync::Mutex<Option<Prototype>>> = (0..KINDS * per).map(|_| std::sync::Mutex::new(None)).collect();
    run(KINDS * per, &|i| {
        let (k, s) = (i / per, i % per);
        let p = alpine(kind_of(k), seed.wrapping_mul(31).wrapping_add(i as u32 * 7919), s < SEEDS as usize);
        if let Ok(mut slot) = slots[i].lock() {
            *slot = Some(p);
        }
    });
    slots.into_iter().map(|s| s.into_inner().ok().flatten().expect("made")).collect()
}

/// The plants over the summit as instances of `prototypes` (numbered from `first`), lifted by `lift`.
#[allow(clippy::too_many_arguments)]
pub fn grow(field: &Field, ch: &Chapel, first: u32, lift: Vec3f, seed: u32, avoid: &dyn Fn(f32, f32, f32) -> bool, stones: &[(f32, f32, f32)], out: &mut Vec<Instance>) {
    let mut r = Rng::new(seed as u64 * 6151 + 41);
    let per = SEEDS + 1;
    let proto = |r: &mut Rng, k: usize, d: f32| -> u32 { first + k as u32 * per + if d < 12.0 { r.int(0, SEEDS as i32) as u32 } else { SEEDS } };
    let ground = |x: f32, z: f32| field.ground(x, z);
    let on_stone = |x: f32, z: f32, pad: f32| stones.iter().any(|&(sx, sz, s)| (x - sx).powi(2) + (z - sz).powi(2) < (0.7 * s + pad).powi(2));
    let put = |r: &mut Rng, k: usize, x: f32, z: f32, size: Vec3f, d: f32, out: &mut Vec<Instance>| {
        let y = ground(x, z) - 0.004;
        let turn = r.range(0.0, std::f32::consts::TAU);
        let lean = r.range(0.0, 0.12);
        let inst = Instance::standing(proto(r, k, d), vec3f(x, y, z) + lift, turn, lean, r.range(0.0, 6.3), 1.0, r.next_u32()).stretched(size);
        out.push(inst);
    };
    let (x0, x1, z0, z1) = super::bedrock::RUIN;
    // the candidates: finer near the eye
    for (r0, r1, st) in [(0.7f32, 8.0f32, 0.2f32), (8.0, 16.0, 0.3), (16.0, 32.0, 0.45)] {
        let n = (2.0 * r1 / st) as i32;
        for i in 0..n {
            for j in 0..n {
                let x = -r1 + (i as f32 + r.f()) * st;
                let z = -r1 + (j as f32 + r.f()) * st;
                let d = (x * x + z * z).sqrt();
                if d < r0 || d >= r1 {
                    continue;
                }
                let inner = x > x0 + 0.75 && x < x1 - 0.75 && z > z0 + 0.75 && z < z1 - 0.75;
                let band = !inner && x > x0 - 1.4 && x < x1 + 1.4 && z > z0 - 1.4 && z < z1 + 1.4;
                let cav = field.cavity(x, z);
                let fill = field.soil(x, z);
                let base = smooth(0.003, 0.03, fill).max(0.75 * smooth(0.12, 0.3, cav));
                let shelter = 0.6 + 0.4 * smooth(0.0, 0.5, cav);
                let c1 = fbm(x, 0.0, z, 1.1, 2, 2601);
                let c2 = fbm(x, 0.0, z, 0.22, 2, 2602);
                let clump = (0.3 + 0.7 * smooth(-0.3, 0.25, c1)) * (0.4 + 0.6 * smooth(-0.35, 0.2, c2));
                let path = smooth(0.6, 0.0, (x - 0.15).abs()) * smooth(-1.5, -3.0, z) * 0.0;
                let pot = if inner {
                    0.8 * shelter * (1.0 - 0.9 * path)
                } else if band {
                    base.max(0.55) * shelter
                } else {
                    base * (0.45 + 0.55 * (cav * 1.6 + fill * 10.0).clamp(0.0, 1.0))
                } * clump;
                if super::fall::in_snow(x, z, 0.3) {
                    continue;
                }
                let cover = if inner || band { 1.8 } else { 3.2 };
                if r.f() >= pot * cover * st * st {
                    continue;
                }
                // the patch
                let kind = if inner {
                    if r.f() < 0.85 { 3 } else { 2 }
                } else if band {
                    [3, 0, 2][pick(&mut r, &[0.5, 0.3, 0.2])]
                } else {
                    [0, 1, 2][pick(&mut r, &[0.45, 0.3, 0.25])]
                };
                let mut rp = (0.5f32.ln() + 0.45 * r.normal()).exp().clamp(0.2, 1.4);
                if kind == 1 {
                    rp = (rp * 1.2).clamp(0.35, 1.2);
                }
                let area = std::f32::consts::PI * rp * rp;
                let nl = r.int(3, 6) as usize;
                let lobes: Vec<(f32, f32)> = (0..nl).map(|_| (r.range(0.0, 6.3), r.range(0.1, 0.3))).collect();
                let pts = |r: &mut Rng, n: usize| -> Vec<(f32, f32)> {
                    let mut v = Vec::new();
                    for _ in 0..n {
                        let th = r.range(0.0, std::f32::consts::TAU);
                        let rr = rp * r.f().sqrt();
                        let e = 1.0 + lobes.iter().enumerate().map(|(k, (ph, am))| am * ((k as f32 + 2.0) * th + ph).sin()).sum::<f32>();
                        if rr < rp * e && r.f() > 0.75 * (rr / (rp * e).max(1.0e-3)).powi(2) {
                            v.push((x + rr * th.sin(), z + rr * th.cos()));
                        }
                    }
                    v
                };
                let free = |px: f32, pz: f32, pad: f32| !ch.in_walls(px, pz, pad) && !super::fall::in_snow(px, pz, 0.1) && (px * px + pz * pz) > 0.2 && !on_stone(px, pz, 0.0);
                let dry_of = |px: f32, pz: f32, r: &mut Rng| -> usize { ((0.62 + 0.9 * fbm(px + 3.0, 0.0, pz - 1.0, 0.35, 3, 611) + 0.25 * r.normal()).clamp(0.0, 0.999) * 5.0) as usize };
                match kind {
                    // a tussock meadow: tussocks of very different heights side by side, shoots between
                    0 => {
                        let n = (0.9 * area / 0.12) as usize + 1;
                        for (px, pz) in pts(&mut r, n) {
                            if !free(px, pz, 0.08) || (avoid(px, pz, 0.06) && !band) {
                                continue;
                            }
                            let h = r.range(0.75, 1.45);
                            let dry = dry_of(px, pz, &mut r);
                            put(&mut r, dry, px, pz, vec3f(h.sqrt(), h, h.sqrt()), d, out);
                        }
                        for (px, pz) in pts(&mut r, (area * 60.0) as usize) {
                            if free(px, pz, 0.03) {
                                let s = r.range(0.7, 1.3);
                                put(&mut r, 5, px, pz, Vec3f::all(s), d, out);
                            }
                        }
                    }
                    // heath cushions with creepers round them
                    1 => {
                        let ns = r.int(1, 4) as usize;
                        for (px, pz) in pts(&mut r, ns * 3).into_iter().take(ns) {
                            if !free(px, pz, 0.3) || avoid(px, pz, 0.3) {
                                continue;
                            }
                            let s = (rp * r.range(0.45, 0.8)).clamp(0.18, 0.75) / 0.25;
                            let t = r.range(0.6, 1.0);
                            put(&mut r, 6, px, pz, vec3f(s, s * t, s), d, out);
                        }
                        for (px, pz) in pts(&mut r, (area / 0.2) as usize) {
                            if free(px, pz, 0.06) {
                                let s = (0.12f32.ln() + 0.4 * r.normal()).exp().clamp(0.05, 0.3) / 0.15;
                                put(&mut r, 8, px, pz, vec3f(s, 1.0, s), d, out);
                            }
                        }
                    }
                    // a mat: creepers, cushions, a few tufts
                    2 => {
                        let n = (0.8 * area / 0.05) as usize + 1;
                        for (px, pz) in pts(&mut r, n) {
                            if !free(px, pz, 0.06) {
                                continue;
                            }
                            let q = r.f();
                            if q < 0.6 {
                                let s = (0.14f32.ln() + 0.4 * r.normal()).exp().clamp(0.05, 0.35) / 0.15;
                                put(&mut r, 8, px, pz, vec3f(s, 1.0, s), d, out);
                            } else if q < 0.8 {
                                let s = r.range(0.04, 0.12) / 0.25;
                                put(&mut r, 6, px, pz, vec3f(s, s * 0.7, s), d, out);
                            } else {
                                let h = r.range(0.5, 1.0);
                                let dry = dry_of(px, pz, &mut r).min(3);
                                put(&mut r, dry, px, pz, vec3f(h.sqrt(), h, h.sqrt()), d, out);
                            }
                        }
                    }
                    // green weeds over the ruin's floor: herbs, green tufts, creepers
                    _ => {
                        let n = (0.8 * area / 0.03) as usize + 1;
                        for (px, pz) in pts(&mut r, n) {
                            if !free(px, pz, 0.06) {
                                continue;
                            }
                            let q = r.f();
                            if q < 0.55 {
                                let s = r.range(0.09, 0.28) / 0.2;
                                let t = r.range(0.7, 1.2);
                                put(&mut r, 7, px, pz, vec3f(s, s * t, s), d, out);
                            } else if q < 0.8 {
                                let h = r.range(0.4, 0.8);
                                put(&mut r, 0, px, pz, vec3f(h.sqrt(), h, h.sqrt()), d, out);
                            } else {
                                let s = (0.12f32.ln() + 0.4 * r.normal()).exp().clamp(0.05, 0.3) / 0.15;
                                put(&mut r, 8, px, pz, vec3f(s, 1.0, s), d, out);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The proof's growth layers under its patches (growth4 `grow` and growth5 `grow5`, which growth6 runs first): plants
/// one at a time where the bedrock holds soil, on a 5 cm lattice as the proof's grid, each cell kept by a chance that
/// rises with its soil, its hollow and the clumping and falls with the distance: dry tufts in lines along every joint's
/// groove, tufts and cushions in the soil pockets (greener and with herbs in the ruin), tufts along the walls' feet
/// inside and out, moss cushions in the damp joints, dwarf shrubs in the deeper pockets and against the walls, and
/// growth5's long arching tussocks, shrubs and tufts in the pockets and joints. Each proof form is a bush.rs Alpine form
/// stretched to the proof's size: a tuft (0.09-0.26 m tall) a short tussock, a cushion or a dwarf shrub the heath
/// cushion, a herb the forb.
#[allow(clippy::too_many_arguments)]
pub fn grow_layers(field: &Field, ch: &Chapel, first: u32, lift: Vec3f, seed: u32, avoid: &dyn Fn(f32, f32, f32) -> bool, stones: &[(f32, f32, f32)], out: &mut Vec<Instance>) {
    let mut r = Rng::new(seed as u64 * 7243 + 59);
    let per = SEEDS + 1;
    let proto = |r: &mut Rng, k: usize, d: f32| -> u32 { first + k as u32 * per + if d < 12.0 { r.int(0, SEEDS as i32) as u32 } else { SEEDS } };
    let on_stone = |x: f32, z: f32, pad: f32| stones.iter().any(|&(sx, sz, s)| (x - sx).powi(2) + (z - sz).powi(2) < (0.7 * s + pad).powi(2));
    let free = |x: f32, z: f32| !on_stone(x, z, 0.0) && !super::fall::in_snow(x, z, 0.05) && (x * x + z * z) > 0.36;
    let put = |r: &mut Rng, k: usize, x: f32, z: f32, size: Vec3f, out: &mut Vec<Instance>| {
        let d = (x * x + z * z).sqrt();
        let y = super::apron::top(field, x, z) - 0.004;
        let turn = r.range(0.0, std::f32::consts::TAU);
        let lean = r.range(0.0, 0.12);
        out.push(Instance::standing(proto(r, k, d), vec3f(x, y, z) + lift, turn, lean, r.range(0.0, 6.3), 1.0, r.next_u32()).stretched(size));
    };
    // a tuft (growth3 tuft3: 0.09-0.26 m x scale) as a short tussock, green or dry; a tussock (growth5: 0.22-0.5 m x
    // scale) as the tussock of its dryness; the heath cushion (0.25 m across its half, 0.22 tall) for a cushion of radius
    // `size` or a dwarf shrub of radius 0.25-0.6 x size; the forb (0.1 m across its half) for a herb
    let tuft = |r: &mut Rng, x: f32, z: f32, scale: f32, green: bool, out: &mut Vec<Instance>| {
        let h = r.range(0.09, 0.26) * scale / 0.36;
        let dry = if green { r.int(0, 2) as usize } else { (2 + r.int(0, 3)) as usize };
        put(r, dry, x, z, vec3f(h.sqrt() * 0.8, h, h.sqrt() * 0.8), out);
    };
    let tussock = |r: &mut Rng, x: f32, z: f32, scale: f32, out: &mut Vec<Instance>| {
        let h = r.range(0.22, 0.5) * scale / 0.36;
        let dry = ((0.62 + 0.9 * fbm(x + 3.0, 0.0, z - 1.0, 0.35, 3, 611) + 0.25 * r.normal()).clamp(0.0, 0.999) * 5.0) as usize;
        put(r, dry, x, z, vec3f(h.sqrt(), h, h.sqrt()), out);
    };
    let cushion = |r: &mut Rng, x: f32, z: f32, size: f32, out: &mut Vec<Instance>| {
        let s = size * r.range(0.8, 1.2) / 0.25;
        let t = r.range(0.3, 0.5);
        put(r, 6, x, z, vec3f(s, s * t, s), out);
    };
    let shrub = |r: &mut Rng, x: f32, z: f32, size: f32, out: &mut Vec<Instance>| {
        let s = r.range(0.25, 0.6) * size / 0.25;
        let t = r.range(0.55, 0.9);
        put(r, 6, x, z, vec3f(s, s * t, s), out);
    };
    let herb = |r: &mut Rng, x: f32, z: f32, size: f32, out: &mut Vec<Instance>| {
        let s = size / 0.1;
        let t = r.range(0.6, 1.0);
        put(r, 7, x, z, vec3f(s, s * t, s), out);
    };
    let (x0, x1, z0, z1) = super::bedrock::RUIN;
    let in_ruin = |x: f32, z: f32| x > x0 && x < x1 && z > z0 && z < z1;
    let jd = |x: f32, z: f32| super::bedrock::bedrock5(x, z, super::bedrock::mesh_sp((x * x + z * z).sqrt()).max(0.05)).jd;
    const RES: f32 = 0.05;
    let n = (34.0 / RES) as i32;
    let mut counts = [0usize; 7];
    for i in -n..=n {
        for j in -n..=n {
            let (x, z) = (j as f32 * RES, i as f32 * RES);
            let d = (x * x + z * z).sqrt();
            if !(0.6..34.0).contains(&d) {
                continue;
            }
            let (cav, fill) = (field.cavity(x, z), field.soil(x, z));
            if !(cav > 0.12 || fill > 0.006) {
                continue;
            }
            let joint = if cav > 0.12 { jd(x, z) } else { 1.0 };
            let jx = x + 0.02 * r.normal();
            let jz = z + 0.02 * r.normal();
            let fall = (1.4 - d / 25.0).clamp(0.2, 1.2);
            let ins = in_ruin(jx, jz);
            // growth4: tufts along the joints' grooves (within 30 m)
            if joint < 0.25 && cav > 0.15 && d < 30.0 && r.f() < 0.13 * cav.sqrt() * fall && !avoid(jx, jz, 0.05) && free(jx, jz) {
                let sc = r.range(0.6, 1.2);
                tuft(&mut r, jx, jz, sc, false, out);
                counts[0] += 1;
            }
            // growth4: the soil pockets, the ruin's floor included (within 30 m)
            if fill > 0.01 && d < 30.0 {
                let p = if ins {
                    let shelter = 0.6 + 0.4 * smooth(0.0, 0.5, cav);
                    0.40 * shelter * (fbm(x, 0.0, z, 1.6, 2, 1801) + 0.2).max(0.0)
                } else {
                    0.045 * (fill / 0.05).clamp(0.2, 1.0)
                } * fall;
                if r.f() < p && !avoid(jx, jz, 0.04) && free(jx, jz) && !ch.in_walls(jx, jz, 0.04) {
                    let q = r.f();
                    if q < if ins { 0.2 } else { 0.12 } {
                        let sz = r.range(0.03, 0.09);
                        cushion(&mut r, jx, jz, sz, out);
                        counts[3] += 1;
                    } else if ins && q < 0.45 {
                        let sz = r.range(0.03, 0.09);
                        herb(&mut r, jx, jz, sz, out);
                        counts[1] += 1;
                    } else {
                        let sc = r.range(0.5, 1.3);
                        tuft(&mut r, jx, jz, sc, ins, out);
                        counts[1] += 1;
                    }
                }
            }
            // growth4: moss cushions in the damp joints (within 18 m)
            if joint < 0.12 && cav > 0.45 && d < 18.0 && r.f() < 0.012 && !avoid(x, z, 0.05) && free(x, z) {
                let sz = r.range(0.025, 0.08);
                cushion(&mut r, x, z, sz, out);
                counts[3] += 1;
            }
            // growth5: tussocks, shrubs and tufts in the pockets and the joints (within 34 m)
            if fill > 0.006 || (joint < 0.22 && cav > 0.12) {
                let shelter = (0.25 + 1.4 * cav + 8.0 * fill).clamp(0.0, 1.4);
                let clump = (fbm(x, 0.0, z, 0.9, 2, 2201) + 0.25).max(0.0);
                let far = (1.3 - d / 30.0).clamp(0.25, 1.0);
                let p_tus = 0.05 * shelter * clump * far;
                let p_shr = if fill > 0.012 { 0.006 * shelter * clump * far } else { 0.0 };
                let p_tuf = 0.07 * shelter * clump * far;
                let u = r.f();
                if u < p_tus + p_shr + p_tuf && !avoid(jx, jz, 0.06) && free(jx, jz) && !ch.in_walls(jx, jz, 0.1) {
                    if u < p_shr {
                        let sz = r.range(0.45, 1.1);
                        shrub(&mut r, jx, jz, sz, out);
                        counts[5] += 1;
                    } else if u < p_shr + p_tus {
                        let sc = r.range(0.6, 1.3) * if ins { 0.7 } else { 1.0 };
                        tussock(&mut r, jx, jz, sc, out);
                        counts[4] += 1;
                    } else {
                        let sc = r.range(0.5, 1.2);
                        tuft(&mut r, jx, jz, sc, ins, out);
                        counts[6] += 1;
                    }
                }
            }
        }
    }
    // growth4: along the walls' feet, inside and out, where dust and water gather
    for _ in 0..9000 {
        let side = r.int(0, 4);
        let t = 0.8;
        let along_x = r.range(x0 - 0.3, x1 + 0.3);
        let along_z = r.range(z0, z1);
        let (pick_out, step) = (r.f() < 0.5, r.range(0.0, 0.5));
        let (x, z) = match side {
            0 => (along_x, if pick_out { z0 - step } else { z0 + t + step }),
            1 => (along_x, if pick_out { z1 + step } else { z1 - t - step }),
            2 => (if pick_out { x0 - step } else { x0 + t + step }, along_z),
            _ => (if pick_out { x1 + step } else { x1 - t - step }, along_z),
        };
        if ch.in_walls(x, z, 0.03) || !free(x, z) {
            continue;
        }
        let clump = (fbm(x, 0.0, z, 1.4, 2, 1811) + 0.1).max(0.0);
        if r.f() > 1.8 * clump {
            continue;
        }
        let ins = x > x0 + t && x < x1 - t && z > z0 + t && z < z1 - t;
        if ins && r.f() < 0.3 {
            let sz = r.range(0.03, 0.1);
            herb(&mut r, x, z, sz, out);
        } else {
            let sc = r.range(0.6, 1.4);
            tuft(&mut r, x, z, sc, ins, out);
        }
        counts[2] += 1;
    }
    // growth4: dwarf shrubs in the deeper soil pockets (scatter_shrubs: 34 within 26 m) and against the walls (14 tries)
    let mut placed = 0;
    for _ in 0..4000 {
        if placed >= 34 {
            break;
        }
        let (a, rr) = (r.range(0.0, std::f32::consts::TAU), 26.0 * r.f().sqrt());
        let (x, z) = (rr * a.sin(), rr * a.cos());
        if rr < 1.5 || field.soil(x, z) < 0.012 || avoid(x, z, 0.3) || !free(x, z) {
            continue;
        }
        let sz = r.range(0.5, 1.0);
        shrub(&mut r, x, z, sz, out);
        placed += 1;
    }
    for _ in 0..14 {
        let (x, z) = (r.range(x0 - 0.9, x1 + 0.9), r.range(z0 - 0.9, z1 + 0.9));
        if ch.in_walls(x, z, 0.25) || !free(x, z) {
            continue;
        }
        let sz = r.range(0.5, 0.9);
        shrub(&mut r, x, z, sz, out);
        placed += 1;
    }
    counts[5] += placed;
    // soil_u3 `blades` and `litter` (his stage-2 point 3: the soil rough, no smooth plane): a sward patch every 0.2 m
    // over the soil, the heap's (its turf share) and the floor's and pockets' (a patchy turf of their own), denser where
    // the turf and the clumping are, a few blades and litter on the bare soil
    let mut swards = 0usize;
    const SW: f32 = 0.2;
    let m = (20.0 / SW) as i32;
    for i in -m..=m {
        for j in -m..=m {
            let (x, z) = (j as f32 * SW + r.range(-0.08, 0.08), i as f32 * SW + r.range(-0.08, 0.08));
            if x * x + z * z < 0.5 {
                continue;
            }
            let ah = field.apron(x, z);
            let fill = field.soil(x, z);
            if ah < 0.004 && fill < 0.008 {
                continue;
            }
            if ch.in_standing(x, z, 0.02) || super::fall::in_snow(x, z, 0.1) || on_stone(x, z, 0.0) {
                continue;
            }
            let turf = if ah >= 0.004 {
                super::apron::turf(x, z, ah)
            } else {
                let t = (0.35 + 0.6 * fbm(x, 0.0, z, 0.9, 3, 833) + 0.3 * fbm(x, 0.0, z, 3.2, 3, 834)).clamp(0.0, 1.0);
                t * (1.0 - super::fall::path_k(x, z)) * (fill / 0.03).clamp(0.3, 1.0)
            };
            let clump = (0.55 + 0.9 * fbm(x, 0.0, z, 2.2, 3, 401)).clamp(0.0, 1.6);
            let v = turf.powf(1.3) * clump;
            let dense = if v < 0.05 { 0 } else if v < 0.2 { 1 } else if v < 0.5 { 2 } else { 3 };
            let s = r.range(0.85, 1.2);
            put(&mut r, 9 + dense, x, z, Vec3f::all(s), out);
            swards += 1;
        }
    }
    log!("hdri summit: {} sward patches", swards);
    // fall6 `build_fall` (growth6 g7): tufts and green herbs over the heap, thicker where it is turfed and sheltered
    // and where it is thin (60 tries a square metre over the ruin's box)
    let (bx0, bx1, bz0, bz1) = (x0 - super::apron::PAD, x1 + super::apron::PAD, z0 - super::apron::PAD, z1 + super::apron::PAD);
    let tries = (60.0 * (bx1 - bx0) * (bz1 - bz0)) as usize;
    let mut heap_plants = 0usize;
    for _ in 0..tries {
        let (x, z) = (r.range(bx0, bx1), r.range(bz0, bz1));
        let ah = field.apron(x, z);
        if ah < 0.01 || (ch.in_standing(x, z, 0.05) && ah < 0.03) || x * x + z * z < 0.64 || !free(x, z) {
            continue;
        }
        let cav = field.cavity(x, z);
        let (d, ins) = super::fall::wall_dist(x, z);
        let sh = (((0.45 + 0.55 * (-d / 0.9).exp()) * if ins { 1.0 } else { 0.6 } + 0.5 * (cav * 1.5).min(1.0)).min(1.0)) * (1.0 - 0.85 * super::fall::path_k(x, z));
        let tf = super::apron::turf(x, z, ah);
        let clump = (fbm(x, 0.0, z, 1.6, 2, 1801) + 0.35 * fbm(x, 0.0, z, 5.0, 2, 1802)).max(0.0);
        if r.f() > (0.9 * sh * clump + 0.25 * tf * sh) * (1.0 - (ah / 0.6).min(1.0)) {
            continue;
        }
        if r.f() < 0.4 {
            let sz = r.range(0.04, 0.1);
            herb(&mut r, x, z, sz, out);
        } else {
            let sc = r.range(0.5, 1.1);
            tuft(&mut r, x, z, sc, ins, out);
        }
        heap_plants += 1;
    }
    log!("hdri summit: {} tufts and herbs on the heap", heap_plants);
    log!(
        "hdri summit: growth layers: {} joint tufts, {} soil tufts and herbs, {} wall-foot plants, {} cushions, {} tussocks, {} shrubs, {} more tufts",
        counts[0], counts[1], counts[2], counts[3], counts[4], counts[5], counts[6]
    );
}

fn pick(r: &mut Rng, p: &[f32]) -> usize {
    let mut u = r.f();
    for (i, w) in p.iter().enumerate() {
        if u < *w {
            return i;
        }
        u -= w;
    }
    p.len() - 1
}
