//! A superyacht's foredeck round the eye (the yacht scenes, plan hdri-yacht): the viewer stands 1.6 m over the white
//! coach roof over its round deck hatch, looking forward over the roof falling gently to the bow, the lounge sunk
//! into the roof's front (an upholstered U bench round a white table, open to the bow), the teak bow well with its anchor
//! gear, the bulwark with its cap and the stainless rail on it raking forward at the bow, and the open sea. Behind the
//! viewer the sun pads set into the roof, the four skylights and the wheelhouse's raked windscreen with its mullions and
//! wipers; the radar mast far aft over it.
//!
//! The shapes follow the owner's own shape reference, the superyacht he put in his TerraScape folder ("super-yacht02",
//! his ruling of 2026-11-26: measured and rebuilt, nothing of its mesh ships): its foredeck was measured in sections and
//! a height grid, and every part is built here in code from those measurements (the plan curves along the length as
//! small tables, the levels, the parts' sizes). The model is twice a person's scale (its seat 0.94 m high, its table
//! 1.5 m), so it is laid down at half its size: a seat 47 cm high, a table 75 cm, the bulwark 97 cm with its rail a
//! metre over the cap. Its anchor gear (the model has none) follows photographs of superyachts' bows: two capstan
//! windlasses on the bow well, their chains to the hawse pipes, chain stoppers, oval fairleads in the bulwark and a
//! pair of bollards.
//!
//! The measured frame (`B` below) has x along the length (the bow toward +x), y across (port +y, symmetric about 0)
//! and z up from the water, in the model's metres. The scene's frame is the aft deck's (mod.rs): x starboard, y up from
//! the water, z aft; the bow toward -z (north at no turn); the origin on the water under the eye (`bv`).
use makepad_draw::*;
use std::sync::OnceLock;

use super::super::mesh_build::Builder;
use super::super::mesh_scene::Prototype;
use super::{Island, FABRIC, GELCOAT, GLASS, LAMP, LED, RUBBER, STEEL, TABLE, TEAK};

/// The model's metres to ours.
const K: f32 = 0.5;
/// Where the eye stands along the model's length: on the roof's centre line over the round hatch, where the
/// prototype's camera stood (the hatch is the dark band of the panorama's nadir, as in the prototype's renders).
const EYE_X: f32 = HATCH_X;
/// The teak's walking level (the side decks, the bow well and the lounge's floor alike: flat, no camber), the model's z.
const DECK: f32 = 7.164;
/// The teak's walking surface over the water, metres.
pub const TEAK_Y: f32 = DECK * K;
/// The coach roof's top under the eye, metres over the water: the viewer stands on it.
pub const ROOF_Y: f32 = (12.877 - 0.0692 * EYE_X) * K;
/// The lounge table: its middle along the length (the model's x), its top (the model's z).
const TABLE_X: f32 = 59.77;
const TABLE_TOP: f32 = 8.661;
/// The table's middle forward of the eye and its top over the water, metres.
pub const TABLE_F: f32 = (TABLE_X - EYE_X) * K;
pub const TABLE_TOP_Y: f32 = TABLE_TOP * K;
/// How far aft the deck and the bulwark run (hidden behind the wheelhouse beyond), the model's x.
const AFT_X: f32 = 22.0;
/// The bulwark's inner face meets itself at the bow here; the sheer's tip (the stem) is further forward.
const BULWARK_TIP: f32 = 70.5;
const SHEER_TIP: f32 = 72.95;
/// The sheer's height (where the hull's side meets the gunwale) and the bulwark cap's width.
const SHEER_Z: f32 = 7.92;
const CAP: f32 = 0.58;

/// The bulwark's inner face along the length (x, its half beam), measured.
const BULWARK_IN: [(f32, f32); 26] = [
    (20.0, 11.10),
    (24.0, 11.25),
    (28.0, 11.36),
    (30.0, 11.40),
    (32.0, 11.42),
    (34.0, 11.45),
    (36.0, 11.42),
    (38.0, 11.39),
    (40.0, 11.34),
    (42.0, 11.22),
    (44.0, 11.09),
    (46.0, 10.88),
    (48.0, 10.64),
    (50.0, 10.36),
    (52.0, 10.02),
    (54.0, 9.61),
    (56.0, 9.06),
    (58.0, 8.40),
    (60.0, 7.63),
    (62.0, 6.72),
    (64.0, 5.65),
    (66.0, 4.36),
    (67.0, 3.62),
    (68.0, 2.80),
    (69.0, 1.91),
    (70.0, 0.93),
];
/// The bulwark cap's height along the length: the low deck edge aft, the bulwark rising from x 32.5, its sheer falling
/// gently to the bow.
const BULWARK_TOP: [(f32, f32); 15] = [
    (20.0, 7.86),
    (32.0, 7.884),
    (32.5, 8.126),
    (33.0, 8.395),
    (33.5, 8.664),
    (34.0, 8.933),
    (34.5, 9.134),
    (36.0, 9.113),
    (40.0, 9.056),
    (44.0, 9.005),
    (48.0, 8.959),
    (52.0, 8.919),
    (56.0, 8.885),
    (62.0, 8.845),
    (70.5, 8.812),
];
/// The sheer line's half beam (the hull's widest, where the sloped gunwale meets its side).
const SHEER: [(f32, f32); 22] = [
    (20.0, 12.30),
    (26.0, 12.38),
    (30.0, 12.46),
    (34.0, 12.50),
    (36.0, 12.47),
    (40.0, 12.40),
    (44.0, 12.17),
    (48.0, 11.77),
    (50.0, 11.51),
    (52.0, 11.20),
    (54.0, 10.83),
    (56.0, 10.36),
    (58.0, 9.79),
    (60.0, 9.11),
    (62.0, 8.30),
    (64.0, 7.38),
    (66.0, 6.31),
    (68.0, 5.03),
    (70.0, 3.51),
    (71.0, 2.64),
    (72.0, 1.69),
    (72.5, 1.19),
];
/// The house under the roof: its side wall's foot on the teak (half beam) and its top's height along the length.
const HOUSE_FOOT: [(f32, f32); 20] = [
    (20.0, 9.12),
    (30.0, 9.08),
    (34.0, 9.02),
    (36.0, 8.99),
    (38.0, 8.92),
    (40.0, 8.85),
    (42.0, 8.73),
    (44.0, 8.59),
    (46.0, 8.39),
    (48.0, 8.14),
    (50.0, 7.82),
    (52.0, 7.41),
    (54.0, 6.89),
    (56.0, 6.27),
    (57.0, 5.92),
    (58.0, 5.57),
    (60.0, 4.66),
    (61.0, 4.15),
    (61.5, 3.88),
    (61.9, 3.30),
];
const HOUSE_TOP: [(f32, f32); 13] = [
    (20.0, 9.55),
    (34.0, 9.51),
    (36.0, 9.43),
    (39.0, 9.31),
    (43.0, 9.13),
    (46.0, 9.04),
    (48.0, 8.98),
    (51.0, 8.90),
    (53.0, 8.85),
    (55.0, 8.80),
    (57.0, 8.77),
    (58.0, 8.73),
    (60.6, 8.70),
];
/// The house wall's lean: its top edge this far inside its foot.
const HOUSE_RAKE: f32 = 0.40;
/// The raised roof's foot (where its edge, rolled down, meets the house's top) along the length; forward of x 56 there
/// is none.
const RAISED_FOOT: [(f32, f32); 21] = [
    (31.0, 7.99),
    (32.0, 8.39),
    (33.0, 8.57),
    (34.0, 8.59),
    (36.0, 8.55),
    (38.0, 8.40),
    (40.0, 8.20),
    (42.0, 7.94),
    (44.0, 7.64),
    (46.0, 7.27),
    (48.0, 6.84),
    (50.0, 6.33),
    (52.0, 5.67),
    (53.0, 5.32),
    (54.0, 4.86),
    (55.0, 4.33),
    (55.5, 3.88),
    (55.8, 3.00),
    (55.9, 2.30),
    (55.97, 1.20),
    (56.0, 0.0),
];
/// The raised roof's edge rolls down this far in from its foot, at this slope.
const RAISED_ROLL: f32 = 0.85;
const RAISED_SLOPE: f32 = 0.765;
/// The sun pads' well (their aft end, where its floor reaches its full depth, and its forward end) and its floor.
const PAD_AFT: f32 = 40.09;
const PAD_FLOOR_X: f32 = 41.5;
const PAD_FORE: f32 = 49.95;
const PAD_FLOOR: f32 = 8.70;
/// The hatch: its middle along the length and the hole its frame sits round.
const HATCH_X: f32 = 52.36;
const HATCH_HOLE: f32 = 1.10;
/// The lounge's pit (the bench's outer face): its aft end, its corners' radius, its half width, the bench's front end.
const PIT_AFT: f32 = 56.51;
const PIT_CORNER: f32 = 1.30;
const PIT_HALF: f32 = 3.23;
const BENCH_END: f32 = 61.61;
/// The wheelhouse's front, measured in the model's sections (y every 0.25 m, z every 0.1 m). The windscreen: its foot
/// (the panes' lower edge, at z `SCREEN_FOOT_Z`) and its head (their upper edge, x and z) across its half width (|y|):
/// the panes wrap round the front, their ends rolling aft faster than the middle.
const SCREEN_FOOT_Z: f32 = 11.62;
const SCREEN_FOOT_X: [(f32, f32); 10] = [(0.0, 31.89), (2.0, 31.77), (3.0, 31.665), (4.0, 31.55), (5.0, 31.33), (6.0, 31.07), (6.5, 30.83), (7.0, 30.57), (7.5, 30.13), (7.67, 29.91)];
const SCREEN_HEAD_X: [(f32, f32); 10] = [(0.0, 26.69), (2.0, 26.615), (3.0, 26.50), (4.0, 26.353), (5.0, 26.10), (6.0, 25.825), (6.5, 25.646), (7.0, 25.426), (7.5, 25.12), (7.67, 24.98)];
const SCREEN_HEAD_Z: [(f32, f32); 10] = [(0.0, 14.262), (2.0, 14.249), (3.0, 14.229), (4.0, 14.200), (5.0, 14.152), (6.0, 14.096), (6.5, 14.053), (7.0, 13.993), (7.5, 13.900), (7.67, 13.86)];
/// The panes' half width, and their upper outer corners' rounding: across (m) and up the pane (its share of the pane;
/// the model's corners are nearly sharp, the header ending in a point over them).
const SCREEN_HALF: f32 = 7.67;
const SCREEN_CORNER: (f32, f32) = (0.12, 0.03);
/// The house's half width (its side walls) and where its shoulder's top starts rounding down to them.
const HOUSE_SIDE: f32 = 8.55;
const SHOULDER_HALF: f32 = 8.30;
/// The brow over the windscreen along the centre line (x, z): from the header's top it curves back and over to the
/// flybridge's front, nearly level aft of x 19.5.
const BROW: [(f32, f32); 12] = [(15.0, 16.25), (17.7, 16.25), (18.5, 16.21), (19.5, 16.16), (20.0, 16.10), (21.0, 15.96), (22.0, 15.79), (23.0, 15.59), (24.0, 15.32), (25.0, 15.00), (25.5, 14.82), (26.14, 14.56)];
/// The house's shoulder (x, z): its top edge beside the panes, the panes' rake from the sill carried up and over into
/// the roof. Across the brow falls from the centre line's height to the shoulder's with the square of |y|.
const SHOULDER: [(f32, f32); 19] = [
    (4.0, 15.5),
    (14.0, 15.5),
    (16.95, 15.5),
    (18.72, 15.4),
    (19.73, 15.3),
    (20.46, 15.2),
    (21.06, 15.1),
    (21.61, 15.0),
    (22.05, 14.9),
    (22.84, 14.7),
    (23.49, 14.5),
    (24.04, 14.3),
    (24.85, 14.0),
    (26.13, 13.5),
    (27.28, 13.0),
    (28.33, 12.5),
    (29.29, 12.0),
    (30.35, 11.4),
    (31.0, 11.0),
];
/// The flybridge's front over the brow: the fairing's foot on the brow (|y|, x), and its dark visor (|y|, the visor's
/// foot x and z); the visor leans forward 0.57 m over its 0.62 m, its ends at `VISOR_HALF`.
const FAIRING_FOOT: [(f32, f32); 11] = [(0.0, 19.17), (1.0, 19.12), (2.0, 19.02), (3.0, 18.85), (4.0, 18.6), (5.0, 18.3), (6.0, 17.97), (6.5, 17.78), (7.0, 17.53), (7.5, 17.26), (7.6, 17.20)];
const VISOR_FOOT_X: [(f32, f32); 10] = [(0.0, 17.14), (1.0, 17.12), (2.0, 17.02), (3.0, 16.91), (4.0, 16.72), (5.0, 16.49), (6.0, 16.16), (6.5, 16.00), (7.0, 15.83), (7.6, 15.62)];
const VISOR_FOOT_Z: [(f32, f32); 10] = [(0.0, 16.88), (1.0, 16.87), (2.0, 16.82), (3.0, 16.78), (4.0, 16.71), (5.0, 16.61), (6.0, 16.49), (6.5, 16.42), (7.0, 16.35), (7.6, 16.26)];
const VISOR_HALF: f32 = 7.2;
const FAIRING_HALF: f32 = 7.6;
/// The side window: one long pane under the shoulder (x, its top z), its foot at z 10.67, its front tip at x 29.36.
const SIDE_WINDOW_TOP: [(f32, f32); 16] = [
    (11.73, 13.30),
    (12.5, 13.57),
    (13.5, 13.72),
    (14.5, 13.85),
    (15.5, 13.89),
    (17.0, 13.91),
    (18.5, 13.85),
    (20.5, 13.67),
    (21.5, 13.37),
    (22.5, 13.24),
    (23.5, 12.94),
    (24.5, 12.63),
    (25.5, 12.41),
    (26.5, 12.07),
    (27.5, 11.50),
    (28.5, 11.00),
];

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A point of the measured frame (x along, y to port, z up; the model's metres) in the yacht's frame.
fn bv(x: f32, y: f32, z: f32) -> Vec3f {
    vec3f(-y * K, z * K, -(x - EYE_X) * K)
}

/// A table of (x, value) read at x by a cubic through its points (its slopes from the neighbours'), held at its ends.
fn table(t: &[(f32, f32)], x: f32) -> f32 {
    let n = t.len();
    if x <= t[0].0 {
        return t[0].1;
    }
    if x >= t[n - 1].0 {
        return t[n - 1].1;
    }
    let i = t.partition_point(|p| p.0 <= x) - 1;
    let ((x0, y0), (x1, y1)) = (t[i], t[i + 1]);
    let h = x1 - x0;
    let s = (x - x0) / h;
    let slope = |k: usize| {
        let (a, b) = (k.saturating_sub(1), (k + 1).min(n - 1));
        (t[b].1 - t[a].1) / (t[b].0 - t[a].0)
    };
    let (m0, m1) = (slope(i) * h, slope(i + 1) * h);
    let (s2, s3) = (s * s, s * s * s);
    (2.0 * s3 - 3.0 * s2 + 1.0) * y0 + (s3 - 2.0 * s2 + s) * m0 + (3.0 * s2 - 2.0 * s3) * y1 + (s3 - s2) * m1
}

/// The raised roof's top on its flat (falling 4 degrees toward the bow), the model's z.
fn roof(x: f32) -> f32 {
    12.877 - 0.0692 * x
}

fn bulwark_in(x: f32) -> f32 {
    if x >= BULWARK_TIP {
        0.0
    } else if x > 70.0 {
        0.93 * (BULWARK_TIP - x) / (BULWARK_TIP - 70.0)
    } else {
        table(&BULWARK_IN, x)
    }
}

fn sheer_half(x: f32) -> f32 {
    if x >= SHEER_TIP {
        0.0
    } else if x > 72.5 {
        1.19 * ((SHEER_TIP - x) / (SHEER_TIP - 72.5)).sqrt()
    } else {
        table(&SHEER, x)
    }
}

fn house_top(x: f32) -> f32 {
    let h = table(&HOUSE_TOP, x);
    // (its forward ends beside the bench's arms fall to the teak as the arms' end cushions do)
    h - (h - DECK) * ((x - 60.6) / 1.35).clamp(0.0, 1.0)
}

fn raised_foot(x: f32) -> f32 {
    if !(31.0..56.0).contains(&x) {
        0.0
    } else {
        table(&RAISED_FOOT, x).max(0.0)
    }
}

/// The sun pads' half width along the length (they narrow toward the bow).
fn pad_half(x: f32) -> f32 {
    4.02 - 0.115 * (x.max(PAD_AFT) - 40.5)
}

/// The lounge pit's half width at x (its aft corners rounded), or 0 aft of it.
fn pit_half(x: f32) -> f32 {
    if x < PIT_AFT {
        return 0.0;
    }
    let c = PIT_AFT + PIT_CORNER;
    if x >= c {
        return PIT_HALF + 0.02;
    }
    let k = c - x;
    PIT_HALF + 0.02 - PIT_CORNER + (PIT_CORNER * PIT_CORNER - k * k).max(0.0).sqrt()
}

/// What is cut out of the house's top at x: the half width of the cut and its floor (the lounge's pit, the sun pads'
/// well, the hatch's hole), or none.
fn cut(x: f32) -> Option<(f32, f32)> {
    if x >= PIT_AFT {
        return Some((pit_half(x), DECK - 0.06));
    }
    let dh = x - HATCH_X;
    if dh.abs() < HATCH_HOLE {
        return Some(((HATCH_HOLE * HATCH_HOLE - dh * dh).sqrt(), roof(x) - 0.12));
    }
    if (PAD_AFT + 0.2..=PAD_FORE + 0.03).contains(&x) {
        // (the well's aft wall slopes down under the headrest as the pads' aft end does)
        let floor = if x < PAD_FLOOR_X { roof(x) + (PAD_FLOOR - roof(x)) * (x - PAD_AFT - 0.2) / (PAD_FLOOR_X - PAD_AFT - 0.2) } else { PAD_FLOOR };
        return Some((pad_half(x) + 0.04, floor));
    }
    None
}

/// Chaikin's corner cutting of a polyline, its ends kept.
fn chaikin(mut pts: Vec<[f32; 2]>, rounds: usize) -> Vec<[f32; 2]> {
    for _ in 0..rounds {
        let mut next = vec![pts[0]];
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            next.push([0.75 * a[0] + 0.25 * b[0], 0.75 * a[1] + 0.25 * b[1]]);
            next.push([0.25 * a[0] + 0.75 * b[0], 0.25 * a[1] + 0.75 * b[1]]);
        }
        next.push(pts[pts.len() - 1]);
        pts = next;
    }
    pts
}

/// A plan path's points with their normals in the plan (unit), each turned toward `inside`.
fn with_normals(pts: &[[f32; 2]], inside: &dyn Fn([f32; 2]) -> [f32; 2]) -> Vec<([f32; 2], [f32; 2])> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(n - 1)]);
            let (tx, ty) = (b[0] - a[0], b[1] - a[1]);
            let l = (tx * tx + ty * ty).sqrt().max(1.0e-6);
            let mut nn = [-ty / l, tx / l];
            let c = inside(pts[i]);
            if nn[0] * (c[0] - pts[i][0]) + nn[1] * (c[1] - pts[i][1]) < 0.0 {
                nn = [-nn[0], -nn[1]];
            }
            (pts[i], nn)
        })
        .collect()
}

/// A grid of the measured frame's points (rows along one way, each row the same count of points), its normals smooth
/// over it.
fn grid(b: &mut Builder, rows: &[Vec<[f32; 3]>], material: u8, params: &dyn Fn(usize, usize) -> [f32; 4]) {
    if rows.len() < 2 {
        return;
    }
    let k = rows[0].len();
    let first = b.positions.len() as u32;
    let first_index = b.indices.len();
    for (i, row) in rows.iter().enumerate() {
        for (j, p) in row.iter().enumerate() {
            b.vertex(bv(p[0], p[1], p[2]), vec3f(0.0, 1.0, 0.0), material, params(i, j), false);
        }
    }
    for i in 0..rows.len() as u32 - 1 {
        for j in 0..k as u32 - 1 {
            let (a, c) = (first + i * k as u32 + j, first + (i + 1) * k as u32 + j);
            b.triangle(a, c, c + 1);
            b.triangle(a, c + 1, a + 1);
        }
    }
    b.smooth_normals(first, first_index);
}

/// A sweep: a profile of (offset along the path's inward normal, height) points carried along a plan path in the
/// measured frame; `closed` joins its last station to its first.
fn sweep(b: &mut Builder, path: &[([f32; 2], [f32; 2])], profile: &dyn Fn(usize) -> Vec<(f32, f32)>, material: u8, params: &dyn Fn(usize) -> [f32; 4], closed: bool) {
    let mut rows: Vec<Vec<[f32; 3]>> = path.iter().enumerate().map(|(i, (p, n))| profile(i).iter().map(|&(o, z)| [p[0] + n[0] * o, p[1] + n[1] * o, z]).collect()).collect();
    if closed {
        rows.push(rows[0].clone());
    }
    let m = path.len();
    grid(b, &rows, material, &|i, _| params(i % m));
}

/// A flat polygon of the measured frame's points (a fan from its middle).
fn fan(b: &mut Builder, pts: &[[f32; 3]], material: u8, params: [f32; 4]) {
    if pts.len() < 3 {
        return;
    }
    let ps: Vec<Vec3f> = pts.iter().map(|p| bv(p[0], p[1], p[2])).collect();
    let mid = ps.iter().fold(Vec3f::default(), |s, &p| s + p) * (1.0 / ps.len() as f32);
    let mut n = Vec3f::default();
    for i in 0..ps.len() {
        n += Vec3f::cross(ps[i] - mid, ps[(i + 1) % ps.len()] - mid);
    }
    let n = if n.length() > 1.0e-9 { n.normalize() } else { vec3f(0.0, 1.0, 0.0) };
    let c = b.vertex(mid, n, material, params, false);
    let first = b.positions.len() as u32;
    for &p in &ps {
        b.vertex(p, n, material, params, false);
    }
    let k = ps.len() as u32;
    for i in 0..k {
        b.triangle(first + i, first + (i + 1) % k, c);
    }
}

/// A rounded rectangle's outline in the plan round (x, y), half sizes `half`, corner radius `r`, counter-clockwise.
fn rounded_rect(x: f32, y: f32, half: [f32; 2], r: f32) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for (k, (cx, cy)) in [(1.0f32, 1.0f32), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        let (mx, my) = (x + cx * (half[0] - r), y + cy * (half[1] - r));
        for s in 0..=4 {
            let a = (k as f32 + s as f32 / 4.0) * std::f32::consts::FRAC_PI_2;
            out.push([mx + r * a.cos(), my + r * a.sin()]);
        }
    }
    out
}

/// A slab on a plan outline (counter-clockwise): its sides from `z0` up to `z1` (both read at each plan point), its top
/// edge rounded by `round`, and its top.
#[allow(clippy::too_many_arguments)]
fn slab(b: &mut Builder, outline: &[[f32; 2]], z0: &dyn Fn([f32; 2]) -> f32, z1: &dyn Fn([f32; 2]) -> f32, round: f32, material: u8, side: [f32; 4], top: [f32; 4]) {
    let c = outline.iter().fold([0.0f32; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
    let c = [c[0] / outline.len() as f32, c[1] / outline.len() as f32];
    let path = with_normals(outline, &|_| c);
    sweep(
        b,
        &path,
        &|i| {
            let p = path[i].0;
            let (lo, hi) = (z0(p), z1(p));
            vec![(0.0, lo), (0.0, hi - round), (0.3 * round, hi - 0.3 * round), (round, hi)]
        },
        material,
        &|_| side,
        true,
    );
    let pts: Vec<[f32; 3]> = path.iter().map(|(p, n)| [p[0] + n[0] * round, p[1] + n[1] * round, z1(*p)]).collect();
    fan(b, &pts, material, top);
}

/// Stations from `a` to `b` about `step` apart (both ends in).
fn stations(a: f32, b: f32, step: f32) -> Vec<f32> {
    let n = (((b - a) / step).ceil() as usize).max(1);
    (0..=n).map(|i| a + (b - a) * i as f32 / n as f32).collect()
}

/// Material parameters: the teak knows its walking level (surface.rs), a cushion its island (and that it is the
/// foredeck's), every other face nothing.
fn teak_params() -> [f32; 4] {
    [0.0, 0.0, TEAK_Y, 1.0]
}
fn cloth_params(island: usize) -> [f32; 4] {
    [island as f32, 1.0, 0.0, 0.0]
}
/// No island (the backs, the ends, the headrest).
const NO_ISLAND: usize = 255;

/// A cushion's frame for its cover's folds: its middle, its axes along and across (the measured frame's x and y), half
/// sizes, top.
fn island(x: f32, y: f32, z: f32, half_x: f32, half_y: f32) -> Island {
    let middle = bv(x, y, z);
    Island { middle, u: vec3f(0.0, 0.0, -1.0), v: vec3f(-1.0, 0.0, 0.0), half: [half_x * K, half_y * K], top: middle.y }
}

/// The foredeck as the scene uses it, made once: the mesh, its cushions' islands and its LED strip.
pub struct ForeDeck {
    parts: (Vec<Vec3f>, Vec<Vec3f>, Vec<super::super::mesh_scene::VertexAttr>, Vec<u32>, f32),
    pub islands: Vec<Island>,
    /// The LED strip at the bulwark's foot: its pieces' ends (the yacht's frame) and the level way into the deck.
    pub strip: Vec<(Vec3f, Vec3f, Vec3f)>,
}

pub fn fore_deck() -> &'static ForeDeck {
    static DECK_MODEL: OnceLock<ForeDeck> = OnceLock::new();
    DECK_MODEL.get_or_init(build)
}

/// The foredeck as a prototype of a mesh scene (its origin on the water under the eye).
pub fn fore_deck_prototype() -> Prototype {
    let (p, n, a, i, finest) = fore_deck().parts.clone();
    Prototype::new(p, n, a, i, finest)
}

/// The bulwark's inner face in the plan all round the bow, from the port side aft to the starboard side aft (rounded at
/// the bow), each point with its inward normal; the port half's points mirror the starboard half's one for one.
fn outline() -> Vec<([f32; 2], [f32; 2])> {
    let mut xs = stations(AFT_X, 34.0, 1.5);
    xs.extend(stations(34.0, 70.0, 0.35).into_iter().skip(1));
    let mut port: Vec<[f32; 2]> = xs.iter().map(|&x| [x, bulwark_in(x)]).collect();
    port.push([BULWARK_TIP, 0.0]);
    let mut all = port.clone();
    all.extend(port.iter().rev().skip(1).map(|p| [p[0], -p[1]]));
    let all = chaikin(all, 2);
    // (the port half as smoothed, its mirror for the starboard half, so the two pair up point for point)
    let half: Vec<[f32; 2]> = all.iter().copied().filter(|p| p[1] > 1.0e-4).collect();
    let tip = all.iter().copied().fold([f32::MIN, 0.0], |m, p| if p[0] > m[0] { p } else { m });
    let mut kept = half.clone();
    kept.push([tip[0], 0.0]);
    kept.extend(half.iter().rev().map(|p| [p[0], -p[1]]));
    with_normals(&kept, &|p| [p[0] - 30.0, 0.0])
}

/// How far out from the bulwark's inner face, along the plan normal `n` at `p`, the sheer line runs.
fn sheer_reach(p: [f32; 2], n: [f32; 2]) -> f32 {
    let out = [-n[0], -n[1]];
    let beyond = |t: f32| {
        let (x, y) = (p[0] + out[0] * t, p[1] + out[1] * t);
        x >= SHEER_TIP || y.abs() >= sheer_half(x)
    };
    let (mut lo, mut hi) = (0.0f32, 0.3f32);
    while !beyond(hi) && hi < 6.0 {
        lo = hi;
        hi += 0.3;
    }
    for _ in 0..20 {
        let mid = 0.5 * (lo + hi);
        if beyond(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi.max(CAP + 0.05)
}

fn build() -> ForeDeck {
    let mut b = Builder::default();
    let mut islands = Vec::new();
    let line = outline();
    let none = |_: usize| [0.0f32; 4];

    // the hull's side under the sheer (flaring in toward the water, the stem raked), the sloped gunwale up to the cap,
    // the cap and the bulwark's inner face down to the teak
    {
        let reach: Vec<f32> = line.iter().map(|&(p, n)| sheer_reach(p, n)).collect();
        sweep(
            &mut b,
            &line,
            &|i| {
                let x = line[i].0[0];
                let flare = 0.24 + 0.9 * smooth(66.0, 72.9, x);
                let r = reach[i];
                vec![(-r + flare * (SHEER_Z + 1.0), -1.0), (-r + flare * 4.0, SHEER_Z - 4.0), (-r + 0.02, SHEER_Z - 0.3), (-r, SHEER_Z)]
            },
            GELCOAT,
            &none,
            false,
        );
        sweep(
            &mut b,
            &line,
            &|i| {
                let top = table(&BULWARK_TOP, line[i].0[0]);
                let r = reach[i];
                vec![(-r, SHEER_Z), (-r + 0.03, SHEER_Z + 0.02), (-CAP - 0.03, top - 0.02), (-CAP, top)]
            },
            GELCOAT,
            &none,
            false,
        );
        sweep(
            &mut b,
            &line,
            &|i| {
                let top = table(&BULWARK_TOP, line[i].0[0]);
                vec![(-CAP, top), (-CAP + 0.035, top + 0.01), (-0.035, top + 0.01), (0.0, top - 0.025)]
            },
            GELCOAT,
            &none,
            false,
        );
        sweep(
            &mut b,
            &line,
            &|i| {
                let top = table(&BULWARK_TOP, line[i].0[0]);
                vec![(0.0, top - 0.025), (0.0, DECK + 0.06), (0.02, DECK + 0.015), (0.07, DECK - 0.01)]
            },
            GELCOAT,
            &none,
            false,
        );
    }

    // the teak inside the bulwark: rows across between the outline's two sides (the house stands on it)
    {
        let n = line.len();
        let half = n / 2;
        let rows: Vec<Vec<[f32; 3]>> = (0..=half)
            .map(|i| {
                let (pp, pn) = line[i];
                let (sp, sn) = line[n - 1 - i];
                let a = [pp[0] + pn[0] * 0.02, pp[1] + pn[1] * 0.02];
                let c = [sp[0] + sn[0] * 0.02, sp[1] + sn[1] * 0.02];
                (0..=12).map(|j| {
                    let t = j as f32 / 12.0;
                    [c[0] + (a[0] - c[0]) * t, c[1] + (a[1] - c[1]) * t, DECK]
                }).collect()
            })
            .collect();
        grid(&mut b, &rows, TEAK, &|_, _| teak_params());
    }

    house(&mut b);
    wheelhouse(&mut b);
    lounge(&mut b, &mut islands);
    sun_pads(&mut b, &mut islands);
    hatch_and_skylights(&mut b);
    rail(&mut b);
    bow_gear(&mut b, &line);
    mast(&mut b);

    // the LED strip at the bulwark's foot, facing in over the teak, from abreast the sun pads round the bow: a piece
    // every four of the outline's points
    let mut strip = Vec::new();
    {
        let on: Vec<&([f32; 2], [f32; 2])> = line.iter().filter(|(p, _)| p[0] > 40.0).collect();
        let picked: Vec<&([f32; 2], [f32; 2])> = on.iter().step_by(4).copied().chain(on.last().copied()).collect();
        for w in picked.windows(2) {
            let (a, c) = (w[0], w[1]);
            let o = 0.012;
            let pa = bv(a.0[0] + a.1[0] * o, a.0[1] + a.1[1] * o, DECK + 0.07);
            let pc = bv(c.0[0] + c.1[0] * o, c.0[1] + c.1[1] * o, DECK + 0.07);
            if (pc - pa).length() < 1.0e-4 {
                continue;
            }
            let n = [a.1[0] + c.1[0], a.1[1] + c.1[1]];
            let inward = (bv(n[0], n[1], 0.0) - bv(0.0, 0.0, 0.0)).normalize();
            strip.push((pa, pc, inward));
        }
        for &(a, c, inward) in &strip {
            let up = vec3f(0.0, 0.035 * K, 0.0);
            b.mark(LED, [0.0; 4]);
            b.quad([a, c, c + up, a + up], inward);
        }
    }

    let finest = b.finest.max(0.012);
    let attrs = b.attributes();
    ForeDeck { parts: (b.positions, b.normals, attrs, b.indices, finest), islands, strip }
}

/// The house the roof is: in sections along the length, each across from the starboard foot to the port foot: its wall
/// (leaning in) up from the teak, its top's rounded edge, its top, the raised roof's rolled edge and its flat, and where
/// the lounge's pit, the sun pads' well or the hatch's hole cut it, the cut's walls and floor.
fn house(b: &mut Builder) {
    let mut xs = stations(AFT_X, 61.6, 0.25);
    for (a, c, step) in [(30.9, 33.6, 0.05), (40.0, 41.6, 0.04), (49.8, 50.1, 0.02), (51.2, 53.5, 0.04), (55.3, 56.1, 0.02), (56.4, 58.0, 0.04), (60.4, 61.6, 0.05)] {
        xs.extend(stations(a, c, step));
    }
    for e in [PAD_AFT + 0.2, PAD_FORE + 0.03, HATCH_X - HATCH_HOLE, HATCH_X + HATCH_HOLE, PIT_AFT, 56.0] {
        xs.push(e - 0.004);
        xs.push(e + 0.004);
    }
    xs.sort_by(|a, c| a.total_cmp(c));
    xs.dedup_by(|a, c| (*a - *c).abs() < 0.002);
    // the half sections (centre outward), as four runs each its own smooth face: the cut's floor, its wall, the top
    // (the raised roof, its rolled edge, the house's top and its rounded edge) and the house's wall
    let mut floor_rows = Vec::new();
    let mut cut_rows = Vec::new();
    let mut top_rows = Vec::new();
    let mut wall_rows = Vec::new();
    let mut last = 0.0;
    for &x in &xs {
        let wf = table(&HOUSE_FOOT, x);
        let wt = wf - HOUSE_RAKE;
        let h = house_top(x);
        let (e, floor) = cut(x).unwrap_or((0.0, 0.0));
        if wt - 0.12 <= e + 0.04 {
            break;
        }
        last = x;
        let rf = raised_foot(x);
        let r = roof(x);
        let y_r = if rf > 0.0 { (rf - RAISED_ROLL).max(0.0) } else { 0.0 };
        let y_h = if rf > 0.0 && r > h { y_r + (r - h) / RAISED_SLOPE } else { y_r };
        let surf = |y: f32| if rf > 0.0 { (r - RAISED_SLOPE * (y - y_r).max(0.0)).max(h) } else { h };
        let lim = wt - 0.12;
        let (y_r, y_h) = (y_r.clamp(e, lim), y_h.clamp(e, lim));
        let floor_z = if e > 0.0 { floor } else { surf(0.0) };
        floor_rows.push((0..=3).map(|k| [x, e * k as f32 / 3.0, floor_z]).collect::<Vec<_>>());
        cut_rows.push(vec![[x, e, floor_z], [x, e, surf(e)]]);
        let mut top = Vec::new();
        for k in 0..=5 {
            let y = e + (y_r - e) * k as f32 / 5.0;
            top.push([x, y, surf(y)]);
        }
        // (the roll: its two ends eased)
        for t in [0.12f32, 0.35, 0.65, 0.88, 1.0] {
            let y = y_r + (y_h - y_r) * t;
            let ease = if t < 0.2 { 0.6 } else { 1.0 };
            top.push([x, y, surf(y_r) + (surf(y) - surf(y_r)) * ease]);
        }
        for k in 1..=4 {
            let y = y_h + (lim - y_h) * k as f32 / 4.0;
            top.push([x, y, h]);
        }
        top.push([x, wt - 0.04, h - 0.012]);
        top.push([x, wt - 0.005, h - 0.05]);
        top.push([x, wt, h - 0.1]);
        top_rows.push(top);
        wall_rows.push(vec![[x, wt, h - 0.1], [x, wt + (wf - wt) * 0.5, 0.5 * (h - 0.1 + DECK)], [x, wf, DECK + 0.02], [x, wf + 0.05, DECK - 0.05]]);
    }
    // each half section mirrored into a whole one (starboard foot to port foot)
    let whole = |rows: &Vec<Vec<[f32; 3]>>| -> Vec<Vec<[f32; 3]>> {
        rows.iter()
            .map(|r| {
                let mut w: Vec<[f32; 3]> = r.iter().rev().map(|p| [p[0], -p[1], p[2]]).collect();
                w.extend(r.iter().skip(1).copied());
                w
            })
            .collect()
    };
    grid(b, &whole(&floor_rows), GELCOAT, &|_, _| [0.0; 4]);
    for side in [1.0f32, -1.0] {
        let flip = |rows: &Vec<Vec<[f32; 3]>>| -> Vec<Vec<[f32; 3]>> { rows.iter().map(|r| r.iter().map(|p| [p[0], side * p[1], p[2]]).collect()).collect() };
        grid(b, &flip(&cut_rows), GELCOAT, &|_, _| [0.0; 4]);
        grid(b, &flip(&wall_rows), GELCOAT, &|_, _| [0.0; 4]);
        // (each half's top on its own: where a cut opens the middle the two halves must not join across it)
        grid(b, &flip(&top_rows), GELCOAT, &|_, _| [0.0; 4]);
    }
    // the forward ends of the house beside the bench's arms, closed down to the teak
    for side in [1.0f32, -1.0] {
        let (Some(t), Some(w)) = (top_rows.last(), wall_rows.last()) else { continue };
        let mut pts: Vec<[f32; 3]> = t.iter().map(|p| [last, side * p[1], p[2]]).collect();
        pts.extend(w.iter().skip(1).map(|p| [last, side * p[1], p[2]]));
        pts.push([last, side * t[0][1], DECK - 0.05]);
        fan(b, &pts, GELCOAT, [0.0; 4]);
    }
}

/// The wheelhouse's front behind the viewer, after the model's sections: the coaming rising from the roof to the
/// windscreen's black sill; the three panes wrapping round the front (their ends rolling aft, their upper outer corners
/// rounded) with their two mullions and three wipers; the black header along their top; over it the brow curving back
/// and over to the flybridge, crowned across and falling at the sides to the house's shoulders, which carry the panes'
/// rake from the sill up and over into the roof and round down to the side walls; on the brow the flybridge's fairing
/// and its dark visor leaning forward; the sides with their long window.
fn wheelhouse(b: &mut Builder) {
    let e = SCREEN_HALF;
    let foot_x = |y: f32| table(&SCREEN_FOOT_X, y.abs().min(e));
    let head_x = |y: f32| table(&SCREEN_HEAD_X, y.abs().min(e));
    let head_z = |y: f32| table(&SCREEN_HEAD_Z, y.abs().min(e));
    let shoulder = |x: f32| table(&SHOULDER, x);
    // the brow's height at (x, y): the centre line's, falling to the shoulder's with the square of |y|
    let brow = |x: f32, y: f32| {
        let (c, s) = (table(&BROW, x), shoulder(x));
        let t = (y.abs() / e).min(1.0);
        c - (c - s) * t * t
    };
    // the shoulder's top rounding down to the side wall beyond `SHOULDER_HALF`
    let drop = |y: f32| {
        let r = HOUSE_SIDE - SHOULDER_HALF;
        let d = (y.abs() - SHOULDER_HALF).clamp(0.0, r);
        r - (r * r - d * d).sqrt()
    };
    let coaming_x = |y: f32| 34.3 - 0.035 * y * y;
    let sill_x = |y: f32| foot_x(y) + 0.48;
    // how far up its pane the glass reaches at y (the panes' upper outer corners rounded), and how far a corner is in
    let corner = |y: f32| ((y.abs() - (e - SCREEN_CORNER.0)) / SCREEN_CORNER.0).clamp(0.0, 1.0);
    let reach = |y: f32| {
        let a = corner(y);
        1.0 - SCREEN_CORNER.1 * (1.0 - (1.0 - a * a).sqrt())
    };
    // a point of the pane at y, t of the way from its foot to its head, `o` off it along its outward normal
    let pane = |y: f32, t: f32, o: f32| {
        let (fx, fz) = (foot_x(y), SCREEN_FOOT_Z);
        let (dx, dz) = (head_x(y) - fx, head_z(y) - fz);
        let l = (dx * dx + dz * dz).sqrt();
        // (the pane's outward normal in the (x, z) plane: forward and up)
        let (nx, nz) = (dz / l, -dx / l);
        [fx + dx * t + nx * o, y, fz + dz * t + nz * o]
    };
    let ys_house = stations(-HOUSE_SIDE, HOUSE_SIDE, 0.25);
    let mut ys_screen = stations(-e, e, 0.25);
    for side in [1.0f32, -1.0] {
        ys_screen.extend(stations(e - SCREEN_CORNER.0 - 0.05, e, 0.05).iter().map(|a| side * a));
    }
    ys_screen.sort_by(|a, c| a.total_cmp(c));
    ys_screen.dedup_by(|a, c| (*a - *c).abs() < 0.01);
    // the coaming from the raised roof up to the sill (beside the panes up to the shoulders' foot)
    let rows: Vec<Vec<[f32; 3]>> = ys_house
        .iter()
        .map(|&y| {
            let (x0, x1, d) = (coaming_x(y), sill_x(y), drop(y));
            vec![[x0 + 0.05, y, roof(x0 + 0.05) - 0.03], [x0, y, roof(x0)], [x0 - 0.3, y, roof(x0) + 0.12], [x1 + 0.08, y, 11.30 - d], [x1, y, 11.38 - d]]
        })
        .collect();
    grid(b, &rows, GELCOAT, &|_, _| [0.0; 4]);
    // the black sill, the panes, the black header along their top (narrowing into the rounded corners)
    let sill: Vec<Vec<[f32; 3]>> = ys_screen.iter().map(|&y| vec![[sill_x(y), y, 11.38], [foot_x(y) + 0.1, y, 11.55], [foot_x(y), y, SCREEN_FOOT_Z + 0.02]]).collect();
    grid(b, &sill, RUBBER, &|_, _| [0.0; 4]);
    let glass: Vec<Vec<[f32; 3]>> = ys_screen.iter().map(|&y| (0..=6).map(|k| pane(y, reach(y) * k as f32 / 6.0, 0.0)).collect()).collect();
    grid(b, &glass, GLASS, &|_, _| [0.0; 4]);
    let header_top = |y: f32| reach(y) + 0.10 - 0.06 * corner(y);
    let head: Vec<Vec<[f32; 3]>> = ys_screen
        .iter()
        .map(|&y| {
            let (r, t) = (reach(y), header_top(y));
            vec![pane(y, r - 0.01, 0.012), pane(y, r + 0.2 * (t - r), 0.035), pane(y, r + 0.8 * (t - r), 0.03), pane(y, t, 0.0)]
        })
        .collect();
    grid(b, &head, RUBBER, &|_, _| [0.0; 4]);
    // the mullions between the panes, proud of the glass
    for m in [-3.5f32, 3.5] {
        let rows: Vec<Vec<[f32; 3]>> = [m - 0.2, m - 0.17, m + 0.17, m + 0.2]
            .iter()
            .enumerate()
            .map(|(j, &y)| {
                let o = if j == 0 || j == 3 { 0.005 } else { 0.03 };
                (0..=4).map(|k| pane(y, k as f32 / 4.0, o)).collect()
            })
            .collect();
        grid(b, &rows, RUBBER, &|_, _| [0.0; 4]);
    }
    // the wipers, as the model has them: each its motor's cap on the coaming in front of the sill, an arm from it out
    // and up to the middle of its blade, the blade straight up the pane from near its foot to near its head
    b.mark(RUBBER, [0.0; 4]);
    for (cap_y, blade_y, z0, z1) in [(0.34f32, 1.13f32, 11.89f32, 13.94f32), (4.34, 5.12, 11.79, 13.84), (-4.34, -5.12, 11.79, 13.84)] {
        let at = |z: f32| (z - SCREEN_FOOT_Z) / (head_z(blade_y) - SCREEN_FOOT_Z);
        let cap = bv(sill_x(cap_y) + 0.35, cap_y, 11.15);
        let cap_top = bv(sill_x(cap_y) + 0.35, cap_y, 11.47);
        let joint = pane(blade_y, at(12.64), 0.07);
        let (lo, hi) = (pane(blade_y, at(z0), 0.04), pane(blade_y, at(z1), 0.04));
        let n = bv(pane(blade_y, 0.5, 1.0)[0], blade_y, pane(blade_y, 0.5, 1.0)[2]) - bv(pane(blade_y, 0.5, 0.0)[0], blade_y, pane(blade_y, 0.5, 0.0)[2]);
        b.rod(cap, cap_top, 0.15 * K, 10, true);
        b.bar(cap_top, bv(joint[0], joint[1], joint[2]), 0.06 * K, n);
        b.bar(bv(lo[0], lo[1], lo[2]), bv(hi[0], hi[1], hi[2]), 0.05 * K, n);
    }
    // the brow: from the header's top back and over to the flybridge (under its fairing), crowned across
    let brow_rows: Vec<Vec<[f32; 3]>> = ys_screen
        .iter()
        .map(|&y| {
            let s = pane(y, header_top(y), 0.0);
            let mut row = vec![s];
            let x0 = s[0] - 0.15;
            for k in 0..=15 {
                let u = k as f32 / 15.0;
                let x = x0 + (15.0 - x0) * u.powf(1.3);
                row.push([x, y, brow(x, y)]);
            }
            row
        })
        .collect();
    grid(b, &brow_rows, GELCOAT, &|_, _| [0.0; 4]);
    // the shoulders beside the panes: the panes' rake from the sill up and over into the roof, rounding down at the sides
    let along: Vec<f32> = {
        let x1 = sill_x(e);
        let mut xs: Vec<f32> = (0..=24).map(|k| x1 + (14.0 - x1) * k as f32 / 24.0).collect();
        xs.extend([10.0, 7.0, 4.0]);
        xs
    };
    for side in [1.0f32, -1.0] {
        let mut ys: Vec<f32> = stations(e, HOUSE_SIDE, 0.05).iter().map(|a| side * a).collect();
        ys.sort_by(|a, c| a.total_cmp(c));
        let rows: Vec<Vec<[f32; 3]>> = ys
            .iter()
            .map(|&y| {
                let d = drop(y);
                along.iter().enumerate().map(|(k, &x)| [x, y, if k == 0 { 11.38 } else { shoulder(x) } - d]).collect()
            })
            .collect();
        grid(b, &rows, GELCOAT, &|_, _| [0.0; 4]);
    }
    // the flybridge's fairing on the brow, up to its visor's foot and back over it; its ends closed down to the brow
    let visor_foot = |y: f32| [table(&VISOR_FOOT_X, y.abs()), y, table(&VISOR_FOOT_Z, y.abs())];
    let fairing_rows: Vec<Vec<[f32; 3]>> = stations(-FAIRING_HALF, FAIRING_HALF, 0.25)
        .iter()
        .map(|&y| {
            let xf = table(&FAIRING_FOOT, y.abs());
            let zf = brow(xf, y) - 0.03;
            let v = visor_foot(y);
            let (xt, zt) = (v[0] + 0.3, v[2] + 0.06);
            let mut row: Vec<[f32; 3]> = (0..=6)
                .map(|k| {
                    let t = k as f32 / 6.0;
                    [xf + (xt - xf) * t, y, zf + (zt - zf) * t + 0.06 * (std::f32::consts::PI * t).sin()]
                })
                .collect();
            row.push([xt - 1.2, y, zt]);
            row
        })
        .collect();
    for end in [0, fairing_rows.len() - 1] {
        let r = &fairing_rows[end];
        let mut pts = r.clone();
        let back = r[r.len() - 1];
        pts.push([back[0], back[1], brow(back[0], back[1])]);
        fan(b, &pts, GELCOAT, [0.0; 4]);
    }
    grid(b, &fairing_rows, GELCOAT, &|_, _| [0.0; 4]);
    // the visor: dark glass leaning forward over the fairing's top
    let visor: Vec<Vec<[f32; 3]>> = stations(-VISOR_HALF, VISOR_HALF, 0.2)
        .iter()
        .map(|&y| {
            let v = visor_foot(y);
            (0..=2).map(|k| [v[0] + 0.285 * k as f32, y, v[2] + 0.31 * k as f32]).collect()
        })
        .collect();
    grid(b, &visor, GLASS, &|_, _| [0.0; 4]);
    // the sides: the wall from the house's top down, its top the shoulder's rounded edge; the long side window
    for side in [1.0f32, -1.0] {
        let y = side * HOUSE_SIDE;
        let (cx, x1) = (coaming_x(y) - 0.25, sill_x(e));
        let mut wall = vec![[4.0, y, 9.5], [cx, y, 9.5], [cx, y, roof(cx) + 0.1], [x1, y, 11.38 - drop(y)]];
        wall.extend(along.iter().skip(1).map(|&x| [x, y, shoulder(x) - drop(y)]));
        fan(b, &wall, GELCOAT, [0.0; 4]);
        let o = side * 0.02;
        let mut window = vec![[11.73, y + o, 10.67], [29.0, y + o, 10.67], [29.36, y + o, 10.75]];
        window.extend(SIDE_WINDOW_TOP.iter().rev().map(|&(x, z)| [x, y + o, z]));
        fan(b, &window, GLASS, [0.0; 4]);
    }
}

/// The lounge sunk in the roof's front: the U bench (its upholstered back, its three seats, the white plinths under
/// them, the arms' sloped end cushions and their low end pads), the white table on its steel pedestal.
fn lounge(b: &mut Builder, islands: &mut Vec<Island>) {
    // the bench's outer face round the U, from the port arm aft, round the aft corners, forward to the starboard arm;
    // `end` is where the run stops forward
    let u_path = |end: f32| -> Vec<([f32; 2], [f32; 2])> {
        let c = PIT_AFT + PIT_CORNER;
        let inner = PIT_HALF - PIT_CORNER;
        let mut pts: Vec<[f32; 2]> = stations(c, end, 0.3).into_iter().rev().map(|x| [x, PIT_HALF]).collect();
        for k in 1..12 {
            let a = std::f32::consts::FRAC_PI_2 * k as f32 / 12.0;
            pts.push([c - PIT_CORNER * a.sin(), inner + PIT_CORNER * a.cos()]);
        }
        for y in stations(inner, -inner, 0.3) {
            pts.push([PIT_AFT, y]);
        }
        for k in 1..12 {
            let a = std::f32::consts::FRAC_PI_2 * k as f32 / 12.0;
            pts.push([PIT_AFT + PIT_CORNER - PIT_CORNER * a.cos(), -inner - PIT_CORNER * a.sin()]);
        }
        pts.extend(stations(c, end, 0.3).into_iter().map(|x| [x, -PIT_HALF]));
        with_normals(&pts, &|_| [59.5, 0.0])
    };
    let back_end = 60.66;
    let seat_end = 61.23;
    let back = u_path(back_end);
    // (the back's top falls a little toward the arms)
    let lift = |x: f32| -0.045 * ((x - (PIT_AFT + PIT_CORNER)) / (back_end - PIT_AFT - PIT_CORNER)).clamp(0.0, 1.0) + 0.07;
    sweep(
        b,
        &back,
        &|i| {
            let d = lift(back[i].0[0]);
            vec![
                (0.0, 7.76),
                (0.0, 8.95 + d),
                (0.02, 9.01 + d),
                (0.07, 9.035 + d),
                (0.30, 9.035 + d),
                (0.36, 9.015 + d),
                (0.39, 8.96 + d),
                (0.40, 8.80),
                (0.385, 8.68),
                (0.335, 8.625),
                (0.37, 8.57),
                (0.385, 8.40),
                (0.38, 8.20),
                (0.365, 8.115),
            ]
        },
        FABRIC,
        &|_| cloth_params(NO_ISLAND),
        false,
    );
    // the seats: three islands (port, aft, starboard), each its own run (sharing one station with the next)
    let seat = u_path(seat_end);
    let corner = PIT_AFT + PIT_CORNER;
    let which = |p: [f32; 2]| -> usize {
        if p[0] < corner - 0.4 {
            1
        } else if p[1] > 0.0 {
            0
        } else {
            2
        }
    };
    let first = islands.len();
    let seat_mid = 0.985;
    islands.push(island(0.5 * (corner + seat_end), PIT_HALF - seat_mid, 8.11, 0.5 * (seat_end - corner) + 0.4, 0.62));
    islands.push(island(PIT_AFT + seat_mid, 0.0, 8.11, 0.62, PIT_HALF - 0.4));
    islands.push(island(0.5 * (corner + seat_end), -(PIT_HALF - seat_mid), 8.11, 0.5 * (seat_end - corner) + 0.4, 0.62));
    // (the aft seat's frame lies across: its axes turned)
    islands[first + 1].u = vec3f(-1.0, 0.0, 0.0);
    islands[first + 1].v = vec3f(0.0, 0.0, -1.0);
    islands[first + 1].half = [(PIT_HALF - 0.4) * K, 0.62 * K];
    let seat_profile = vec![(0.36, 8.105), (0.45, 8.11), (1.20, 8.112), (1.45, 8.097), (1.56, 8.06), (1.61, 7.98), (1.62, 7.87), (1.60, 7.78), (1.55, 7.755)];
    let mut runs: [Vec<usize>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for (i, p) in seat.iter().enumerate() {
        runs[which(p.0)].push(i);
    }
    for (id, idx) in runs.iter().enumerate() {
        if idx.is_empty() {
            continue;
        }
        let lo = idx[0].saturating_sub(1);
        let hi = (idx[idx.len() - 1] + 1).min(seat.len() - 1);
        let part = &seat[lo..=hi];
        sweep(b, part, &|_| seat_profile.clone(), FABRIC, &|_| cloth_params(first + id), false);
    }
    // the white plinths under the seats, set back from the seats' fronts
    sweep(b, &seat, &|_| vec![(1.48, 7.765), (1.48, DECK + 0.02), (1.50, DECK - 0.03)], GELCOAT, &|_| [0.0; 4], false);
    // the arms' ends: the back's sloped end cushion, the seat's low end pad, the seat's front end closed
    for side in [1.0f32, -1.0] {
        let (y0, y1) = (side * (PIT_HALF - 0.40), side * PIT_HALF);
        let wedge = [(back_end, 7.76), (back_end, 9.0), (back_end + 0.29, 8.975), (BENCH_END, 7.86), (BENCH_END, 7.76)];
        for y in [y0, y1] {
            fan(b, &wedge.iter().map(|&(x, z)| [x, y, z]).collect::<Vec<_>>(), FABRIC, cloth_params(NO_ISLAND));
        }
        let rows: Vec<Vec<[f32; 3]>> = [y0, y0 + 0.4 * (y1 - y0), y1].iter().map(|&y| wedge.iter().skip(1).take(3).map(|&(x, z)| [x, y, z]).collect()).collect();
        grid(b, &rows, FABRIC, &|_, _| cloth_params(NO_ISLAND));
        let pad = rounded_rect(0.5 * (seat_end + BENCH_END), side * (PIT_HALF - 0.40 - 0.62), [0.5 * (BENCH_END - seat_end), 0.62], 0.05);
        slab(b, &pad, &|_| 7.76, &|_| 8.04, 0.05, FABRIC, cloth_params(NO_ISLAND), cloth_params(NO_ISLAND));
        let end: Vec<[f32; 3]> = seat_profile.iter().map(|&(o, z)| [seat_end, side * (PIT_HALF - o), z]).chain([[seat_end, side * (PIT_HALF - 0.36), 7.755]]).collect();
        fan(b, &end, FABRIC, cloth_params(NO_ISLAND));
    }
    // the table: a white lacquered top on a tapered steel column with its round foot
    let top = rounded_rect(TABLE_X, 0.0, [1.38, 1.15], 0.10);
    slab(b, &top, &|_| 8.515, &|_| TABLE_TOP, 0.03, TABLE, [0.0; 4], [0.0; 4]);
    let base = bv(59.75, 0.0, 0.0);
    b.lathe(
        &[(0.0, DECK), (0.42, DECK), (0.42, DECK + 0.025), (0.36, DECK + 0.05), (0.19, DECK + 0.08), (0.158, DECK + 0.16), (0.10, 8.515), (0.0, 8.515)].map(|(r, z)| (r * K, z * K)),
        28,
        STEEL,
        [0.0; 4],
        &|p| base + p,
        &|n| n,
    );
}

/// The sun pads set into the roof behind the eye: across the whole well, a headrest and raised back at the aft end, a
/// pillow pad, the long middle pad and the forward pad, each its own cushion (its seams between them), the well's sides
/// round them.
fn sun_pads(b: &mut Builder, islands: &mut Vec<Island>) {
    #[allow(clippy::type_complexity)]
    let pads: [(&[(f32, f32)], f32, bool); 4] = [
        (&[(40.09, 9.98), (40.18, 10.12), (40.30, 10.20), (40.88, 10.19), (41.05, 10.06), (41.15, 9.90), (41.25, 9.91), (41.60, 9.86), (42.00, 9.75), (42.28, 9.64), (42.35, 9.55)], 8.70, false),
        (&[(42.37, 9.50), (42.44, 9.60), (42.80, 9.625), (43.20, 9.64), (43.90, 9.62), (44.30, 9.56), (44.45, 9.45)], 8.70, true),
        (&[(44.48, 9.45), (44.55, 9.52), (45.50, 9.50), (46.80, 9.46), (47.75, 9.43), (47.86, 9.33)], 8.70, true),
        (&[(47.89, 9.33), (47.96, 9.43), (48.70, 9.50), (49.35, 9.58), (49.55, 9.535), (49.75, 9.40), (49.95, 9.18)], 8.72, true),
    ];
    for (top, z0, folds) in pads {
        let (xa, xc) = (top[0].0, top[top.len() - 1].0);
        let id = if folds {
            let xm = 0.5 * (xa + xc);
            islands.push(island(xm, 0.0, table(top, xm), 0.5 * (xc - xa), pad_half(xm)));
            islands.len() - 1
        } else {
            NO_ISLAND
        };
        let xs = stations(xa, xc, 0.08);
        let r = 0.10;
        let rows: Vec<Vec<[f32; 3]>> = xs
            .iter()
            .map(|&x| {
                let h = pad_half(x);
                let zt = table(top, x);
                // (the headrest's aft face and the forward pad's front lean in toward its foot)
                let zb = if x < 41.48 { z0.max(9.98 - (x - PAD_AFT) * 1.3 / 1.39) } else if x > 49.71 { z0 + (9.18 - z0) * (x - 49.71) / 0.24 } else { z0 };
                let zt = zt.max(zb + 0.02);
                let rr = r.min(0.5 * (zt - zb));
                let mut row = vec![[x, -h, zb], [x, -h, zt - rr], [x, -h + 0.3 * rr, zt - 0.3 * rr]];
                for k in 0..=6 {
                    let y = -h + rr + (2.0 * h - 2.0 * rr) * k as f32 / 6.0;
                    row.push([x, y, zt]);
                }
                row.extend([[x, h - 0.3 * rr, zt - 0.3 * rr], [x, h, zt - rr], [x, h, zb]]);
                row
            })
            .collect();
        grid(b, &rows, FABRIC, &|_, j| if (3..=9).contains(&j) { cloth_params(id) } else { cloth_params(NO_ISLAND) });
        for row in [&rows[0], &rows[rows.len() - 1]] {
            fan(b, row, FABRIC, cloth_params(NO_ISLAND));
        }
    }
}

/// The round deck hatch in the roof (a white collar rising round it, its black rubber frame, the dark lens), and the four
/// skylights aft (glass in black frames).
fn hatch_and_skylights(b: &mut Builder) {
    let r0 = roof(HATCH_X);
    let c = bv(HATCH_X, 0.0, r0);
    // (the roof falls toward the bow: the hatch lies in it)
    let tilt = 0.0692;
    let place = move |p: Vec3f| c + p + vec3f(0.0, tilt * p.z, 0.0);
    let turn = move |n: Vec3f| n + vec3f(0.0, 0.0, -tilt * n.y);
    let scaled = |prof: &[(f32, f32)]| -> Vec<(f32, f32)> { prof.iter().map(|&(r, z)| (r * K, z * K)).collect() };
    b.lathe(&scaled(&[(1.75, -0.04), (1.62, 0.02), (1.45, 0.06), (1.30, 0.085), (1.20, 0.088), (1.15, 0.075)]), 64, GELCOAT, [0.0; 4], &place, &turn);
    b.lathe(&scaled(&[(1.15, 0.075), (1.12, 0.07), (1.085, 0.03), (1.06, -0.04), (1.045, -0.085)]), 64, RUBBER, [0.0; 4], &place, &turn);
    b.lathe(&scaled(&[(1.05, -0.09), (0.85, -0.075), (0.5, -0.06), (0.0, -0.055)]), 64, GLASS, [0.0; 4], &place, &turn);
    // the skylights: outer pair and inner pair
    for (x0, x1, y0, y1) in [(34.17f32, 36.98f32, 2.45f32, 4.55f32), (34.57, 36.97, 0.37, 1.83)] {
        for side in [1.0f32, -1.0] {
            let (ym, hy) = (side * 0.5 * (y0 + y1), 0.5 * (y1 - y0));
            let (xm, hx) = (0.5 * (x0 + x1), 0.5 * (x1 - x0));
            let frame = rounded_rect(xm, ym, [hx + 0.10, hy + 0.10], 0.06);
            slab(b, &frame, &|p| roof(p[0]) - 0.05, &|p| roof(p[0]) + 0.07, 0.02, RUBBER, [0.0; 4], [0.0; 4]);
            let pane = rounded_rect(xm, ym, [hx - 0.02, hy - 0.02], 0.03);
            let pts: Vec<[f32; 3]> = pane.iter().map(|p| [p[0], p[1], roof(p[0]) + 0.075]).collect();
            fan(b, &pts, GLASS, [0.0; 4]);
        }
    }
}

/// The stainless rail on the bulwark's cap: thirteen stanchions a side (upright abreast the house, raking forward at the
/// bow), each on its round foot; the thick top rail past the bow and the thin mid rail.
fn rail(b: &mut Builder) {
    // (each stanchion's foot and head, the port side's; the starboard's mirror it)
    const STANCHIONS: [([f32; 3], [f32; 3]); 13] = [
        ([27.92, 11.62, 7.82], [27.92, 11.62, 11.11]),
        ([31.63, 11.69, 7.87], [31.63, 11.69, 11.11]),
        ([35.26, 11.73, 9.11], [35.26, 11.73, 11.10]),
        ([39.57, 11.62, 9.05], [39.57, 11.62, 11.12]),
        ([43.89, 11.38, 9.00], [43.89, 11.38, 11.10]),
        ([48.20, 10.97, 8.96], [48.20, 10.97, 11.10]),
        ([52.51, 10.36, 8.91], [52.51, 10.36, 11.12]),
        ([56.71, 9.18, 8.87], [57.06, 9.37, 11.08]),
        ([60.44, 7.79, 8.87], [60.80, 8.21, 11.08]),
        ([63.44, 6.38, 8.84], [64.43, 6.78, 11.10]),
        ([66.06, 4.76, 8.81], [67.56, 5.19, 11.09]),
        ([68.29, 3.01, 8.81], [70.60, 3.12, 11.09]),
        ([70.52, 0.73, 8.80], [73.32, 0.73, 11.08]),
    ];
    const TOP: [(f32, f32); 36] = [
        (20.0, 11.45),
        (25.0, 11.55),
        (28.0, 11.62),
        (31.0, 11.68),
        (34.0, 11.72),
        (35.5, 11.72),
        (37.0, 11.70),
        (38.5, 11.65),
        (40.0, 11.60),
        (41.5, 11.52),
        (43.0, 11.44),
        (44.5, 11.32),
        (46.0, 11.20),
        (47.5, 11.05),
        (49.0, 10.87),
        (50.5, 10.66),
        (52.0, 10.43),
        (53.5, 10.17),
        (55.0, 9.86),
        (56.5, 9.51),
        (58.0, 9.10),
        (59.5, 8.64),
        (61.0, 8.13),
        (62.5, 7.57),
        (64.0, 6.94),
        (65.5, 6.26),
        (67.0, 5.49),
        (68.5, 4.61),
        (70.0, 3.57),
        (70.75, 3.0),
        (71.38, 2.5),
        (71.99, 2.0),
        (72.55, 1.5),
        (73.07, 1.0),
        (73.47, 0.5),
        (73.60, 0.0),
    ];
    const MID: [(f32, f32); 23] = [
        (39.57, 11.62),
        (41.5, 11.51),
        (43.0, 11.42),
        (44.5, 11.32),
        (46.0, 11.21),
        (47.5, 11.07),
        (49.0, 10.90),
        (50.5, 10.69),
        (52.0, 10.43),
        (53.5, 10.11),
        (55.0, 9.75),
        (56.5, 9.34),
        (58.0, 8.88),
        (59.5, 8.36),
        (61.0, 7.77),
        (62.5, 7.13),
        (64.0, 6.42),
        (65.5, 5.60),
        (67.0, 4.66),
        (68.5, 3.57),
        (70.0, 2.35),
        (71.5, 0.90),
        (71.91, 0.0),
    ];
    let round_bow = |half: &[(f32, f32)], z: f32| -> Vec<Vec3f> {
        let mut pts: Vec<[f32; 2]> = half.iter().map(|&(x, y)| [x, y]).collect();
        pts.extend(half.iter().rev().skip(1).map(|&(x, y)| [x, -y]));
        chaikin(pts, 3).into_iter().map(|p| bv(p[0], p[1], z)).collect()
    };
    let top = round_bow(&TOP, 11.12);
    b.tube(&top, &vec![0.085 * K; top.len()], [1.0, 1.0], 12, STEEL, &|_| [0.0; 4], true);
    let mid = round_bow(&MID, 9.92);
    b.tube(&mid, &vec![0.024 * K; mid.len()], [1.0, 1.0], 8, STEEL, &|_| [0.0; 4], true);
    for (foot, head) in STANCHIONS {
        for side in [1.0f32, -1.0] {
            let a = bv(foot[0], side * foot[1], foot[2]);
            let c = bv(head[0], side * head[1], head[2]);
            b.mark(STEEL, [0.0; 4]);
            b.rod(a, c, 0.05 * K, 10, false);
            b.lathe(&[(0.105, 0.0), (0.105, 0.04), (0.085, 0.09), (0.065, 0.18), (0.055, 0.25)].map(|(r, z)| (r * K, z * K)), 14, STEEL, [0.0; 4], &|p| a + p, &|n| n);
        }
    }
}

/// The anchor gear on the bow well (after photographs of superyachts' bows; the model has none): a capstan windlass a
/// side, its chain running forward over a chain stopper to the hawse pipe's deck opening, an oval fairlead through the
/// bulwark a side and a pair of bollards a side.
fn bow_gear(b: &mut Builder, line: &[([f32; 2], [f32; 2])]) {
    for side in [1.0f32, -1.0] {
        let (wx, wy) = (66.55, side * 1.45);
        let base = bv(wx, wy, 0.0);
        // the windlass: its base, the gypsy's housing, the capstan drum with its flared head
        b.lathe(
            &[(0.0, DECK), (0.56, DECK), (0.56, DECK + 0.09), (0.48, DECK + 0.13), (0.45, DECK + 0.36), (0.40, DECK + 0.40), (0.40, DECK + 0.47), (0.44, DECK + 0.50), (0.34, DECK + 0.56), (0.30, DECK + 0.60), (0.27, DECK + 0.78), (0.33, DECK + 0.90), (0.33, DECK + 0.95), (0.20, DECK + 0.99), (0.0, DECK + 1.0)].map(|(r, z)| (r * K, z * K)),
            32,
            STEEL,
            [0.0; 4],
            &|p| base + p,
            &|n| n,
        );
        // the chain: links alternately flat and upright from the gypsy forward over the stopper to the hawse pipe
        let hawse = [68.55, side * 1.85];
        let path = [[wx + 0.42, wy + side * 0.05, DECK + 0.44], [wx + 0.95, wy + side * 0.15, DECK + 0.20], [67.75, side * 1.66, DECK + 0.12], [hawse[0] - 0.12, hawse[1] - side * 0.02, DECK + 0.06], [hawse[0], hawse[1], DECK - 0.1]];
        let mut run = vec![0.0f32];
        for w in path.windows(2) {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]];
            run.push(run[run.len() - 1] + (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
        }
        let total = run[run.len() - 1];
        let pitch = 0.15;
        let at = |s: f32| -> ([f32; 3], [f32; 3]) {
            let i = run.partition_point(|&r| r <= s).clamp(1, path.len() - 1);
            let t = ((s - run[i - 1]) / (run[i] - run[i - 1]).max(1.0e-6)).clamp(0.0, 1.0);
            let (a, c) = (path[i - 1], path[i]);
            let d = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            ([a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t], d)
        };
        let mut s = 0.5 * pitch;
        let mut k = 0;
        while s < total {
            let (p, d) = at(s);
            let pc = bv(p[0], p[1], p[2]);
            let dir = (bv(d[0], d[1], d[2]) - bv(0.0, 0.0, 0.0)).normalize();
            let flat = Builder::square_to(dir);
            let across = if k % 2 == 0 { Vec3f::cross(dir, vec3f(0.0, 1.0, 0.0)).normalize() } else { vec3f(0.0, 1.0, 0.0) };
            let across = if across.length() > 0.5 { across } else { flat };
            let ring: Vec<Vec3f> = (0..=10).map(|j| {
                let a = std::f32::consts::TAU * j as f32 / 10.0;
                pc + dir * (0.10 * K * a.cos()) + across * (0.055 * K * a.sin())
            }).collect();
            b.tube(&ring, &vec![0.02 * K; ring.len()], [1.0, 1.0], 6, STEEL, &|_| [0.0; 4], false);
            s += pitch;
            k += 1;
        }
        // the chain stopper astride the chain: a block and its lever
        b.mark(STEEL, [0.0; 4]);
        let st = bv(67.75, side * 1.66, DECK);
        b.block(st, vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, -1.0), [-0.17 * K, 0.17 * K], 0.2 * K, [0.0, 0.16 * K], (0.0, 0.0), 0.0);
        b.rod(bv(67.75, side * 1.85, DECK + 0.2), bv(67.45, side * 1.98, DECK + 0.38), 0.025 * K, 8, true);
        // the hawse pipe's deck opening: a stainless lip round its dark mouth
        let hb = bv(hawse[0], hawse[1], 0.0);
        b.lathe(&[(0.30, DECK + 0.005), (0.30, DECK + 0.025), (0.24, DECK + 0.06), (0.17, DECK + 0.06), (0.15, DECK + 0.0)].map(|(r, z)| (r * K, z * K)), 28, STEEL, [0.0; 4], &|p| hb + p, &|n| n);
        b.lathe(&[(0.155, DECK + 0.01), (0.0, DECK + 0.01)].map(|(r, z)| (r * K, z * K)), 20, RUBBER, [0.0; 4], &|p| hb + p, &|n| n);
        // the bollards: a plate along the bulwark's foot and two posts with flared heads
        let near = |x: f32| line.iter().copied().filter(|(p, _)| p[1] * side > 0.0).min_by(|a, c| (a.0[0] - x).abs().total_cmp(&(c.0[0] - x).abs()));
        if let Some((p, n)) = near(63.4) {
            let t = [n[1], -n[0]];
            let at = |a: f32, o: f32| [p[0] + t[0] * a + n[0] * o, p[1] + t[1] * a + n[1] * o];
            let plate: Vec<[f32; 2]> = [(-0.5, 0.25), (0.5, 0.25), (0.5, 0.62), (-0.5, 0.62)].iter().map(|&(a, o)| at(a, o)).collect();
            let plate = if (plate[1][0] - plate[0][0]) * (plate[2][1] - plate[0][1]) - (plate[1][1] - plate[0][1]) * (plate[2][0] - plate[0][0]) < 0.0 { plate.into_iter().rev().collect() } else { plate };
            slab(b, &plate, &|_| DECK - 0.01, &|_| DECK + 0.05, 0.015, STEEL, [0.0; 4], [0.0; 4]);
            for a in [-0.28f32, 0.28] {
                let q = at(a, 0.435);
                let pb = bv(q[0], q[1], 0.0);
                b.lathe(&[(0.11, DECK + 0.05), (0.10, DECK + 0.30), (0.15, DECK + 0.36), (0.15, DECK + 0.40), (0.0, DECK + 0.41)].map(|(r, z)| (r * K, z * K)), 18, STEEL, [0.0; 4], &|v| pb + v, &|v| v);
            }
        }
        // the fairlead: an oval stainless ring set in the bulwark's inner face, its dark opening
        if let Some((p, n)) = near(64.9) {
            let t = [n[1], -n[0]];
            let zc = 8.18;
            let ring: Vec<[f32; 3]> = (0..=24).map(|j| {
                let a = std::f32::consts::TAU * j as f32 / 24.0;
                [p[0] + t[0] * 0.30 * a.cos() + n[0] * 0.03, p[1] + t[1] * 0.30 * a.cos() + n[1] * 0.03, zc + 0.17 * a.sin()]
            }).collect();
            let pts: Vec<Vec3f> = ring.iter().map(|q| bv(q[0], q[1], q[2])).collect();
            b.tube(&pts, &vec![0.045 * K; pts.len()], [1.0, 1.0], 8, STEEL, &|_| [0.0; 4], false);
            let mouth: Vec<[f32; 3]> = ring.iter().take(24).map(|q| [q[0] - n[0] * 0.015, q[1] - n[1] * 0.015, q[2]]).collect();
            fan(b, &mouth, RUBBER, [0.0; 4]);
        }
    }
}

/// The radar mast far aft over the wheelhouse (only its top shows over the brow): its tapered post, a crossbar with the
/// open-array radar on its top, two radomes on short pedestals.
fn mast(b: &mut Builder) {
    b.mark(GELCOAT, [0.0; 4]);
    let (x, z0) = (-14.0f32, 18.8f32);
    let base = bv(x, 0.0, 0.0);
    b.lathe(&[(0.55, z0), (0.45, 22.0), (0.30, 24.4), (0.25, 24.6), (0.0, 24.65)].map(|(r, z)| (r * K, z * K)), 20, GELCOAT, [0.0; 4], &|p| base + p, &|n| n);
    b.mark(GELCOAT, [0.0; 4]);
    b.bar(bv(x, -2.4, 24.3), bv(x, 2.4, 24.3), 0.28 * K, vec3f(0.0, 1.0, 0.0));
    b.mark(RUBBER, [0.0; 4]);
    b.bar(bv(x + 0.1, -1.9, 25.05), bv(x + 0.1, 1.9, 25.05), 0.22 * K, vec3f(0.0, 0.0, 1.0));
    b.mark(GELCOAT, [0.0; 4]);
    b.rod(bv(x, 0.0, 24.6), bv(x + 0.1, 0.0, 25.0), 0.12 * K, 10, true);
    b.rod(bv(x, 0.0, 24.6), bv(x, 0.0, 25.97), 0.035 * K, 8, true);
    // (the radomes as the model has them: 2.5 m across, their tops at 23.2, 3.75 to either side; they show over the
    // flybridge's visor from the foredeck)
    for y in [-3.75f32, 3.75] {
        b.mark(GELCOAT, [0.0; 4]);
        b.rod(bv(x + 1.2, y, z0), bv(x + 1.2, y, 20.6), 0.3 * K, 12, true);
        b.rod(bv(x + 1.2, y, 20.4), bv(x + 1.2, y, 21.9), 1.25 * K, 20, false);
        b.ball(bv(x + 1.2, y, 21.9), 1.25 * K, 14);
    }
}

/// The roof lamps (yacht/lights.rs `roof_lamps`; his words, 2026-11-18: "tevens kunnen er ook lampen van het dak op het
/// voordek schijnen"): two wide floods and, further out, two narrow spots on the wheelhouse roof's brow just over the
/// windscreen's header, each a round drum held in a U-yoke whose foot clamps on the brow (his rule, 2026-11-18: "nee
/// die spotjes moeten niet op staafjes"), the floods aimed down over the coach roof ahead of the eye, the spots over the
/// lounge to the bow well. Each: the model's x and |y| of its foot on the brow, the model's x, |y| and z it is aimed
/// at, its cone's half angle (degrees) and its drum's radius and length (metres).
const ROOF_LAMPS: [(f32, f32, [f32; 3], f32, f32, f32); 2] = [(25.3, 2.4, [55.0, 3.0, 10.0], 22.0, 0.085, 0.12), (25.0, 4.8, [66.0, 2.0, 7.6], 12.0, 0.07, 0.10)];

/// One roof lamp as built (the scene's frame): its lens's middle, the way it faces (unit), its cone's half angle in
/// degrees, its drum's radius and length, and the yoke's foot on the brow.
#[derive(Clone, Copy, Debug)]
pub struct RoofLamp {
    pub lens: Vec3f,
    pub dir: Vec3f,
    pub half_deg: f32,
    pub radius: f32,
    pub length: f32,
    pub foot: Vec3f,
}

/// The brow's height at the model's (x, y): the centre line's, falling to the shoulder's with the square of |y| (as
/// `wheelhouse` builds it).
fn brow_z(x: f32, y: f32) -> f32 {
    let (c, s) = (table(&BROW, x), table(&SHOULDER, x));
    let t = (y.abs() / SCREEN_HALF).min(1.0);
    c - (c - s) * t * t
}

/// The roof lamps, starboard and port of each pair (`ROOF_LAMPS`).
pub fn roof_lamps() -> Vec<RoofLamp> {
    let mut out = Vec::new();
    for &(x, y, aim, half_deg, radius, length) in &ROOF_LAMPS {
        for side in [-1.0f32, 1.0] {
            let foot = bv(x, side * y, brow_z(x, y));
            // (the drum's pivot over the foot, clear of the brow falling away under its front)
            let pivot = foot + vec3f(0.0, radius * 1.7, 0.0);
            let dir = (bv(aim[0], side * aim[1], aim[2]) - pivot).normalize();
            out.push(RoofLamp { lens: pivot + dir * (0.5 * length), dir, half_deg, radius, length, foot });
        }
    }
    out
}

/// The roof lamps' fittings as a prototype of a mesh scene (the foredeck's frame), added to the scene only while they
/// are switched on: each a steel drum closed at its back, its lens glowing at its front, held at its pivot by the two
/// cheeks of a U-yoke whose foot is a short bar clamped on the brow.
pub fn roof_lamps_prototype() -> Prototype {
    let mut b = Builder::default();
    for lamp in roof_lamps() {
        let (r, l, d) = (lamp.radius, lamp.length, lamp.dir);
        let pivot = lamp.lens - d * (0.5 * l);
        let side = Vec3f::cross(d, vec3f(0.0, 1.0, 0.0)).normalize();
        b.mark(STEEL, [0.0; 4]);
        b.rod(pivot - d * (0.5 * l), lamp.lens, r, 20, true);
        // (the bezel round the lens)
        b.rod(lamp.lens - d * 0.01, lamp.lens + d * 0.008, r * 1.06, 20, false);
        let cheek = r + 0.014;
        for s in [-1.0f32, 1.0] {
            b.bar(lamp.foot + side * (s * cheek), pivot + side * (s * cheek), 0.018, d);
            b.rod(pivot + side * (s * r), pivot + side * (s * (cheek + 0.012)), 0.014, 10, true);
        }
        b.bar(lamp.foot - side * (cheek + 0.02), lamp.foot + side * (cheek + 0.02), 0.03, vec3f(0.0, 1.0, 0.0));
        b.mark(LAMP, [0.0; 4]);
        b.rod(lamp.lens, lamp.lens + d * 0.003, r * 0.88, 20, true);
    }
    let finest = b.finest.max(0.012);
    let attrs = b.attributes();
    Prototype::new(b.positions, b.normals, attrs, b.indices, finest)
}
