//! Planning a cell grid over a profile: the cells of one shape that fill a sketch area (an outer
//! loop is the field, a loop inside it a keep-out) with their closed loops, counts and open area.
//!
//! A recipe of one kernel call (`solidcore::cell_grid`, which holds the lattice, the clipping and
//! the checks of its inputs): the record's spec and loops are converted by
//! [`solidcore_convert::cell_grid`], the kernel plans, and the plan comes back as the record's.
//! It computes no geometric quantity.

use solidcore::cell_grid as kernel;
use solidcore_convert as convert;
use solidcore_record::cell_grid::{CellGridPlan, CellGridSpec, GridCell, SketchCell};
use solidcore_record::{Loop2, Region2, Vec2};

pub use solidcore::cell_grid::{
    CellGridError, FLATTEN_TOL, MAX_CELLS, MAX_CELL_REACH, MAX_CELL_SEGMENTS, MAX_COORD, MAX_SIDES,
    MAX_SNAP_INSET, MIN_SIZE,
};

/// The grid a new cell grid starts from (the kernel's defaults).
#[must_use]
pub fn default_spec() -> CellGridSpec {
    convert::cell_grid::record_spec(&kernel::CellGridSpec::default())
}

/// The cells of the grid `spec` over `field`, closed loops of the sketch plane nested by depth:
/// an outer loop is a field, a loop inside it a keep-out, a loop inside that a field again.
///
/// # Errors
///
/// [`CellGridError`]: a parameter or the field is refused (not finite, out of range, a loop not
/// closed), or the field reaches more than [`MAX_CELLS`] lattice cells.
pub fn plan_cell_grid(field: &[Loop2], spec: &CellGridSpec) -> Result<CellGridPlan, CellGridError> {
    let plan = kernel::plan(
        &convert::cell_grid::field(field),
        &convert::cell_grid::spec(spec),
    )?;
    Ok(convert::cell_grid::record_plan(&plan))
}

/// The cells of the sketched cell `cell` on its lattice over `field` (see [`plan_cell_grid`] for
/// the field). `spec` gives `web`, `angle`, `anchor`, `clip` (`whole` or `free`; `snap` is
/// refused), `keepout_clip` and `margin`.
///
/// # Errors
///
/// [`CellGridError`]: a parameter, the profile or the field is refused, a cell overlaps a neighbour
/// or comes nearer than the web, or the field reaches more than [`MAX_CELLS`] lattice cells.
pub fn plan_sketch_cell_grid(
    field: &[Loop2],
    cell: &SketchCell,
    spec: &CellGridSpec,
) -> Result<CellGridPlan, CellGridError> {
    let plan = kernel::plan_sketch(
        &convert::cell_grid::field(field),
        &convert::cell_grid::sketch_cell(cell),
        &convert::cell_grid::spec(spec),
    )?;
    Ok(convert::cell_grid::record_plan(&plan))
}

/// The origin, in the sketch plane, of lattice cell `(i, j)` of the sketched cell `cell`.
///
/// # Errors
///
/// [`CellGridError`] when a parameter is refused.
pub fn sketch_cell_center(
    spec: &CellGridSpec,
    cell: &SketchCell,
    i: i64,
    j: i64,
) -> Result<Vec2, CellGridError> {
    kernel::sketch_cell_center(
        &convert::cell_grid::spec(spec),
        &convert::cell_grid::sketch_cell(cell),
        i,
        j,
    )
    .map(convert::record_vec2)
}

/// The opening of `cell` as regions: each counter-clockwise loop an outer loop, each clockwise
/// loop a hole of the outer loop that holds it.
///
/// # Errors
///
/// [`CellGridError`] when a loop has no decided orientation or a hole lies in no outer loop.
pub fn cell_regions(cell: &GridCell) -> Result<Vec<Region2>, CellGridError> {
    let k = convert::cell_grid::cell(cell);
    Ok(k.regions()?.iter().map(convert::record_region2).collect())
}

/// The centre, in the sketch plane, of lattice cell `(i, j)` of the grid `spec`.
///
/// # Errors
///
/// [`CellGridError`] when a parameter is refused.
pub fn cell_center(spec: &CellGridSpec, i: i64, j: i64) -> Result<Vec2, CellGridError> {
    kernel::cell_center(&convert::cell_grid::spec(spec), i, j).map(convert::record_vec2)
}

#[cfg(test)]
#[path = "cell_grid_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
