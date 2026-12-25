//! Exact straight parameter-line restriction of a positive rational tensor, moved to the neutral
//! `solidcore-nurbs` with its knot-vector half and re-exported here.
pub use solidcore_nurbs::parameter_line::{
    basis_bezier, extract, restrict_row, split_basis, Error,
};

#[cfg(test)]
#[path = "parameter_line_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
