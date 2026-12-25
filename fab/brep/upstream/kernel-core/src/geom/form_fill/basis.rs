//! Fixed tensor weights and one-sided rational derivative rows for guided fitting, moved to
//! [`solidcore_nurbs::form_fill::basis`]; the kernel's [`TensorBasis`] wraps it in its vectors.
use super::error;
use crate::{Result, Vec3};
use solidcore_nurbs::form_fill::basis as moved;

/// The U index, V index and scalar coefficient of a tensor derivative row.
pub use solidcore_nurbs::form_fill::basis::Term;

/// Validated immutable basis shared by a guided patch's repeated coordinate solves.
#[derive(Clone)]
pub struct TensorBasis(moved::TensorBasis);

impl std::fmt::Debug for TensorBasis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl TensorBasis {
    /// Own bounded clamped axes and positive weights once, independently of coordinates.
    pub fn new(degree: [usize; 2], knots: [Vec<f64>; 2], weights: Vec<f64>) -> Result<Self> {
        moved::TensorBasis::new(degree, knots, weights)
            .map(Self)
            .map_err(error)
    }
    /// The fixed weights, U varying fastest.
    pub fn weights(&self) -> &[f64] {
        self.0.weights()
    }
    /// One fixed weight at its stable local coefficient identity.
    pub fn weight(&self, i: usize, j: usize) -> Option<f64> {
        self.0.weight(i, j)
    }
    /// Tensor derivative row, with exact one-sided knot ownership and total order at most five.
    pub fn row(&self, uv: [f64; 2], orders: [usize; 2], left: [bool; 2]) -> Result<Vec<Term>> {
        self.0.row(uv, orders, left).map_err(error)
    }
    /// Apply an exact row to mutable Cartesian solve coordinates, without copying their net.
    pub fn apply<C>(&self, points: &[C], row: &[Term], point: impl Fn(&C) -> Vec3) -> Result<Vec3> {
        self.0
            .apply(points, row, |c| point(c).to_array())
            .map(|[x, y, z]| Vec3::new(x, y, z))
            .map_err(error)
    }
    /// Normal using the guided fitter's existing 1e-9 differential cutoff.
    pub fn normal<C>(
        &self,
        points: &[C],
        uv: [f64; 2],
        point: impl Fn(&C) -> Vec3,
    ) -> Option<Vec3> {
        self.0
            .normal(points, uv, |c| point(c).to_array())
            .map(|[x, y, z]| Vec3::new(x, y, z))
    }
}

#[cfg(test)]
#[path = "basis_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
