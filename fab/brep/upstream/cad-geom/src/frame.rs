//! Proper orthonormal frames from a first axis and a second direction, the check that three
//! axes form one, and the parallel transport of a perpendicular from one tangent to the next, on
//! plain `[x, y, z]` numbers. The arithmetic is solidcore's (`geom::affine_fit`,
//! `geom::form_pipe::sweep`) operation for operation, and those modules call these, so the two
//! give the same bits.

use crate::vector::{add, cross, dot, length, length_and_unit, length_squared, scaled, sub};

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

/// The unit axes and the major radius of the ellipse about `center` lying in the plane of
/// `normal`, its major axis running to `major_end`: `x` is the unit direction from `center` to
/// `major_end`, `y` is the unit `normal` crossed with `x`, and the radius is the distance to
/// `major_end`. `None` for a `major_end` on `center` or a `normal` with no length, or numbers
/// that are not finite.
#[must_use]
pub fn ellipse_axes(
    center: [f64; 3],
    major_end: [f64; 3],
    normal: [f64; 3],
) -> Option<([f64; 3], [f64; 3], f64)> {
    let (radius, x) = length_and_unit(sub(major_end, center))?;
    let (_, n) = length_and_unit(normal)?;
    Some((x, cross(n, x), radius))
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
/// the rotation taking `a` to `b` (`u + k × u + k × (k × u) / (1 + a · b)` with `k = a × b`,
/// and `1 + a · b` as `|k|² / (1 - a · b)` past a quarter turn), then takes the part perpendicular
/// to `b` and makes it unit.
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
    // 1 + a · b, written as |a × b|² / (1 - a · b) when the turn is past a quarter (equal for unit
    // tangents, as |a × b|² = 1 - (a · b)²), so a tangent just short of reversing does not lose k
    // to cancellation and the turn stays a rotation to rounding, as in [`z_frame`].
    let k = if along < 0.0 {
        length_squared(axis) / (1.0 - along)
    } else {
        1.0 + along
    };
    let rotated = add(
        add(u, cross(axis, u)),
        [turned[0] / k, turned[1] / k, turned[2] / k],
    );
    unit(sub(rotated, scaled(b, dot(rotated, b)))).ok_or(TransportRefused::LostPerpendicular)
}

/// Why [`z_frame`] has no frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZFrameRefused {
    /// `z` is zero or not finite.
    NoZ,
    /// The `x` given is zero or not finite.
    NoX,
    /// The `x` given lies along `z` (its part across `z` is not above [`DIRECTION_EPS`] of its
    /// length).
    XAlongZ,
}

/// The proper frame `[x, y, z]` of something placed with its +z along `z` (any finite non-zero
/// length). With `x`, it is turned about `z` so that its x is `x`'s part across `z`. With none,
/// it is the shortest turn taking +Z to `z` (`k = Z × z`, `R = I + [k]× + [k]×² / (1 + Z · z)`),
/// and a half turn about +X when `z` is within `1e-12` of -Z.
///
/// # Errors
///
/// [`ZFrameRefused`] for a `z` or `x` with no direction, or an `x` along `z`.
pub fn z_frame(z: [f64; 3], x: Option<[f64; 3]>) -> Result<[[f64; 3]; 3], ZFrameRefused> {
    let (_, z) = length_and_unit(z).ok_or(ZFrameRefused::NoZ)?;
    if let Some(x) = x {
        let (_, x) = length_and_unit(x).ok_or(ZFrameRefused::NoX)?;
        let x = unit(sub(x, scaled(z, dot(x, z)))).ok_or(ZFrameRefused::XAlongZ)?;
        return Ok([x, cross(z, x), z]);
    }
    let [a, b, c] = z;
    // 1 + c, written as (a² + b²) / (1 - c) on the lower half (equal for a unit z), so a z just
    // off -Z does not lose k to cancellation and the frame stays orthonormal to rounding.
    let k = if c < 0.0 {
        (a * a + b * b) / (1.0 - c)
    } else {
        1.0 + c
    };
    if k <= 1e-12 {
        return Ok([[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]]);
    }
    Ok([
        [1.0 - a * a / k, -a * b / k, -a],
        [-a * b / k, 1.0 - b * b / k, -b],
        z,
    ])
}

/// Two z axes nearer than this (the sine of the angle between them) count as parallel in
/// [`tilt_turns`].
///
/// A part that leans by more tilts towards its lean, the one nearest way. So two parts that lean by
/// a little less and a little more than this can tilt about different lines: no choice of line for
/// parallel axes agrees with every direction of lean.
pub const PARALLEL_Z: f64 = 1e-6;

/// The turns `[turn, spin]` that take the axes `[x, y, z]` of a part, in the coordinates of a
/// base, to the nearest axes whose z is tilted by `tilt` from the base's z (from its opposite when
/// `against`). `turn` is about the base's z and `spin` about the part's own; the tilted axes are
/// the rows of `Rz(spin) · Rx(tilt) · F · Rz(turn)` for row vectors, where `F` is a half turn
/// about x when `against` and nothing otherwise.
///
/// The part tilts about the line square to both z axes, which is the least it can turn. When the
/// two z axes are parallel (to [`PARALLEL_Z`]), every line square to them is as near as the others.
/// Then it is always the line halfway between the two x axes, which does not depend on `tilt`, so
/// a small change of the tilt is a small change of the axes. `None` for numbers that are not finite.
#[must_use]
pub fn tilt_turns([x, y, z]: [[f64; 3]; 3], against: bool, tilt: f64) -> Option<[f64; 2]> {
    let ([xx, xy, _], [yx, yy, _], [zx, zy, _]) = (x, y, z);
    let turn = if crate::det::hypot(zx, zy) > PARALLEL_Z {
        // Towards the side the part leans to. A tilt past a half turn leans the other way.
        let side = if against == (crate::det::sin(tilt) < 0.0) {
            1.0
        } else {
            -1.0
        };
        crate::det::atan2(side * zx, -side * zy)
    } else {
        // Opposite x axes, a hair either way, count as a half turn one way.
        let apart = crate::det::atan2(xy, xx);
        let opposite = apart < PARALLEL_Z - std::f64::consts::PI;
        0.5 * if opposite {
            apart + std::f64::consts::TAU
        } else {
            apart
        }
    };
    // The line the part tilts about keeps its place in the part.
    let (s, c) = (crate::det::sin(turn), crate::det::cos(turn));
    let spin = crate::det::atan2(-(yx * c + yy * s), xx * c + xy * s);
    (finite(x)
        && finite(y)
        && finite(z)
        && turn.is_finite()
        && spin.is_finite()
        && tilt.is_finite())
    .then_some([turn, spin])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "frame_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
