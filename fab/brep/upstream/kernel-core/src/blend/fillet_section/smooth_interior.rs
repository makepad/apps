//! Compact correction kernels for option A of issue #2356.
//!
//! Upstream: none; the approved solidcore #2356 construction, Q = 2.
//!
//! | Rust | Design |
//! |------|--------|
//! | [`correction_kernels`] | `G(d, eps)`, `G2(d, eps)` and their sided d-jets |
//!
//! Deviations: factored polynomials avoid endpoint cancellation. These primitives
//! are not wired into a surface: the correction still needs a matching interval
//! certificate, station data and rail compatibility checks. No recursion.

use crate::{Result, SolidError};

/// Value and first two derivatives with respect to the station displacement d.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CorrectionJet {
    /// Function value.
    pub value: f64,
    /// First d derivative.
    pub first: f64,
    /// Second d derivative.
    pub second: f64,
}

/// Evaluates the compact kernels `(G, G2)` of the approved Q = 2 construction.
///
/// The unique endpoint Hermite polynomials are
/// `H(u) = 3/16 + u/2 + 3u²/8 - u⁴/16` and
/// `H2(u) = 3u/32 + u²/4 + 3u³/16 - u⁵/32`.
/// Inside the window their compact residuals factor as
/// `G = -eps (1 - |u|)³ (3 + |u|) / 16`, `G2 = d G / 2`.
/// Both join zero to order two at `|d| = eps`. At d = 0, `before`
/// chooses the left jet: G's first derivative and G2's second derivative
/// have unit jumps (right minus left). The other derivatives are continuous.
///
/// Width must be strictly positive. At a rail the caller must use the exact
/// boundary extension of the complete correction, not divide by zero here.
/// A positive width does not itself prove regularity or rail compatibility.
///
/// # Errors
///
/// Returns invalid input for nonfinite d, nonpositive/nonfinite width, or
/// derivatives that cannot be represented as finite doubles.
pub fn correction_kernels(
    d: f64,
    eps: f64,
    before: bool,
) -> Result<(CorrectionJet, CorrectionJet)> {
    const OP: &str = "blend::fillet_section::smooth_interior::correction_kernels";
    if !d.is_finite() || !eps.is_finite() || eps <= 0.0 {
        return Err(SolidError::invalid_input(
            OP,
            "finite displacement and positive finite width required",
        ));
    }
    if d.abs() >= eps {
        return Ok((CorrectionJet::default(), CorrectionJet::default()));
    }
    let v = d.abs() / eps;
    let sign = if d < 0.0 || (d == 0.0 && before) {
        -1.0
    } else {
        1.0
    };
    let q = 1.0 - v;
    let g = CorrectionJet {
        value: (-q * q * q * ((3.0 + v) / 16.0)) * eps,
        first: sign * q * q * (2.0 + v) / 4.0,
        second: (-0.75 * (1.0 - v * v)) / eps,
    };
    let g2 = CorrectionJet {
        value: (d / 2.0) * g.value,
        first: (g.value + d * g.first) / 2.0,
        second: g.first + (d / 2.0) * g.second,
    };
    if [g.value, g.first, g.second, g2.value, g2.first, g2.second]
        .iter()
        .any(|v| !v.is_finite())
    {
        return Err(SolidError::invalid_input(
            OP,
            "correction derivatives exceed finite double range",
        ));
    }
    Ok((g, g2))
}

#[cfg(test)]
#[path = "smooth_interior_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
