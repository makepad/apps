//! The storm base as a cloud volume (cloud_volume_deck.rs holds its field as the deck's third kind, cloud_gpu's
//! export/stormbase.rs draws it): a low layer of thick rolling masses, the dark bands of a stormy broken overcast. Its
//! darkness is its depth and the bright layers over it (cloud_light.rs: its sun and its dome are what those pass), its
//! light parts the thin cloud between its cores and the gaps where the layer over it shows.
//!
//! - **The masses**: a column of cloud over every plane point, its thickness share C rising from the cut (Cover's
//!   solved threshold) over a wide ramp of a coarse field: broad masses one a Size, rolls along the wind about 0.4 of
//!   it across (Rolls their share), the plane warped. Its outline is torn by finer form (three octaves from an eighth
//!   of a Size), which also moves the base; it is not in the thickness (as the thickness the finer form stood as spikes
//!   hundreds of metres tall on a few hundred metres).
//! - **A column**: its base sags where it is thin and hangs in lumps where it is thick, its top stands C^1.3 of the
//!   layer over the base (wide and shallow masses: a fast-rising thickness showed tall lit walls), its density rising
//!   over 120 m from the base and falling over 400 m under the top, with a 3D texture inside and a 3D mottle of its
//!   density in blobs from a tenth of a Size (Mottling): from below the light through it mottles at every scale (a
//!   mottle of whole columns stood as upright streaks seen from the side), its lower skin eaten into by 3D billows
//!   from 0.067 of a Size (from below and from the side the masses are rounded lumps of vapour, not the smooth skin of a
//!   height field). A layer under 2.6 km takes these lengths
//!   as shares of its thickness, a column under 650 m its density's rise and fall as shares of its height.
//! - **The light** (export/stormbase.rs): the sun diffused through the layer by the slab law, sun_up / pi of the sun's
//!   light times T_d of the depth over the point (T_d = 1 / (1 + TD_K tau)), and the dome through the same T_d; the
//!   depth over a point is its column's density profile integrated from it to the top, times the mean of its mottle
//!   over that span (read at three heights).

use super::deck::{DeckKind, DeckLook, StormLook};
use super::*;

/// The recipe's id in the footprint grid's key.
const SB_RECIPE: f32 = 13.0;
/// Its extinction a metre at Density 1: a 2 km core is an optical depth of about 75 (T_d 0.11), a 300 m edge about 7.8
/// (0.54), a 100 m one 2.6 (0.78).
const SB_SIGMA: f32 = 0.0432;
/// The base's sag, its lumps' depth and the finer form's reach on it, and the density's rise over the base and fall
/// under the top (m), for a layer of at least LENGTHS_LAYER_M; a thinner layer takes them as shares of its thickness
/// (their sum, 650 m, a quarter of it), so its columns still stand tall enough to reach the full density (at the
/// metres themselves a 600 m layer's columns were 1 m tall and drew nothing while Cover still solved its share).
const SAG_M: f32 = 200.0;
const LUMP_M: f32 = 300.0;
const FINE_BASE_M: f32 = 150.0;
const EDGE_BASE_M: f32 = 120.0;
const EDGE_TOP_M: f32 = 400.0;
const LENGTHS_LAYER_M: f32 = 4.0 * (SAG_M + LUMP_M + FINE_BASE_M);
/// The base's billows: how far up they eat into a column's lower skin (m, as the other lengths a share of a thinner
/// layer) and their size, a share of Size (600 m at Size 9): from below and from the side the masses are rounded lumps of
/// vapour, not the smooth skin of the base's height field (the "smooth silk" at 4x, storm round 8).
const BILLOW_M: f32 = 250.0;
const BILLOW_SHARE: f32 = 0.067;
/// The separate cells (storm round 9): the cell deck's Worley CELL_SHARE of Size apart (5.4 km at Size 9), CELL_STRETCH
/// times that along the wind, warped by CELL_WARP of a cell, CELL_FINE of it a second octave (lobed masses, not round
/// ones), over the masses at CELL_MASS_W (whole groups of cells and wide gaps between) and the rolls at CELL_ROLL_SHARE
/// of Rolls; the thickness rising over CELL_RAMP of the field (about a third of a cell: domes, not walls).
const CELL_SHARE: f32 = 0.6;
const CELL_STRETCH: f32 = 1.4;
const CELL_WARP: f32 = 0.9;
const CELL_FINE: f32 = 0.35;
const CELL_MASS_W: f32 = 0.8;
const CELL_ROLL_SHARE: f32 = 0.5;
const CELL_RAMP: f32 = 0.3;
/// A column stands at most this share of the cells' spacing over its base (`StormLook::tall_m`): at Size 9 (5.4 km
/// apart) 2.16 km, over a 2.7 km layer's own usable height, so its cells are as they were; at a small Size the masses
/// are as squat as at a large one, domes and not spires (storm round 10, T6). So the masses rise with the layer's
/// thickness only up to this height (at Size 5, 1.2 km): a thicker layer past it deepens its shell, not its masses.
const CELL_TALL: f32 = 0.4;
/// A column shorter than this (m, as the other lengths a share of a thinner layer) is a wisp whose density falls with
/// its height (`StormLook::wisp_m`).
const WISP_M: f32 = 150.0;

/// The volume of a storm base `spec`, None at no cover or no density.
pub(super) fn build(spec: &VolumeSpec, cancelled: &dyn Fn() -> bool, run: RowRunner) -> Result<Option<VolumeShape>, Cancelled> {
    let b = spec.layer.stormbase_params();
    let size = b.size_km;
    let lengths = ((b.tops_m - b.base_m) / LENGTHS_LAYER_M).clamp(0.0, 1.0);
    let storm = StormLook {
        mass_km: size,
        roll_km: 0.39 * size,
        roll_stretch: 3.0,
        fine_km: 0.133 * size,
        warp_per_km: 2.25 / size,
        warp_km: 0.089 * size,
        mass_w: CELL_MASS_W,
        roll_w: CELL_ROLL_SHARE * b.rolls,
        fine_w: 0.25,
        ramp: CELL_RAMP,
        edge: 0.03,
        sag_m: SAG_M * lengths,
        lump_m: LUMP_M * lengths,
        lump_km: 0.133 * size,
        fine_base_m: FINE_BASE_M * lengths,
        top_pow: 1.3,
        edge_base_m: EDGE_BASE_M * lengths,
        edge_top_m: EDGE_TOP_M * lengths,
        tex: 0.5,
        tex_km: 0.45,
        mottle: b.mottling,
        mottle_km: 0.09 * size,
        billow_m: BILLOW_M * lengths,
        billow_km: BILLOW_SHARE * size,
        cell_km: CELL_SHARE * size,
        cell_stretch: CELL_STRETCH,
        cell_warp: CELL_WARP,
        cell_fine: CELL_FINE,
        cell_w: 1.0,
        tall_m: CELL_TALL * CELL_SHARE * size * 1000.0,
        wisp_m: (WISP_M * lengths).max(1.0),
    };
    // the deck's own numbers stand unused by this kind (its field is the storm's), but for its extinction and lobe
    let look = DeckLook {
        kind: DeckKind::StormBase,
        cells_per_km: 1.0 / size,
        mass_per_km: 1.0 / size,
        mass: 0.0,
        cut_edge: 0.0,
        ramp: 1.0,
        squash: 1.0,
        profile: 0.0,
        base_rise: 0.0,
        top_fall: 1.0,
        sun_rise: 0.0,
        sun_km: 6.0,
        veil: 0.0,
        veil_band: 0.0,
        veil_per_km: 3.0,
        veil_share: 0.0,
        water_base: 0.0,
        water_full: 0.6,
        stretch: 1.0,
        texture: 0.0,
        far_from_m: 12_000.0,
        far_to_m: 35_000.0,
        fold: 0.0,
        erosion: 0.0,
        inside: 0.0,
        lift: 0.0,
        sigma: SB_SIGMA,
        forward_g: 0.6,
    };
    deck::build_with(spec, look, Some(storm), b.density, b.base_m, b.tops_m, size, SB_RECIPE, cancelled, run)
}
