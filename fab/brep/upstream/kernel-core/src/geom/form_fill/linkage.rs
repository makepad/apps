//! Geometric continuity of order `n` (G0 … G4) between two surfaces that share a curve, in the
//! linkage-curve formulation (moved to [`solidcore_nurbs::form_fill::linkage`], which documents it).
//! The kernel keeps [`surface_jet`], which reads a surface through its evaluator, and
//! [`from_partials`] in its vectors.

use crate::eval::SurfaceEval;
use solidcore_nurbs::plan::partials::MAX_PARTIAL_ORDER;

use crate::Vec3;

/// A surface's partial derivatives on the kernel's vector, as [`SurfaceEval::partials`] gives them.
type Partials = [[Vec3; MAX_PARTIAL_ORDER + 1]; MAX_PARTIAL_ORDER + 1];

pub use solidcore_nurbs::form_fill::linkage::{Jet, Target, MAX_CONTINUITY};

const _: () = assert!(MAX_CONTINUITY == MAX_PARTIAL_ORDER);

/// The surface `s` near `uv` as a height along its unit normal `n` (either sign) over its tangent
/// plane, to order `order` (2 ..= [`MAX_CONTINUITY`]), on the frame `t = n × w`, `w` (`w` a unit
/// tangent vector): see [`Jet`]. `None` where the surface has no tangent plane (a pole) or cannot
/// be evaluated.
pub fn surface_jet(s: &SurfaceEval, uv: [f64; 2], n: Vec3, w: Vec3, order: usize) -> Option<Jet> {
    if !(2..=MAX_CONTINUITY).contains(&order) {
        return None;
    }
    from_partials(&s.partials(uv[0], uv[1])?, n, w, order)
}

/// Height jet from the source surface's exact partial derivative data
/// ([`solidcore_nurbs::form_fill::linkage::from_partials`]).
pub fn from_partials(d: &Partials, n: Vec3, w: Vec3, order: usize) -> Option<Jet> {
    solidcore_nurbs::form_fill::linkage::from_partials(
        &d.map(|row| row.map(Vec3::to_array)),
        n.to_array(),
        w.to_array(),
        order,
    )
}

#[cfg(test)]
#[path = "linkage_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
