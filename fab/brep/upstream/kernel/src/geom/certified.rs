//! Certified comparisons: a computed quantity with a bound on the rounding of computing
//! it, and the three-way answer of comparing it with a tolerance. A query that decides
//! with a tolerance answers [`Verdict::Yes`] or [`Verdict::No`] only when the bound
//! proves it, and [`Verdict::Undecided`] when the tolerance lies within the bound: it
//! decides nothing at a tolerance it can't prove.
//!
//! The bounds use Higham's `gamma_k = k u / (1 - k u)` (`u` the unit roundoff, half
//! `f64::EPSILON`): `k` floating-point operations, each correctly rounded, move a
//! result by at most `gamma_k` relative to the size of its terms. `cos`, `sin` and
//! `atan2` are taken as within one ulp of the true value (the platform's libm; IEEE
//! does not round them correctly), counted as two roundings each.
//!
//! Not upstream. Deviations: none (no upstream counterpart). No recursion.

use crate::geom::vector3d::{Point3, Vec3};

/// `gamma_k = k u / (1 - k u)`: the kernel's one copy, [`crate::nurbs::math::gamma`].
pub use crate::nurbs::math::gamma;

/// `a > b`, false for a NaN: a refusal written `!above(..)` refuses NaN too.
#[must_use]
pub fn above(a: f64, b: f64) -> bool {
    matches!(a.partial_cmp(&b), Some(core::cmp::Ordering::Greater))
}

/// The next double above `x` (`f64::next_up` needs Rust 1.86; the MSRV is 1.85). The
/// sign branches prevent integer wrap: positive finite bits are below +infinity's, and
/// negative nonzero bits are above the sign bit. NaN and +infinity are returned as is.
#[must_use]
pub(crate) fn next_up(x: f64) -> f64 {
    if x.is_nan() || x == f64::INFINITY {
        x
    } else if x == 0.0 {
        f64::from_bits(1)
    } else if x > 0.0 {
        f64::from_bits(x.to_bits() + 1)
    } else {
        f64::from_bits(x.to_bits() - 1)
    }
}

/// The next double below `x`, using the same MSRV-compatible primitive as
/// [`next_up`]. Both signed zeros step to the negative minimum subnormal;
/// negative infinity and NaN (including its sign and payload) are unchanged.
#[must_use]
pub(crate) fn next_down(x: f64) -> f64 {
    if x.is_nan() {
        x
    } else {
        -next_up(-x)
    }
}

/// The answer of comparing a certified quantity with a tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Proved: true for every value within the bound.
    Yes,
    /// Proved: false for every value within the bound.
    No,
    /// The tolerance lies within the bound: not decided.
    Undecided,
}

impl Verdict {
    /// Both: `No` when either is, `Yes` when both are, `Undecided` otherwise.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::No, _) | (_, Self::No) => Self::No,
            (Self::Yes, Self::Yes) => Self::Yes,
            _ => Self::Undecided,
        }
    }

    /// Whether it is proved true.
    #[must_use]
    pub fn is_yes(self) -> bool {
        self == Self::Yes
    }
}

/// A computed value and a bound on its distance from the exact value of the same
/// expression on the same inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounded {
    /// The computed value.
    pub value: f64,
    /// `|value - exact| <= bound`.
    pub bound: f64,
}

impl Bounded {
    /// Whether the exact value is at most `tol`. `Yes` needs the rounded `value + bound`
    /// strictly below `tol`: rounding is monotone and `tol` a double, so the exact sum is then
    /// below it too (a sum that rounds down onto `tol` is `Undecided`); a bound of 0 is an
    /// exact value, compared as it is. `No` needs `value - bound` above it, by the same
    /// argument. A bound that is negative or not a number bounds nothing: `Undecided`.
    #[must_use]
    pub fn at_most(self, tol: f64) -> Verdict {
        if !(self.value.is_finite() && self.bound.is_finite() && self.bound >= 0.0) {
            Verdict::Undecided
        } else if self.value + self.bound < tol || (self.bound == 0.0 && self.value <= tol) {
            Verdict::Yes
        } else if self.value - self.bound > tol {
            Verdict::No
        } else {
            Verdict::Undecided
        }
    }

    /// Whether the exact value is above `tol`.
    #[must_use]
    pub fn above(self, tol: f64) -> Verdict {
        match self.at_most(tol) {
            Verdict::Yes => Verdict::No,
            Verdict::No => Verdict::Yes,
            Verdict::Undecided => Verdict::Undecided,
        }
    }
}

/// The absolute part of [`distance`]'s bound: squares below the smallest normal double
/// round by up to half a subnormal unit each, absolutely, so the sum of three is off by at
/// most `3 * 2^-1075` and its root by the root of that, about `2.8e-162`.
pub const UNDERFLOW_ROOT: f64 = 1e-161;

/// The distance between two given points, `|a - b|` as [`Vec3::length`] computes it:
/// each difference rounds once, the sum of squares three times, the root once, so
/// the computed value is within `gamma_5` of exact, relatively, while the squares are
/// normal doubles, and within [`UNDERFLOW_ROOT`] more, absolutely, when they underflow
/// (points closer than about `1e-154`: two points `1e-170` apart have a computed
/// distance of 0).
#[must_use]
pub fn distance(a: Point3, b: Point3) -> Bounded {
    let value = (a - b).length();
    Bounded {
        value,
        bound: gamma(5) * value + UNDERFLOW_ROOT,
    }
}

/// `|a - b|` for two given numbers: one rounding.
#[must_use]
pub fn difference(a: f64, b: f64) -> Bounded {
    let value = (a - b).abs();
    Bounded {
        value,
        bound: gamma(1) * value,
    }
}

/// `v` made unit by [`Vec3::unitize`], or `None` for a vector not finite or one it refuses
/// (shorter than `1e-12`): each component within [`unit_error`] of `v / |v|`.
#[must_use]
pub fn unit(v: Vec3) -> Option<Vec3> {
    if !(v.x.is_finite() && v.y.is_finite() && v.z.is_finite()) {
        return None;
    }
    v.unitize().ok()
}

/// The error of each component of a unit vector made by [`unit`] from a given `v`:
/// `v / |v|`, the squared length within `gamma_3`, then the root and the quotient,
/// within `gamma_4` absolute (a unit vector's components being at most 1); a vector
/// whose squared length rounds to 1 is kept as it is, as near. Counted as `gamma_6`.
#[must_use]
pub fn unit_error() -> f64 {
    gamma(6)
}

/// The error of each component of a unit vector made by [`unit`] from a `c` whose
/// components are each within `ec` of exact: `|delta c| <= 2 ec` (`sqrt 3 < 2`) moves
/// the direction by at most `2 |delta c| / |c|`, then [`unit_error`]'s rounding.
#[must_use]
pub fn unit_error_of(ec: f64, c_length: f64) -> f64 {
    4.0 * ec / (c_length * (1.0 - gamma(5))) + gamma(6)
}

/// The bound on the dot of two vectors of length at most about 1 whose components
/// are within `ea` and `eb` of exact: `|delta a| <= 2 ea` (`sqrt 3 < 2`), so the inputs
/// move the dot by at most `2 (ea + eb) + 4 ea eb`, and its rounding by `gamma_3` of
/// the terms' size.
#[must_use]
pub fn dot_error(ea: f64, eb: f64) -> f64 {
    2.0 * (ea + eb) + 4.0 * ea * eb + gamma(3) * (1.0 + 2.0 * ea) * (1.0 + 2.0 * eb)
}

/// `a . b`, certified, for vectors as [`dot_error`] takes them.
#[must_use]
pub fn dot(a: Vec3, b: Vec3, ea: f64, eb: f64) -> Bounded {
    Bounded {
        value: a.dot(b),
        bound: dot_error(ea, eb),
    }
}

/// `1 - a . b`, certified, for vectors as [`dot_error`] takes them: the subtraction
/// rounds once more.
#[must_use]
pub fn one_minus_dot(a: Vec3, b: Vec3, ea: f64, eb: f64) -> Bounded {
    let value = 1.0 - a.dot(b);
    Bounded {
        value,
        bound: dot_error(ea, eb) * (1.0 + gamma(1)) + gamma(1) * value.abs(),
    }
}

/// `|a x b|`, certified, for vectors as [`dot_error`] takes them: the inputs move the
/// cross by at most `2 (ea + eb) + 4 ea eb`, each component's two products and
/// difference by `gamma_2` of the terms (at most `4 gamma_2` over the vector), and the
/// length rounds as [`distance`]'s.
#[must_use]
pub fn cross_length(a: Vec3, b: Vec3, ea: f64, eb: f64) -> Bounded {
    let value = a.cross(b).length();
    let input = 2.0 * (ea + eb) + 4.0 * ea * eb;
    let rounding = 4.0 * gamma(2) * (1.0 + 2.0 * ea) * (1.0 + 2.0 * eb);
    Bounded {
        value,
        bound: (input + rounding) * (1.0 + gamma(4)) + gamma(4) * value,
    }
}

/// `x * s` for a bounded `x` and a given non-negative `s`: the bound scaled, plus
/// the product's rounding (relative, and a subnormal unit for a product that underflows).
#[must_use]
pub fn scaled(x: Bounded, s: f64) -> Bounded {
    let value = x.value * s;
    Bounded {
        value,
        bound: x.bound * s * (1.0 + gamma(1)) + gamma(1) * value.abs() + f64::from_bits(1),
    }
}

#[cfg(test)]
#[path = "certified_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
