//! Compatible rational boundary rows blended into a bounded Coons tensor net, moved to
//! [`solidcore_nurbs::form_fill`] with the guided fit's tensor basis ([`basis`]). The kernel keeps
//! thin wrappers in its vectors, and [`error`] gives back the error each refusal gave before.
use crate::error::nurbs::NurbsFailure;
use crate::{Result, SolidError, Vec3};

pub mod basis;
pub mod linkage;
pub mod quad_cap;
pub mod rechart;
pub mod regularity;

pub use solidcore_nurbs::form_fill::Refusal;
// the Coons corner join, which quad_cap qualifies its corners with
use solidcore_nurbs::form_fill::{compatible_corner, CORNER_JOIN_MM};

/// The kernel's error for a fill refusal: invalid input or a NURBS memory failure under the
/// operation the refusal names, as before the move.
pub fn error(refusal: Refusal) -> SolidError {
    match refusal {
        Refusal::Invalid { operation, reason } => SolidError::InvalidInput { operation, reason },
        Refusal::Memory { operation } => SolidError::nurbs(operation, NurbsFailure::Memory),
    }
}

/// Scale the fairing weight by the tolerance relative to the extent of all
/// control and guide points ([`solidcore_nurbs::form_fill::guide_regularization`]).
pub fn guide_regularization(
    controls: impl Iterator<Item = Vec3>,
    guides: impl Iterator<Item = Vec3>,
    tolerance: f64,
) -> f64 {
    solidcore_nurbs::form_fill::guide_regularization(
        controls.map(Vec3::to_array),
        guides.map(Vec3::to_array),
        tolerance,
    )
}

/// Cartesian net plus its separately retained positive weights.
pub struct CoonsNet {
    /// U-varying-fastest Cartesian controls.
    pub points: Vec<Vec3>,
    /// Positive homogeneous weights.
    pub weights: Vec<f64>,
    /// Whether any weight differs from one.
    pub rational: bool,
}

/// Blend bottom, top, left, right rows running with their normalized parameters
/// ([`solidcore_nurbs::form_fill::coons`]).
pub fn coons(degree: [usize; 2], knots: [&[f64]; 2], sides: [&[[f64; 4]]; 4]) -> Result<CoonsNet> {
    let net = solidcore_nurbs::form_fill::coons(degree, knots, sides).map_err(error)?;
    Ok(CoonsNet {
        points: net
            .points
            .into_iter()
            .map(|[x, y, z]| Vec3::new(x, y, z))
            .collect(),
        weights: net.weights,
        rational: net.rational,
    })
}

#[cfg(test)]
#[path = "form_fill_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
