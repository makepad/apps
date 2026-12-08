//! A parking deck's painted marks (`RoomColumns::level`): the bay numbers stencilled on its columns and the level's
//! mark on its walls, in the painted band's colour, worn with the room. They are paint on the surface (the surface's
//! own shade under them, the room's light on them), not lights.
//!
//! The glyphs are stencil numerals drawn here as filled boxes (seven bars with the stencil's gaps where they meet,
//! no font), laid in one strip and rastered once by the pattern lights' fill rasteriser (`pattern::Stencil`); a
//! lookup reads the strip filtered over its footprint, so a mark far off is its mean and never shimmers.
//!
//! Where they go, in the room's own metres: each column's number on its four faces, NUMERAL_M tall (less where the
//! face is too narrow for it) round COLUMN_MARK_Y over the floor (higher where the band reaches up to there),
//! consecutive along each row of columns in threes (a bay each side of the column and one under it: 1, 4, 7 .. down
//! the first row, on from there in the next); the level mark (`P` and the level) LEVEL_M tall round LEVEL_MARK_Y (over
//! the band and under the ceiling) on every closed wall, every WALL_MARK_STEP along it from half of that off the
//! wall's middle (so the middle of a wall, where a way out is, stays clear).
//!
//! Cost per lookup on a column or a wall: a height test; inside a mark's box a glyph's cell, one filtered read of
//! the strip (1 to 8 bilinear taps) and one band-limited FBM for the paint's wear. The strip is rastered once per
//! run, shared by every room.
//!
//! A car park's bays on a roof's deck (`RoomParams::bays`, `Bays`) are the same paint on the floor: the stalls' lines
//! and the aisles' arrows, drawn as shapes (a line a band, an arrow its distance) box-filtered over the footprint, with
//! the cars' marks under and over them: the tyres' rubber along each aisle and in arcs into the stalls, oil under about
//! a third of the stalls (`room_material::stain`, as a parking deck's), and a cast iron drain grate in the aisles.
//! Cost per floor lookup: a few bands; in an aisle the arcs of the seven stalls each side round the point (a hash
//! each), in a stall row the stains of the three stalls round it.
use makepad_draw::*;

use super::params::{RoomBays, RoomPlant};
use super::pattern::Stencil;
use super::patterns::{fbm, gl, gn, h01, smooth};
use super::room_material::{self, Surface};
use super::room_plant::{bars, out_of};
use super::runway::RunwayLights;
use crate::noise::hash3_u32;
use crate::sky::luminance;

/// The glyphs' strip: each in a cell CELL_W x CELL_H units (the glyph 60 x 100 in it), rastered at RASTER_PER_UNIT
/// texels a unit.
const CELL_W: f32 = 72.0;
const CELL_H: f32 = 110.0;
const GLYPH_H: f32 = 100.0;
const RASTER_PER_UNIT: f32 = 0.6;
/// The glyphs in strip order.
const GLYPHS: &str = "0123456789-P";
/// The marks' sizes and heights over the floor, and the step between the walls' marks, metres.
const NUMERAL_M: f32 = 0.28;
const COLUMN_MARK_Y: f32 = 1.5;
const LEVEL_M: f32 = 0.6;
const LEVEL_MARK_Y: f32 = 1.75;
const WALL_MARK_STEP: f32 = 16.0;
/// How much of a column's face a number takes at most, and the gap kept between a mark and the band or the ceiling,
/// metres.
const FACE_SHARE: f32 = 0.9;
const MARK_CLEAR_M: f32 = 0.1;
/// The bars a numeral is drawn from, units in its 60 x 100 box (x0, y0, x1, y1, y down): top, top right, bottom
/// right, bottom, bottom left, top left, middle; and the bars of each glyph.
const BARS: [[f32; 4]; 7] = [
    [3.0, 0.0, 57.0, 13.0],
    [47.0, 16.0, 60.0, 47.0],
    [47.0, 53.0, 60.0, 84.0],
    [3.0, 87.0, 57.0, 100.0],
    [0.0, 53.0, 13.0, 84.0],
    [0.0, 16.0, 13.0, 47.0],
    [16.0, 43.5, 44.0, 56.5],
];
const GLYPH_BARS: [&[usize]; 12] = [
    &[0, 1, 2, 3, 4, 5],
    &[1, 2],
    &[0, 1, 6, 4, 3],
    &[0, 1, 6, 2, 3],
    &[5, 6, 1, 2],
    &[0, 5, 6, 2, 3],
    &[0, 5, 6, 4, 2, 3],
    &[0, 1, 2],
    &[0, 1, 2, 3, 4, 5, 6],
    &[0, 1, 2, 3, 5, 6],
    &[6],
    &[0, 1, 5, 4, 6],
];

/// The strip's SVG: each glyph's bars as filled rects in its cell.
fn strip_svg() -> String {
    let (w, h) = (CELL_W * GLYPHS.len() as f32, CELL_H);
    let (ox, oy) = (0.5 * (CELL_W - 60.0), 0.5 * (CELL_H - GLYPH_H));
    let mut body = String::new();
    for (g, bars) in GLYPH_BARS.iter().enumerate() {
        for &b in *bars {
            let [x0, y0, x1, y1] = BARS[b];
            // the dash is the middle bar run wider
            let (x0, x1) = if g == 10 { (6.0, 54.0) } else { (x0, x1) };
            body.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#ffffff\"/>",
                g as f32 * CELL_W + ox + x0,
                oy + y0,
                x1 - x0,
                y1 - y0
            ));
        }
    }
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">{body}</svg>")
}

/// The glyphs' strip, rastered the first time a room has marks.
fn strip() -> &'static Stencil {
    static STRIP: std::sync::OnceLock<Stencil> = std::sync::OnceLock::new();
    STRIP.get_or_init(|| Stencil::new(&strip_svg(), CELL_W * GLYPHS.len() as f32 * RASTER_PER_UNIT, CELL_H * RASTER_PER_UNIT))
}

/// The room's marks: the glyphs' strip, the level's text, each part's number (empty: none) with its height (metres),
/// the heights the columns' and the walls' marks are centred on, and the paint.
#[derive(Debug)]
pub(crate) struct Marks {
    stencil: &'static Stencil,
    level: Vec<usize>,
    numbers: Vec<(Vec<usize>, f32)>,
    column_y: f32,
    wall_y: f32,
    paint: Vec3f,
    wear: f32,
}

/// A number's or a text's glyphs, as indices into the strip.
fn glyphs(text: &str) -> Vec<usize> {
    text.chars().filter_map(|c| GLYPHS.find(c)).collect()
}

impl Marks {
    /// The marks of level `level` in paint `paint` worn by `wear`, for the parts whose middles (x, z) are
    /// `columns` (None: not a column), each `face` metres wide, under a band `band` metres high in a room `height`
    /// metres high.
    pub(crate) fn new(level: i32, paint: Vec3f, wear: f32, columns: &[Option<(f32, f32)>], face: f32, band: f32, height: f32) -> Marks {
        let lines = |pick: fn(&(f32, f32)) -> f32| {
            let mut at: Vec<f32> = columns.iter().flatten().map(pick).collect();
            at.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            at.dedup_by(|a, b| (*a - *b).abs() < 1.0e-3);
            at
        };
        let (xs, zs) = (lines(|c| c.0), lines(|c| c.1));
        let index = |at: &[f32], v: f32| at.iter().position(|a| (a - v).abs() < 1.0e-3).unwrap_or(0);
        // a number as tall as NUMERAL_M where its glyphs fit across the face, else as tall as they do
        let numbers: Vec<(Vec<usize>, f32)> = columns
            .iter()
            .map(|c| {
                let text = c.map_or(Vec::new(), |(x, z)| glyphs(&(1 + 3 * index(&zs, z) + 3 * zs.len() * index(&xs, x)).to_string()));
                let size = NUMERAL_M.min(FACE_SHARE * face * GLYPH_H / (CELL_W * text.len().max(1) as f32));
                (text, size)
            })
            .collect();
        let tallest = numbers.iter().map(|n| n.1).fold(0.0, f32::max);
        let column_y = COLUMN_MARK_Y.max(band + MARK_CLEAR_M + 0.5 * tallest);
        let wall_y = LEVEL_MARK_Y.max(band + MARK_CLEAR_M + 0.5 * LEVEL_M).min(height - MARK_CLEAR_M - 0.5 * LEVEL_M);
        Marks { stencil: strip(), level: glyphs(&format!("P{level}")), numbers, column_y, wall_y, paint, wear }
    }

    /// How much of `text`, `size` metres tall, centred on (0, `mid`), covers the point `s` metres to its right and
    /// `h` metres up, for a footprint `foot` metres; 0 outside its box.
    fn cover(&self, text: &[usize], size: f32, mid: f32, s: f32, h: f32, foot: f32) -> f32 {
        let unit = size / GLYPH_H;
        let half_w = 0.5 * CELL_W * text.len() as f32 * unit;
        if text.is_empty() || (h - mid).abs() > 0.5 * CELL_H * unit || s.abs() > half_w {
            return 0.0;
        }
        let x = (s + half_w) / unit;
        let g = ((x / CELL_W).floor() as usize).min(text.len() - 1);
        let u = (text[g] as f32 * CELL_W + (x - g as f32 * CELL_W)) * RASTER_PER_UNIT;
        let v = (0.5 * CELL_H - (h - mid) / unit) * RASTER_PER_UNIT;
        // (held within a cell: a footprint wider than that would read the strip's next glyph)
        let f = (foot / unit * RASTER_PER_UNIT).min(CELL_W * RASTER_PER_UNIT);
        self.stencil.cover(u, v, f, f)
    }

    /// `surface` (of colour `base`) under the paint where `cover` of it is painted: the paint keeps the surface's own
    /// shade (as the band does) and flakes off in patches as the room wears, at (`u`, `v`) metres on it.
    fn painted(&self, surface: Surface, base: Vec3f, cover: f32, u: f32, v: f32, foot: f32, seed: u32) -> Surface {
        if !(cover > 0.0) {
            return surface;
        }
        paint_over(surface, base, self.paint, self.wear, cover, u, v, foot, seed)
    }

    /// Column part `i`'s face at `pos` (facing `normal`), `height` over the floor, its middle (x, z).
    pub(crate) fn on_column(&self, surface: Surface, base: Vec3f, i: usize, middle: (f32, f32), pos: Vec3f, normal: Vec3f, height: f32, foot: f32) -> Surface {
        let Some((text, size)) = self.numbers.get(i) else { return surface };
        if text.is_empty() || (height - self.column_y).abs() > *size {
            return surface;
        }
        // to the right as one faces the face
        let right = vec3f(normal.z, 0.0, -normal.x);
        let s = (pos.x - middle.0) * right.x + (pos.z - middle.1) * right.z;
        let cover = self.cover(text, *size, self.column_y, s, height, foot);
        self.painted(surface, base, cover, s, height, foot, 0x6c8e_9cf5 ^ i as u32)
    }

    /// A wall facing `normal` (into the room) at `pos`, `height` over the floor; the wall runs from `lo` to `hi`
    /// along its own axis (x for the north and south walls, z for the others).
    pub(crate) fn on_wall(&self, surface: Surface, base: Vec3f, pos: Vec3f, normal: Vec3f, (lo, hi): (f32, f32), height: f32, foot: f32) -> Surface {
        if (height - self.wall_y).abs() > LEVEL_M {
            return surface;
        }
        let (along, sign) = if normal.z.abs() > 0.5 { (pos.x, normal.z.signum()) } else { (pos.z, -normal.x.signum()) };
        let middle = 0.5 * (lo + hi) + 0.5 * WALL_MARK_STEP;
        let at = middle + WALL_MARK_STEP * ((along - middle) / WALL_MARK_STEP).round();
        if at < lo + 1.0 || at > hi - 1.0 {
            return surface;
        }
        let s = (along - at) * sign;
        let cover = self.cover(&self.level, LEVEL_M, self.wall_y, s, height, foot);
        self.painted(surface, base, cover, along, height, foot, 0x2545_f491)
    }
}

/// `surface` (of colour `base`) under `paint` where `cover` of it is painted: the paint keeps the surface's own shade
/// (as the band does) and flakes off in patches as `wear` grows, at (`u`, `v`) metres on it.
#[allow(clippy::too_many_arguments)]
fn paint_over(surface: Surface, base: Vec3f, paint: Vec3f, wear: f32, cover: f32, u: f32, v: f32, foot: f32, seed: u32) -> Surface {
    if !(cover > 0.0) {
        return surface;
    }
    let flakes = smooth(0.15, 0.35, fbm(u, v, 0.06, 3, foot, seed)) * wear;
    let cover = cover * (1.0 - 0.7 * flakes);
    let shade = (luminance(surface.albedo) / luminance(base).max(1.0e-3)).clamp(0.3, 1.25);
    Surface { albedo: surface.albedo + (paint * shade - surface.albedo) * cover, ..surface }
}

/// A band `half` either side of 0 at `x`, box-filtered over `foot`.
fn band(x: f32, half: f32, foot: f32) -> f32 {
    let w = foot.max(1.0e-6);
    let lo = (x - 0.5 * w).max(-half);
    let hi = (x + 0.5 * w).min(half);
    ((hi - lo) / w).clamp(0.0, 1.0)
}

/// A tyre's track: how far its two tyres stand either side of the car's middle, and a track's half width (m).
const TRACK_HALF: f32 = 0.78;
const TYRE_HALF: f32 = 0.1;
/// How dark the tyres' rubber makes a worn track at most (on a track and in an arc into a stall), and the aisle's lane
/// between the tracks, at full use.
const TRACK_RUBBER: f32 = 0.5;
const LANE_RUBBER: f32 = 0.1;
/// The arcs' radii (m) the tyres turn into a stall on.
const ARC_RADIUS_MIN: f32 = 4.5;
const ARC_RADIUS_MAX: f32 = 6.0;
/// The aisles' arrows: the shaft's back end and its half width, the head's base, its half width there and its tip,
/// metres along and across the arrow from its middle.
const ARROW_TAIL: f32 = -1.6;
const ARROW_SHAFT: f32 = 0.11;
const ARROW_BASE: f32 = 0.4;
const ARROW_WING: f32 = 0.45;
const ARROW_TIP: f32 = 1.4;
/// A drain grate's frame (half along, half across), the frame's width, its bars' pitch and width (m), and the iron's
/// and the dark slots' albedo.
const GRATE_HALF: (f32, f32) = (0.3, 0.225);
const GRATE_FRAME: f32 = 0.04;
const GRATE_PITCH: f32 = 0.035;
const GRATE_BAR: f32 = 0.012;
const GRATE_IRON: f32 = 0.09;
const GRATE_SLOT: f32 = 0.02;
/// How far round a drain the deck falls toward it (m), and how much lower that makes it for the wet patches.
const DRAIN_FALL_M: f32 = 2.0;
const DRAIN_FALL: f32 = 0.08;

/// A car park's bays on a roof's deck (`RoomBays`), in the room's frame: (across, along) a floor point is the first
/// aisle's middle's way across (east, or north) and the aisles' way along.
#[derive(Debug)]
pub(crate) struct Bays {
    north_south: bool,
    mid: Vec3f,
    offset: f32,
    aisle: f32,
    stall_w: f32,
    stall_d: f32,
    line: f32,
    paint: Vec3f,
    arrows: f32,
    drains: f32,
    used: f32,
    wear: f32,
    seed: u32,
    /// Where along the aisles the stalls' lines, the arrows and the drains start (from the seed).
    shift: (f32, f32, f32),
}

impl Bays {
    /// The bays of `b` on the floor of a room whose middle is `mid`, worn by `wear`.
    pub(crate) fn new(b: &RoomBays, mid: Vec3f, wear: f32) -> Bays {
        let h = hash3_u32(b.seed as i32, 0x6261, 0x7973, 0x2a);
        Bays {
            north_south: b.north_south(),
            mid,
            offset: b.offset_m,
            aisle: b.aisle_m,
            stall_w: b.stall_w_m,
            stall_d: b.stall_d_m,
            line: b.line_m,
            paint: vec3f(b.paint[0], b.paint[1], b.paint[2]),
            arrows: b.arrows_m,
            drains: b.drains_m,
            used: b.used,
            wear,
            seed: h,
            shift: (b.stall_w_m * h01(h, 1), b.arrows_m * h01(h, 2), b.drains_m * (0.25 + 0.5 * h01(h, 3))),
        }
    }

    /// A floor point's (across, along).
    fn frame(&self, pos: Vec3f) -> (f32, f32) {
        if self.north_south {
            (pos.x - self.mid.x - self.offset, pos.z - self.mid.z)
        } else {
            (self.mid.z - pos.z - self.offset, pos.x - self.mid.x)
        }
    }

    /// An aisle and its two stall rows across (m).
    fn module(&self) -> f32 {
        self.aisle + 2.0 * self.stall_d
    }

    /// The nearest drain's offset (along, across) from a point `l` along aisle-middle offset `q`, or None without drains.
    fn drain(&self, l: f32, q: f32) -> Option<(f32, f32)> {
        (self.drains > 0.0).then(|| {
            let i = ((l - self.shift.2) / self.drains).round();
            (l - (self.shift.2 + i * self.drains), q)
        })
    }

    /// How much lower the slab lies at floor point `pos` for its wet patches (`room_material::wet_patches`): it falls
    /// toward each drain over the last DRAIN_FALL_M round it.
    pub(crate) fn fall(&self, pos: Vec3f) -> f32 {
        let (a, l) = self.frame(pos);
        let m = self.module();
        let q = a - m * (a / m).round();
        match self.drain(l, q) {
            Some((dl, dq)) => DRAIN_FALL * (1.0 - smooth(0.0, DRAIN_FALL_M, (dl * dl + dq * dq).sqrt())),
            None => 0.0,
        }
    }

    /// The floor's `surface` (its colour `base`) at `pos` for a footprint `foot` under the bays' marks.
    pub(crate) fn on_floor(&self, surface: Surface, base: Vec3f, pos: Vec3f, foot: f32) -> Surface {
        let (a, l) = self.frame(pos);
        let m = self.module();
        let k = (a / m).round();
        let q = a - k * m;
        let half_aisle = 0.5 * self.aisle;
        let into = q.abs() - half_aisle;
        let side = if q < 0.0 { -1.0 } else { 1.0 };
        // (the aisles run one way in turn)
        let way = if (k as i32).rem_euclid(2) == 0 { 1.0 } else { -1.0 };
        let mut s = surface;
        let j = ((l - self.shift.0) / self.stall_w).floor();
        // oil under about a third of the stalls: the engine's drips near the aisle under a car backed in, near the back
        // under one nosed in, drawn out a little along the stall
        if into > -0.5 && self.used > 0.0 {
            let (mut soaked, mut wicked) = (0.0f32, 0.0f32);
            for jj in [j - 1.0, j, j + 1.0] {
                let h = hash3_u32(k as i32, jj as i32, side as i32 * 7, self.seed ^ 0x0115);
                if h01(h, 1) >= 1.0 / 3.0 {
                    continue;
                }
                let deep = if h01(h, 2) < 0.5 { 1.1 } else { self.stall_d - 1.2 } + 0.3 * h01(h, 9);
                let mid = self.shift.0 + (jj + 0.5) * self.stall_w + 0.25 * (2.0 * h01(h, 3) - 1.0);
                let core = 0.2 + 0.25 * h01(h, 4);
                let spread = core * (2.0 + h01(h, 5));
                let smear = if h01(h, 6) < 0.4 { 1.5 + h01(h, 7) } else { 1.0 };
                // (held inside its stall row: from the aisle's edge in front, where this loop starts, to the line its
                // back shares with the next row, past which that row's own stains are drawn; drawn out further it was
                // cut along both in straight lines)
                let room = (deep + 0.45).min(self.stall_d - deep - 0.05).max(0.1);
                let smear = smear.min(room / (1.5 * spread));
                if let Some((c, w)) = room_material::stain(pos.x, pos.z, (into - deep) / smear, l - mid, core, spread, h, foot) {
                    soaked = soaked.max(c);
                    wicked = wicked.max(w);
                }
            }
            let (soaked, wicked) = (soaked * self.used, wicked * self.used);
            if soaked > 0.0 || wicked > 0.0 {
                let tint = vec3f(1.0, 1.0 - 0.04 * wicked, 1.0 - 0.1 * wicked);
                let shade = (1.0 - 0.6 * soaked) * (1.0 - 0.25 * wicked);
                s.albedo = vec3f(s.albedo.x * tint.x, s.albedo.y * tint.y, s.albedo.z * tint.z) * shade;
                s.gloss *= 1.0 - 0.6 * soaked.max(0.5 * wicked);
            }
        }
        // the stalls' own grime where the cars stand: drips and the dirt off their tyres, darker in each stall's middle
        if into > 0.0 && self.used > 0.0 {
            let off = l - self.shift.0 - (j + 0.5) * self.stall_w;
            let stood = smooth(0.3, 1.2, into) * smooth(0.3, 1.2, self.stall_d - into) * smooth(0.15, 0.7, 0.5 * self.stall_w - off.abs());
            let h = hash3_u32(k as i32, j as i32, side as i32 * 5, self.seed ^ 0x51);
            let grime = stood * (0.4 + 0.6 * h01(h, 1)) * (0.7 + 0.3 * gl(l, q, 1.2, foot, self.seed ^ 0x52));
            s.albedo = s.albedo * (1.0 - 0.16 * self.used * grime);
        }
        // the paint: the stalls' lines across their rows and the line their backs share, an arrow in the aisle
        let mut cover = 0.0f32;
        if into > -self.line {
            let off = l - self.shift.0 - self.stall_w * ((l - self.shift.0) / self.stall_w).round();
            let row = band(into - 0.5 * self.stall_d, 0.5 * self.stall_d, foot);
            cover = cover.max(band(off, 0.5 * self.line, foot) * row);
            cover = cover.max(band(q.abs() - 0.5 * m, 0.5 * self.line, foot));
        }
        if self.arrows > 0.0 && into < 0.0 {
            let i = ((l - self.shift.1) / self.arrows).round();
            let x = (l - self.shift.1 - i * self.arrows) * way;
            let y = q.abs();
            // (box-filtered over the footprint as the lines are: the shaft a band along by a band across, the head a
            // band along by a band across as wide as the head is there, so a far arrow keeps its paint's mean)
            let shaft = band(x - 0.5 * (ARROW_TAIL + ARROW_BASE), 0.5 * (ARROW_BASE - ARROW_TAIL), foot) * band(y, ARROW_SHAFT, foot);
            let slope = ARROW_WING / (ARROW_TIP - ARROW_BASE);
            let wing = slope * (ARROW_TIP - x).clamp(0.0, ARROW_TIP - ARROW_BASE);
            let head = band(x - 0.5 * (ARROW_BASE + ARROW_TIP), 0.5 * (ARROW_TIP - ARROW_BASE), foot) * band(y, wing, foot);
            cover = cover.max((shaft + head).min(1.0));
        }
        if cover > 0.0 {
            // (the paint worn where the tyres cross a line's end at the aisle)
            let worn = self.wear * (1.0 + 0.8 * (1.0 - smooth(0.0, 1.5, into)) * self.used);
            s = paint_over(s, base, self.paint, worn.min(1.0), cover, pos.x, pos.z, foot, self.seed ^ 0x9a17);
            s.gloss *= 1.0 - 0.2 * cover;
        }
        // the tyres' rubber: two tracks along the aisle round its wandering middle, and arcs into the stalls
        if self.used > 0.0 && into < 1.0 {
            let c = 0.35 * gn(l / 12.0, 7.1 * k, self.seed ^ 0x7e);
            let track = band(q - c - TRACK_HALF, TYRE_HALF, foot).max(band(q - c + TRACK_HALF, TYRE_HALF, foot));
            let lane = 1.0 - smooth(0.6, 1.3, (q - c).abs());
            let streaks = (0.55 + 0.45 * gl(l, q, 2.5, foot, self.seed ^ 0x7f) + 0.3 * gl(l, q * 4.0, 0.7, foot, self.seed ^ 0x80)).clamp(0.0, 1.0);
            let mut rubber = TRACK_RUBBER * track * streaks + LANE_RUBBER * lane;
            for sigma in [-1.0f32, 1.0] {
                let qc = sigma * half_aisle;
                // (an arc runs from its entry back `radius` along the way the aisle runs: only the stalls whose entry
                // lies from a metre behind the point to the widest arc's reach ahead of it can reach it)
                let (near, far) = if way > 0.0 { (l - 1.0, l + ARC_RADIUS_MAX + 0.2) } else { (l - ARC_RADIUS_MAX - 0.2, l + 1.0) };
                let first = (((near - self.shift.0) / self.stall_w - 0.5).floor() as i32).max(j as i32 - 3);
                let last = (((far - self.shift.0) / self.stall_w - 0.5).ceil() as i32).min(j as i32 + 3);
                for jj in first..=last {
                    let h = hash3_u32(k as i32, jj, sigma as i32 * 3, self.seed ^ 0x7a);
                    if h01(h, 1) >= 0.6 {
                        continue;
                    }
                    let radius = ARC_RADIUS_MIN + (ARC_RADIUS_MAX - ARC_RADIUS_MIN) * h01(h, 2);
                    let entry = self.shift.0 + (jj as f32 + 0.5) * self.stall_w;
                    let (dl, dq) = (l - (entry - way * radius), q - qc);
                    let (u, v) = (dl * way, -dq * sigma);
                    if u < -0.2 || v < -0.2 || u > radius + 1.0 || v > radius + 1.0 {
                        continue;
                    }
                    let rho = (dl * dl + dq * dq).sqrt();
                    let tyres = band(rho - radius + TRACK_HALF, 0.8 * TYRE_HALF, foot).max(band(rho - radius - TRACK_HALF, 0.8 * TYRE_HALF, foot));
                    if tyres > 0.0 {
                        let t = u.atan2(v) / std::f32::consts::FRAC_PI_2;
                        let strength = smooth(0.1, 0.7, t) * (0.6 + 0.4 * h01(h, 3)) * (0.6 + 0.4 * gl(dl, dq, 0.8, foot, h).abs());
                        rubber = rubber.max(TRACK_RUBBER * tyres * strength);
                    }
                }
            }
            let rubber = rubber * self.used;
            s.albedo = s.albedo * (1.0 - rubber);
            s.gloss *= 1.0 + 0.5 * rubber;
        }
        // a drain grate in the aisle's middle: its frame, its bars over the dark slots, dirt round it
        if let Some((dl, dq)) = self.drain(l, q).filter(|_| into < 0.0) {
            let r = (dl * dl + dq * dq).sqrt();
            if r < 1.0 {
                let dirt = 1.0 - smooth(0.25, 0.9, r);
                s.albedo = s.albedo * (1.0 - 0.3 * dirt * self.used.max(0.3));
                let (ha, hq) = GRATE_HALF;
                let frame = band(dl, ha, foot) * band(dq, hq, foot);
                if frame > 0.0 {
                    let inner = band(dl, ha - GRATE_FRAME, foot) * band(dq, hq - GRATE_FRAME, foot);
                    let bar = bars(dl, GRATE_PITCH, GRATE_BAR, foot);
                    let iron = vec3f(GRATE_IRON, 0.85 * GRATE_IRON, 0.75 * GRATE_IRON) * (1.0 + 0.3 * gl(dl, dq, 0.15, foot, self.seed ^ 0x6d));
                    let grate = iron * (1.0 - inner) + Vec3f::all(GRATE_SLOT + (GRATE_IRON - GRATE_SLOT) * bar) * inner;
                    s.albedo = s.albedo + (grate - s.albedo) * frame;
                    s.gloss *= 1.0 - 0.7 * frame;
                }
            }
        }
        s
    }
}

/// A helipad's paint (after the owner's helipad model: a white border round the square, the touchdown circle, the H
/// and a thin cross through the middle): the border HELIPAD_BORDER_M wide inside the square's edge, the circle's
/// outer radius HELIPAD_CIRCLE of the side and HELIPAD_RING_M wide, the H HELIPAD_H of the side tall (ICAO's 3 m H's
/// proportions: 0.6 of its height wide, its strokes 0.13 of it), the cross HELIPAD_CROSS_M wide.
const HELIPAD_BORDER_M: f32 = 0.5;
const HELIPAD_CIRCLE: f32 = 0.375;
const HELIPAD_RING_M: f32 = 0.5;
const HELIPAD_H: f32 = 0.2;
const HELIPAD_CROSS_M: f32 = 0.15;
/// The pad's paint: a road paint's white, as the bays' lines.
const HELIPAD_PAINT: [f32; 3] = [0.72, 0.72, 0.69];

/// A helipad on a roof's deck (`RoomPlant` of kind "helipad"): its middle at the item's place, the H's legs along the
/// way it faces, a square `length_m` on a side; its paint (`on_floor`) and its ring of green perimeter lights on short
/// stalks, `count` a side (runway.rs `RunwayLights::helipad`, seen, pooled and mirrored as a runway's lights are).
/// Cost per floor lookup: a box test, then a few bands.
#[derive(Debug)]
pub(crate) struct Helipad {
    centre: Vec3f,
    along: Vec3f,
    across: Vec3f,
    half: f32,
    wear: f32,
    seed: u32,
    pub(crate) lights: RunwayLights,
}

impl Helipad {
    /// The helipad `item` on the floor (at height `floor_y`, the eye `eye` over it) of a room whose middle is `mid`,
    /// worn by `wear`.
    pub(crate) fn new(item: &RoomPlant, mid: Vec3f, floor_y: f32, eye: f32, wear: f32) -> Helipad {
        let along = out_of(&item.facing);
        let across = vec3f(-along.z, 0.0, along.x);
        let centre = vec3f(mid.x + item.east_m, floor_y, mid.z - item.north_m);
        let side = item.length_m;
        Helipad {
            centre,
            along,
            across,
            half: 0.5 * side,
            wear,
            seed: hash3_u32(item.seed as i32, 0x6865, 0x6c69, 0x70),
            lights: RunwayLights::helipad(centre, along, side, item.count, eye),
        }
    }

    /// The pad's middle on the deck (map frame).
    pub(crate) fn centre(&self) -> Vec3f {
        self.centre
    }

    /// The floor's `surface` (its colour `base`) at `pos` for a footprint `foot` under the pad's paint.
    pub(crate) fn on_floor(&self, surface: Surface, base: Vec3f, pos: Vec3f, foot: f32) -> Surface {
        let (dx, dz) = (pos.x - self.centre.x, pos.z - self.centre.z);
        let (u, v) = (dx * self.along.x + dz * self.along.z, dx * self.across.x + dz * self.across.z);
        let h = self.half;
        if u.abs() > h + foot || v.abs() > h + foot {
            return surface;
        }
        let inside = band(u, h, foot) * band(v, h, foot);
        // the border: the square less the square inside it
        let inner = band(u, h - HELIPAD_BORDER_M, foot) * band(v, h - HELIPAD_BORDER_M, foot);
        let mut cover = inside - inner;
        // the touchdown circle
        let r = (u * u + v * v).sqrt();
        let ring = 2.0 * h * HELIPAD_CIRCLE;
        cover = cover.max(band(r - (ring - 0.5 * HELIPAD_RING_M), 0.5 * HELIPAD_RING_M, foot));
        // the H: its legs along the way it faces, its bar across
        let tall = 2.0 * h * HELIPAD_H;
        let (wide, stroke) = (0.6 * tall, 0.13 * tall);
        let legs = band(v.abs() - 0.5 * (wide - stroke), 0.5 * stroke, foot) * band(u, 0.5 * tall, foot);
        let bar = band(u, 0.5 * stroke, foot) * band(v, 0.5 * wide, foot);
        cover = cover.max(legs.max(bar));
        // the thin cross through the middle, out to the border
        let cross = (band(u, 0.5 * HELIPAD_CROSS_M, foot) + band(v, 0.5 * HELIPAD_CROSS_M, foot)).min(1.0) * inner;
        cover = cover.max(cross).min(1.0);
        if !(cover > 0.0) {
            return surface;
        }
        let paint = vec3f(HELIPAD_PAINT[0], HELIPAD_PAINT[1], HELIPAD_PAINT[2]);
        let mut s = paint_over(surface, base, paint, self.wear, cover, pos.x, pos.z, foot, self.seed);
        s.gloss *= 1.0 - 0.2 * cover;
        s
    }
}
