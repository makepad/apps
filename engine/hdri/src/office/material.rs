//! What the office's surfaces are made of, in metres on each surface's own plane, seen at a footprint `foot` (m: what
//! one texel covers there). Every detail fades into its own mean once the footprint passes it (patterns.rs `lod`,
//! `edge`), so a far or grazing surface is its mean colour and never shimmers.
//!
//! The walls and the ceiling are the room engine's painted plaster (room_material.rs `surface`); the rest is the
//! office's own: carpet tile laid quarter-turned, laminate and wood veneer, powder-coated steel, the screens' woven
//! fabric, plastics, a monitor's bezel and glass (off, a dark mirror; on, a generated desktop), keys, paper with lines
//! of type, a mug's coffee, a cabinet's doors, binders' spines and a whiteboard's marks.
use makepad_draw::*;

use super::scene::{Floor, Hit, Prim, Scene, What};
use crate::patterns::{edge, fbm, gl, h01, lod, smooth};
use crate::room_material::{surface, RoomMaterial, Side, Weather};

/// The walls' and the ceiling's paint: a warm white, as office emulsion is.
pub const WALL: Vec3f = Vec3f { x: 0.74, y: 0.72, z: 0.67 };
pub const CEILING: Vec3f = Vec3f { x: 0.8, y: 0.79, z: 0.76 };

/// The spacing given `edge` for a lone step (a skirting's top, a panel's outline): none it could beat with, so the
/// step stays its box-filtered coverage at every footprint and never fades to a mean.
const LONE: f32 = 1.0e6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mat {
    Laminate,
    Veneer,
    Steel,
    Fabric,
    Plastic,
    MonitorOn,
    MonitorOff,
    Keys,
    Paper,
    /// A glazed cup, a pot or a bin: its open top dark inside the rim (a mug's coffee).
    Mug,
    Tower,
    Melamine,
    Whiteboard,
    Binder,
    Wood,
    /// A pane: it passes its colour (a tint) and mirrors a little; a partition's (seed odd) has a frosted band at
    /// 1.0-1.45 m.
    Glass,
    /// A fitting whose underside gives off its colour (a radiance): a downlight, a pendant, a desk lamp's head.
    Lamp,
    /// Painted plaster in its colour (a column, a bulkhead).
    Paint,
    /// An air grille: slots across a frame.
    Grille,
    /// A panelled door (seed: leaves).
    Door,
    /// Timber slats on a dark ground.
    Slats,
    Chrome,
    Leaf,
    /// A row of books, spines toward +z.
    Books,
    /// A server rack: its doors (local ±z) and their status lights are server.rs's (seed: the rack's).
    Rack,
}

/// A surface point's look: its albedo, what it gives off itself (radiance), how much it mirrors straight on (a
/// Fresnel F0; 0 for a matte surface), and how much it shows a blurred sheen of the windows and lamps (a satin
/// finish's F0: laminate, lacquer, glaze).
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub albedo: Vec3f,
    pub emit: Vec3f,
    pub mirror: f32,
    /// How far a mirror blurs (radians: the spread of its surface's tilts, as the width at half height; 0 sharp).
    pub blur: f32,
    pub sheen: f32,
    /// What a pane lets through (what lies behind it, times this).
    pub pass: Vec3f,
    /// Lit from both sides (a frosted film).
    pub both: bool,
    /// A tilt of the surface's normal (added to it; zero for none): the relief of a rack door's sheet.
    pub bend: Vec3f,
}

fn matte(albedo: Vec3f) -> Look {
    Look { albedo, ..Default::default() }
}

fn satin(albedo: Vec3f, sheen: f32) -> Look {
    Look { albedo, sheen, ..Default::default() }
}

fn clamp01(c: Vec3f) -> Vec3f {
    vec3f(c.x.clamp(0.0, 1.0), c.y.clamp(0.0, 1.0), c.z.clamp(0.0, 1.0))
}

fn mix(a: Vec3f, b: Vec3f, t: f32) -> Vec3f {
    a + (b - a) * t
}

/// The two in-plane coordinates of a point on a face of a primitive, the face given by its local normal: (x, z) on a
/// top or bottom, (z, y) on an x face, (x, y) on a z face; and the face's axis.
fn face_uv(pl: Vec3f, nl: Vec3f) -> (f32, f32, usize) {
    let a = nl.abs();
    if a.y >= a.x && a.y >= a.z {
        (pl.x, pl.z, 1)
    } else if a.x >= a.z {
        (pl.z, pl.y, 0)
    } else {
        (pl.x, pl.y, 2)
    }
}

/// The plaster's terms on a room surface: no wear (an office's paint is kept: the plaster's wear peels it in
/// patches, which read as stains), none of the room's open walls; its touch-up patches stay.
fn weather(side: Side, seam: f32, top: f32) -> Weather {
    Weather { side, seam_m: seam, top_m: top, amount: 0.0, open_m: f32::INFINITY, mouths: [(f32::INFINITY, 0.0); 4], uneven: 0.0, look: (0.0, 0.0), dew: 0.0, rain: 0.0, barrel: None }
}

/// Parallel stripes `pitch` apart along `a`, each `2 half` wide about the middle of its cell (cells from 0, on
/// either side of it): the share of the footprint they cover, `mean` once unresolved.
fn stripes(a: f32, pitch: f32, half: f32, foot: f32, mean: f32) -> f32 {
    edge(((a / pitch).rem_euclid(1.0) - 0.5).abs() * pitch - half, foot, pitch, mean)
}

/// Square things laid on a grid of `size` from `origin`: the cell's (i, j) and the point's distance to the nearest
/// joint (m).
fn cells(x: f32, z: f32, origin: Vec2f, size: f32) -> (i32, i32, f32) {
    let (gx, gz) = ((x - origin.x) / size, (z - origin.y) / size);
    let (i, j) = (gx.floor(), gz.floor());
    let (fx, fz) = (gx - i, gz - j);
    (i as i32, j as i32, fx.min(1.0 - fx).min(fz).min(1.0 - fz) * size)
}

/// Glossy 600 mm ceramic floor tiles: each its own small tone (a few a shade off: another batch), a faint cloud in
/// the glaze, grey joints 3 mm wide, darker with dirt; the glaze's sheen is the caller's.
fn tile(x: f32, z: f32, foot: f32, base: Vec3f, seed: u32) -> Vec3f {
    let (i, j, joint) = cells(x, z, vec2f(0.0, 0.0), 0.6);
    let h = crate::noise::hash3_u32(i, j, 3, seed);
    let tone = 1.0 + 0.035 * (h01(h, 1) - 0.5) - if h01(h, 2) < 0.06 { 0.05 } else { 0.0 };
    let cloud = 1.0 + 0.04 * fbm(x, z, 0.25, 4, foot, seed ^ 0x71) + 0.03 * gl(x, z, 0.01, foot, seed ^ 0x72);
    let grime = 1.0 - 0.1 * (fbm(x, z, 1.5, 3, foot, seed ^ 0x73) + 0.3).clamp(0.0, 1.0);
    let j = edge(joint - 0.0015, foot, 0.6, 0.0);
    mix(base * (tone * cloud * grime), vec3f(0.22, 0.21, 0.2), j)
}

/// Tiles of two tones `a` and `b` laid as a checker of `size` squares from the room's corner: the share of the second
/// tone box-filtered over the footprint (a checker's exact filter, so its edges stay clean and its far squares grey
/// to their mean), each tile its own small tone, a faint cloud in the glaze, fine joints.
fn checker(x: f32, z: f32, foot: f32, a: Vec3f, b: Vec3f, size: f32, seed: u32) -> Vec3f {
    let w = (foot / size).max(1.0e-4);
    let tri = |p: f32| 2.0 * (((p - 0.5 * w) * 0.5).rem_euclid(1.0) - 0.5).abs() - 2.0 * (((p + 0.5 * w) * 0.5).rem_euclid(1.0) - 0.5).abs();
    let t = 0.5 - 0.5 * (tri(x / size) / w) * (tri(z / size) / w);
    let (i, j, joint) = cells(x, z, vec2f(0.0, 0.0), size);
    let h = crate::noise::hash3_u32(i, j, 5, seed);
    let tone = 1.0 + 0.03 * (h01(h, 1) - 0.5) * lod(size, foot);
    let cloud = 1.0 + 0.03 * fbm(x, z, 0.3, 3, foot, seed ^ 0x61);
    let c = mix(a, b, t) * (tone * cloud);
    mix(c, c * 0.8, edge(joint - 0.001, foot, size, 0.0))
}

/// A suspended ceiling of 600 mm mineral tiles in a T-bar grid 24 mm wide (lines on `origin` + 0.6 k): the tiles'
/// fissures and pinholes, each tile its tone (about `paint`, the ceiling's colour: `Finish::ceiling_rgb`), now and then
/// a newer whiter one or a water stain; the grid white on white tiles, as dark as the tiles on dark ones.
fn ceiling_tiles(x: f32, z: f32, foot: f32, origin: Vec2f, seed: u32, paint: Vec3f) -> Vec3f {
    let (i, j, joint) = cells(x, z, origin, 0.6);
    let h = crate::noise::hash3_u32(i, j, 9, seed);
    let mut c = paint * (1.0 + 0.03 * (h01(h, 1) - 0.5));
    if h01(h, 2) < 0.07 {
        c = c * 1.05;
    }
    // fissures: short dark worm marks a few millimetres across, sparse; pinholes finer
    let k = lod(0.006, foot);
    let worm = smooth(0.45, 0.6, gl(x * 0.5, z, 0.008, foot, seed ^ 0x31)) * smooth(0.0, 0.3, gl(x, z, 0.05, foot, seed ^ 0x32));
    let pin = smooth(0.55, 0.7, gl(x, z, 0.003, foot, seed ^ 0x33));
    c = c * (1.0 - k * (0.35 * worm + 0.2 * pin) - (1.0 - k) * 0.02);
    if h01(h, 3) < 0.015 {
        // a stain from a leak above: a ring of brown round a paler middle
        let (cx, cz) = (origin.x + (i as f32 + 0.3 + 0.4 * h01(h, 4)) * 0.6, origin.y + (j as f32 + 0.3 + 0.4 * h01(h, 5)) * 0.6);
        let r = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt() + 0.02 * fbm(x, z, 0.05, 3, foot, h);
        c = mix(c, vec3f(0.55, 0.45, 0.3), 0.5 * smooth(0.06, 0.14, r) * (1.0 - smooth(0.14, 0.17, r)) + 0.15 * (1.0 - smooth(0.0, 0.14, r)));
    }
    // the T-bar's white face and the shade where the tile drops into it
    let bar = edge(joint - 0.012, foot, 0.6, 0.04);
    let lip = edge(joint - 0.017, foot, 0.6, 0.0) - bar;
    let grid = vec3f(0.86, 0.86, 0.85) * ((paint.x + paint.y + paint.z) / (CEILING.x + CEILING.y + CEILING.z)).min(1.0);
    mix(c * (1.0 - 0.5 * lip.max(0.0)), grid, bar)
}

/// A louvre troffer's face at (u, v) from its middle (m; the tubes run along u): three tubes behind cross blades
/// every 0.1 m over polished reflectors; the face's mean radiance is about 1.
fn troffer(u: f32, v: f32, foot: f32) -> f32 {
    let tube = [-0.15f32, 0.0, 0.15].iter().map(|t| (v - t).abs()).fold(1.0f32, f32::min);
    let lit = edge(tube - 0.013, foot, 0.15, 0.13);
    let blade = 1.0 - stripes(u, 0.1, 0.047, foot, 0.94);
    let face = 0.02 + 7.8 * lit;
    let k = lod(0.3, foot);
    k * face * (1.0 - 0.9 * blade) + (1.0 - k)
}

/// Carpet tile 500 mm square, laid quarter-turned: the loop pile's rows run across in one tile and along in the
/// next, so each tile takes the light a little differently; each tile its own small tone, faint seams, and a broad
/// mottle of use.
fn carpet(x: f32, z: f32, foot: f32, base: Vec3f, seed: u32) -> Vec3f {
    let size = 0.5;
    let (i, j) = ((x / size).floor() as i32, (z / size).floor() as i32);
    let h = crate::noise::hash3_u32(i, j, 7, seed);
    let tone = 1.0 + 0.05 * (h01(h, 1) - 0.5);
    let (a, b) = if (i + j) & 1 == 0 { (x, z) } else { (z, x) };
    // the rows of loops: long along the pile, fine across it, then the loops' own speckle
    let rows = gl(a * 0.25, b, 0.0035, foot, seed ^ 0x51) * 0.16 + gl(x, z, 0.0022, foot, seed ^ 0x77) * 0.12;
    // flecks of a lighter and a darker yarn, a few millimetres across, their mean once unresolved
    let k = crate::patterns::lod(0.006, foot);
    let f = gl(x, z, 0.006, foot, seed ^ 0x2b) + 0.5 * gl(x, z, 0.003, foot, seed ^ 0x2c);
    let fleck = 1.0 + k * (0.9 * smooth(0.3, 0.55, f) - 0.35 * smooth(0.3, 0.55, -f) - 0.07) ;
    // a pile turned across the light reads a little darker
    let turn = if (i + j) & 1 == 0 { 1.0 } else { 0.975 };
    let (fx, fz) = (x / size - i as f32, z / size - j as f32);
    let seam_d = fx.min(1.0 - fx).min(fz).min(1.0 - fz) * size;
    let seam = 1.0 - 0.15 * edge(seam_d - 0.0012, foot, size, 0.0048);
    let mottle = 1.0 + 0.08 * fbm(x, z, 1.2, 4, foot, seed ^ 0x3c) + 0.05 * fbm(x, z, 0.08, 3, foot, seed ^ 0x9a);
    base * (tone * turn * seam * mottle * fleck * (1.0 + rows))
}

/// A lit monitor's desktop at (u, v) in 0..1 across its glass (v up): a blue wallpaper with soft forms, two windows
/// with title bars and lines of text, a dark taskbar.
fn desktop(u: f32, v: f32, w: f32, foot: f32, seed: u32) -> Vec3f {
    let fu = foot / w;
    if seed & 1 == 1 {
        // an editor in a dark theme: a side bar, lines of coloured text, a status bar
        let mut c = vec3f(0.11, 0.115, 0.13);
        if u < 0.18 {
            c = vec3f(0.085, 0.09, 0.1);
        }
        if v < 0.035 {
            return vec3f(0.12, 0.3, 0.6);
        }
        let pitch = 0.028;
        let row = ((0.97 - v) / pitch).floor();
        let fr = (0.97 - v) / pitch - row;
        let x0 = if u < 0.18 { 0.02 } else { 0.21 + 0.03 * (h01(seed, row as i32 as u32) * 4.0).floor() };
        let len = x0 + 0.08 + 0.5 * h01(seed ^ 0x55, row as i32 as u32);
        let on = (fr > 0.3 && fr < 0.7 && u > x0 && u < len && gl(u * 40.0, row, 0.3, fu * 40.0, seed) > -0.4) as i32 as f32;
        let ink = [vec3f(0.75, 0.75, 0.72), vec3f(0.45, 0.65, 0.9), vec3f(0.85, 0.6, 0.35), vec3f(0.55, 0.8, 0.5)][(h01(seed ^ 0x99, row as i32 as u32) * 3.99) as usize];
        let k = lod(pitch, fu);
        return c + (ink - c) * (0.8 * (k * on + (1.0 - k) * 0.15));
    }
    let wall = mix(vec3f(0.07, 0.16, 0.36), vec3f(0.25, 0.38, 0.6), v) * (1.0 + 0.25 * fbm(u * 1.6, v, 0.4, 3, fu, seed));
    let mut c = wall;
    let bar = 0.045;
    if v < bar {
        c = vec3f(0.08, 0.085, 0.1);
    }
    let r = |k: u32| h01(seed, k);
    for k in 0..2u32 {
        let (x0, y0) = (0.05 + 0.35 * r(10 + k) + 0.15 * k as f32, 0.12 + 0.25 * r(20 + k));
        let (x1, y1) = ((x0 + 0.42 + 0.2 * r(30 + k)).min(0.97), (y0 + 0.45 + 0.25 * r(40 + k)).min(0.96));
        if u > x0 && u < x1 && v > y0 && v < y1 {
            let title = v > y1 - 0.05;
            c = if title { vec3f(0.82, 0.84, 0.88) } else { vec3f(0.97, 0.97, 0.98) };
            if !title {
                // lines of text: dark dashes in rows, faded to their mean once unresolved
                let pitch = 0.035;
                let row = ((y1 - 0.07 - v) / pitch).floor();
                let fr = (y1 - 0.07 - v) / pitch - row;
                let len = 0.3 + 0.6 * h01(seed ^ (row as i32 as u32), 5 + k);
                let on = (fr > 0.35 && fr < 0.65 && (u - x0) / (x1 - x0) > 0.06 && (u - x0) / (x1 - x0) < len) as i32 as f32;
                let k2 = lod(pitch, fu);
                c = c * (1.0 - 0.6 * (k2 * on + (1.0 - k2) * 0.3 * 0.5 * len));
            }
        }
    }
    c
}

/// A pane at height `y`, seen at footprint `foot`: how much of it is a partition's frosted band (seed odd: a film at
/// 1.0-1.45 m) and what it lets through (its tint, 92 % of it, none through the band).
pub fn pane_pass(prim: &Prim, y: f32, foot: f32) -> (f32, Vec3f) {
    let band = if prim.seed & 1 == 1 { edge((y - 1.225).abs() - 0.225, foot, LONE, 0.0) } else { 0.0 };
    (band, prim.color * (0.92 * (1.0 - band)))
}

/// The surface of primitive `prim` at the hit, seen along `d` at footprint `foot`; `monitor` is a lit screen's white.
fn prim_look(prim: &Prim, hit: &Hit, foot: f32, monitor: Vec3f) -> Look {
    let pl = prim.local_point(hit.p);
    let nl = prim.local_dir(hit.n);
    let h = prim.half();
    let (u, v, axis) = face_uv(pl, nl);
    let col = prim.color;
    let seed = prim.seed;
    match prim.mat {
        Mat::Laminate => {
            // a fine speckle in the print, the faint grey of use where hands rest (toward the front edge), and on
            // the edges the banding a little darker
            let speck = 1.0 + 0.04 * gl(u, v, 0.002, foot, seed) + 0.03 * fbm(u, v, 0.3, 3, foot, seed ^ 3);
            let used = 1.0 - 0.035 * (fbm(u, v, 0.12, 4, foot, seed ^ 7) + 0.4).clamp(0.0, 1.0) * smooth(-0.1, 0.35, pl.z / h.z.max(0.01));
            let band = if axis != 1 { 0.9 } else { 1.0 };
            satin(clamp01(col * (speck * band * used)), if axis == 1 { 0.045 } else { 0.0 })
        }
        Mat::Veneer => {
            // oak: grain lines along the top's length, wandering, with rays and a slow figure
            let wobble = 0.004 * gl(u, v, 0.3, foot, seed);
            let g = gl(u * 0.03, v + wobble, 0.0025, foot, seed ^ 11) * 0.18 + gl(u * 0.1, v, 0.012, foot, seed ^ 12) * 0.12;
            let figure = fbm(u * 0.25, v, 0.25, 3, foot, seed ^ 13) * 0.1;
            let side = if axis != 1 { 0.85 } else { 1.0 };
            satin(clamp01(col * ((1.0 + g + figure) * side)), if axis == 1 { 0.04 } else { 0.0 })
        }
        Mat::Steel => matte(clamp01(col * (1.0 + 0.05 * gl(u, v, 0.003, foot, seed)))),
        Mat::Fabric => {
            // a plain weave, 1.2 mm threads crossing, and a soft mottle
            let k = lod(0.0024, foot);
            let wv = k * (((u / 0.0012).floor() as i32 + (v / 0.0012).floor() as i32) & 1) as f32;
            let m = 1.0 + 0.12 * (wv - 0.5 * k) + 0.06 * fbm(u, v, 0.2, 3, foot, seed);
            matte(clamp01(col * m))
        }
        Mat::Plastic => matte(clamp01(col * (1.0 + 0.04 * gl(u, v, 0.004, foot, seed)))),
        Mat::MonitorOn | Mat::MonitorOff => {
            // the glass is the front face's middle, inside its bezel (thicker at the bottom)
            let (bx, top, bottom) = (0.008, 0.008, 0.016);
            let front = axis == 2 && nl.z > 0.0;
            let inside = |m: f32| pl.x.abs() < h.x - bx - m && pl.y < h.y - top - m && pl.y > -h.y + bottom + m;
            let k = if !front {
                0.0
            } else if inside(0.5 * foot) {
                1.0
            } else if inside(-0.5 * foot) {
                0.5
            } else {
                0.0
            };
            let housing = col * (1.0 + 0.08 * gl(u, v, 0.003, foot, seed));
            if k == 0.0 {
                return matte(housing);
            }
            let glass = vec3f(0.012, 0.013, 0.015);
            let emit = if prim.mat == Mat::MonitorOn {
                let (gu, gv) = ((pl.x + h.x - bx) / (2.0 * (h.x - bx)), (pl.y + h.y - bottom) / (2.0 * h.y - top - bottom));
                monitor * desktop(gu, gv, 2.0 * h.x, foot, seed) * k
            } else {
                Vec3f::default()
            };
            Look { albedo: mix(housing, glass, k), emit, mirror: 0.04 * k + 0.02 * (1.0 - k), ..Default::default() }
        }
        Mat::Keys => {
            // the top: key caps on a 19 mm pitch in staggered rows, dark gaps between; the rest the case
            if axis == 1 && nl.y > 0.0 {
                let pitch = 0.019;
                let row = ((pl.z + h.z) / pitch).floor();
                let off = [0.0, 0.25, 0.375, 0.625, 0.125, 0.5][(row as i32).rem_euclid(6) as usize] * pitch;
                let fx = ((pl.x + h.x + off) / pitch).fract();
                let fz = ((pl.z + h.z) / pitch).fract();
                let gap = (fx.min(1.0 - fx).min(fz).min(1.0 - fz)) * pitch;
                let g = edge(gap - 0.0012, foot, pitch, 0.25);
                matte(clamp01(mix(col * 1.15, col * 0.35, g)))
            } else {
                matte(col)
            }
        }
        Mat::Paper => {
            // a printed page: lines of type in rows 5 mm apart within margins, some short, faded to their mean far off
            let mut c = col;
            if axis == 1 && nl.y > 0.0 && seed != 0 {
                let (pu, pv) = (pl.x / h.x, pl.z / h.z);
                if pu.abs() < 0.8 && pv.abs() < 0.85 {
                    let pitch = 0.005;
                    let r = ((pl.z + h.z) / pitch).floor();
                    let fr = (pl.z + h.z) / pitch - r;
                    let len = 0.3 + 0.7 * h01(seed ^ (r as i32 as u32).wrapping_mul(2654435761), 3);
                    let word = gl(pl.x * 0.6, r, 0.004, foot, seed) > -0.25;
                    let on = (fr > 0.35 && fr < 0.7 && (pu + 0.8) / 1.6 < len && word) as i32 as f32;
                    let k = lod(pitch, foot);
                    c = c * (1.0 - 0.55 * (k * on + (1.0 - k) * 0.2));
                }
            }
            matte(clamp01(c))
        }
        Mat::Mug => {
            if axis == 1 && nl.y > 0.0 {
                let r = (pl.x * pl.x + pl.z * pl.z).sqrt();
                let inner = smooth(h.x - 0.004 - foot, h.x - 0.004 + foot, r);
                matte(mix(vec3f(0.035, 0.022, 0.014), col, inner))
            } else {
                satin(col, 0.05)
            }
        }
        Mat::Tower => {
            // a dark case; on the front a lighter mesh panel and a power light
            let mut c = col;
            if axis == 2 && nl.z > 0.0 && pl.y > h.y * 0.2 {
                c = col * (1.3 + 0.2 * lod(0.003, foot) * ((((pl.x / 0.0015) as i32 + (pl.y / 0.0015) as i32) & 1) as f32 - 0.5));
            }
            matte(clamp01(c))
        }
        Mat::Melamine => {
            // a tall cabinet's front (seed 2): doors split down the middle and across above the drawers; a low
            // cupboard's (seed 3): two doors; a pedestal's (seed 1): two shallow drawers over a deep one, each with a
            // finger groove under its top; thin dark gaps; others plain
            let mut c = col * (1.0 + 0.02 * gl(u, v, 0.004, foot, seed));
            if axis == 2 && nl.z > 0.0 && (1..=3).contains(&seed) {
                let gap = if seed == 3 {
                    pl.x.abs()
                } else if seed == 1 {
                    let tops = [h.y - 0.13, h.y - 0.26];
                    let g = tops.iter().map(|t| (pl.y - t).abs()).fold(1.0f32, f32::min);
                    let groove = [h.y, h.y - 0.13, h.y - 0.26].iter().map(|t| (pl.y - (t - 0.025)).abs() - 0.004).fold(1.0f32, f32::min);
                    c = c * (1.0 - 0.45 * edge(groove, foot, 0.13, 0.0));
                    g
                } else {
                    let gy = (pl.y - (-h.y + 0.75)).abs();
                    pl.x.abs().min(if pl.y < -h.y + 0.75 { 1.0 } else { gy })
                };
                c = c * (1.0 - 0.75 * edge(gap - 0.0015, foot, 0.4, 0.0));
            }
            matte(clamp01(c))
        }
        Mat::Whiteboard => {
            // the board: white enamel, a few lines of marker (blue, black, red) and the grey ghosts of wiped ones
            let mut c = col;
            if axis == 2 && nl.z > 0.0 && pl.x.abs() < h.x - 0.012 && pl.y.abs() < h.y - 0.012 {
                let ghost = fbm(pl.x, pl.y, 0.25, 4, foot, seed) * 0.05;
                c = c * (1.0 - ghost.max(0.0));
                for k in 0..6u32 {
                    let y0 = h.y - 0.15 - 0.13 * k as f32 - 0.03 * h01(seed, k);
                    let x0 = -h.x + 0.1 + 0.15 * h01(seed, 10 + k);
                    let x1 = x0 + (0.4 + 1.0 * h01(seed, 20 + k)).min(2.0 * h.x - 0.3);
                    if pl.x > x0 && pl.x < x1 {
                        // handwriting: a wandering line with loops, 2 mm wide
                        let s = (pl.x - x0) * 60.0;
                        let wav = 0.012 * (s * 1.7 + 0.8 * (s * 0.37).sin()).sin() + 0.004 * gl(pl.x, 0.0, 0.02, foot, seed ^ k);
                        let gaps = gl(pl.x, k as f32, 0.05, foot, seed ^ (k + 99)) > -0.3;
                        let dist = (pl.y - y0 - wav).abs();
                        let ink = edge(dist - 0.0012, foot, 0.01, 0.06) * gaps as i32 as f32;
                        let pen = [vec3f(0.08, 0.15, 0.45), vec3f(0.05, 0.05, 0.06), vec3f(0.45, 0.06, 0.05)][(h01(seed, 30 + k) * 2.99) as usize];
                        c = mix(c, pen, ink);
                    }
                }
                return Look { albedo: clamp01(c), mirror: 0.05, ..Default::default() };
            }
            matte(vec3f(0.55, 0.56, 0.58))
        }
        Mat::Binder => {
            // a spine (the face toward the room) with a white label
            let mut c = col * (1.0 + 0.05 * gl(u, v, 0.01, foot, seed));
            if axis == 2 && nl.z > 0.0 {
                let label = pl.x.abs() < h.x * 0.6 && (pl.y - h.y * 0.35).abs() < 0.04;
                if label {
                    c = vec3f(0.78, 0.78, 0.74);
                }
                let hole = ((pl.x).powi(2) + (pl.y + h.y * 0.6).powi(2)).sqrt();
                c = c * (1.0 - 0.7 * edge(hole - 0.01, foot, 0.05, 0.0));
            }
            matte(clamp01(c))
        }
        Mat::Wood => {
            let g = gl(u * 0.05, v, 0.003, foot, seed) * 0.12;
            matte(clamp01(col * (1.0 + g)))
        }
        Mat::Glass => {
            let (band, pass) = pane_pass(prim, hit.p.y, foot);
            if band > 0.0 {
                // a frosted film: what lies behind scattered into it (its own light from both sides is about this)
                return Look { albedo: vec3f(0.72, 0.73, 0.73) * band, mirror: 0.04, pass, both: true, ..Default::default() };
            }
            Look { mirror: 0.05, pass, ..Default::default() }
        }
        Mat::Lamp => {
            // its face: the underside, or (seed 1, an LED strip) its front; a lamp switched off a grey diffuser
            if (seed == 1 && nl.z > 0.5) || (seed != 1 && nl.y < -0.5) {
                if col.x + col.y + col.z > 0.0 { Look { emit: col, ..Default::default() } } else { matte(vec3f(0.72, 0.72, 0.7)) }
            } else {
                satin(vec3f(0.6, 0.6, 0.6), 0.04)
            }
        }
        Mat::Paint => {
            let w = weather(Side::Wall, 1.0, 1.0);
            matte(surface(RoomMaterial::Plaster, col, u, v, foot, &w, seed).albedo)
        }
        Mat::Grille => {
            // slots 12 mm wide every 25 mm along the long side, in a 30 mm frame
            let (a, b, ha, hb) = if h.x >= h.z { (pl.x, pl.z, h.x, h.z) } else { (pl.z, pl.x, h.z, h.x) };
            let inside = (ha - a.abs()).min(hb - b.abs()) - 0.03;
            let slot = stripes(a, 0.025, 0.006, foot, 0.48);
            let dark = if axis == 1 { slot * edge(-inside, foot, LONE, 0.0) } else { 0.0 };
            matte(mix(col, vec3f(0.02, 0.02, 0.022), dark))
        }
        Mat::Door => {
            // leaves (seed) across x, each with a lower and an upper raised panel: their mouldings' shade lines
            if axis == 2 && nl.z > 0.0 {
                let n = seed.max(1) as f32;
                let leaf = 2.0 * h.x / n;
                let lx = (pl.x + h.x).rem_euclid(leaf);
                let split = edge(lx.min(leaf - lx) - 0.002, foot, LONE, 0.0);
                let (px, py) = ((lx - 0.5 * leaf).abs(), pl.y + h.y);
                let mid = 0.95;
                let panel = |y0: f32, y1: f32| (px - (0.5 * leaf - 0.12)).max(y0 - py).max(py - y1);
                let d = panel(0.15, mid - 0.08).min(panel(mid + 0.08, 2.0 * h.y - 0.15)).abs();
                let line = edge(d - 0.004, foot, LONE, 0.0);
                return satin(clamp01(col * (1.0 - 0.35 * line - 0.6 * split) * (1.0 + 0.05 * gl(u, v, 0.02, foot, seed))), 0.03);
            }
            matte(col)
        }
        Mat::Slats => {
            let (a, b) = if axis == 0 { (pl.z, pl.y) } else { (pl.x, pl.y) };
            let slat = stripes(a, 0.06, 0.024, foot, 0.8);
            let grain = 1.0 + 0.12 * gl(a * 8.0, b * 0.15, 0.02, foot, seed) + 0.06 * fbm(a * 3.0, b, 0.3, 3, foot, seed ^ 5);
            matte(clamp01(mix(vec3f(0.015, 0.014, 0.013), col * grain, slat)))
        }
        Mat::Chrome => Look { albedo: col * 0.3, mirror: 0.5, ..Default::default() },
        Mat::Rack => matte(col),
        Mat::Leaf => {
            // a midrib along the leaf, the tone of each leaf a little its own
            let rib = edge(pl.z.abs() - 0.0015, foot, LONE, 0.0);
            let tone = 1.0 + 0.25 * (h01(seed, 1) - 0.5) + 0.1 * gl(pl.x, pl.z, 0.05, foot, seed);
            satin(clamp01(col * tone * (1.0 + 0.5 * rib)), 0.03)
        }
        Mat::Books => {
            // spines 16-48 mm wide (cells of 32 mm whose sides wander), each its colour and height under the shelf
            // above, dark gaps
            if axis == 2 && nl.z > 0.0 {
                let x = pl.x + h.x;
                const P: f32 = 0.032;
                let side = |k: i32| (k as f32 + 0.48 * (h01(seed, k as u32) - 0.5)) * P;
                let mut k = (x / P).floor() as i32;
                if x < side(k) {
                    k -= 1;
                } else if x >= side(k + 1) {
                    k += 1;
                }
                let (lo, hi) = (side(k), side(k + 1));
                let hk = crate::noise::hash3_u32(k, 1, 2, seed);
                let top = h.y - 0.07 * h01(hk, 1);
                let pal = [vec3f(0.5, 0.08, 0.06), vec3f(0.05, 0.1, 0.3), vec3f(0.75, 0.73, 0.68), vec3f(0.06, 0.06, 0.06), vec3f(0.1, 0.3, 0.14), vec3f(0.6, 0.45, 0.1), vec3f(0.3, 0.3, 0.32)];
                let c = pal[(h01(hk, 2) * 6.99) as usize];
                let gap = edge((x - lo).min(hi - x) - 0.0015, foot, 0.03, 0.08);
                let above = 1.0 - edge(pl.y - top, foot, LONE, 0.0);
                let label = (pl.y - (top - 0.05)).abs() < 0.012;
                let spine = if label { vec3f(0.8, 0.78, 0.7) } else { c * (1.0 + 0.05 * gl(u, v, 0.01, foot, hk)) };
                let dark = vec3f(0.02, 0.02, 0.02);
                return matte(clamp01(mix(mix(spine, dark, gap), dark, above)));
            }
            matte(vec3f(0.8, 0.78, 0.72))
        }
    }
}

/// A raised floor's laminate: a plastic's mirror head on (F0), and the spread of its tiles' tilts and its surface's
/// fine relief (the half vector's width at half height, radians), from the lights' streaks on the dark server room's
/// floor in its photograph (4 s at f/4.5, 22 mm): a server's four pairs of lights mirrored 1.5-2 m past the floor
/// point, 5.5 m from the eye, the eye meeting the floor 22 degrees down: each column of four mirrors as one streak
/// 3 mrad wide (2 x the spread x that sine x 1.5-2 / 5.5) and merged along its length (2 x the spread x 1.5-2 / 5.5,
/// against its lights' 5-16 mrad apart).
const RAISED_F0: f32 = 0.05;
const RAISED_BLUR: f32 = 0.012;

/// A floor of kind `f` and base colour `c` at (x, z): its albedo and its sheen (or its mirror).
fn floor(f: Floor, c: Vec3f, st: &super::scene::Style, x: f32, z: f32, foot: f32, seed: u32) -> Look {
    let w = weather(Side::Floor, 1.0, f32::INFINITY);
    match f {
        Floor::Checker => satin(checker(x, z, foot, c, st.tone2, st.cell, seed), 0.05),
        Floor::Carpet => matte(carpet(x, z, foot, c, seed)),
        Floor::Tile => satin(tile(x, z, foot, c, seed), 0.05),
        Floor::Planks => satin(surface(RoomMaterial::Planks, c, x, z, foot, &w, seed).albedo, 0.035),
        Floor::Concrete => satin(surface(RoomMaterial::PolishedConcrete, c, x, z, foot, &w, seed).albedo, 0.03),
        Floor::Raised => Look { albedo: tile(x, z, foot, c, seed), mirror: RAISED_F0, blur: RAISED_BLUR, ..Default::default() },
    }
}

/// The look of whatever `hit` met along `d` at footprint `foot` (its widest, across a slanted surface; `tall` more
/// along the vertical, for a blurred mirror's ray); `monitor` is a lit screen's radiance. `racks` false leaves out a rack's own light (its status lights, the light round them),
/// for a caller that takes it from the racks' faces' panels and would throw it away.
pub fn look(scene: &Scene, hit: &Hit, d: Vec3f, foot: f32, tall: f32, monitor: Vec3f, seed: u32, racks: bool) -> Look {
    let s = scene.size;
    let st = &scene.style;
    let p = hit.p;
    match hit.what {
        What::Prim(i) => {
            let prim = &scene.prims[i as usize];
            if prim.mat == Mat::Rack {
                let (pl, nl, dl) = (prim.local_point(p), prim.local_dir(hit.n), prim.local_dir(d));
                let unit = if racks { scene.racks.nits } else { 0.0 };
                let lk = super::server::look(&scene.racks, prim, pl, nl, dl, foot, tall, hit.t, unit);
                return Look { bend: if lk.bend == Vec3f::default() { lk.bend } else { prim.world_dir(lk.bend) }, ..lk };
            }
            prim_look(prim, hit, foot, monitor)
        }
        What::Floor => match st.zone {
            Some((lo, hi, f, c)) if p.x > lo.x && p.x < hi.x && p.z > lo.y && p.z < hi.y => floor(f, c, st, p.x, p.z, foot, seed ^ 0x2f),
            _ => floor(st.floor, st.floor_tone, st, p.x, p.z, foot, seed),
        },
        What::Ceiling => match st.tiles {
            Some(o) => matte(ceiling_tiles(p.x, p.z, foot, o, seed, st.ceiling)),
            None => {
                let seam = p.x.min(s.x - p.x).min(p.z).min(s.z - p.z);
                let w = weather(Side::Ceiling, seam, f32::INFINITY);
                matte(surface(RoomMaterial::Plaster, st.ceiling, p.x, p.z, foot, &w, seed ^ 0xce).albedo)
            }
        },
        What::Wall(k) => {
            let u = if k == 0 || k == 2 { p.x } else { p.z };
            let w = weather(Side::Wall, p.y, s.y - p.y);
            let plaster = surface(RoomMaterial::Plaster, st.wall, u, p.y, foot, &w, seed ^ (k as u32 * 77)).albedo;
            // the skirting 90 mm high, its top lip a little darker
            let skirt = 1.0 - edge(0.09 - p.y, foot, LONE, 0.0);
            let lip = edge((p.y - 0.088).abs() - 0.002, foot, LONE, 0.0);
            matte(mix(plaster, st.skirting * (1.0 - 0.3 * lip), skirt))
        }
        What::Frame(_, albedo) => matte(albedo),
        What::Panel(i) => {
            // the diffuser or the louvre, in a 14 mm white frame; footprint-filtered at its outline
            let pnl = scene.panels[i as usize];
            let (dx, dz) = (p.x - pnl.center.x, p.z - pnl.center.z);
            let e = (dx.abs() - pnl.half.x).max(dz.abs() - pnl.half.y);
            let face = 1.0 - edge(-0.014 - e, foot, LONE, 0.0);
            let frame = 1.0 - edge(-e, foot, LONE, 0.0);
            let albedo = mix(if st.tiles.is_some() { CEILING } else { st.ceiling }, vec3f(0.85, 0.85, 0.85), frame - face);
            let k = if pnl.troffer { troffer(dx, dz, foot) } else { 1.0 };
            // switched off: the diffuser's grey (a troffer's dark louvre)
            let off = if pnl.radiance.x + pnl.radiance.y + pnl.radiance.z > 0.0 { 0.0 } else if pnl.troffer { 0.3 } else { 0.72 };
            Look { albedo: albedo * (1.0 - face) + vec3f(off, off, off) * face, emit: pnl.radiance * (face * k), ..Default::default() }
        }
        What::Pane(..) => Look::default(),
    }
}
