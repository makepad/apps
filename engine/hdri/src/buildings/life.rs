//! What stands on the streets, as the 11th floor and the roof see it at 30-150 m (the street trials' reader's numbers,
//! rewritten): cars parked and moving at 45-70 a kilometre, each a body and a cabin in its paint with dark glass;
//! lamp posts every 18.5 m with an arm over the road, a procedural LED cobra head on NYC DOT's
//! 9.1 m pole; people on two to four paths along each pavement, now and then a group. All of it parts of the cells
//! (`Role::Car`, `Person`, `Lamp`), grouped along each segment every CHUNK_M, so a ray tests only what stands where it
//! passes. Nothing is allocated per texel. The street trees every 10-14 m in their pits are listed (`Tree`), not parts:
//! the mesh carrier's plane and lime (bush.rs `street_tree`), drawn by the mesh pass (`Buildings::with_trees`).
use makepad_draw::*;

use super::facade::span;
use super::lots::{bound, hk, pick, City, Part, Role, Use, Yard};
use super::street::{lamp_ok, lamp_rows, seg_hash, toward_far_high, tree_at, trees, LAMP_H, ZEBRA_M};
use super::trace::Hit;
use crate::bush::StreetTree;
use crate::noise::hash3_u32;
use crate::patterns::h01;
use crate::tri_bvh::{TriMaterial, TriMesh};

/// What stands on a segment is grouped along it every SPAN_M and, inside that, every CHUNK_M (m).
const SPAN_M: f32 = 30.0;
const CHUNK_M: f32 = 10.0;

fn v3(r: f32, g: f32, b: f32) -> Vec3f {
    vec3f(r, g, b)
}

/// The cars, trees, lamp posts and people on the two streets of cell (i, j) (along x south of its block, along z east
/// of it), and the cars in its block's car parks (its yards from `yards` on): each street's segment and the car parks a
/// group of groups, its index in `City::parts` (u32::MAX: none).
pub fn place(city: &mut City, i: usize, j: usize, yards: usize) -> [u32; 3] {
    let mut out = [u32::MAX; 3];
    let (w, p) = (city.street, city.profile);
    let mut items: Vec<(f32, Part)> = Vec::new();
    // (a kit reaching past REACH_M, round a roof over a low district (`NearCity::reach`): past REACH_M its streets keep
    // their lamps and the traffic, whose lights show from there, but no parked cars, people or street trees, each under
    // a texel from a storey up and millions of boxes over that ground)
    let far = city.reach > super::REACH_M && {
        let (mx, mz) = (0.5 * (city.xl[i] + city.xl[i + 1]), 0.5 * (city.zl[j] + city.zl[j + 1]));
        mx * mx + mz * mz > super::REACH_M * super::REACH_M
    };
    for (m, along_x) in [true, false].into_iter().enumerate() {
        let (a0, s0, len) = if along_x { (city.zl[j + 1] - w, city.xl[i], city.xl[i + 1] - w - city.xl[i]) } else { (city.xl[i + 1] - w, city.zl[j], city.zl[j + 1] - w - city.zl[j]) };
        if !lamp_ok(city, s0 + 0.5 * len, a0 + 0.5 * w, !along_x, true) {
            continue;
        }
        let gh = seg_hash(city, i, j, along_x);
        items.clear();
        // a box from its range across (a) and along (s) the street and its heights
        let put = |a: (f32, f32), s: (f32, f32), y: (f32, f32), role: Role, var: u32| -> (f32, Part) {
            let (lo, hi) = if along_x { (vec3f(s0 + s.0, y.0, a0 + a.0), vec3f(s0 + s.1, y.1, a0 + a.1)) } else { (vec3f(a0 + a.0, y.0, s0 + s.0), vec3f(a0 + a.1, y.1, s0 + s.1)) };
            (0.5 * (s.0 + s.1), Part { lo, hi, style: 0, parapet: 0.0, role, var, shell: 0, party: 0 })
        };
        // street trees in each tree strip and on a wide median, a side's of one species: a crown reaching 1.15 R out
        for side in (0..3u32).filter(|_| !far) {
            let h = if side < 2 { hash3_u32(gh as i32, (side == 0) as i32, 5, 0x51) } else { hash3_u32(gh as i32, 2, 5, 0x51) };
            let Some((first, step, n)) = trees(&p, h, len, side == 2) else { continue };
            let ac = match side {
                0 => p.kerb - 0.5 * p.strip,
                1 => w - p.kerb + 0.5 * p.strip,
                _ => 0.5 * w,
            };
            let size = 0.75 + 0.5 * hk(h, 9);
            let kind = if hk(h, 12) < 0.55 { StreetTree::Plane } else { StreetTree::Lime };
            for k in 0..=n {
                let Some(st) = tree_at(h, k, first, step) else { continue };
                let ht = hash3_u32(h as i32, k, 84, 0x7a3);
                // (pruned clear of the facades: the crown 0.5 m short of the building line)
                let r = ((2.0 + 1.6 * hk(ht, 1)) * size).min(if side < 2 { (p.kerb - 0.5 * p.strip - 0.5) / 1.15 } else { 1.0e3 });
                let top = 2.4 + 0.45 * r + 1.9 * r;
                let foot = if along_x { vec3f(s0 + st, 0.0, a0 + ac) } else { vec3f(a0 + ac, 0.0, s0 + st) };
                city.trees.push(Tree { foot, r, top, seed: ht, kind });
            }
        }
        // lamp posts every 18.5 m in each row, their arms over the road, and each row's at its corner (`lamp_light`)
        let line = if along_x { j + 1 } else { i + 1 };
        for (r, (pole, head, phase)) in lamp_rows(city, line, !along_x).into_iter().enumerate() {
            let (pa, ha) = (pole - a0, head - a0);
            let m0 = ((s0 - phase) / super::street::LAMP_STEP).ceil() as i32;
            let m1 = ((s0 + len - phase) / super::street::LAMP_STEP).floor() as i32;
            for k in m0..=m1 + 1 {
                let s = if k > m1 { s0 + if r > 0 { len - 0.5 } else { 0.5 } } else { phase + k as f32 * super::street::LAMP_STEP };
                if k <= m1 && !lamp_ok(city, s, a0 + 0.5 * w, !along_x, false) {
                    continue;
                }
                // (the model's light where the row's luminaire is: its pole LAMP_ARM_M back from it, toward the pavement)
                let sign = if ha > pa { 1.0 } else { -1.0 };
                let foot = ha - sign * LAMP_ARM_M;
                let (b0, b1) = (foot - sign * LAMP_BACK_M, foot + sign * LAMP_REACH_M);
                let var = (ha > pa) as u32 | ((k > m1) as u32) << 1;
                items.push(put((b0.min(b1), b0.max(b1)), (s - s0 - LAMP_SIDE_M, s - s0 + LAMP_SIDE_M), (0.0, LAMP_TOP_M), Role::Lamp, var));
            }
        }
        // cars: a car's hash, its front (toward s rising or not) and whether it moves, then its size from its kind
        let car = |hc: u32, a: f32, front: bool, moving: bool| -> (f32, (f32, f32), (f32, f32), u32) {
            let var = (hc & !3) | front as u32 | (moving as u32) << 1;
            let (l, wd, ht) = car_size(var);
            (l, (a - 0.5 * wd, a + 0.5 * wd), (0.0, ht), var)
        };
        let far_high = toward_far_high(along_x);
        if p.park > 0.0 && !far {
            for low in [true, false] {
                let h = hash3_u32(gh as i32, low as i32, 11, 0x9a);
                let occ = 0.4 + 0.45 * hk(h, 1);
                let ac = if low { p.kerb + p.bike + 0.5 * p.park - 0.1 } else { w - p.kerb - p.bike - 0.5 * p.park + 0.1 };
                let clear = p.stop() + 3.0;
                let (mut s, mut k) = (clear + 2.0 * hk(h, 2), 0);
                while s < len - clear {
                    let hc = hash3_u32(h as i32, k, 12, 0x9b);
                    k += 1;
                    let (l, a, y, var) = car(hc, ac, low != far_high, false);
                    if s + l > len - clear {
                        break;
                    }
                    if hk(hc, 5) < occ {
                        items.push(put(a, (s, s + l), y, Role::Car, var));
                        s += l + 0.9 + 1.6 * hk(hc, 6);
                    } else {
                        s += 5.5;
                    }
                }
            }
        }
        for k in 0..p.lanes {
            let ac = p.lane(k, w);
            let h = hash3_u32(gh as i32, k as i32, 13, 0x9c);
            let up = if p.lanes == 1 { hk(gh, 31) < 0.5 } else { (ac > 0.5 * w) == far_high };
            // (s measured from the end the lane drives toward, back along it)
            let at = |b: f32, l: f32| if up { (len - b - l, len - b) } else { (b, b + l) };
            let (stop, clear) = (p.stop() + 0.5, p.zebra + ZEBRA_M + 0.5);
            let mut b = clear;
            let mut n = 0;
            // a queue at a red light: the junction's hash as the street draws its stop line
            let jh = hash3_u32(gh as i32, up as i32, 9, city.seed);
            if hk(jh, 1) < 0.6 && hk(h, 1) < 0.4 {
                b = stop;
                for q in 0..1 + (hk(h, 2) * 3.5) as i32 {
                    let hc = hash3_u32(h as i32, q, 14, 0x9d);
                    let (l, a, y, var) = car(hc, ac + 0.3 * (hk(hc, 7) - 0.5), up, true);
                    if b + l > len - clear {
                        break;
                    }
                    let (s0, s1) = at(b, l);
                    items.push(put(a, (s0, s1), y, Role::Car, var));
                    b += l + 1.5 + 1.2 * hk(hc, 8);
                }
            }
            // and the rest at 45-70 a kilometre, never nearer than 9 m behind the one ahead
            let mean = 1000.0 * p.lanes as f32 / (45.0 + 25.0 * hk(h, 3));
            loop {
                let hc = hash3_u32(h as i32, n, 15, 0x9e);
                n += 1;
                b += if n == 1 && b == clear { mean * hk(hc, 9) } else { 9.0 + (mean - 13.0).max(1.0) * -(1.0 - hk(hc, 9)).max(1.0e-4).ln() };
                let (l, a, y, var) = car(hc, ac + 0.3 * (hk(hc, 7) - 0.5), up, true);
                if b + l > len - clear {
                    break;
                }
                let (s0, s1) = at(b, l);
                items.push(put(a, (s0, s1), y, Role::Car, var));
                b += l;
            }
        }
        // people on two to four paths along each pavement, now and then a group standing
        for low in [true, false].into_iter().filter(|_| !far) {
            let h = hash3_u32(gh as i32, low as i32, 16, 0x9f);
            let (b0, b1) = (0.45, p.walk - 0.35);
            if b1 - b0 < 0.5 {
                continue;
            }
            let paths = 2 + (hk(h, 1) * 2.99) as i32;
            let count = (city.people * (0.5 + hk(h, 2)) * p.walk * len) as i32;
            for k in 0..count {
                let hp = hash3_u32(h as i32, k, 17, 0xa0);
                let s = 1.5 + hk(hp, 1) * (len - 3.0);
                let lane = (hk(hp, 2) * paths as f32) as i32;
                let d = b0 + (b1 - b0) * (lane as f32 + 0.5 + 0.4 * (hk(hp, 3) - 0.5)) / paths as f32;
                let a = if low { d } else { w - d };
                let group = if hk(hp, 4) < 0.12 { 2 + (hk(hp, 5) * 2.99) as i32 } else { 1 };
                for g in 0..group {
                    let hg = hash3_u32(hp as i32, g, 18, 0xa1);
                    let (da, ds) = if group > 1 {
                        let t = std::f32::consts::TAU * (g as f32 + 0.3 * hk(hg, 1)) / group as f32;
                        (0.55 * t.cos(), 0.55 * t.sin())
                    } else {
                        (0.0, 0.0)
                    };
                    let ht = 1.55 + 0.35 * hk(hg, 2);
                    let (aw, sw) = if group > 1 { (0.4, 0.4) } else { (0.46, 0.28) };
                    items.push(put((a + da - 0.5 * aw, a + da + 0.5 * aw), (s + ds - 0.5 * sw, s + ds + 0.5 * sw), (0.0, ht), Role::Person, hg));
                }
            }
        }
        out[m] = group(city, &mut items);
    }
    // cars in the bays of the cell's car parks (street.rs `yard`: bays 2.5 m wide in bands 5 m deep either side of
    // each aisle), nose in, some bays empty
    items.clear();
    let ys: Vec<Yard> = city.yards[yards..].iter().filter(|y| y.kind == Use::Parking && !far).copied().collect();
    // (each car park its own groups, 3 km apart)
    for (yi, y) in ys.into_iter().enumerate() {
        let (w, d) = (y.hi.0 - y.lo.0, y.hi.1 - y.lo.1);
        let along_x = w >= d;
        let (wa, ws) = if along_x { (d, w) } else { (w, d) };
        let occ = 0.35 + 0.55 * hk(y.seed, 40);
        for m in 0..((wa - 2.0) / 16.5).ceil() as i32 {
            for (band, nose_in) in [(1.0f32, false), (12.5, true)] {
                let b0 = 16.5 * m as f32 + band;
                for k in 0..((ws - 2.0) / 2.5).floor() as i32 {
                    let hc = hash3_u32(y.seed as i32, m * 4 + (band > 5.0) as i32, k, 0xa2);
                    if hk(hc, 5) >= occ {
                        continue;
                    }
                    let var = (hc & !3) | (nose_in as u32);
                    let (l, wd, ht) = car_size(var);
                    let (a0, a1) = if nose_in { (b0 + 4.7 - l, b0 + 4.7) } else { (b0 + 0.3, b0 + 0.3 + l) };
                    if a1 > wa - 1.0 {
                        continue;
                    }
                    let sc = 1.0 + 2.5 * k as f32 + 1.25 + 0.2 * (hk(hc, 6) - 0.5);
                    let (s0, s1) = (sc - 0.5 * wd, sc + 0.5 * wd);
                    let (lo, hi) = if along_x { (vec3f(y.lo.0 + s0, 0.0, y.lo.1 + a0), vec3f(y.lo.0 + s1, ht, y.lo.1 + a1)) } else { (vec3f(y.lo.0 + a0, 0.0, y.lo.1 + s0), vec3f(y.lo.0 + a1, ht, y.lo.1 + s1)) };
                    items.push((sc + 3000.0 * yi as f32, Part { lo, hi, style: 0, parapet: 0.0, role: Role::Car, var, shell: 0, party: 0 }));
                }
            }
        }
    }
    out[2] = group(city, &mut items);
    out
}

/// Pushes `items` (by their place along) as groups of groups: every SPAN_M along a group, in it every CHUNK_M a group
/// of what stands low (cars, people) and one of what stands tall (trees, lamp posts), so a ray coming down on the
/// street meets few boxes; the whole's index (u32::MAX for none).
fn group(city: &mut City, items: &mut [(f32, Part)]) -> u32 {
    if items.is_empty() {
        return u32::MAX;
    }
    // (an insertion sort, stable: a segment's items, in far less code than the library's)
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && items[j - 1].0.total_cmp(&items[j].0).is_gt() {
            items.swap(j - 1, j);
            j -= 1;
        }
    }
    // (a group's box and count once its parts are in)
    fn close(city: &mut City, g: usize) {
        let (lo, hi) = bound(&city.parts[g + 1..]);
        city.parts[g] = Part { lo, hi, style: 0, parapet: 0.0, role: Role::Group, var: (city.parts.len() - g - 1) as u32, shell: 0, party: 0 };
    }
    let g0 = city.parts.len();
    city.parts.push(items[0].1);
    let mut k = 0;
    while k < items.len() {
        let span = (items[k].0 / SPAN_M).floor();
        let g1 = city.parts.len();
        city.parts.push(items[k].1);
        while k < items.len() && (items[k].0 / SPAN_M).floor() == span {
            let c = (items[k].0 / CHUNK_M).floor();
            let mut end = k;
            while end < items.len() && (items[end].0 / CHUNK_M).floor() == c {
                end += 1;
            }
            for tall in [false, true] {
                let start = city.parts.len();
                city.parts.push(items[k].1);
                city.parts.extend(items[k..end].iter().filter(|x| matches!(x.1.role, Role::Tree | Role::Lamp) == tall).map(|x| x.1));
                if city.parts.len() == start + 1 {
                    city.parts.pop();
                } else {
                    close(city, start);
                }
            }
            k = end;
        }
        close(city, g1);
    }
    close(city, g0);
    g0 as u32
}

/// A car's length, width and height from its hash: a saloon or hatchback, an SUV or people carrier, a van.
fn car_size(var: u32) -> (f32, f32, f32) {
    let (k, u) = (h01(var, 1), h01(var, 2));
    if k < 0.72 {
        (4.0 + 0.8 * u, 1.78, 1.42 + 0.06 * u)
    } else if k < 0.93 {
        (4.4 + 0.5 * u, 1.86, 1.68 + 0.1 * u)
    } else {
        (4.8 + 0.8 * u, 1.95, 2.0 + 0.4 * u)
    }
}

/// A car's shape in its part's box: along x or z, its front's sign along that axis, its body's top, its cabin's
/// extent along it (world) and how far the cabin stands in from the body's sides; a van is one box.
pub struct CarShape {
    pub along_x: bool,
    pub front: f32,
    pub body_top: f32,
    pub cab: (f32, f32),
    pub inset: f32,
    pub van: bool,
}

pub fn car_shape(q: &Part) -> CarShape {
    let along_x = q.hi.x - q.lo.x > q.hi.z - q.lo.z;
    let (lo, hi) = if along_x { (q.lo.x, q.hi.x) } else { (q.lo.z, q.hi.z) };
    let l = hi - lo;
    let front = if q.var & 1 == 1 { 1.0 } else { -1.0 };
    let k = h01(q.var, 1);
    let van = k >= 0.93;
    // (the cabin from 22 % of the length behind the front's end to 72 % of it; an SUV's longer, a van's all of it)
    let (c0, c1) = if van { (0.0, 1.0) } else if k < 0.72 { (0.28, 0.75) } else { (0.24, 0.8) };
    let body_top = if van { q.hi.y } else { q.lo.y + if k < 0.72 { 0.92 } else { 1.05 } };
    // (fractions measured from the front)
    let at = |f: f32| if front > 0.0 { hi - f * l } else { lo + f * l };
    let (a, b) = (at(c0), at(c1));
    CarShape { along_x, front, body_top, cab: (a.min(b), a.max(b)), inset: 0.09, van }
}

/// A street tree in its pit (`City::trees`): its foot on the pavement (the kit's frame), its crown's radius (the
/// crown reaching 1.15 of it out, as the kit's old crowns did) and its height, its seed and its species.
#[derive(Clone, Copy, Debug)]
pub struct Tree {
    pub foot: Vec3f,
    pub r: f32,
    pub top: f32,
    pub seed: u32,
    pub kind: StreetTree,
}

/// The procedural street lamp's geometry (an LED cobra head on a straight pole) scaled to
/// LAMP_H: its light's middle LAMP_ARM_M out from the pole (its 0.279 of the height: NYC DOT's 2.4 m arm, 2.54 m), and
/// round its pole the box it fills: LAMP_BACK_M behind it, LAMP_REACH_M out, LAMP_SIDE_M either side, LAMP_TOP_M up.
const LAMP_ARM_M: f32 = 0.2786 * LAMP_H;
const LAMP_BACK_M: f32 = 0.13;
const LAMP_REACH_M: f32 = 2.8;
const LAMP_SIDE_M: f32 = 0.19;
const LAMP_TOP_M: f32 = 9.3;

/// What the street's sky is cut by at the ground's (x, z) under what stands on it (1: all of it open): a car's
/// footprint and a fringe round it (the trees' is the mesh carrier's ground sky, `Buildings::ground`).
pub fn sky_seen(city: &City, x: f32, z: f32) -> f32 {
    let (Some(i), Some(j)) = (city.cell_x(x), city.cell_z(z)) else { return 1.0 };
    let c = city.cells[j * city.columns() + i];
    let mut open = 1.0f32;
    let inside = |q: &Part, g: f32| x >= q.lo.x - g && x <= q.hi.x + g && z >= q.lo.z - g && z <= q.hi.z + g;
    for g in c.life {
        if g == u32::MAX || !inside(&city.parts[g as usize], 1.0) {
            continue;
        }
        let end = g as usize + 1 + city.parts[g as usize].var as usize;
        let mut k = g as usize + 1;
        while k < end {
            let span = &city.parts[k];
            let span_end = k + 1 + span.var as usize;
            if !inside(span, 1.0) {
                k = span_end;
                continue;
            }
            k += 1;
            while k < span_end {
                let chunk = &city.parts[k];
                let n = chunk.var as usize;
                if inside(chunk, 1.0) {
                    for q in &city.parts[k + 1..k + 1 + n] {
                        match q.role {
                            Role::Car if inside(q, 1.0) => {
                                let (dx, dz) = ((q.lo.x - x).max(x - q.hi.x).max(0.0), (q.lo.z - z).max(z - q.hi.z).max(0.0));
                                let d = (dx * dx + dz * dz).sqrt();
                                open *= 1.0 - 0.45 * (-d / 0.35).exp();
                            }
                            _ => {}
                        }
                    }
                }
                k += 1 + n;
            }
        }
    }
    open
}

/// What a texel of a car, a lamp post or a person is: its albedo, how much its surface mirrors at a square look
/// (Fresnel's f0), how much of the sky round it it sees, and what it gives off (a moving car's lamps at night).
pub struct LifeLook {
    pub albedo: Vec3f,
    pub f0: f32,
    pub open: f32,
    pub emit: Vec3f,
}

const PAINTS: [(f32, Vec3f); 8] = [
    (0.24, Vec3f { x: 0.72, y: 0.72, z: 0.7 }),
    (0.2, Vec3f { x: 0.025, y: 0.025, z: 0.028 }),
    (0.18, Vec3f { x: 0.2, y: 0.21, z: 0.22 }),
    (0.15, Vec3f { x: 0.46, y: 0.47, z: 0.48 }),
    (0.08, Vec3f { x: 0.05, y: 0.1, z: 0.26 }),
    (0.08, Vec3f { x: 0.42, y: 0.04, z: 0.03 }),
    (0.04, Vec3f { x: 0.45, y: 0.38, z: 0.26 }),
    (0.03, Vec3f { x: 0.08, y: 0.18, z: 0.1 }),
];

fn paint(var: u32) -> Vec3f {
    let mut u = h01(var, 11);
    if h01(var, 1) >= 0.93 {
        // (a van white or silver)
        return PAINTS[if u < 0.7 { 0 } else { 3 }].1;
    }
    for (w, c) in PAINTS {
        if u < w {
            return c;
        }
        u -= w;
    }
    PAINTS[0].1
}

/// The look of what stands on the street where `h` met it, seen `foot` wide; `night` how far the evening has come.
pub fn look(q: &Part, h: &Hit, foot: f32, night: f32) -> LifeLook {
    let p = h.p;
    let mut out = LifeLook { albedo: v3(0.2, 0.2, 0.2), f0: 0.0, open: 1.0, emit: Vec3f::default() };
    match q.role {
        Role::Car => {
            let cs = car_shape(q);
            let c = paint(q.var);
            let along = if cs.along_x { p.x } else { p.z };
            let (lo, hi) = if cs.along_x { (q.lo.x, q.hi.x) } else { (q.lo.z, q.hi.z) };
            let (side_lo, side_hi) = if cs.along_x { (q.lo.z, q.hi.z) } else { (q.lo.x, q.hi.x) };
            let across = if cs.along_x { p.z } else { p.x };
            let long_n = if cs.along_x { h.n.x } else { h.n.z };
            out.f0 = 0.05;
            // (a van's glass only round its cab at the front)
            let cab = if cs.van { let f = if cs.front > 0.0 { hi - along } else { along - lo }; f < 1.4 && p.y > q.hi.y - 1.0 } else { false };
            if h.var == 2 || cab && h.n.y < 0.5 {
                // the cabin: its roof in the paint (black on a few), its sides glass between the pillars
                if h.n.y > 0.5 {
                    out.albedo = if h01(q.var, 12) < 0.08 { v3(0.03, 0.03, 0.03) } else { c };
                } else {
                    let (c0, c1) = cs.cab;
                    let pillar = if long_n.abs() > 0.5 { span(across, side_lo + cs.inset, side_lo + cs.inset + 0.1, foot) + span(across, side_hi - cs.inset - 0.1, side_hi - cs.inset, foot) } else { span(along, c0, c0 + 0.12, foot) + span(along, c1 - 0.12, c1, foot) + span(along, 0.5 * (c0 + c1) - 0.05, 0.5 * (c0 + c1) + 0.05, foot) };
                    let pillar = pillar.min(1.0);
                    out.albedo = c * pillar + v3(0.015, 0.017, 0.02) * (1.0 - pillar);
                    out.f0 = 0.05 + 0.03 * (1.0 - pillar);
                }
            } else if h.n.y > 0.5 {
                out.albedo = c;
            } else {
                // the body's sides: the paint over a dark sill and the wheels; its ends a grille and lamps
                let y = p.y - q.lo.y;
                let low = span(y, 0.0, 0.32, foot);
                if long_n.abs() > 0.5 {
                    let lamp = (span(across, side_lo + 0.12, side_lo + 0.42, foot) + span(across, side_hi - 0.42, side_hi - 0.12, foot)) * span(y, 0.6, 0.78, foot);
                    out.albedo = c * (1.0 - low) + v3(0.03, 0.03, 0.03) * low;
                    let front = long_n * cs.front > 0.0;
                    out.albedo = out.albedo * (1.0 - lamp) + if front { v3(0.5, 0.5, 0.5) } else { v3(0.35, 0.04, 0.03) } * lamp;
                    if q.var & 2 != 0 && night > 0.0 {
                        // (seen from above and aside: a headlamp's lens about 2000 cd/m2, a tail lamp's 400, scene units)
                        out.emit = if front { v3(0.32, 0.3, 0.26) } else { v3(0.06, 0.0008, 0.0003) } * (lamp * night);
                    }
                } else {
                    let l = hi - lo;
                    let wheel = |f: f32| span(along, lo + f * l - 0.33, lo + f * l + 0.33, foot) * span(y, 0.0, 0.62, foot);
                    let tyres = (wheel(0.18) + wheel(0.82)).min(1.0);
                    out.albedo = c * (1.0 - low.max(tyres)) + v3(0.03, 0.03, 0.03) * low.max(tyres);
                }
            }
        }
        Role::Person => {
            // a head over the clothes (a shirt or coat, trousers or a skirt under it), seen from above as hair and
            // shoulders
            let y = p.y - q.lo.y;
            let top = q.hi.y - q.lo.y;
            let cloth = pick(q.var, 1, &[[0.62, 0.6, 0.56], [0.03, 0.03, 0.035], [0.2, 0.2, 0.21], [0.35, 0.08, 0.07], [0.08, 0.12, 0.25], [0.4, 0.33, 0.22], [0.14, 0.2, 0.12]]);
            let legs = pick(q.var, 2, &[[0.04, 0.05, 0.09], [0.03, 0.03, 0.03], [0.22, 0.2, 0.17], [0.12, 0.12, 0.13]]);
            let hair = pick(q.var, 3, &[[0.03, 0.022, 0.018], [0.09, 0.06, 0.04], [0.3, 0.24, 0.15]]);
            out.albedo = if h.n.y > 0.5 {
                let (cx, cz) = (0.5 * (q.lo.x + q.hi.x), 0.5 * (q.lo.z + q.hi.z));
                let head = span(p.x - cx, -0.1, 0.1, foot) * span(p.z - cz, -0.1, 0.1, foot);
                hair * head + cloth * (1.0 - head)
            } else {
                let (k_legs, k_head) = (span(y, 0.0, 0.82, foot), span(y, top - 0.24, top, foot));
                legs * k_legs + v3(0.25, 0.17, 0.13) * k_head + cloth * (1.0 - k_legs - k_head).max(0.0)
            };
        }
        Role::Lamp => {
            // the pole painted (a city's grey or dark green), the head's casing grey aluminium, its lens glass (lit at
            // night: `lamp_lens`)
            out.albedo = match h.var {
                LAMP_LENS => v3(0.3, 0.3, 0.3),
                LAMP_HOUSING => v3(0.28, 0.28, 0.29),
                _ if h01(hash3_u32(q.lo.x as i32, q.lo.z as i32, 5, 1), 1) < 0.5 => v3(0.17, 0.17, 0.17),
                _ => v3(0.05, 0.07, 0.06),
            };
            out.f0 = 0.04;
        }
        _ => {
            out.albedo = v3(0.17, 0.17, 0.17);
            out.f0 = 0.04;
        }
    }
    out
}

/// Where a ray meets a car (`car_shape`'s body and cabin): the distance, the normal, what it met (1 body, 2 cabin).
pub fn hit_car(q: &Part, hit_box: impl Fn(Vec3f, Vec3f) -> Option<(f32, Vec3f)>) -> Option<(f32, Vec3f, u8)> {
    let cs = car_shape(q);
    let body = hit_box(vec3f(q.lo.x, q.lo.y + 0.15, q.lo.z), vec3f(q.hi.x, cs.body_top, q.hi.z)).map(|(t, n)| (t, n, 1u8));
    if cs.van {
        return body;
    }
    let (lo, hi) = if cs.along_x { (vec3f(cs.cab.0, cs.body_top, q.lo.z + cs.inset), vec3f(cs.cab.1, q.hi.y, q.hi.z - cs.inset)) } else { (vec3f(q.lo.x + cs.inset, cs.body_top, cs.cab.0), vec3f(q.hi.x - cs.inset, q.hi.y, cs.cab.1)) };
    let cab = hit_box(lo, hi).map(|(t, n)| (t, n, 2u8));
    match (body, cab) {
        (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
        (a, b) => a.or(b),
    }
}

/// What a lamp's hit met (`Hit::var`): its pole and arm, the head's casing, its lens.
pub const LAMP_POLE: u8 = 1;
pub const LAMP_HOUSING: u8 = 2;
pub const LAMP_LENS: u8 = 3;

/// A lamp post's arm (the kit's frame, unit, level) and its pole's foot.
fn lamp_frame(q: &Part) -> (Vec3f, Vec3f) {
    let ax = q.hi.x - q.lo.x > q.hi.z - q.lo.z;
    let sign = if q.var & 1 == 1 { 1.0 } else { -1.0 };
    let (lo, hi) = if ax { (q.lo.x, q.hi.x) } else { (q.lo.z, q.hi.z) };
    let foot = if sign > 0.0 { lo + LAMP_BACK_M } else { hi - LAMP_BACK_M };
    let s = if ax { 0.5 * (q.lo.z + q.hi.z) } else { 0.5 * (q.lo.x + q.hi.x) };
    if ax {
        (vec3f(sign, 0.0, 0.0), vec3f(foot, 0.0, s))
    } else {
        (vec3f(0.0, 0.0, sign), vec3f(s, 0.0, foot))
    }
}

/// Procedural cobra-head street lamp mesh in normalised units (pole foot at origin, y up to 1.0, arm out along +z to
/// 0.2786): returns the mesh and its downward-facing lens area (normalised units squared).
fn street_lamp_mesh() -> &'static (TriMesh, f32) {
    #[derive(Default)]
    struct LampBuf {
        pos: Vec<Vec3f>,
        norm: Vec<Vec3f>,
        idx: Vec<u32>,
        mat: Vec<TriMaterial>,
    }
    impl LampBuf {
        fn quad(&mut self, a: Vec3f, b: Vec3f, c: Vec3f, d: Vec3f, n: Vec3f, m: TriMaterial) {
            let base = self.pos.len() as u32;
            self.pos.extend_from_slice(&[a, b, c, d]);
            self.norm.extend_from_slice(&[n, n, n, n]);
            self.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            self.mat.extend_from_slice(&[m, m]);
        }

        fn tube(&mut self, p0: Vec3f, r0: f32, p1: Vec3f, r1: f32, sides: usize, m: TriMaterial) {
            let axis = (p1 - p0).normalize();
            let ref_v = if axis.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
            let u = Vec3f::cross(axis, ref_v).normalize();
            let v = Vec3f::cross(axis, u).normalize();
            let base = self.pos.len() as u32;
            for i in 0..sides {
                let ang = (i as f32) * std::f32::consts::TAU / sides as f32;
                let (ca, sa) = (ang.cos(), ang.sin());
                let radial = u * ca + v * sa;
                self.pos.push(p0 + radial * r0);
                self.norm.push(radial);
                self.pos.push(p1 + radial * r1);
                self.norm.push(radial);
            }
            for i in 0..sides {
                let j = (i + 1) % sides;
                let a = base + (2 * i) as u32;
                let b = base + (2 * i + 1) as u32;
                let c = base + (2 * j + 1) as u32;
                let d = base + (2 * j) as u32;
                self.idx.extend_from_slice(&[a, b, c, a, c, d]);
                self.mat.extend_from_slice(&[m, m]);
            }
        }

        fn aabb(&mut self, lo: Vec3f, hi: Vec3f, m: TriMaterial) {
            let v000 = vec3f(lo.x, lo.y, lo.z);
            let v100 = vec3f(hi.x, lo.y, lo.z);
            let v110 = vec3f(hi.x, hi.y, lo.z);
            let v010 = vec3f(lo.x, hi.y, lo.z);
            let v001 = vec3f(lo.x, lo.y, hi.z);
            let v101 = vec3f(hi.x, lo.y, hi.z);
            let v111 = vec3f(hi.x, hi.y, hi.z);
            let v011 = vec3f(lo.x, hi.y, hi.z);
            self.quad(v010, v110, v111, v011, vec3f(0.0, 1.0, 0.0), m);
            self.quad(v000, v001, v101, v100, vec3f(0.0, -1.0, 0.0), m);
            self.quad(v100, v101, v111, v110, vec3f(1.0, 0.0, 0.0), m);
            self.quad(v000, v010, v011, v001, vec3f(-1.0, 0.0, 0.0), m);
            self.quad(v001, v011, v111, v101, vec3f(0.0, 0.0, 1.0), m);
            self.quad(v000, v100, v110, v010, vec3f(0.0, 0.0, -1.0), m);
        }
    }

    static LAMP: std::sync::OnceLock<(TriMesh, f32)> = std::sync::OnceLock::new();
    LAMP.get_or_init(|| {
        let mut buf = LampBuf::default();
        // Tapered pole (height 0.995) and arched bracket arm reaching out along +z
        buf.tube(vec3f(0.0, 0.0, 0.0), 0.012, vec3f(0.0, 0.995, 0.0), 0.007, 8, TriMaterial::Pole);
        let arm_pts = [
            vec3f(0.0, 0.93, 0.0),
            vec3f(0.0, 0.968, 0.07),
            vec3f(0.0, 0.994, 0.155),
            vec3f(0.0, 1.005, 0.245),
        ];
        for w in arm_pts.windows(2) {
            buf.tube(w[0], 0.0055, w[1], 0.005, 6, TriMaterial::Pole);
        }
        // Cobra luminaire housing and downward-facing LED lens
        buf.aabb(vec3f(-0.016, 0.996, 0.245), vec3f(0.016, 1.014, 0.302), TriMaterial::Housing);
        let (lx, lz0, lz1, ly) = (0.013f32, 0.254f32, 0.296f32, 0.9955f32);
        buf.quad(
            vec3f(-lx, ly, lz0),
            vec3f(-lx, ly, lz1),
            vec3f(lx, ly, lz1),
            vec3f(lx, ly, lz0),
            vec3f(0.0, -1.0, 0.0),
            TriMaterial::Light,
        );
        let lens_area = (2.0 * lx) * (lz1 - lz0);
        (TriMesh::from_triangles(&buf.pos, buf.norm, buf.idx, buf.mat), lens_area)
    })
}

/// Where a ray from `o` along `d` (unit) meets a lamp post: a procedural cobra-head street lamp scaled to LAMP_H, its
/// arm over the road: the distance, the normal and what it met (`LAMP_POLE`, `LAMP_HOUSING`, `LAMP_LENS`).
pub fn hit_lamp(q: &Part, o: Vec3f, d: Vec3f) -> Option<(f32, Vec3f, u8)> {
    let (arm, foot) = lamp_frame(q);
    // (the model's frame: its arm along +z, y up)
    let unturn = |v: Vec3f| vec3f(v.x * arm.z - v.z * arm.x, v.y, v.x * arm.x + v.z * arm.z);
    let turn = |v: Vec3f| vec3f(v.x * arm.z + v.z * arm.x, v.y, -v.x * arm.x + v.z * arm.z);
    let hit = street_lamp_mesh().0.hit(unturn(o - foot) * (1.0 / LAMP_H), unturn(d))?;
    let m = match hit.material {
        TriMaterial::Light => LAMP_LENS,
        TriMaterial::Housing => LAMP_HOUSING,
        _ => LAMP_POLE,
    };
    Some((hit.t * LAMP_H, turn(hit.n), m))
}

/// A lit lens's radiance per unit of the street lamps' light (`Lamps::street`): its intensity straight down (the
/// street's LAMP_CD, a corner lamp's three times) over the lens's area seen from under it, at LAMP_H.
pub fn lamp_lens(q: &Part) -> f32 {
    let corner = if q.var & 2 != 0 { 3.0 } else { 1.0 };
    corner * super::street::LAMP_CD / (street_lamp_mesh().1 * LAMP_H * LAMP_H)
}
