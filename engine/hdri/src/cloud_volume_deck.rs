//! The deck of the four kept looks on the CPU (cloud_gpu's export/deck.rs draws it; the look runner's rounds of
//! 2026-11-04/05, the owner's picks): the Stratocumulus (its low-sun look, round 50, a turbulence deck; its high-sun
//! look, round 22, a cell deck), the Altocumulus (ac2) and the Cumulus (cu3) are one density with each type's numbers
//! ([`DeckLook`]). This is the GPU's twin, the same field from the same hash (`noise::hash3_u32`, the shader's `tbh`),
//! so Cover's solve, the sun's grids and the fallback march see what the GPU draws.
//!
//! - **The turbulence deck** ([`DeckKind::Turbulence`]): a turbulence sum of |gradient noise| (five octaves, lacunarity
//!   2.6434, gain 0.5; the first `fold` octaves fold at zero, their creases the gaps between cells, the finer ones signed
//!   bumps round the same mean), plus broad masses that thin and thicken it, lowered toward both faces by the vertical
//!   profile; the density is the field over a soft cut (the solved threshold), its water growing with height, with a
//!   fine texture, the cells drawn out along the wind (rolls). The cut rises toward the sun (the deck opens there, as
//!   in the real sky 103), and a veil of thin cloud fills the gaps away from the sun, faded far away.
//! - **The cell deck** ([`DeckKind::Cells`]): Worley billows (three octaves) over value-noise masses (three octaves),
//!   the top standing from `top_fall` of the layer where the masses are weak to all of it where strong, the field
//!   lowered toward both faces, over the cut by the ramp; the full reads eroded at their edges by billowy detail, the
//!   inside modulated by it, the underside hanging in lumps.
//! - **The footprint grid** holds an upper bound of the field over its column: the maximum over NH heights of the
//!   octaves the grid can hold (a period of at least GRID_PERIODS of its cells), plus what the finer octaves can add
//!   over their mean and MARGIN for the heights between. Where it passes the threshold cloud may stand (the max
//!   pyramid's skips, the walk's envelope); the cloud itself is the field over the cut (the threshold), the grid only
//!   says where to look. The quantile tables are measured on the field's own column maximum (`column_max`), and
//!   Cover's solve measures the marched density.
//! - **The light** is the slab family's through the column (cloud_volume_light.rs), each point's own dome the column
//!   over it read coarsely (two octaves, three reads leaning out sideways by half the layer: diffused light spreads
//!   about the thickness; the cell deck straight up), `Cheap::up`. On the GPU the deck's section holds the shares and
//!   its own sun march; the slab share goes up as `sc_r`.

use super::*;
use crate::cloud_volume_gpu::UploadBuilder;
use crate::noise::hash3_u32;

/// Which density a deck is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DeckKind {
    Turbulence,
    Cells,
    /// The storm base's columns ([`StormLook`]).
    StormBase,
}

/// The storm base's numbers (cloud_volume_stormbase.rs; cloud_gpu's export/stormbase.rs, its `sb_*` uniforms): a column
/// of cloud over every plane point whose thickness share C rises from the cut over `ramp` of the coarse field (broad
/// masses and rolls along the wind, the plane warped), its outline torn by the finer form; its base sagging where it is
/// thin, hanging in lumps where thick and moved by the finer form, its top standing C^`top_pow` of the layer; a 3D
/// texture and a 3D mottle of the density inside.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StormLook {
    /// The masses' and the rolls' size (km), the rolls' stretch along the wind, the finer form's coarsest octave (km).
    pub mass_km: f32,
    pub roll_km: f32,
    pub roll_stretch: f32,
    pub fine_km: f32,
    /// The plane's warp: its cycles a km and its reach (km).
    pub warp_per_km: f32,
    pub warp_km: f32,
    /// The field's weights: the masses, the rolls, the finer form.
    pub mass_w: f32,
    pub roll_w: f32,
    pub fine_w: f32,
    /// The thickness' ramp over the cut (coarse field units) and the outline's (the full field's).
    pub ramp: f32,
    pub edge: f32,
    /// The base: its sag where thin, its lumps' depth and size, the finer form's reach (m, m, km, m).
    pub sag_m: f32,
    pub lump_m: f32,
    pub lump_km: f32,
    pub fine_base_m: f32,
    /// The top's power of C, the density's rise over the base and fall under the top (m).
    pub top_pow: f32,
    pub edge_base_m: f32,
    pub edge_top_m: f32,
    /// The texture's strength and size (km), the mottle's strength and size (km).
    pub tex: f32,
    pub tex_km: f32,
    pub mottle: f32,
    pub mottle_km: f32,
    /// The billows of the base (m, km): how far up 3D billows of this size eat into a column's lower skin, which the
    /// view's own density reads (`storm_density`'s `billows`, the shader's `tbfield` at its finest read).
    pub billow_m: f32,
    pub billow_km: f32,
    /// The separate cells the masses stand as (storm round 9: one continuous field cut at a high Cover read from the
    /// ground as one band, every gap narrower than the layer's depth / tan(elevation) hidden): the cell deck's Worley on
    /// the plane, `cell_km` apart (`cell_stretch` times that along the wind), its own warp (`cell_warp` of a cell),
    /// `cell_fine` of it a second octave 2.1 times finer (lobed, not round), weighed by `cell_w` into the coarse field.
    pub cell_km: f32,
    pub cell_stretch: f32,
    pub cell_warp: f32,
    pub cell_fine: f32,
    pub cell_w: f32,
    /// The most a column stands over its base, m: CELL_TALL of the cells' spacing (`cloud_volume_stormbase.rs`). The
    /// layer's own height alone stood a small Size's cells, 1.2 km apart at Size 2, as cones 2 km tall: pale spires.
    pub tall_m: f32,
    /// A column shorter than this (m) is a wisp: its density falls with its height (`thin`). At full density the
    /// outline's columns a few metres tall stood as sheets a grazing look met or missed texel by texel: white specks
    /// over a dark storm (storm round 10, T5).
    pub wisp_m: f32,
}

impl StormLook {
    /// The share of the density a column `height` metres tall holds (`wisp_m`).
    fn thin(&self, height: f32) -> f32 {
        (height / self.wisp_m).min(1.0)
    }

    /// The density's rise over a column's base and fall under its top (m) for a column `height` metres tall: the look's,
    /// shared down so they take at most RAMPS_SHARE of a shorter one. At the full lengths a short column never reached
    /// its density (a 100 m column peaked near 0.02, a 300 m one near 0.46): the masses' outlines were a wide fringe a
    /// view saw through, the plane's share with any cloud at Cover 0.1 2.3 times the Cover (design §3.4 holds it to 2).
    fn ramps(&self, height: f32) -> (f32, f32) {
        let k = (RAMPS_SHARE * height / (self.edge_base_m + self.edge_top_m)).clamp(0.0, 1.0);
        (self.edge_base_m * k, self.edge_top_m * k)
    }

    /// How far the octaves of the column's field that the footprint grid's spline does not hold can raise it over the
    /// grid (field units): each octave whose period is under twice GRID_PERIODS of the grid's cells counts its amplitude
    /// times OCTAVE_EXCESS (the outline sits on the spline: an octave a few cells over GRID_PERIODS still under-reads
    /// its peaks). The finer form's three octaves, the masses' two and the rolls by their own periods, so a small Size,
    /// whose octaves all fall under it, keeps its outline (a margin for the finer form's last two alone clipped it on
    /// the grid). At Size 9 the finer form's last two.
    fn grid_excess(&self) -> f32 {
        let finest_km = 2.0 * GRID_PERIODS * GRID_CELL_M * 0.001;
        let (mut fine, mut amp, mut per) = (0.0f32, 0.5f32, self.fine_km);
        for _ in 0..3 {
            if per < finest_km {
                fine += amp;
            }
            amp *= 0.5;
            per /= 2.3;
        }
        let mut excess = self.fine_w * fine * OCTAVE_EXCESS;
        if self.mass_km < finest_km {
            excess += self.mass_w * 0.7 * OCTAVE_EXCESS;
        }
        if self.mass_km / 2.3 < finest_km {
            excess += self.mass_w * 0.3 * OCTAVE_EXCESS;
        }
        if self.roll_km < finest_km {
            excess += self.roll_w * OCTAVE_EXCESS;
        }
        // the cells' Worley: a cone at each site, whose tip the spline through the grid's nodes reads low by up to its
        // slope times the way from the tip to the nearest node (half a cell's diagonal), at any period (the warp steepens
        // the slope by up to CELL_WARP_SLOPE times its share a cell); an octave under the grid's finest period by up to
        // its whole amplitude
        if self.cell_w > 0.0 {
            let warp = 1.0 + CELL_WARP_SLOPE * self.cell_warp / CELL_WARP_PERIOD;
            let reach_km = 0.5 * std::f32::consts::SQRT_2 * GRID_CELL_M * 0.001;
            excess += self.cell_w * warp * reach_km * ((1.0 - self.cell_fine) + self.cell_fine * CELL_FINE_FREQ) / self.cell_km;
            if self.cell_km < finest_km {
                excess += self.cell_w * (1.0 - self.cell_fine);
            }
            if self.cell_km / CELL_FINE_FREQ < finest_km {
                excess += self.cell_w * self.cell_fine;
            }
        }
        excess
    }
}

/// A type's numbers for the deck (the runner's parameter rows at the kept look; cloud_gpu's `tb_*` uniforms).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DeckLook {
    pub kind: DeckKind,
    /// The cells' cycles a km, the masses' cycles a km and their strength.
    pub cells_per_km: f32,
    pub mass_per_km: f32,
    pub mass: f32,
    /// The cut's edge (field units), the ramp (the field over the cut at density 1), the vertical squash of the cells
    /// (1: cells as tall as wide), the profile's strength (how far the field is lowered toward the faces).
    pub cut_edge: f32,
    pub ramp: f32,
    pub squash: f32,
    pub profile: f32,
    /// The base's rise (of the layer), the top's fall from (the cell deck: the top's lowest stand), the cut's rise toward
    /// the sun over how many km (0: no edge).
    pub base_rise: f32,
    pub top_fall: f32,
    pub sun_rise: f32,
    pub sun_km: f32,
    /// The veil: its density (a share of sigma; 0 off), the field band under the cut it fills, its noise's cycles a km,
    /// the share it covers.
    pub veil: f32,
    pub veil_band: f32,
    pub veil_per_km: f32,
    pub veil_share: f32,
    /// The water at the base (a share of the full density; 0: the flat profile), full at this height of the layer; the
    /// rolls' stretch along the wind (1 none); the texture's share.
    pub water_base: f32,
    pub water_full: f32,
    pub stretch: f32,
    pub texture: f32,
    /// The far fade's reach (m), how many octaves fold.
    pub far_from_m: f32,
    pub far_to_m: f32,
    pub fold: f32,
    /// The cell deck's erosion at the edges, its inside's modulation by the detail, its underside's lift (of the local
    /// top).
    pub erosion: f32,
    pub inside: f32,
    pub lift: f32,
    /// Its extinction a metre at Density 1 (the runner's density, /m), and the light's forward lobe.
    pub sigma: f32,
    pub forward_g: f32,
}

/// How many heights the footprint's column maximum is read at, and its margin (field units) for the field between them.
const NH: usize = 7;
const MARGIN: f32 = 0.01;
/// The finest octave the footprint grid holds has a period of at least this many of its 66 m cells (finer ones are
/// bounded instead), and how far an octave's term can stand over its mean, a share of its amplitude (|n| of the
/// gradient noise reaches about 0.66 over its mean 0.16, a signed term 0.8 n about 0.53).
const GRID_PERIODS: f32 = 4.0;
const GRID_CELL_M: f32 = 66.40625;
const OCTAVE_EXCESS: f32 = 0.66;
/// The share of a storm base's column its density's rise and fall take at most together (`StormLook::ramps`).
const RAMPS_SHARE: f32 = 0.8;
/// The storm base's cells: the second Worley octave's frequency (times the first's) and the cells' warp's period (cells).
const CELL_FINE_FREQ: f32 = 2.1;
const CELL_WARP_PERIOD: f32 = 1.6;
/// The gradient noise's steepest slope (field units a unit), a bound for the warp's (`StormLook::grid_excess`).
const CELL_WARP_SLOPE: f32 = 2.0;
/// The soak on the export march (`sc_r.z`, the look runner's): the sun diffused through the cloud, SOAK of the sun's light
/// times its height (at least 0.05), the deck's light where the octaves leave nothing (a thick deck under a low sun, the
/// faces turned from the sun). The CPU fallback lights a deck with the slab family's diffuse share instead.
const SOAK: f32 = 1.0;
/// The shape key's part.
const DECK_KEY_PART: f32 = 29.0;
/// The CPU march's lattice in air is never coarser than this, metres: a deck is a wide sheet.
const LATTICE_M: f32 = 80.0;

impl DeckLook {
    /// The cell deck's bound past its sampled heights and the grid's spline (its Worley billows are a few grid cells
    /// across; 0 for the turbulence deck, whose bound is `grid_octaves`).
    fn cells_margin(&self) -> f32 {
        if self.kind == DeckKind::Cells { 0.12 } else { 0.0 }
    }

    /// The octaves of the turbulence the footprint grid holds (their period at least GRID_PERIODS of its cells), and
    /// how far the octaves it leaves out can raise the field over their mean.
    fn grid_octaves(&self) -> (u32, f32) {
        if self.kind == DeckKind::Cells {
            return (5, 0.0);
        }
        let finest = 1000.0 / (GRID_PERIODS * GRID_CELL_M);
        let (mut held, mut excess, mut f, mut a) = (0u32, 0.0f32, self.cells_per_km, 0.5f32);
        for o in 0..5u32 {
            if f <= finest && held == o {
                held += 1;
            } else {
                excess += a * OCTAVE_EXCESS;
            }
            f *= 2.6434;
            a *= 0.5;
        }
        (held.max(1), excess)
    }
}

/// What a deck volume adds to its `VolumeShape`: its look, its seed and place in the noise, its wind frame and the sun.
#[derive(Clone)]
pub(crate) struct DeckShape {
    look: DeckLook,
    seed: u32,
    /// The deck's offset in the noise, km.
    offset: Vec3f,
    /// The wind's direction on the plane and the drift along it, metres.
    down: Vec2f,
    drift_m: f32,
    /// The sun's direction on the plane (unit; 0 with no edge toward the sun).
    sun_xz: Vec2f,
    /// The storm base's numbers (its kind only).
    storm: Option<StormLook>,
    /// Which deck it is, for the last column a thread read (`LAST_COLUMN`): each shape built gets its own
    /// (`with_column_key`), and a shape does not change once built, so a key's column is that shape's whatever its storm
    /// column reads.
    column_key: u64,
}

thread_local! {
    /// The last storm column a thread read (`DeckShape::storm_column`): its deck's key and the point's (along, across, cut,
    /// thickness) bits, and the column. A column's reads up its height (the tau_up grid's, the footprint's NH heights,
    /// the dome's over a point) read its 2D field (the warp, the masses, the rolls, the finer form, the cells' two
    /// Worleys, the lumps) once; the same bits give the same column, so the maps do not change.
    static LAST_COLUMN: std::cell::Cell<(u64, [u32; 4], (f32, f32, f32, f32))> = const { std::cell::Cell::new((0, [u32::MAX; 4], (0.0, 0.0, 0.0, 0.0))) };
}

/// The storm base's density profile, ss(base, base + rise, y) (1 - ss(top - fall, top, y)), integrated over [lo, top]
/// (lo at or over base): three-point Gauss-Legendre on the pieces between the ramps' inner ends, on each of which the
/// profile is one cubic (exact) or, where the ramps overlap on a thin column, the product of two (degree 6, all but
/// exact). The shader's `sbint`.
fn storm_profile_integral(lo: f32, base: f32, top: f32, rise: f32, fall: f32) -> f32 {
    let k1 = (base + rise).clamp(lo, top);
    let k2 = (top - fall).clamp(lo, top);
    let (a, b) = (k1.min(k2), k1.max(k2));
    let prof = |y: f32| ss(base, base + rise, y) * (1.0 - ss(top - fall, top, y));
    let piece = |x0: f32, x1: f32| {
        let (m, hw) = (0.5 * (x0 + x1), 0.5 * (x1 - x0));
        let o = hw * 0.774_596_7;
        hw * (0.555_555_6 * (prof(m - o) + prof(m + o)) + 0.888_888_9 * prof(m))
    };
    piece(lo, a) + piece(a, b) + piece(b, top)
}

use crate::patterns::smooth as ss;

#[inline]
fn floor3(p: Vec3f) -> Vec3f {
    vec3f(p.x.floor(), p.y.floor(), p.z.floor())
}

/// The corner `c` (integers as floats) hashed: the shader's `tbh`.
#[inline]
fn corner(c: Vec3f, seed: u32) -> u32 {
    hash3_u32(c.x as i32, c.y as i32, c.z as i32, seed)
}

/// A corner's gradient, uniform in the cube: the shader's `tbg`.
#[inline]
fn grad(h: u32) -> Vec3f {
    vec3f((h & 1023) as f32, ((h >> 10) & 1023) as f32, ((h >> 20) & 1023) as f32) * (1.0 / 511.5) - vec3f(1.0, 1.0, 1.0)
}

/// Gradient noise with the quintic fade, about -0.5..0.5: the shader's `tbn`.
fn gnoise(p: Vec3f, seed: u32) -> f32 {
    let i = floor3(p);
    let f = p - i;
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let u = vec3f(fade(f.x), fade(f.y), fade(f.z));
    let n = |dx: f32, dy: f32, dz: f32| grad(corner(i + vec3f(dx, dy, dz), seed)).dot(f - vec3f(dx, dy, dz));
    let (n000, n100, n010, n110) = (n(0.0, 0.0, 0.0), n(1.0, 0.0, 0.0), n(0.0, 1.0, 0.0), n(1.0, 1.0, 0.0));
    let (n001, n101, n011, n111) = (n(0.0, 0.0, 1.0), n(1.0, 0.0, 1.0), n(0.0, 1.0, 1.0), n(1.0, 1.0, 1.0));
    let x00 = n000 + (n100 - n000) * u.x;
    let x10 = n010 + (n110 - n010) * u.x;
    let x01 = n001 + (n101 - n001) * u.x;
    let x11 = n011 + (n111 - n011) * u.x;
    let y0 = x00 + (x10 - x00) * u.y;
    let y1 = x01 + (x11 - x01) * u.y;
    y0 + (y1 - y0) * u.z
}

/// Value noise 0..1 on the corner hash: the shader's `tbv`.
fn vnoise(p: Vec3f, seed: u32) -> f32 {
    let i = floor3(p);
    let f0 = p - i;
    let f = vec3f(f0.x * f0.x * (3.0 - 2.0 * f0.x), f0.y * f0.y * (3.0 - 2.0 * f0.y), f0.z * f0.z * (3.0 - 2.0 * f0.z));
    let v = |dx: f32, dy: f32, dz: f32| (corner(i + vec3f(dx, dy, dz), seed) >> 8) as f32 * (1.0 / 16_777_216.0);
    let (a, b, c, d) = (v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(1.0, 1.0, 0.0));
    let (e, g, h, j) = (v(0.0, 0.0, 1.0), v(1.0, 0.0, 1.0), v(0.0, 1.0, 1.0), v(1.0, 1.0, 1.0));
    let x0 = a + (b - a) * f.x;
    let x1 = c + (d - c) * f.x;
    let x2 = e + (g - e) * f.x;
    let x3 = h + (j - h) * f.x;
    let y0 = x0 + (x1 - x0) * f.y;
    let y1 = x2 + (x3 - x2) * f.y;
    y0 + (y1 - y0) * f.z
}

/// Worley noise, inverted: 1 at a site, 0 a cell away: the shader's `tbw`. The layer of cells the point stands in is read
/// first, and a layer under or over it only where its sites could stand nearer than the nearest yet (a site in the layer
/// under stands at least f.y away, in the one over at least 1 - f.y): the same nearest site as all 27, in about half the
/// reads for the storm base's slices.
fn worley(p: Vec3f, seed: u32) -> f32 {
    let i = floor3(p);
    let f = p - i;
    let mut d1 = 9.0f32;
    for y in [1usize, 0, 2] {
        // (less a hair for the rounding of a site's offset, which may stand an ulp past 1: the result stays exact)
        let gap = match y {
            0 => f.y - 1.0e-6,
            2 => 1.0 - f.y - 1.0e-6,
            _ => 0.0,
        };
        if gap > 0.0 && !(gap * gap < d1) {
            continue;
        }
        for z in 0..3 {
            for x in 0..3 {
                let c = i + vec3f(x as f32 - 1.0, y as f32 - 1.0, z as f32 - 1.0);
                let h = corner(c, seed);
                let o = vec3f((h & 1023) as f32, ((h >> 10) & 1023) as f32, ((h >> 20) & 1023) as f32) * (1.0 / 1023.0);
                let r = c - i + o - f;
                d1 = d1.min(r.dot(r));
            }
        }
    }
    1.0 - d1.sqrt().clamp(0.0, 1.0)
}

/// Where the shape's cut stands: the solved threshold and, for the turbulence deck, its rise toward the sun.
struct Cut {
    cut: f32,
    open: f32,
}

impl DeckShape {
    /// It with its own column key (`column_key`).
    fn with_column_key(mut self) -> DeckShape {
        // (0 is no shape's: a thread's first read never matches)
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.column_key = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self
    }

    /// The turbulence at `p` (cells) with `oct` octaves read, the rest standing in by their mean: the shader's `tbturb`.
    fn turb(&self, p0: Vec3f, oct: u32) -> f32 {
        let (mut p, mut t, mut a) = (p0, 0.0f32, 0.5f32);
        for o in 0..5u32 {
            if o < oct {
                let n = gnoise(p, self.seed);
                t += a * if (o as f32) < self.look.fold { n.abs() } else { 0.16 + 0.8 * n };
            } else {
                t += a * 0.16;
            }
            p = p * 2.6434 + vec3f(1.7, 9.2, 4.4);
            a *= 0.5;
        }
        t
    }

    /// The turbulence deck's masses at q (km): the shader's `tbmass`.
    fn mass(&self, q: Vec3f) -> f32 {
        let k = self.look.mass_per_km;
        gnoise(q * k + vec3f(3.3, 3.3, 3.3), self.seed) * 0.7 + gnoise(q * k * 2.3 + vec3f(7.1, 7.1, 7.1), self.seed) * 0.3
    }

    /// The cell deck's masses: the shader's `tbmass2`.
    fn mass2(&self, q: Vec3f) -> f32 {
        let k = self.look.mass_per_km;
        vnoise(q * k + vec3f(3.3, 3.3, 3.3), self.seed) * 0.6 + vnoise(q * k * 2.3 + vec3f(7.1, 7.1, 7.1), self.seed) * 0.3 + vnoise(q * k * 5.1 + vec3f(1.9, 1.9, 1.9), self.seed) * 0.1
    }

    /// The noise point of the wind-frame metres (`along` past the drift, `across`) at height `h` over the base: the
    /// shader's `q`.
    #[inline]
    fn q_of(&self, along: f32, h: f32, across: f32) -> Vec3f {
        let qa = along / self.look.stretch.max(0.01);
        vec3f(qa * 0.001 + self.offset.x, h * 0.001 + self.offset.y, across * 0.001 + self.offset.z)
    }

    /// The wind-frame metres of the plane point (x, z): the shader's, the drift taken off along the wind.
    #[inline]
    fn frame_of(&self, x: f32, z: f32) -> (f32, f32) {
        (x * self.down.x + z * self.down.y - self.drift_m, z * self.down.x - x * self.down.y)
    }

    /// The turbulence deck's raw field at q (km): the shader's `tbraw`.
    fn raw(&self, q: Vec3f, oct: u32) -> f32 {
        let l = &self.look;
        self.turb(vec3f(q.x, q.y * l.squash, q.z) * l.cells_per_km, oct) + self.mass(q) * l.mass
    }

    /// The field over the cut and the density (a share of sigma) at the wind-frame point, with `oct` octaves (the
    /// turbulence deck: 5 the full field, 3 the sun's far reads, 2 the dome's column; the cell deck: 5 with the
    /// erosion, less without); the shader's `tbfield` and `tbfield2`. `cut` is the cut there. (density, field - cut)
    fn field_at(&self, along: f32, h: f32, across: f32, hn: f32, dist: f32, cut: &Cut, oct: u32) -> (f32, f32) {
        let l = &self.look;
        let q = self.q_of(along, h, across);
        match l.kind {
            DeckKind::Turbulence => {
                let prof = ss(0.0, l.base_rise, hn) * (1.0 - ss(l.top_fall, 1.0, hn));
                let raw = self.raw(q, oct);
                let field = raw - (1.0 - prof) * l.profile;
                let ramp = l.ramp;
                let mut d = (field - cut.cut + 0.05 * ramp / 0.3) * ss(cut.cut, cut.cut + l.cut_edge, field) / ramp;
                let far = ss(l.far_from_m, l.far_to_m, dist);
                let mut dv = 0.0;
                if l.veil > 0.0 {
                    let band = ss(cut.cut - l.veil_band, cut.cut, field);
                    let mut tex = 0.5;
                    if oct > 2 {
                        let n = gnoise(q * l.veil_per_km + vec3f(5.1, 5.1, 5.1), self.seed) + 0.5 * gnoise(q * l.veil_per_km * 2.7 + vec3f(2.3, 2.3, 2.3), self.seed);
                        tex = 1.0 - ss(-0.18, 0.18, n - 0.45 * (2.0 * l.veil_share - 1.0));
                    }
                    dv = band * tex * l.veil * (1.0 - cut.open) * (1.0 - far);
                }
                if oct > 4 && l.texture > 0.0 {
                    let ft = gnoise(q * l.cells_per_km * 7.0 + vec3f(3.7, 3.7, 3.7), self.seed) * 0.6 + gnoise(q * l.cells_per_km * 18.0 + vec3f(1.3, 1.3, 1.3), self.seed) * 0.4;
                    d *= (1.0 + 2.0 * l.texture * ft).clamp(0.2, 2.0);
                }
                let lw = if l.water_base > 0.0 { l.water_base + (1.0 - l.water_base) * ss(0.0, l.water_full, hn) } else { 1.0 };
                (d.clamp(0.0, 1.5) * lw + dv, field - cut.cut)
            }
            // read in `field`, with the shape's thickness
            DeckKind::StormBase => unreachable!("the storm base's field is read in `field`"),
            DeckKind::Cells => {
                let kc = l.cells_per_km;
                let w = worley(q * kc, self.seed) * 0.625 + worley(q * kc * 2.03 + vec3f(11.7, 11.7, 11.7), self.seed) * 0.25 + worley(q * kc * 4.07 + vec3f(3.1, 3.1, 3.1), self.seed) * 0.125;
                let m = self.mass2(q);
                let raw = w * (1.0 - l.mass) + m * l.mass;
                let topn = l.top_fall + (1.0 - l.top_fall) * ss(0.3, 0.7, m);
                let prof = ss(0.0, l.base_rise, hn) * (1.0 - ss((0.3 * topn).max(0.2).min(0.6 * topn), topn, hn));
                let field = raw - (1.0 - prof) * l.profile;
                let mut d = ((field - cut.cut) / l.ramp).clamp(0.0, 1.0);
                if d > 0.0 && oct > 4 {
                    let det = worley(q * kc * 4.0 + vec3f(1.7, 1.7, 1.7), self.seed) * 0.5 + worley(q * kc * 9.0 + vec3f(4.2, 4.2, 4.2), self.seed) * 0.3 + worley(q * kc * 19.0 + vec3f(7.7, 7.7, 7.7), self.seed) * 0.1;
                    let e = l.erosion * det * (1.0 - 0.5 * d);
                    d = ((d - e) / (1.0 - e).max(0.05)).clamp(0.0, 1.0);
                    d *= 1.0 - l.inside + l.inside * (0.35 + 0.9 * det);
                    d *= ss(0.0, 0.08 * topn, hn - l.lift * topn * (1.0 - det));
                }
                (d, field - cut.cut)
            }
        }
    }

    /// The storm base's column at the wind-frame point (metres): (C, the full field over the cut, the base and the top
    /// over the layer's base, m); the shader's `sbcol`, `thickness` the layer's.
    fn storm_column(&self, along: f32, across: f32, cut: f32, thickness: f32) -> (f32, f32, f32, f32) {
        let bits = [along.to_bits(), across.to_bits(), cut.to_bits(), thickness.to_bits()];
        let (key, at, col) = LAST_COLUMN.get();
        if key == self.column_key && at == bits {
            return col;
        }
        let col = self.storm_column_read(along, across, cut, thickness);
        LAST_COLUMN.set((self.column_key, bits, col));
        col
    }

    /// `storm_column` read afresh.
    fn storm_column_read(&self, along: f32, across: f32, cut: f32, thickness: f32) -> (f32, f32, f32, f32) {
        let s = self.storm.as_ref().expect("a storm base has its numbers");
        let (qa, qc) = (along * 0.001, across * 0.001);
        let wq = vec3f(qa * s.warp_per_km, 7.7, qc * s.warp_per_km);
        let a = qa + gnoise(wq, self.seed) * s.warp_km + self.offset.x;
        let c = qc + gnoise(wq + vec3f(5.2, 1.3, 2.8), self.seed) * s.warp_km + self.offset.z;
        let m = gnoise(vec3f(a / s.mass_km, 0.5, c / s.mass_km), self.seed) * 0.7 + gnoise(vec3f(a / s.mass_km * 2.3, 2.5, c / s.mass_km * 2.3), self.seed) * 0.3;
        let r = gnoise(vec3f(a / (s.roll_km * s.roll_stretch), 4.5, c / s.roll_km), self.seed);
        let (mut fo, mut amp, mut k) = (0.0f32, 0.5f32, 1.0 / s.fine_km);
        for o in 0..3 {
            fo += amp * gnoise(vec3f(a * k, 9.1 + 3.1 * o as f32, c * k), self.seed);
            amp *= 0.5;
            k *= 2.3;
        }
        let mut fc = s.mass_w * m + s.roll_w * r;
        if s.cell_w > 0.0 {
            fc += s.cell_w * self.storm_cells(a, c);
        }
        let fld = fc + s.fine_w * fo;
        let cc = ss(cut, cut + s.ramp, fc) * ss(cut, cut + s.edge, fld);
        let lk = 1.0 / s.lump_km;
        let lmp = (0.5 + 1.6 * (gnoise(vec3f(a * lk, 13.3, c * lk), self.seed) * 0.65 + gnoise(vec3f(a * lk * 2.4, 17.9, c * lk * 2.4), self.seed) * 0.35)).clamp(0.0, 1.0);
        let base = s.sag_m * (1.0 - cc) + s.lump_m * (1.0 - lmp * cc) + s.fine_base_m * (0.5 - 3.0 * fo).clamp(0.0, 1.0);
        let thk = (thickness - s.sag_m - s.lump_m - s.fine_base_m).max(1.0).min(s.tall_m) * cc.max(0.0).powf(s.top_pow);
        (cc, fld.min(fc) - cut, base, base + thk)
    }

    /// The storm base's cells at the warped plane point (`a`, `c`, km; `storm_column`'s): the cell deck's Worley (1 at a
    /// site, 0 a cell away) in the cells' own warp, its second octave `cell_fine` of it: the shader's `sbcells`.
    fn storm_cells(&self, a: f32, c: f32) -> f32 {
        let s = self.storm.as_ref().expect("a storm base has its numbers");
        let (ua, uc) = (a / (s.cell_km * s.cell_stretch), c / s.cell_km);
        let k = 1.0 / CELL_WARP_PERIOD;
        let wa = s.cell_warp * gnoise(vec3f(ua * k, 11.3, uc * k), self.seed);
        let wc = s.cell_warp * gnoise(vec3f(ua * k + 3.1, 12.9, uc * k + 6.2), self.seed);
        let (ua, uc) = (ua + wa, uc + wc);
        let w = worley(vec3f(ua, 0.37, uc), self.seed);
        let w2 = worley(vec3f(ua * CELL_FINE_FREQ + 5.3, 2.07, uc * CELL_FINE_FREQ + 2.9), self.seed);
        (1.0 - s.cell_fine) * w + s.cell_fine * w2
    }

    /// The storm base's density mottle at the wind-frame point, `h` metres over the layer's base (3D): the shader's
    /// `sbdm`.
    fn storm_mottle(&self, along: f32, h: f32, across: f32) -> f32 {
        let s = self.storm.as_ref().expect("a storm base has its numbers");
        let (qa, qc, qy) = (along * 0.001 + self.offset.x, across * 0.001 + self.offset.z, h * 0.001);
        let (mut fo, mut amp, mut k) = (0.0f32, 0.5f32, 1.0 / s.mottle_km);
        for o in 0..4 {
            fo += amp * gnoise(vec3f(qa * k, qy * k + 21.1 + 3.7 * o as f32, qc * k), self.seed);
            amp *= 0.55;
            k *= 2.2;
        }
        (1.0 + s.mottle * 4.0 * fo).clamp(0.25, 1.75)
    }

    /// The storm base's density at the wind-frame point (`along`, `across`, metres) `h` metres over the layer's base, in
    /// the column `col` (`storm_column`, C over 0), as a share of sigma: its profile (rising over the base, falling under
    /// the top), its 3D mottle and, `full`, its 3D texture; `billows` (the view's own read), its lower skin eaten into by
    /// 3D billows. The shader's `tbfield`.
    fn storm_density(&self, along: f32, h: f32, across: f32, col: (f32, f32, f32, f32), full: bool, billows: bool) -> f32 {
        self.storm_densities(along, h, across, col, full, billows).0
    }

    /// `storm_density`, and beside it the density as the sun's field reads it at the point (the profile and the mottle
    /// alone: no texture and no billows, as the GPU's sun march reads lod 0), the mottle read once. Where the profile is
    /// 0 (under the base, or in the billows' hollows) the texture and the mottle are not read.
    fn storm_densities(&self, along: f32, h: f32, across: f32, col: (f32, f32, f32, f32), full: bool, billows: bool) -> (f32, f32) {
        let s = self.storm.as_ref().expect("a storm base has its numbers");
        let (_, _, base, top) = col;
        let (rise, fall) = s.ramps(top - base);
        let fade = 1.0 - ss(top - fall, top, h);
        let plain = ss(base, base + rise, h) * fade;
        // The base's billows: three octaves of 3D gradient noise raise the skin by up to billow_m, smoothly, so a mass seen
        // from below or from the side is rounded lumps of vapour with soft hollows between them, varying with height
        // too (not a height field). The base itself is a 2D height field with kilometre lumps: seen at a slant its
        // smooth skin read as draped silk at 4x (storm round 8, Q4). Only up: the column's base stays a bound (the
        // profile with billows never exceeds `plain`). At most half a column's height: eaten whole, the thin edges'
        // short columns went, and Cover's solve, which counts what the march draws, spread the masses to make it up (a
        // storm base at Cover 0.1 had cloud over 2.2 times its share of the plane).
        let mut prof = plain;
        let reach = s.billow_m.min(0.5 * (top - base));
        if billows && reach > 0.0 && h < base + reach + rise {
            let bk = 1.0 / s.billow_km;
            let q = vec3f(along * 0.001 * bk, h * 0.001 * bk, across * 0.001 * bk);
            let n = gnoise(q + vec3f(4.1, 2.3, 7.7), self.seed) * 0.57 + gnoise(q * 2.3 + vec3f(8.2, 1.7, 3.1), self.seed) * 0.29 + gnoise(q * 5.3 + vec3f(2.9, 5.5, 6.4), self.seed) * 0.14;
            let billowed = base + reach * ss(-0.35, 0.45, n);
            prof = ss(billowed, billowed + rise, h) * fade;
        }
        if !(plain > 0.0) {
            return (0.0, 0.0);
        }
        let mottle = self.storm_mottle(along, h, across) * s.thin(top - base);
        if !(prof > 0.0) {
            return (0.0, plain * mottle);
        }
        let mut tex = 1.0;
        if full {
            let tk = 1.0 / s.tex_km;
            let q = vec3f(along * 0.001 * tk, h * 0.001 * tk * 1.5, across * 0.001 * tk);
            let n = gnoise(q + vec3f(3.7, 1.1, 8.2), self.seed) * 0.6 + gnoise(q * 2.6 + vec3f(1.3, 6.1, 2.2), self.seed) * 0.4;
            tex = (1.0 + 2.0 * s.tex * n).clamp(0.3, 1.7);
        }
        (prof * tex * mottle, plain * mottle)
    }

    /// The depth over the point `h` metres over the layer's base in the column `col` (C over 0), in sigma's metres:
    /// the density profile's integral from the point (or the column's base) to its top, times the mottle's mean over
    /// that span, weighted by the profile at its three Gauss-Legendre points. The shader's `tbfield` .z (with `sbint`).
    /// The profile is integrated as the march reads it: with the top's 400 m counted whole, a thin edge's depth stood at
    /// several times its own (a 300 m edge 13 where the march read 2.7). The mottle read once half way up stood
    /// constant down a vertical line, so a tall flank's dome light stood as upright streaks (storm round 9, Size 2).
    fn storm_depth(&self, along: f32, h: f32, across: f32, col: (f32, f32, f32, f32)) -> f32 {
        let s = self.storm.as_ref().expect("a storm base has its numbers");
        let (_, _, base, top) = col;
        let lo = h.max(base);
        if !(top > lo) {
            return 0.0;
        }
        let (rise, fall) = s.ramps(top - base);
        let prof = |y: f32| ss(base, base + rise, y) * (1.0 - ss(top - fall, top, y));
        let hw = 0.5 * (top - lo);
        let mid = lo + hw;
        let (ya, yb) = (mid - 0.774_596_7 * hw, mid + 0.774_596_7 * hw);
        let (wa, wm, wb) = (0.555_555_6 * prof(ya), 0.888_888_9 * prof(mid), 0.555_555_6 * prof(yb));
        let mean = (wa * self.storm_mottle(along, ya, across) + wm * self.storm_mottle(along, mid, across) + wb * self.storm_mottle(along, yb, across))
            / (wa + wm + wb).max(1e-6);
        storm_profile_integral(lo, base, top, rise, fall) * mean * s.thin(top - base)
    }

    /// The cut at the plane point: the solved threshold, risen toward the sun for the turbulence deck.
    #[inline]
    fn cut_at(&self, shape: &VolumeShape, x: f32, z: f32) -> Cut {
        let l = &self.look;
        if l.kind == DeckKind::Cells || !(l.sun_rise != 0.0) {
            return Cut { cut: shape.threshold, open: 0.0 };
        }
        let along = (x * self.sun_xz.x + z * self.sun_xz.y) * 0.001;
        let open = ss(0.0, l.sun_km.max(0.1), along);
        Cut { cut: shape.threshold + l.sun_rise * open, open }
    }

    /// The field at `p` (metres) with `oct` octaves: (the density as a share of sigma, the field over the cut); None
    /// outside the shell.
    fn field(&self, shape: &VolumeShape, p: Vec3f, oct: u32) -> Option<(f32, f32)> {
        let h = p.y - shape.base_m;
        let hn = h / shape.thickness;
        if !(hn > 0.0 && hn < 1.0) {
            return None;
        }
        let (along, across) = self.frame_of(p.x, p.z);
        if self.storm.is_some() {
            let col = self.storm_column(along, across, shape.threshold, shape.thickness);
            let den = if col.0 > 0.0 { self.storm_density(along, h, across, col, oct > 4, false) } else { 0.0 };
            return Some((den, col.1));
        }
        let cut = self.cut_at(shape, p.x, p.z);
        Some(self.field_at(along, h, across, hn, (p.x * p.x + p.z * p.z).sqrt(), &cut, oct))
    }

    /// The recipe at the wind-frame point `f` (cells): the field's column maximum over NH heights without a cut (the cut
    /// only lowers it) plus MARGIN, what the footprint grid holds and the quantile tables measure. The other channels
    /// are unused.
    pub(super) fn at(&self, f: Vec2f, cell_m: f32, thickness: f32) -> Node {
        let (along, across) = (f.x * cell_m, f.y * cell_m);
        if let Some(s) = self.storm.as_ref() {
            // the storm base stands where its column's field passes the cut; the grid's spline round the finer form's
            // last octaves (a few cells across) may stand under it by about their reach
            let (_, over, _, _) = self.storm_column(along, across, 0.0, thickness);
            return [over + s.grid_excess() + MARGIN, 0.0, 0.0, 0.0, 0.0];
        }
        let cut = Cut { cut: 0.0, open: 0.0 };
        let (held, excess) = self.look.grid_octaves();
        let mut most = f32::NEG_INFINITY;
        for k in 0..NH {
            let hn = (k as f32 + 0.5) / NH as f32;
            let (_, over) = self.field_at(along, hn * thickness, across, hn, 0.0, &cut, held.min(4));
            most = most.max(over);
        }
        [most + excess + self.look.cells_margin() + MARGIN, 0.0, 0.0, 0.0, 0.0]
    }

    /// Its footprint at the ground point (x, z), metres (`VolumeShape::footprint_at`): how far its column's field stands
    /// over the cut at its highest over NH heights, in ramps (0 where it never passes the cut: the deck's footprint before
    /// the cell deck erodes its edges, what the quantile tables measure), held to 1, times the tail gate; the field
    /// itself, anywhere on the plane
    /// (the grid that bounds it spans the march's range only).
    pub(super) fn footprint(&self, shape: &VolumeShape, x: f32, z: f32) -> f32 {
        let g = self.gate(shape, vec2f(x, z));
        let mut most = 0.0f32;
        for k in 0..NH {
            let y = shape.base_m + (k as f32 + 0.5) / NH as f32 * shape.thickness;
            if let Some((_, over)) = self.field(shape, vec3f(x, y, z), 5) {
                most = most.max(over / self.look.ramp);
            }
        }
        (most * g).clamp(0.0, 1.0)
    }

    /// The tail gate at the ground point `q`: 1 unless the Cover is under the quantile tables' tail, where CoverRemap's
    /// gate thins the clouds by its lattice points (the shader's gate_at).
    fn gate(&self, shape: &VolumeShape, q: Vec2f) -> f32 {
        if shape.gated {
            shape.remap.gate_at(shape.frame.of(q / shape.cell_m))
        } else {
            1.0
        }
    }

    /// The field's own column maximum at the wind-frame point `f` (cells) over NH heights, all its octaves, no margin:
    /// what Cover's quantile tables measure, so the share of the plane whose column holds cloud follows the threshold
    /// (measured on the grid's bound, which stands wider than the cloud, a tiny Cover drew a fraction of its share).
    fn column_max(&self, f: Vec2f, cell_m: f32, thickness: f32) -> f32 {
        let (along, across) = (f.x * cell_m, f.y * cell_m);
        if self.storm.is_some() {
            return self.storm_column(along, across, 0.0, thickness).1;
        }
        let cut = Cut { cut: 0.0, open: 0.0 };
        let mut most = f32::NEG_INFINITY;
        for k in 0..NH {
            let hn = (k as f32 + 0.5) / NH as f32;
            most = most.max(self.field_at(along, hn * thickness, across, hn, 0.0, &cut, 5).1);
        }
        most
    }

    /// The footprint after the cover remap at the ground point `q` on the noise `n` (over the threshold).
    fn cover(&self, shape: &VolumeShape, q: Vec2f, n: f32) -> f32 {
        if shape.gated {
            shape.remap.density(n, shape.threshold, shape.frame.of(q / shape.cell_m))
        } else {
            cover_density(n, shape.threshold, FOOTPRINT_EDGE)
        }
    }

    /// The optical depth of the column over `p` read coarsely (two octaves), three reads up to the top leaning out
    /// sideways by up to half the layer (the cell deck straight up): the shader's `tbup`, times the gate.
    fn column(&self, shape: &VolumeShape, p: Vec3f, gate: f32) -> f32 {
        if self.storm.is_some() {
            // the storm base's column is known: its depth over the point, read whole
            let (along, across) = self.frame_of(p.x, p.z);
            let col = self.storm_column(along, across, shape.threshold, shape.thickness);
            let up = if col.0 > 0.0 { self.storm_depth(along, p.y - shape.base_m, across, col) } else { 0.0 };
            return up * shape.sigma * gate;
        }
        let top_m = shape.top_m - p.y;
        let mut up = 0.0f32;
        for k in 0..3 {
            let a = 2.0944 * k as f32;
            let rr = if self.look.kind == DeckKind::Cells { 0.0 } else { 0.5 * shape.thickness * (k as f32 + 0.5) / 3.0 };
            let o3 = vec3f(a.cos() * rr, (k as f32 + 0.5) / 3.0 * top_m, a.sin() * rr);
            if let Some((den, _)) = self.field(shape, p + o3, 2) {
                up += den * top_m / 3.0;
            }
        }
        up * shape.sigma * gate
    }

    /// `VolumeShape::cheap` for a deck: the density where the footprint (the column maximum) passes the threshold, no
    /// detail (its skin weight 0), the envelope where the field stands within the veil's band under the cut, its own
    /// dome the column over the point. The sun's field is the view's.
    pub(super) fn cheap(&self, shape: &VolumeShape, p: Vec3f, footprint_m: f32) -> Cheap {
        let h01 = (p.y - shape.base_m) / shape.thickness;
        let q = vec2f(p.x, p.z);
        if !(h01 > 0.0 && h01 < 1.0) || !(p.x.abs() < shape.grid.half_m() && p.z.abs() < shape.grid.half_m()) {
            return Cheap { h01, q, ..Cheap::default() };
        }
        let n = shape.grid.sample(q.x, q.y, footprint_m)[0];
        if !(n > shape.threshold) {
            return Cheap { h01, q, ..Cheap::default() };
        }
        // the grid bounds the field: cloud may stand here (the walk looks for it in short probes), and the field over
        // the cut is the cloud; the tail gate thins it at a tiny Cover
        let g = self.gate(shape, q);
        let f = self.cover(shape, q, n);
        if !(g > 0.0) {
            return Cheap { h01, q, f, ..Cheap::default() };
        }
        let air = Cheap { h01, q, f, envelope: true, ..Cheap::default() };
        if self.storm.is_some() {
            // the storm base: its column once, for the density and the depth over the point
            let (along, across) = self.frame_of(p.x, p.z);
            let h = p.y - shape.base_m;
            let col = self.storm_column(along, across, shape.threshold, shape.thickness);
            if !(col.0 > 0.0) {
                return air;
            }
            // (the sun's field at the point is the sun march's read, without the texture and the billows, as the GPU's)
            let (view, sun) = self.storm_densities(along, h, across, col, true, true);
            let view = view * g;
            if !(view > 0.0) {
                return air;
            }
            let up = self.storm_depth(along, h, across, col) * shape.sigma * g;
            return Cheap { view, h01, q, f, skin: 0.0, sun: sun * g, envelope: true, up: Some(up) };
        }
        let Some((den, _)) = self.field(shape, p, 5) else {
            return air;
        };
        let view = den * g;
        if !(view > 0.0) {
            return air;
        }
        Cheap { view, h01, q, f, skin: 0.0, sun: view, envelope: true, up: Some(self.column(shape, p, g)) }
    }

    /// The sun's field its grids and live sun steps read (`VolumeShape::extinction` over sigma): the field at three
    /// octaves (the sun march's far reads), gated as the view.
    pub(super) fn sun_field(&self, shape: &VolumeShape, p: Vec3f) -> f32 {
        let h01 = (p.y - shape.base_m) / shape.thickness;
        if !(h01 > 0.0 && h01 < 1.0) || !(p.x.abs() < shape.grid.half_m() && p.z.abs() < shape.grid.half_m()) {
            return 0.0;
        }
        let n = shape.grid.sample(p.x, p.z, 0.0)[0];
        if !(n > shape.threshold) {
            return 0.0;
        }
        let g = self.gate(shape, vec2f(p.x, p.z));
        if !(g > 0.0) {
            return 0.0;
        }
        self.field(shape, p, 3).map_or(0.0, |(den, _)| den * g)
    }

    /// The deck's numbers as the GPU export's deck reads them (cloud_gpu's export/deck.rs), and its shares of the light
    /// law.
    pub(super) fn gpu_layout(&self, shape: &VolumeShape, sun_up: f32, out: &mut UploadBuilder) {
        let l = &self.look;
        // the export doubles the shell's extinction (xa.x, the density scale): it is given half the deck's
        out.uniform("shell", [shape.base_m, shape.top_m, shape.thickness, 0.5 * shape.sigma]);
        // the storm base's diffused sun is the slab law's (sun_up / pi of the sun's light, times T_d of the depth over the
        // point in its march), the deck types' the look runner's soak
        let soak = if self.storm.is_some() { sun_up.max(0.0) / std::f32::consts::PI } else { SOAK * sun_up.max(0.05) };
        out.uniform("sc_r", [0.0, 0.0, soak, 0.0]);
        out.uniform("tb_a", [0.0, l.cells_per_km, l.mass_per_km, l.mass]);
        out.uniform("tb_b", [l.cut_edge, l.ramp, l.squash, l.profile]);
        out.uniform("tb_c", [l.base_rise, l.top_fall, l.sun_rise, l.sun_km]);
        out.uniform("tb_d", [l.veil, l.veil_band, l.veil_per_km, l.veil_share]);
        out.uniform("tb_e", [l.water_base, l.water_full, l.stretch, l.texture]);
        out.uniform("tb_f", [l.far_from_m, l.far_to_m, l.fold, (self.seed & 0xffff) as f32]);
        out.uniform("tb_g", [0.0, 0.0, self.offset.y, self.offset.z]);
        out.uniform("tb_h", [self.offset.x, 0.0, 0.0, (self.seed >> 16) as f32]);
        out.uniform("tb_i", [if l.kind == DeckKind::Cells { 1.0 } else { 0.0 }, l.erosion, l.inside, l.lift]);
        if let Some(s) = self.storm.as_ref() {
            out.uniform("sb_a", [s.mass_km, s.roll_km, s.roll_stretch, s.fine_km]);
            out.uniform("sb_b", [s.warp_per_km, s.warp_km, s.mass_w, s.roll_w]);
            out.uniform("sb_c", [s.fine_w, s.ramp, s.edge, s.sag_m]);
            out.uniform("sb_d", [s.lump_m, s.lump_km, s.fine_base_m, s.top_pow]);
            out.uniform("sb_e", [s.edge_base_m, s.edge_top_m, s.tex, s.tex_km]);
            out.uniform("sb_f", [s.mottle, s.mottle_km, RAMPS_SHARE, s.cell_w]);
            out.uniform("sb_g", [s.billow_m, s.billow_km, CELL_FINE_FREQ, CELL_WARP_PERIOD]);
            out.uniform("sb_h", [s.cell_km, s.cell_stretch, s.cell_warp, s.cell_fine]);
            out.uniform("sb_m", [s.tall_m, s.wisp_m, 0.0, 0.0]);
        }
        crate::cloud_volume_light::gpu_forward_lobe(out, l.forward_g);
    }
}

/// The volume of a deck type at `look` (design §2.2): its shell `base_m` to `top_m`, Density `density`, its cells
/// `size_km` apart (the wind frame's cell; the look's frequencies are its own), `recipe_id` in its grid's key. None at
/// no cover or no density: its footprint grid (the field's column maximum) looked up or built, the seed's tiles, and
/// Cover's share solved as the Cumulus' is (design §3), on the marched density.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build(spec: &VolumeSpec, look: DeckLook, density: f32, base_m: f32, top_m: f32, size_km: f32, recipe_id: f32, cancelled: &dyn Fn() -> bool, run: RowRunner) -> Result<Option<VolumeShape>, Cancelled> {
    build_with(spec, look, None, density, base_m, top_m, size_km, recipe_id, cancelled, run)
}

/// `build` with the storm base's numbers (`storm`, its kind only).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_with(spec: &VolumeSpec, look: DeckLook, storm: Option<StormLook>, density: f32, base_m: f32, top_m: f32, size_km: f32, recipe_id: f32, cancelled: &dyn Fn() -> bool, run: RowRunner) -> Result<Option<VolumeShape>, Cancelled> {
    let c = spec.cover;
    if !(c > 0.0) || !(density > 0.0) {
        return Ok(None);
    }
    let cell_m = size_km * 1000.0;
    let stream = cloud_layer_seed(spec.map_seed, spec.layer.seed, spec.genus);
    let streams = Streams::of(stream);
    let drift_cells = spec.layer.drift_km.unwrap_or(0.0) * 1000.0 / cell_m;
    let frame = WindFrame::new(spec.downwind, drift_cells);
    let top_m = top_m.max(base_m + 1.0);
    let thickness = top_m - base_m;
    let place = |k: u32| (hash_u32(stream ^ k.wrapping_mul(0x68e3_1da4)) >> 8) as f32 * (1.0 / 16_777_216.0);
    let [down_x, down_z, drift] = frame.gpu();
    let sun_xz = {
        let s = vec2f(spec.sun_dir.x, spec.sun_dir.z);
        let len = s.length();
        if len > 1.0e-6 { s / len } else { Vec2f::default() }
    };
    let deck = DeckShape { look, seed: hash_u32(stream ^ 0x7b1d_c0de), offset: vec3f(place(1), place(2), place(3)) * 16.0, down: vec2f(down_x, down_z), drift_m: drift * cell_m, sun_xz, storm, column_key: 0 }.with_column_key();
    // Cover's tables are measured on the deck at MEASURE_SEED (its noise seed and offset from that stream), as every
    // other type's are: the set is shared by the shape's fingerprint, which holds no seed, so a table measured on the
    // layer's own seed was whichever layer of that shape measured it first in the process (its 4096 points differ by
    // seed), and a stack's threshold hung on what had been built before it.
    let measured = {
        let place = |k: u32| (hash_u32(MEASURE_SEED ^ k.wrapping_mul(0x68e3_1da4)) >> 8) as f32 * (1.0 / 16_777_216.0);
        DeckShape { seed: hash_u32(MEASURE_SEED ^ 0x7b1d_c0de), offset: vec3f(place(1), place(2), place(3)) * 16.0, ..deck.clone() }.with_column_key()
    };
    let l = &look;
    let kind = match l.kind {
        DeckKind::Turbulence => 0.0,
        DeckKind::Cells => 1.0,
        DeckKind::StormBase => 2.0,
    };
    // the storm base's numbers its column reads (none for the other kinds, whose keys stay as they were)
    let storm_key: Vec<f32> = storm.map_or_else(Vec::new, |s| vec![s.mass_km, s.roll_km, s.roll_stretch, s.fine_km, s.warp_per_km, s.warp_km, s.mass_w, s.roll_w, s.fine_w, s.ramp, s.edge, s.sag_m, s.lump_m, s.lump_km, s.fine_base_m, s.top_pow, s.cell_km, s.cell_stretch, s.cell_warp, s.cell_fine, s.cell_w]);
    // the grid's key: everything its column maximum reads
    let grid_key = footprint_grid_key(
        &[&[recipe_id, kind, size_km, l.cells_per_km, l.mass_per_km, l.mass, l.squash, l.profile, l.base_rise, l.top_fall, l.stretch, l.fold, spec.downwind.x, spec.downwind.y, drift_cells, base_m, top_m, deck.offset.x, deck.offset.y, deck.offset.z, f32::from_bits(deck.seed)][..], &storm_key].concat(),
        stream,
        GRID_SIZE,
        GRID_SPAN_M,
    );
    let bounds = move |_: [f32; 2], _: [f32; 2]| (base_m, top_m);
    let margin = SkipMargin { across_m: 1.0, below_m: 0.0, above_m: 0.0 };
    let at_m = |x: f32, z: f32| deck.at(frame.of(vec2f(x / cell_m, z / cell_m)), cell_m, thickness);
    let grid = shared_footprint_grid(grid_key, &|| FootprintGrid::build(GRID_SIZE, GRID_SPAN_M, &at_m, &bounds, margin, cancelled, run))?;
    let noise = noise_for(spec.map_seed, cancelled, run)?;
    let billow = noise.billow(cancelled, run)?;
    let sigma = l.sigma * density;
    let steps = spec.march_steps.clamp(STEPS_LEAST, STEPS_MOST);
    let bits = f32::from_bits;
    let key = footprint_grid_key(&[density, sigma, l.sun_rise, sun_xz.x, sun_xz.y, bits(spec.map_seed), bits(grid_key as u32), bits((grid_key >> 32) as u32)], stream, TOP_COLS, DECK_KEY_PART);
    // the quantile tables: the column maximum's distribution, which these fields set (the thickness through the squash
    // and the vertical sampling)
    let fields = [kind, l.cells_per_km * size_km / l.stretch, l.cells_per_km * size_km, l.mass_per_km * size_km, l.mass, l.squash * thickness * 0.001 * l.cells_per_km, l.profile, l.base_rise, l.top_fall, l.fold];
    let set = quantile_set(fingerprint(spec.genus, FOOTPRINT_PART, &[&fields[..], &storm_key].concat()));
    let mut shape = VolumeShape {
        base_m,
        top_m,
        thickness,
        cell_m,
        frame,
        recipe: VolumeRecipe::Cumulus(CumulusRecipe { clustering: 0.0, streets: 0.0 }),
        streams,
        grid,
        grid_key,
        remap: CoverRemap::new(set.clone(), c, FOOTPRINT_EDGE, stream),
        threshold: 0.0,
        gated: false,
        share: c,
        k: 1.0,
        // The Cumulus' tables: none read for a deck (the GPU upload sends them at their lengths).
        tops: vec![0.0; TOP_COLS],
        rise: vec![0.0; RISE_ROWS],
        rise_threshold: 0.0,
        levels: vec![0.0; LEVEL_ROWS + 1],
        shape_scale: 1.0 / (SHAPE_TILE_M * VOLUME_SHAPE_TILE * size_km),
        detail_scale: 1.0 / (DETAIL_TILE_M * size_km),
        detail_texel_m: DETAIL_TILE_M * size_km / noise.detail.size() as f32,
        detail_mean: noise.detail.mean(),
        noise,
        billow,
        offset: vec3f(place(4), place(5), place(6)),
        sigma,
        carve: 1.0,
        billow_cut: 0.5,
        span: 0.3,
        erosion: 0.0,
        lean: Vec2f::default(),
        steps,
        lattice_m: LATTICE_M,
        cover: c,
        stream,
        key,
        genus: spec.genus,
        stratus: None,
        deck: Some(deck),
        ns: None,
    };
    // the tables are measured on the deck's own column maximum (its seed and offset do not move its distribution)
    let n = |_: u32, x: f32, y: f32| measured.column_max(vec2f(x, y), cell_m, thickness);
    shape.solve_share(c, &set, &n, cancelled, run)?;
    shape.key = footprint_grid_key(&[bits(key as u32), bits((key >> 32) as u32), shape.threshold, shape.share, shape.gated as u32 as f32], stream, TOP_COLS, DECK_KEY_PART);
    Ok(Some(shape))
}
