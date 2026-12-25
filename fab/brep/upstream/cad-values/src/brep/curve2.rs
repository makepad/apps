//! Pcurves: an edge in its face's surface parameters, (u, v). 2D B-splines only, as SMLib keeps
//! its UV trim curves (`SmBSplineCurve`); 2D lines and arcs are exact as degree-1 and rational
//! quadratic splines. Evaluating one is the kernel's.
use serde::{Deserialize, Serialize};

use super::{Budget, Result, knots, numbers, require};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Curve2 {
    Spline {
        knots: Vec<f64>,
        points: Vec<[f64; 2]>,
    },
    /// Homogeneous `[u*w, v*w, w]` coefficients.
    RationalSpline {
        knots: Vec<f64>,
        homogeneous: Vec<[f64; 3]>,
    },
}

impl Curve2 {
    /// The active parameter interval `[knots[degree], knots[count]]`.
    pub fn interval(&self) -> Option<[f64; 2]> {
        let (k, count) = match self {
            Curve2::Spline { knots, points } => (knots, points.len()),
            Curve2::RationalSpline { knots, homogeneous } => (knots, homogeneous.len()),
        };
        let degree = k.len().checked_sub(count.checked_add(1)?)?;
        Some([*k.get(degree)?, *k.get(count)?])
    }
}

pub(super) fn curve2(c: &Curve2, budget: &mut Budget) -> Result<()> {
    budget.add(1)?;
    match c {
        Curve2::Spline { knots: k, points } => {
            knots(k, points.len(), budget)?;
            budget.add(points.len())?;
            numbers(points.iter().flatten().copied())
        }
        Curve2::RationalSpline {
            knots: k,
            homogeneous,
        } => {
            knots(k, homogeneous.len(), budget)?;
            budget.add(homogeneous.len())?;
            numbers(homogeneous.iter().flatten().copied())?;
            require(
                homogeneous.iter().all(|p| p[2] >= 1e-12),
                "non-positive rational weight",
            )
        }
    }
}

#[cfg(test)]
#[path = "curve2_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1, T1.
