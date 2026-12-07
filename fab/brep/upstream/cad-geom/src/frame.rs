//! Proper orthonormal frames from a first axis and a second direction, the check that three
//! axes form one, and the parallel transport of a perpendicular from one tangent to the next, on
//! plain `[x, y, z]` numbers. The arithmetic is solidcore's (`geom::affine_fit`,
//! `geom::form_pipe::sweep`) operation for operation, and those modules call these, so the two
//! give the same bits.

use crate::vector::{add, cross, dot, length, length_squared, scaled, sub};

/// A direction whose length is not above this has no direction for [`frame`].
pub const DIRECTION_EPS: f64 = 1e-9;

fn finite(v: [f64; 3]) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// `v` over its length, when that length is finite and above [`DIRECTION_EPS`].
fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = length(v);
    (len > DIRECTION_EPS && len.is_finite()).then(|| [v[0] / len, v[1] / len, v[2] / len])
}

/// Whether `x`, `y` and `z` are a proper (right-handed) orthonormal frame to within `tolerance`:
/// each finite and of squared length within `tolerance` of 1, each pair's dot product within
/// `tolerance` of 0 and `(x × y) · z` at least `1 - tolerance`. `tolerance` must be finite and in
/// `[0, 1)`.
#[must_use]
pub fn proper_axes([x, y, z]: [[f64; 3]; 3], tolerance: f64) -> bool {
    tolerance.is_finite()
        && (0.0..1.0).contains(&tolerance)
        && [x, y, z]
            .iter()
            .all(|&v| finite(v) && (length_squared(v) - 1.0).abs() <= tolerance)
        && dot(x, y).abs() <= tolerance
        && dot(y, z).abs() <= tolerance
        && dot(z, x).abs() <= tolerance
        && dot(cross(x, y), z) >= 1.0 - tolerance
}

/// The proper frame `[x, y, z]` whose `x` is along `x` and whose xy-plane holds `xy`; `None`
/// when `x`, or `x × xy`, has no direction.
#[must_use]
pub fn frame(x: [f64; 3], xy: [f64; 3]) -> Option<[[f64; 3]; 3]> {
    let x = unit(x)?;
    let z = unit(cross(x, xy))?;
    Some([x, cross(z, x), z])
}

/// Why [`transport`] gives no direction. Its words are the kernel's Form pipe words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportRefused {
    /// The next tangent turns back on the previous one.
    Reverses,
    /// The carried direction lies along the next tangent.
    LostPerpendicular,
}

impl std::fmt::Display for TransportRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Reverses => "pipe path reverses direction",
            Self::LostPerpendicular => "pipe frame lost a perpendicular direction",
        })
    }
}

impl std::error::Error for TransportRefused {}

/// Carries `u`, perpendicular to the unit tangent `a`, to the unit tangent `b`: it turns `u` by
/// the rotation taking `a` to `b` (`u + k × u + k × (k × u) / (1 + a · b)` with `k = a × b`),
/// then takes the part perpendicular to `b` and makes it unit.
///
/// # Errors
///
/// [`TransportRefused::Reverses`] when `a · b` is within `1e-10` of `-1`;
/// [`TransportRefused::LostPerpendicular`] when the result has no direction.
pub fn transport(u: [f64; 3], a: [f64; 3], b: [f64; 3]) -> Result<[f64; 3], TransportRefused> {
    let along = dot(a, b).clamp(-1.0, 1.0);
    if along < -1.0 + 1e-10 {
        return Err(TransportRefused::Reverses);
    }
    let axis = cross(a, b);
    let turned = cross(axis, cross(axis, u));
    let k = 1.0 + along;
    let rotated = add(
        add(u, cross(axis, u)),
        [turned[0] / k, turned[1] / k, turned[2] / k],
    );
    unit(sub(rotated, scaled(b, dot(rotated, b)))).ok_or(TransportRefused::LostPerpendicular)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "frame_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
