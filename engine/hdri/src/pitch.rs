//! A football pitch on the Grass kind (plan hdri-stadium stage 1): the mowing stripes, the line paint and the wear by
//! place, as a variation of the ground's albedo that the far model and the near relief both take
//! (`FloorFar::pitch`, `FloorFar::near_albedo`): the near relief's blades under it and the far model's mean alike,
//! so nothing changes where one hands over to the other. Every part is filtered over the texel's footprint on the
//! ground (`foot` along the look, `side` across it), as the runway's paint is: a line is the share of the footprint
//! it covers, a band of the stripes the box filter of its factor over the bands, the turf's and the wear's noise
//! octaves fade by their wavelength over the footprint, and the wear's outlines soften by it, so nothing sparkles
//! and the far pitch keeps the stripes' mean (the wear's, near enough: its shares are not linear in its noise).
//!
//! The stripes. A mower lays a band's blades along its run and the next band's back the other way. Seen along the
//! lean a band shows the blades' lit flat sides and reads light; seen against it, their tips and the shade under
//! them, and it reads dark. So the stripes are the view's, not paint: they swap from one side of the pitch to the
//! other and fade looking straight down. The bands run across the pitch, `stripe_width_m` wide, fitted to a whole
//! number in each half, so the halfway line and both goal lines lie on a band's edge; a crossed pitch has a second,
//! weaker set along it, fitted to each half of its width.
//! Their edges wander a little and soften over the mower's overlap. A band scales the albedo by exp(k g c): k by
//! `mow_stripes`, c the cosine of its lean against the look's way over the ground, g smaller looking down. At the
//! stadium's default that is about 0.5 stops between a light and a dark band seen along them (stadium_01 measures
//! 0.43 to 0.73).
//!
//! The lines: FIFA's layout (105 x 68 m, the centre circle of 9.15 m, the penalty areas 16.5 by 40.32 m, the goal
//! areas 5.5 by 18.32 m, the penalty spots at 11 m with their arcs, the corner arcs of 1 m), 12 cm wide, their edges
//! ragged by a few millimetres to a centimetre, the paint on the blades' tips patchy (the grass shows through) and
//! thinner where the turf is worn. Paint, straw and soil are laid on the blades as they are drawn: their colour
//! scaled by the blades' own luminance over the kind's mean, so a painted or worn texel keeps the near relief's
//! texture (its lit tips and dark gaps) instead of becoming a flat decal.
//!
//! The wear: where the play wears the turf (the goalmouths in a fan out of the goal area, the corner kick spots, the
//! linesmen's strips outside the touchlines, the centre circle, a warm-up strip beside one touchline). Each place's
//! outline is warped by a noise of a few metres, so none is a stamped shape, then torn by a fine noise into thin,
//! straw-coloured turf, with the soil showing only where it is worn deepest. No divots.
//!
//! The turf itself is uneven: a hue field over 10 to 15 m (healthier or yellower) and its brightness over metres,
//! about the kind's own colour (its Dryness and the floor's tint set how olive it is).
//!
//! Only a Grass floor with the stripes, the line paint or the wear has one (`FloorParams::is_pitch`; the other
//! settings only shape it); every other floor, and every file saved before the pitch, has none and is drawn as before,
//! bit for bit.

use makepad_draw::*;

use super::floor::cell_noise_on;
use super::params::FloorParams;

/// Half the pitch's length and width between the lines' middles, metres.
const HALF_LENGTH_M: f32 = 52.5;
const HALF_WIDTH_M: f32 = 34.0;
/// Half a line's width (lines are 10 cm, as a club ground paints them; the Laws allow up to 12).
const LINE_HALF_M: f32 = 0.05;
/// The most a line's ragged edge moves it (the sum of its three octaves' amplitudes in `Pitch::paint`).
const RAGGED_M: f32 = 0.021;
/// The centre circle's and the penalty arcs' radius.
const CIRCLE_M: f32 = 9.15;
/// The penalty area: its depth from the goal line and half its width.
const PENALTY_DEPTH_M: f32 = 16.5;
const PENALTY_HALF_M: f32 = 20.16;
/// The goal area: its depth and half its width.
const GOAL_AREA_DEPTH_M: f32 = 5.5;
const GOAL_AREA_HALF_M: f32 = 9.16;
/// The penalty spot from the goal line, and a spot's radius (the centre spot's too).
const SPOT_M: f32 = 11.0;
const SPOT_HALF_M: f32 = 0.11;
/// The corner arcs' radius.
const CORNER_ARC_M: f32 = 1.0;
/// The run-off round the lines, beyond the goal lines and beyond the touchlines: the mown turf runs on over it to the
/// advertising boards (a club ground's layout: about 6 m along the sides, 7 to 10 m behind the goals), so the boards
/// stand on the same turf as the pitch with a strip of it in front of them on every side.
pub(crate) const RUN_OFF_M: [f32; 2] = [8.5, 6.0];
/// The row of uncut grass the mower leaves along the mown area's edge, before the boards (its blades the GPU's,
/// stadium.rs `TurfFeet::row`): this deep, no stripes in it (its blades stand up, none laid by a run), its tone darker
/// and deeper green than the sward's, uneven over decimetres (`UNCUT_TONE`, `UNCUT_HUE`).
pub(crate) const UNCUT_M: f32 = 1.0;
const UNCUT_TONE: f32 = 0.5;
const UNCUT_HUE: [f32; 3] = [0.86, 1.0, 0.8];
/// The bands' edges soften over the mower's overlap.
const STRIPE_EDGE_M: f32 = 0.25;
/// The bands' lean term per unit of `mow_stripes` (exp(0.24) between the mean and a band seen along its lean).
const STRIPE_K: f32 = 0.24;
/// The second, crossed set's share of the first's lean.
const CROSS_SHARE: f32 = 0.5;
/// The paint on the blades' tips where it covers them (white, the grass's green a little through it), its albedo
/// where the blades under it are at their mean, and the share of it that follows their luminance (the shade in the
/// gaps between painted blades; the rest is the paint's own, even white).
/// Mezokovesd's and orlando's lines are a soft off-white over the turf, never a solid band: the paint lies on the
/// blades' tips, the green and the gaps' shade through it, and it breaks up along the line where the tips were missed
/// or have grown out since (`PAINT_BREAK`).
const PAINT: [f32; 3] = [0.46, 0.48, 0.44];
const PAINT_TEXTURE: f32 = 0.6;
/// The paint's cover broken up on the blades over 2 to 6 cm: its mean share where the footprint has faded the breaks,
/// and how far either side of it they reach.
const PAINT_BREAK: [f32; 2] = [0.78, 0.45];
/// Worn turf: thin, short turf that stays green (orlando's worn half, Mezokovesd's linesman's strip), a share of its
/// blades dead and flattened (straw: a pale olive-tan this many times the turf's luminance, with these ratios r/g,
/// b/g) and the soil showing between the rest; where the wear is full, the straw's and the soil's shares of the turf
/// (THIN_MIX, THIN_SOIL), and the wear setting's scale on the places' mask. Where it is worn through, the soil shows
/// in spots a hand across (WORN_SPOT_M, about WORN_SPOT_SHARE of the worn turf: orlando's divots and stud holes).
const STRAW_LIGHT: f32 = 1.25;
const STRAW_RATIO: [f32; 2] = [1.07, 0.41];
const THIN_MIX: f32 = 0.3;
const THIN_SOIL: f32 = 0.25;
const WORN_SPOT_M: f32 = 0.09;
const WORN_SPOT_SHARE: f32 = 0.18;
const WEAR_SCALE: f32 = 1.6;
/// A mown sward's albedo over a field's of the same blades (the kind's `grass_mean`): a dense canopy cut short shades
/// itself more than a field's loose blades do. The day references' turf measures 0.075 to 0.097 in luminance (orlando,
/// stadium_01 and the suburban ground: their radiance over their own sky's irradiance), the field's at Dryness 0.2
/// about 0.12 to 0.14.
const TURF_SHADE: f32 = 0.7;
/// A mown sward brightens as it is seen lower: the shaded gaps between its blades hide behind the blades in front, and
/// what shows is more and more the lit sides of the leaves. Its far mean is `1 + SWARD_RISE exp(-s / SWARD_S)` of its
/// mean seen from above, s the sine of the look's depression: 1.03 at 5 m from an eye at 1.7 m, 1.19 at 11 m, 1.35
/// at 20 m and 1.45 at 30 m, as the GPU's drawn turf over the far model's (both suns, r2 handover.py); the references'
/// turf rises the same way (orlando 1.24, stadium_01 1.44 from 5 to 30 m). The references' turf reaches no lower than
/// about 36 m from their eye (the stands stand past it; orlando's is level from 15 to 36 m), so the rise is held at
/// its value there (`SWARD_S_MIN`, 1.49) for any lower look, not carried on toward 1.75 at the horizon.
const SWARD_RISE: f32 = 0.75;
const SWARD_S: f32 = 0.11;
const SWARD_S_MIN: f32 = 1.7 / 36.0;

/// The mown sward's brightness seen at a look's depression of sine `s`, over its mean seen from above (`SWARD_RISE`).
pub(crate) fn sward_view(s: f32) -> f32 {
    1.0 + SWARD_RISE * (-s.max(SWARD_S_MIN) / SWARD_S).exp()
}
/// The fields' grid (`Fields`): its nodes' spacing, half its extent along the length and across (the wear's places
/// reach 58.5 and 43 m with their warp, the paint 53.5 and 35 m), and the margin at its edges over which it hands
/// over to the fields' own noise outside it.
const GRID_CELL_M: f32 = 0.25;
const GRID_HALF_M: [f32; 2] = [62.0, 46.0];
const GRID_MARGIN_M: f32 = 4.0;
/// Rec. 709 luminance.
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// An albedo's luminance (Rec. 709), for the pitch's terms and `FloorFar::pitched`.
pub(crate) fn luma(a: Vec3f) -> f32 {
    LUMA[0] * a.x + LUMA[1] * a.y + LUMA[2] * a.z
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The share of a window w wide about x in the span a..b (the runway's `boxc`).
fn boxc(x: f32, a: f32, b: f32, w: f32) -> f32 {
    let h = 0.5 * w.max(1.0e-5);
    ((b.min(x + h) - a.max(x - h)) / (2.0 * h)).clamp(0.0, 1.0)
}

/// A square wave of period 2 (+1 on 0..1, -1 on 1..2) averaged over a window w wide about t: its integral, a
/// triangle wave, differenced over the window.
fn square_mean(t: f32, w: f32) -> f32 {
    // (t mod 2 by floor: rem_euclid is a library call)
    let wrap = |t: f32| t - 2.0 * (0.5 * t).floor();
    let tri = |t: f32| {
        let m = wrap(t);
        if m < 1.0 { m } else { 2.0 - m }
    };
    if !(w > 1.0e-4) {
        return if wrap(t) < 1.0 { 1.0 } else { -1.0 };
    }
    (tri(t + 0.5 * w) - tri(t - 0.5 * w)) / w
}

/// How much of a noise octave of wavelength `l` a footprint `foot` keeps: all of it from 3.5 footprints, none under
/// 1.5 (0 footprint: an exact lookup, all).
fn keep(l: f32, foot: f32) -> f32 {
    if foot > 0.0 { smooth(1.5, 3.5, l / foot) } else { 1.0 }
}

/// floor(x) without the library call that `f32::floor` is on x86_64 without SSE4.1 (the pitch takes about 25 noise
/// lookups a texel, two floors each): the same value for every x (2^23 and up, and NaN, are left to `floor`).
#[inline(always)]
fn floor_fast(x: f32) -> f32 {
    if !(x.abs() < 8_388_608.0) {
        return x.floor();
    }
    let t = x as i32 as f32;
    if t > x { t - 1.0 } else { t }
}

/// The distant map's value noise (`floor::cell_noise`, the same values) in 0..1 at (x, z).
#[inline(always)]
fn cell(x: f32, z: f32, seed: u32) -> f32 {
    cell_noise_on(x, z, floor_fast(x), floor_fast(z), seed)
}

/// Value noise about 0 (-1..1) at ground point (x, z), wavelength `l` (the distant map's: one hash a corner).
fn signed(x: f32, z: f32, l: f32, seed: u32) -> f32 {
    2.0 * cell(x / l, z / l, seed) - 1.0
}

/// `signed` faded by the footprint `foot` (`keep`), not looked up where it is gone.
fn faded(x: f32, z: f32, l: f32, foot: f32, seed: u32) -> f32 {
    let k = keep(l, foot);
    if k > 0.0 { k * signed(x, z, l, seed) } else { 0.0 }
}

/// An fbm about 0 of `octaves` from wavelength `l` (each half the last's and a little more, turned off the last's
/// lattice), each octave faded by the footprint, the sum over all of them: under the footprint it is its mean, 0.
fn fbm(x: f32, z: f32, l: f32, octaves: u32, seed: u32, foot: f32) -> f32 {
    fbm_part(x, z, l, 0..octaves, octaves, seed, foot)
}

/// The octaves `part` of `fbm`'s `octaves` (its normalisation the whole sum's), so a coarse part and a fine part add up
/// to the whole.
fn fbm_part(x: f32, z: f32, l: f32, part: std::ops::Range<u32>, octaves: u32, seed: u32, foot: f32) -> f32 {
    let (mut s, mut amp, mut norm, mut wl) = (0.0, 0.5, 0.0, l);
    for o in 0..octaves {
        let k = keep(wl, foot);
        if k > 0.0 && part.contains(&o) {
            let of = o as f32;
            s += k * amp * (2.0 * cell(x / wl + 0.37 * of, z / wl - 0.71 * of, seed.wrapping_add(17 * o)) - 1.0);
        }
        norm += amp;
        amp *= 0.5;
        wl /= 2.03;
    }
    s / norm
}

/// The pitch's view-independent fields at a point (`Pitch::fields`): the turf's brightness about 1 and its hue, the
/// wear's mask (before the wear setting), its tear noise's coarse octave and the paint's density about its mean.
const FIELDS: usize = 5;
const F_BRIGHT: usize = 0;
const F_HUE: usize = 1;
const F_MASK: usize = 2;
const F_TEAR: usize = 3;
const F_DENS: usize = 4;

/// One level of the fields' grid: `w` x `h` nodes `cell` m apart from the grid's origin, row by row along u.
#[derive(Debug)]
struct Level {
    w: usize,
    h: usize,
    cell: f32,
    data: Vec<[f32; FIELDS]>,
}

impl Level {
    /// The fields bilinearly between the nodes at (u, v) from the grid's origin (clamped onto the grid).
    #[inline(always)]
    fn at(&self, u: f32, v: f32) -> [f32; FIELDS] {
        let gx = (u / self.cell).clamp(0.0, (self.w - 1) as f32 - 1.0e-3);
        let gz = (v / self.cell).clamp(0.0, (self.h - 1) as f32 - 1.0e-3);
        let (ix, iz) = (gx as usize, gz as usize);
        let (tx, tz) = (gx - ix as f32, gz - iz as f32);
        let i = iz * self.w + ix;
        let (a, b, c, d) = (&self.data[i], &self.data[i + 1], &self.data[i + self.w], &self.data[i + self.w + 1]);
        let mut o = [0.0; FIELDS];
        for k in 0..FIELDS {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bottom = c[k] + (d[k] - c[k]) * tx;
            o[k] = top + (bottom - top) * tz;
        }
        o
    }

    /// The next coarser level: every other node, each the [1 2 1] / 4 mean of this level's about it along both axes
    /// (a box filter of twice the spacing, near enough), so a far texel reads the fields' mean under its footprint. It
    /// covers all of this level: an odd span of nodes takes one node more, past the last (its taps clamped onto it).
    fn coarser(&self) -> Level {
        let (w, h) = (self.w / 2 + 1, self.h / 2 + 1);
        let mut data = vec![[0.0; FIELDS]; w * h];
        let tap = |x: isize, z: isize| &self.data[z.clamp(0, self.h as isize - 1) as usize * self.w + x.clamp(0, self.w as isize - 1) as usize];
        for j in 0..h {
            for i in 0..w {
                let (x, z) = (2 * i as isize, 2 * j as isize);
                let o = &mut data[j * w + i];
                for (dz, wz) in [(-1, 0.25), (0, 0.5), (1, 0.25)] {
                    for (dx, wx) in [(-1, 0.25), (0, 0.5), (1, 0.25)] {
                        let n = tap(x + dx, z + dz);
                        for k in 0..FIELDS {
                            o[k] += wx * wz * n[k];
                        }
                    }
                }
            }
        }
        Level { w, h, cell: 2.0 * self.cell, data }
    }
}

/// The pitch's view-independent fields baked once per bake (`Pitch::new`) on GRID_CELL_M nodes over the pitch and round
/// it, and coarser levels for far texels: a ground texel reads them (`Fields::at`, two levels' bilinear reads) instead
/// of about twenty noise lookups. Octaves finer than the grid holds well (the wear's tear under a metre, the paint's
/// ragged edge, the stripes' wander) stay the texel's own.
#[derive(Debug)]
struct Fields {
    /// The first node (u, v in the pitch's frame).
    origin: [f32; 2],
    levels: Vec<Level>,
}

impl Fields {
    /// The fields at (u, v) seen over a footprint `fl`: the level whose spacing is the footprint's, blended with the next.
    #[inline(always)]
    fn at(&self, u: f32, v: f32, fl: f32) -> [f32; FIELDS] {
        let (x, z) = (u - self.origin[0], v - self.origin[1]);
        let top = self.levels.len() - 1;
        let lev = (fl.max(GRID_CELL_M) * (1.0 / GRID_CELL_M)).log2().min(top as f32);
        let l0 = (lev as usize).min(top);
        let t = lev - l0 as f32;
        let a = self.levels[l0].at(x, z);
        if t <= 1.0e-3 || l0 == top {
            return a;
        }
        let b = self.levels[l0 + 1].at(x, z);
        let mut o = a;
        for k in 0..FIELDS {
            o[k] += (b[k] - a[k]) * t;
        }
        o
    }
}

/// The pitch's grids as one floor's settings make them (`Pitch::new_par`): the fields and the GPU's turf grid, by the
/// settings they depend on (seed, wear, lines). Every held bake of a drag on the sky or the lights makes a new Env and
/// its floor model; they take these instead of baking the grids again.
type Grids = (std::sync::Arc<Fields>, std::sync::Arc<Vec<[f32; 4]>>, u64);
static LAST_GRIDS: std::sync::Mutex<Option<([u32; 3], Grids)>> = std::sync::Mutex::new(None);

/// A pitch's turf as the GPU's mown turf draws it (`FloorModel::turf`, the app's `FloorAsk::turf`): the pitch's frame,
/// the mower's bands and the wear on the fields' finest grid (per node the wear's mask at the wear setting, its tear's
/// coarse octave, and the wander of the bands' edges across the pitch and of the crossed set's along it, as the far
/// ground's light takes them), row by row along u.
#[derive(Clone, Debug)]
pub struct PitchTurf {
    pub centre: [f32; 2],
    pub along: [f32; 2],
    pub band: [f32; 2],
    pub crossed: bool,
    pub mown: [f32; 2],
    pub grid: [usize; 2],
    pub cell_m: f32,
    pub origin: [f32; 2],
    pub wear: std::sync::Arc<Vec<[f32; 4]>>,
    /// A hash of `wear`, made with it (an ask's cache key takes it instead of the grid).
    pub wear_key: u64,
}

/// A pitch on a Grass floor: its frame on the ground and its settings, worked out once (`FloorModel::new`).
#[derive(Clone, Debug)]
pub struct Pitch {
    seed: u32,
    /// The centre spot (x, z in the map's frame: x east, z south) and the units along the length and across it.
    centre: [f32; 2],
    along: [f32; 2],
    across: [f32; 2],
    /// The bands' lean term (STRIPE_K x `mow_stripes`), their widths along the length and across it, and whether the
    /// second set is mown.
    stripes: f32,
    band: f32,
    band_across: f32,
    crossed: bool,
    lines: bool,
    wear: f32,
    /// Worn turf's bare soil.
    soil: Vec3f,
    /// The view-independent fields on their grid (shared by the model's clones), and the wear on its finest level as
    /// the GPU's turf reads it (`turf`).
    fields: std::sync::Arc<Fields>,
    wear_grid: std::sync::Arc<Vec<[f32; 4]>>,
    wear_key: u64,
}

/// A texel's footprint on the ground in the pitch's frame: the look's way over the ground against the pitch's two
/// axes (along it and across it), so its width along any direction of the pitch is `along_dir`.
struct Footprint {
    dot: [f32; 2],
    cross: [f32; 2],
    foot: f32,
    side: f32,
}

impl Footprint {
    /// The footprint's width along the unit (eu, ev) of the pitch's frame (eu along the length, ev across).
    fn along_dir(&self, eu: f32, ev: f32) -> f32 {
        self.foot * (eu * self.dot[0] + ev * self.dot[1]).abs() + self.side * (eu * self.cross[0] + ev * self.cross[1]).abs()
    }
}

impl Pitch {
    /// The pitch of `floor` (as clamp() holds it), its bare soil `soil`; None when the floor is not one
    /// (`FloorParams::is_pitch`). Its grids' rows are spread by `run` (`row(0..n)`, each once; a row it skips is made
    /// here), and the last floor's grids are taken again while its seed, wear and lines are the same.
    pub fn new_par(floor: &FloorParams, soil: Vec3f, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Pitch> {
        if !floor.is_pitch() {
            return None;
        }
        let h = floor.pitch_heading().to_radians();
        let along = [h.sin(), -h.cos()];
        let across = [-along[1], along[0]];
        let [east, north] = floor.pitch_centre();
        // (a whole number of bands in each half, so the halfway line and the goal lines lie on their edges)
        let width = floor.stripe_width().max(0.5);
        let fit = |half: f32| half / (half / width).round().max(1.0);
        let mut pitch = Pitch {
            seed: floor.seed,
            centre: [east, -north],
            along,
            across,
            stripes: STRIPE_K * floor.mow_stripes(),
            band: fit(HALF_LENGTH_M),
            band_across: fit(HALF_WIDTH_M),
            crossed: floor.stripes_crossed(),
            lines: floor.pitch_lines(),
            wear: floor.pitch_wear(),
            soil,
            fields: std::sync::Arc::new(Fields { origin: [0.0; 2], levels: Vec::new() }),
            wear_grid: std::sync::Arc::new(Vec::new()),
            wear_key: 0,
        };
        let key = [pitch.seed, pitch.wear.to_bits(), pitch.lines as u32];
        let last = LAST_GRIDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref().filter(|(k, _)| *k == key).map(|(_, g)| g.clone());
        let (fields, wear_grid, wear_key) = match last {
            Some(grids) => grids,
            None => {
                // (made with the lock let go: a bake that waits for it waits for a lookup, never for a grid)
                let grids = pitch.grids(run);
                *LAST_GRIDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((key, grids.clone()));
                grids
            }
        };
        (pitch.fields, pitch.wear_grid, pitch.wear_key) = (fields, wear_grid, wear_key);
        Some(pitch)
    }

    /// The pitch's grids (`Grids`): the fields' finest level exact at its nodes (no footprint), the coarser ones its
    /// means, and the GPU's turf grid from the finest; a row of nodes at a time through `run`.
    fn grids(&self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Grids {
        let (w, h) = ((2.0 * GRID_HALF_M[0] / GRID_CELL_M).round() as usize + 1, (2.0 * GRID_HALF_M[1] / GRID_CELL_M).round() as usize + 1);
        let origin = [-GRID_HALF_M[0], -GRID_HALF_M[1]];
        let scale = self.wear * WEAR_SCALE;
        let make_row = |j: usize| {
            let v = origin[1] + j as f32 * GRID_CELL_M;
            let wander_v = self.wander_across(v, 0.0);
            (0..w)
                .map(|i| {
                    let u = origin[0] + i as f32 * GRID_CELL_M;
                    let f = self.fields(u, v, 0.0, true);
                    (f, [f[F_MASK] * scale, f[F_TEAR], wander_v, self.wander_along(u, 0.0)])
                })
                .collect::<Vec<_>>()
        };
        let rows: Vec<std::sync::OnceLock<Vec<([f32; FIELDS], [f32; 4])>>> = (0..h).map(|_| std::sync::OnceLock::new()).collect();
        run(h, &|j| {
            let _ = rows[j].set(make_row(j));
        });
        let mut data = Vec::with_capacity(w * h);
        let mut wear = Vec::with_capacity(w * h);
        for (j, row) in rows.iter().enumerate() {
            for (f, t) in row.get_or_init(|| make_row(j)) {
                data.push(*f);
                wear.push(*t);
            }
        }
        let wear_key = wear.iter().flatten().fold(0xcbf2_9ce4_8422_2325u64, |h, f| (h ^ f.to_bits() as u64).wrapping_mul(0x0000_0100_0000_01b3));
        let mut levels = vec![Level { w, h, cell: GRID_CELL_M, data }];
        while levels.last().is_some_and(|l| l.w.min(l.h) >= 12) {
            let next = levels.last().map(Level::coarser);
            levels.extend(next);
        }
        (std::sync::Arc::new(Fields { origin, levels }), std::sync::Arc::new(wear), wear_key)
    }

    /// How far the edges of the bands across the pitch wander along u at v (a few centimetres; faded by the footprint
    /// `fv` along the band, so far off an edge does not jump from row to row).
    fn wander_across(&self, v: f32, fv: f32) -> f32 {
        0.10 * faded(v, 3.0, 4.0, fv, self.seed(61)) + 0.04 * faded(v, 5.0, 0.6, fv, self.seed(62))
    }

    /// How far the edges of the crossed set's bands wander along v at u (`wander_across`'s).
    fn wander_along(&self, u: f32, fu: f32) -> f32 {
        0.10 * faded(u, 7.0, 4.0, fu, self.seed(63))
    }

    /// The turf as the GPU's mown turf draws it (`PitchTurf`).
    pub fn turf(&self) -> PitchTurf {
        let level = &self.fields.levels[0];
        PitchTurf {
            centre: self.centre,
            along: self.along,
            band: [self.band, self.band_across],
            crossed: self.crossed,
            mown: [HALF_LENGTH_M + RUN_OFF_M[0], HALF_WIDTH_M + RUN_OFF_M[1]],
            grid: [level.w, level.h],
            cell_m: level.cell,
            origin: self.fields.origin,
            wear: self.wear_grid.clone(),
            wear_key: self.wear_key,
        }
    }

    fn seed(&self, k: u32) -> u32 {
        self.seed.wrapping_mul(0x9e37_79b9) ^ (0x917c_0000 + k)
    }

    /// The view-independent fields at (u, v) over a footprint `fl` from their own noise (`FIELDS`): what the grid holds
    /// at its nodes (`fl` 0), and the ground round it reads. The wear's mask is 0 off its places, which all lie on the grid,
    /// and so is the paint: without `places` only the turf's tone is made (the wear and the paint's density 0).
    fn fields(&self, u: f32, v: f32, fl: f32, places: bool) -> [f32; FIELDS] {
        let mut f = [0.0; FIELDS];
        f[F_BRIGHT] = 0.10 * fbm(u, v, 13.0, 2, self.seed(1), fl) + 0.10 * fbm(u, v, 3.1, 2, self.seed(2), fl);
        f[F_HUE] = 0.7 * fbm(u, v, 12.0, 2, self.seed(3), fl) + 0.3 * fbm(u, v, 2.5, 1, self.seed(4), fl);
        if !places {
            return f;
        }
        if self.wear > 0.0 {
            f[F_MASK] = self.wear_mask(u, v, fl);
            f[F_TEAR] = fbm_part(u, v, 1.11, 0..1, 4, self.seed(17), fl);
        }
        if self.lines {
            f[F_DENS] = fbm(u, v, 1.25, 2, self.seed(23), fl);
        }
        f
    }

    /// The fields at (u, v) over a footprint `fl`: the grid's (`Fields`), their own noise off it (the turf's tone only:
    /// the places lie on the grid, and a footprint wide enough to reach them from off it is far off, where they are a
    /// few texels' share), the two blended over the grid's margin.
    #[inline(always)]
    fn fields_at(&self, u: f32, v: f32, fl: f32) -> [f32; FIELDS] {
        let edge = (GRID_HALF_M[0] - u.abs()).min(GRID_HALF_M[1] - v.abs());
        if edge >= GRID_MARGIN_M {
            return self.fields.at(u, v, fl);
        }
        let own = self.fields(u, v, fl, edge > 0.0);
        if edge <= 0.0 {
            return own;
        }
        let grid = self.fields.at(u, v, fl);
        let t = edge / GRID_MARGIN_M;
        let mut o = own;
        for k in 0..FIELDS {
            o[k] += (grid[k] - own[k]) * t;
        }
        o
    }

    /// The pitch at ground point (x, z) (map frame, `r` from the viewer's foot, seen `s` = the sine of the
    /// depression down), over a footprint `foot` along the look and `side` across it, on a kind whose mean albedo there
    /// has luminance `mean_lum`: (tone, add, by) for the ground's albedo a there to become a x tone + add + by x lum(a)
    /// (its turf, stripes, wear and paint: `FloorFar::pitched`); and where the GPU's mown turf draws a share `drawn` of
    /// the wear itself (its short, dead and missing blades: the planes' near share there), the same for the planes'
    /// texels with that share of the wear's straw and soil left out (None where it leaves none out).
    #[allow(clippy::too_many_arguments)]
    pub fn at(&self, x: f32, z: f32, r: f32, s: f32, foot: f32, side: f32, mean_lum: f32, drawn: f32) -> ([Vec3f; 3], Option<[Vec3f; 3]>) {
        let q = [x - self.centre[0], z - self.centre[1]];
        let u = q[0] * self.along[0] + q[1] * self.along[1];
        let v = q[0] * self.across[0] + q[1] * self.across[1];
        // the look's way over the ground in the pitch's frame (straight down: none, the footprint round)
        let (hx, hz) = if r > 0.0 { (x / r, z / r) } else { (self.along[0], self.along[1]) };
        let fp = Footprint {
            dot: [hx * self.along[0] + hz * self.along[1], hx * self.across[0] + hz * self.across[1]],
            cross: [self.along[0] * hz - self.along[1] * hx, self.across[0] * hz - self.across[1] * hx],
            foot,
            side,
        };
        let (wu, wv) = (fp.along_dir(1.0, 0.0), fp.along_dir(0.0, 1.0));
        // (the noise's own footprint: the longer way, so no octave aliases along the look)
        let fl = foot.max(side);
        let per_lum = 1.0 / mean_lum.max(1.0e-4);

        // the view-independent fields: from their grid (`Fields`)
        let fields = self.fields_at(u, v, fl);
        // the turf: a mown sward's albedo (TURF_SHADE), its brightness over metres and its hue over 10 to 15 m (the
        // yellower patches warmer, a little more blue in them too), both about 1 on average
        let bright = 1.0 + fields[F_BRIGHT];
        let hue = fields[F_HUE];
        let turf = vec3f(1.0 + 0.4 * hue, 1.0, 1.0 + 0.15 * hue) * (bright * TURF_SHADE);
        // (toward a colour c laid on the blades by share k: c where the blades are at the kind's mean, a share t of it
        // following their luminance, so it keeps their texture)
        let mix_to = |o: &mut [Vec3f; 3], c: Vec3f, k: f32, t: f32| {
            o[0] = o[0] * (1.0 - k);
            o[1] = o[1] * (1.0 - k) + c * ((1.0 - t) * k);
            o[2] = o[2] * (1.0 - k) + c * (t * per_lum * k);
        };

        // the wear: thin turf where it is worn, soil where it is worn deepest and in spots where it is worn through, by
        // its mask torn by a noise (its coarse octave from the grid, the finer ones the texel's own)
        let (mut worn, mut thin, mut bare) = (0.0, 0.0, 0.0);
        let (mut straw, mut soil) = (Vec3f::default(), Vec3f::default());
        if self.wear > 0.0 {
            worn = fields[F_MASK] * self.wear * WEAR_SCALE;
            // (under 0.09 the tear (at most about 1.5) leaves the turf whole and there are no spots: no lookups)
            if worn > 0.09 {
                let n = fields[F_TEAR] + fbm_part(u, v, 1.11, 1..4, 4, self.seed(17), fl) + 0.35 * fbm(u, v, 0.25, 2, self.seed(18), fl);
                thin = smooth(0.15, 0.75, worn * (0.75 + 0.6 * n));
                bare = smooth(0.80, 1.10, worn * (0.70 + 0.7 * n));
                // (the spots their share far off, where the footprint has faded them)
                if worn > 0.35 {
                    let k = keep(WORN_SPOT_M, fl);
                    let spot = if k > 0.0 { k * smooth(0.25, 0.5, signed(u, v, WORN_SPOT_M, self.seed(21))) + (1.0 - k) * WORN_SPOT_SHARE } else { WORN_SPOT_SHARE };
                    bare = bare.max(0.85 * spot * smooth(0.35, 0.9, worn));
                }
                let ratio = vec3f(STRAW_RATIO[0], 1.0, STRAW_RATIO[1]);
                straw = ratio * (STRAW_LIGHT * TURF_SHADE * mean_lum * bright / luma(ratio));
                if thin > 0.0 || bare > 0.0 {
                    soil = self.soil * (1.0 + 0.25 * faded(u, v, 0.055, fl, self.seed(20)));
                }
            }
        }

        // the paint: patchy on the tips over a metre, thinner where the turf is worn
        let mut paint = 0.0;
        if self.lines {
            let cover = self.paint(u, v, &fp, wu, wv, fl);
            if cover > 0.0 {
                // (broken on the blades' tips: dashes and gaps over a few centimetres, their mean as they fade)
                let br = (PAINT_BREAK[0] + PAINT_BREAK[1] * (0.7 * faded(u, v, 0.06, fl, self.seed(26)) + 0.5 * faded(u, v, 0.022, fl, self.seed(27)))).clamp(0.0, 1.0);
                paint = (cover * br * (0.82 + 0.13 * fields[F_DENS]) * (1.0 - 0.5 * worn.min(1.0))).min(1.0);
            }
        }

        // the stripes, on all of it (worn turf and paint lean too)
        let mut f = 1.0;
        // (the uncut row along the mown area's edge: its share of the footprint)
        let (eu, ev) = (HALF_LENGTH_M + RUN_OFF_M[0], HALF_WIDTH_M + RUN_OFF_M[1]);
        let row = (boxc(u, -eu, eu, wu) * boxc(v, -ev, ev, wv) - boxc(u, UNCUT_M - eu, eu - UNCUT_M, wu) * boxc(v, UNCUT_M - ev, ev - UNCUT_M, wv)).max(0.0);
        if self.stripes > 0.0 {
            let mown = boxc(u, -(HALF_LENGTH_M + RUN_OFF_M[0]), HALF_LENGTH_M + RUN_OFF_M[0], wu) * boxc(v, -(HALF_WIDTH_M + RUN_OFF_M[1]), HALF_WIDTH_M + RUN_OFF_M[1], wv);
            if mown > 0.0 {
                // the bands across the pitch lean across it; their edges wander along a band by a few centimetres
                // (faded by the footprint along the band, so far off an edge does not jump from row to row)
                let wander = self.wander_across(v, wv.max(fl));
                let main = square_mean((u + wander) / self.band, (wu + STRIPE_EDGE_M) / self.band);
                // a band's factor exp(a c) (c its lean against the look, its sign the band's) box-filtered over the
                // bands: the wave is two-valued, so the filter is cosh(a c) plus sinh(a c) times the wave's mean, and
                // far off the turf keeps the bands' mean
                let a = self.stripes * (1.0 - 0.7 * s) * mown;
                let band = |c: f32, mean: f32| {
                    let e = (a * c).exp();
                    0.5 * (e + 1.0 / e) + 0.5 * (e - 1.0 / e) * mean
                };
                f = band(fp.dot[1], main);
                if self.crossed {
                    let wander = self.wander_along(u, wu.max(fl));
                    let second = square_mean((v + wander) / self.band_across, (wv + STRIPE_EDGE_M) / self.band_across);
                    f *= band(CROSS_SHARE * fp.dot[0], second);
                }
            }
        }

        // the turf, its wear by a share k of it, the paint, all leaning in the stripes
        let build = |k: f32| {
            let mut o = [turf, Vec3f::default(), Vec3f::default()];
            if thin > 0.0 {
                mix_to(&mut o, straw, THIN_MIX * thin * k, 1.0);
                mix_to(&mut o, soil, THIN_SOIL * thin * k, 1.0);
            }
            if bare > 0.0 {
                mix_to(&mut o, soil, bare * k, 1.0);
            }
            if paint > 0.0 {
                mix_to(&mut o, vec3f(PAINT[0], PAINT[1], PAINT[2]), paint, PAINT_TEXTURE);
            }
            let mut tone = vec3f(f, f, f);
            if row > 0.0 {
                let k = UNCUT_TONE * (1.0 + 0.22 * faded(u, v, 0.45, fl, self.seed(86)) + 0.12 * faded(u, v, 0.14, fl, self.seed(87)));
                let uncut = vec3f(UNCUT_HUE[0] * k, UNCUT_HUE[1] * k, UNCUT_HUE[2] * k);
                tone = tone * (1.0 - row) + uncut * row;
            }
            [o[0] * tone, o[1] * tone, o[2] * tone]
        };
        let near = if drawn > 0.0 && (thin > 0.0 || bare > 0.0) { Some(build(1.0 - drawn.min(1.0))) } else { None };
        (build(1.0), near)
    }

    /// Where the play wears the turf at (u, v) in the pitch's frame, 0..1, before the noise that tears it: the places'
    /// outlines warped by a noise of 2 to 5 m, both over a footprint `fl` (the warp's octaves fade by it and every
    /// outline softens by half of it, about a smoothstep's box filter, so a far place is its mean, not speckle).
    fn wear_mask(&self, u: f32, v: f32, fl: f32) -> f32 {
        let (hl, hw) = (HALF_LENGTH_M, HALF_WIDTH_M);
        let e = 0.5 * fl;
        // (a smoothstep from a to b widened by e at each end)
        let soft = |a: f32, b: f32, x: f32| {
            let (m, d) = (0.5 * (a + b), 0.5 * (b - a));
            let d = d + d.signum() * e;
            smooth(m - d, m + d, x)
        };
        // (nothing far from every place: the warp moves an outline by 2.2 m at most, the softening by e)
        let (pu, pv) = (u.abs(), v.abs());
        let near_end = pu > hl - 22.5 - e && pu < hl + 6.0 + e && pv < hw + 6.0 + e;
        let near_side = pv > hw - 4.5 - e && pv < hw + 9.0 + e && pu < hl + 6.0 + e;
        if !(near_end || near_side || (u * u + v * v).sqrt() < 7.2 + e) {
            return 0.0;
        }
        let wu = u + 1.6 * faded(u, v, 4.76, fl, self.seed(81)) + 0.6 * faded(u, v, 1.43, fl, self.seed(82));
        let wv = v + 1.6 * faded(u, v, 4.76, fl, self.seed(83)) + 0.6 * faded(u, v, 1.43, fl, self.seed(84));
        let (au, av) = (wu.abs(), wv.abs());
        let mut w: f32 = 0.0;
        // the goalmouths: the keeper's goal area worn most, thinning out toward the penalty spot in a fan
        let dz = hl - au;
        if dz > -1.5 - e && dz < 16.0 + e {
            let core = soft(6.0, 2.5, av) * soft(-1.5, 0.3, dz) * soft(7.5, 3.0, dz);
            let fan = soft(4.5 + 0.35 * dz, 1.0 + 0.2 * dz, av) * soft(-1.0, 1.0, dz) * soft(16.0, 6.0, dz);
            w = w.max(core.max(0.55 * fan));
        }
        // the corners: the kick spot and the run-up round the arc
        let rc = ((av - hw) * (av - hw) + (au - hl) * (au - hl)).sqrt();
        w = w.max(0.55 * soft(3.0, 0.6, rc));
        // the linesmen's strips outside the touchlines (each runs half of one, the other half a little; the two
        // halves meet over a few metres about the halfway line)
        let linesman = 0.31 + 0.18 * (wu * wv.signum() / (4.0 + fl)).clamp(-0.5, 0.5);
        w = w.max(linesman * soft(1.6, 0.3, (av - (hw + 0.6)).abs()) * soft(hl + 1.0, hl - 3.0, au));
        // the centre circle and the kick-off spot
        w = w.max(0.45 * soft(4.0, 0.8, (wu * wu + wv * wv).sqrt()));
        // a warm-up strip beside one touchline (nothing short of where its outline starts)
        if wv > hw + 2.0 - e {
            w = w.max(0.35 * soft(2.0, 0.5, (wv - (hw + 4.0)).abs()) * soft(30.0, 20.0, wu.abs()));
        }
        w
    }

    /// The paint's share of the footprint at (u, v) (`wu` long along the length, `wv` across it; `fp` for the arcs'
    /// radial widths, `fl` the noise's footprint): every line of the layout, each the share of the footprint its
    /// band covers (the union of overlapping ones is their largest).
    fn paint(&self, u: f32, v: f32, fp: &Footprint, wu: f32, wv: f32, fl: f32) -> f32 {
        let (hl, hw) = (HALF_LENGTH_M, HALF_WIDTH_M);
        let (au, av) = (u.abs(), v.abs());
        if au > hl + 1.0 + wu || av > hw + 1.0 + wv {
            return 0.0;
        }
        // every line at half-width h (the penalty arcs cut off at half-width `cut`): a line across the pitch at
        // |u| = at and one along it at |v| = at, each through the axis out to `to` (its extent filtered on the signed
        // coordinate: a window over the axis covers the line's other half too), and a line along it at |v| = at from
        // |u| = from to `to`, on one side of the axis
        let lines = |h: f32, cut: f32| {
            let across = |at: f32, to: f32| boxc(au, at - h, at + h, wu) * boxc(v, -(to + h), to + h, wv);
            let along = |at: f32, to: f32| boxc(av, at - h, at + h, wv) * boxc(u, -(to + h), to + h, wu);
            let along_part = |at: f32, from: f32, to: f32| boxc(av, at - h, at + h, wv) * boxc(au, from - h, to + h, wu);
            let mut p: f32 = 0.0;
            // the touchlines, the goal lines and the halfway line
            p = p.max(along(hw, hl));
            p = p.max(across(hl, hw));
            p = p.max(boxc(u, -h, h, wu) * boxc(v, -(hw + h), hw + h, wv));
            // the penalty areas and the goal areas
            p = p.max(across(hl - PENALTY_DEPTH_M, PENALTY_HALF_M));
            p = p.max(along_part(PENALTY_HALF_M, hl - PENALTY_DEPTH_M, hl));
            p = p.max(across(hl - GOAL_AREA_DEPTH_M, GOAL_AREA_HALF_M));
            p = p.max(along_part(GOAL_AREA_HALF_M, hl - GOAL_AREA_DEPTH_M, hl));
            // a circle's band about centre (cu, cv) of radius rr (in the folded quarter): the footprint across it is
            // along its radius, unfolded into the point's own quarter (the look is not folded)
            let (su, sv) = (u.signum(), v.signum());
            let ring = |cu: f32, cv: f32, rr: f32| {
                let (du, dv) = (au - cu, av - cv);
                let rho = (du * du + dv * dv).sqrt();
                if (rho - rr).abs() > rr.min(2.0) + wu.max(wv) {
                    return 0.0;
                }
                let (eu, ev) = if rho > 1.0e-6 { (du / rho, dv / rho) } else { (1.0, 0.0) };
                boxc(rho, rr - h, rr + h, fp.along_dir(eu * su, ev * sv))
            };
            p = p.max(ring(0.0, 0.0, CIRCLE_M));
            // the penalty arcs, outside the area only
            p = p.max(ring(hl - SPOT_M, 0.0, CIRCLE_M) * boxc(au, -1.0, hl - PENALTY_DEPTH_M - cut, wu));
            // the corner arcs, inside the pitch
            p = p.max(ring(hl, hw, CORNER_ARC_M) * boxc(au, -1.0, hl, wu) * boxc(av, -1.0, hw, wv));
            // the spots: discs, the footprint across their edge along their radius (unfolded as the rings')
            let spot = |cu: f32| {
                let (du, dv) = (au - cu, av);
                let rho = (du * du + dv * dv).sqrt();
                if rho > SPOT_HALF_M + wu.max(wv) {
                    return 0.0;
                }
                let (eu, ev) = if rho > 1.0e-6 { (du / rho, dv / rho) } else { (1.0, 0.0) };
                boxc(rho, -SPOT_HALF_M, SPOT_HALF_M, fp.along_dir(eu * su, ev * sv))
            };
            p.max(spot(0.0)).max(spot(hl - SPOT_M))
        };
        // (none even at the ragged edge's widest, the arcs' cut at its narrowest: none, without the edge's noise;
        // every share grows with h and shrinks with the cut)
        if !(lines(LINE_HALF_M + RAGGED_M, LINE_HALF_M - RAGGED_M) > 0.0) {
            return 0.0;
        }
        // a ragged edge: the line machine's wobble over 30 cm, the paint's edge on the blades over 4 and 1.25 cm
        let h = LINE_HALF_M
            + 0.006 * faded(u, v, 0.3, fl, self.seed(21))
            + 0.010 * faded(u, v, 0.04, fl, self.seed(22))
            + 0.005 * faded(u, v, 0.0125, fl, self.seed(25));
        lines(h, h)
    }
}
