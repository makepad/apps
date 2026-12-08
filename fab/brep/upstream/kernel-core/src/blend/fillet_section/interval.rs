//! Rounded interval arithmetic for the G^n section's certificate: every result widened
//! outward past its rounding error, so it holds the exact result of the operation on any
//! numbers in the operands. An empty or undefined result (a division by an interval holding
//! 0, a NaN) is the whole line, which no test passes.
//!
//! Fork: `sm_Ivl` and its helpers in `source/SMLib/src/SmFilletSection.cpp`
//! (tangency-labs/smlib@11ea2d9); see [`super`] for the table.
//!
//! Deviations: the widening and the products whose result is subnormal are computed in
//! integers where the floating operation would be subnormal, bit for bit the same values
//! (an Intel core's microcode assist on every subnormal result made them 17 to 25 times
//! slower; [`round_up`], `product`).

use core::ops::{Add, Div, Mul, Sub};

use crate::geom::certified::next_up;

/// `std::min(a, b)`: `(b < a) ? b : a` (a NaN `a` is kept).
#[inline]
pub fn cmin(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// `std::max(a, b)`: `(a < b) ? b : a` (a NaN `a` is kept).
#[inline]
pub fn cmax(a: f64, b: f64) -> f64 {
    if a < b {
        b
    } else {
        a
    }
}

/// `sm_Dn`: moved down by twice the rounding error of an operation that gave `x`
/// (`|x| 2^-53`, or `2^-1075` below the normal range).
#[inline]
#[must_use]
pub fn round_down(x: f64) -> f64 {
    x - widening(x)
}

/// `sm_Up`: moved up by twice the rounding error of an operation that gave `x`.
#[inline]
#[must_use]
pub fn round_up(x: f64) -> f64 {
    x + widening(x)
}

/// The relative part of [`widening`].
const WIDEN_REL: f64 = 2.3e-16;
/// The absolute part of [`widening`].
const WIDEN_ABS: f64 = 1.0e-300;
/// Below this, `|x| WIDEN_REL` is under the normal range (`9e-293 * 2.3e-16 = 2.07e-308`,
/// less than `f64::MIN_POSITIVE`, 2.2250738585072014e-308).
const WIDEN_TINY: f64 = 9.0e-293;

/// `|x| * 2.3e-16 + 1.0e-300`, bit for bit, the amount [`round_down`] and [`round_up`]
/// move `x` by (not the fork's, which writes the expression; the value is the same).
///
/// For `0 < |x| <` [`WIDEN_TINY`] (every end of an interval that holds 0 is about 1e-300
/// from it) the product `|x| * 2.3e-16` is subnormal, and an Intel core takes a microcode
/// assist for every subnormal result: 28 ns against 1.6 ns for a normal one, which was
/// most of a G^n certificate's time. There it is computed in integers as the floating
/// operations round it: the product rounded once to the subnormal grid (`2^-1074`, ties
/// to even), then the sum with 1e-300 rounded to 1e-300's grid (ties to an even
/// significand). Every other `x` (0, a normal product, infinities, NaN) takes the
/// expression itself.
#[inline]
fn widening(x: f64) -> f64 {
    let a = x.abs();
    if a > 0.0 && a < WIDEN_TINY {
        if let Some(w) = widening_tiny(a) {
            return w;
        }
    }
    a * WIDEN_REL + WIDEN_ABS
}

/// The integer significand and the exponent of a positive finite `x`:
/// `x = m 2^(e - 1075)` (a subnormal `x` has no hidden bit and `e = 1`).
fn significand_exponent(x: f64) -> (u64, u64) {
    let bits = x.to_bits();
    let e = (bits >> 52) & 0x7ff;
    let f = bits & ((1 << 52) - 1);
    if e == 0 {
        (f, 1)
    } else {
        (f | (1 << 52), e)
    }
}

/// `a * b`, bit for bit (not the fork's, which writes the product). Where the product is
/// subnormal, an Intel core takes a microcode assist (41 ns against 2 ns; a G^n
/// certificate meets one wherever an end about 1e-300 from 0 meets a number under about
/// 2e-8): there it is the product of the significands in integers, rounded once to the
/// subnormal grid `2^-1074` (ties to even). Every other product is the floating one.
#[inline]
fn product(a: f64, b: f64) -> f64 {
    let (ba, bb) = (a.to_bits(), b.to_bits());
    let (ea, eb) = ((ba >> 52) & 0x7ff, (bb >> 52) & 0x7ff);
    // |a b| < 2^(ea + eb - 2044): under 2^-1075 (rounds to 0, no assist) for ea + eb <= 969;
    // at least 2^-1022 (normal) for ea + eb >= 1024; subnormal inputs (e = 0) and
    // infinities or NaNs (e = 0x7ff, so ea + eb >= 2047) take the floating product.
    if (ea + eb).wrapping_sub(970) >= 54 || ea == 0 || eb == 0 {
        return a * b;
    }
    product_subnormal(a, b).unwrap_or(a * b)
}

/// [`product`] in integers, for normal `a`, `b` with `969 < ea + eb < 1024`; `None` where
/// the product is not under the normal range after all.
#[cold]
#[inline(never)]
fn product_subnormal(a: f64, b: f64) -> Option<f64> {
    let (ma, ea) = significand_exponent(a.abs());
    let (mb, eb) = significand_exponent(b.abs());
    // |a b| = ma mb 2^(ea + eb - 2150): in units of 2^-1074, ma mb 2^(ea + eb - 1076)
    let sh = 1076_u64.checked_sub(ea + eb)?;
    if !(1..128).contains(&sh) {
        return None;
    }
    let p = u128::from(ma) * u128::from(mb);
    if (p >> sh) >= 1 << 52 {
        return None; // normal
    }
    let n = u64::try_from(shift_rounded(p, sh, |q| q & 1 == 1)).ok()?;
    let sign = (a.to_bits() ^ b.to_bits()) & (1 << 63);
    Some(f64::from_bits(sign | n))
}

/// `q >> sh` rounded to nearest, a tie to the side `odd` does not call odd.
fn shift_rounded(q: u128, sh: u64, odd: impl Fn(u128) -> bool) -> u128 {
    let lo = q >> sh;
    let rest = q & ((1 << sh) - 1);
    let half = 1 << (sh - 1);
    if rest > half || (rest == half && odd(lo)) {
        lo + 1
    } else {
        lo
    }
}

/// [`widening`] for a positive finite `a` under [`WIDEN_TINY`], in integers; `None` where the
/// exponents leave the cases worked out (never for these constants).
#[cold]
#[inline(never)]
fn widening_tiny(a: f64) -> Option<f64> {
    let (ma, ea) = significand_exponent(a);
    let (mc, ec) = significand_exponent(WIDEN_REL);
    let (mf, ef) = significand_exponent(WIDEN_ABS);
    // a * WIDEN_REL = ma mc 2^(ea + ec - 2150), in units of the subnormal grid 2^-1074:
    // ma mc 2^(ea + ec - 1076), rounded once (ties to even)
    let sh = 1076_u64.checked_sub(ea + ec)?;
    if !(1..128).contains(&sh) {
        return None;
    }
    let n = shift_rounded(u128::from(ma) * u128::from(mc), sh, |q| q & 1 == 1);
    // t = n 2^-1074; WIDEN_ABS = mf 2^(ef - 1075), its grid 2^(ef - 1075): t is n 2^(1 - ef)
    // of those, and the sum mf + that is rounded to an integer (ties to an even
    // significand), staying in WIDEN_ABS's binade
    let sh2 = ef.checked_sub(1)?;
    if !(1..64).contains(&sh2) {
        return None;
    }
    let mf = u128::from(mf);
    if (n >> sh2) + mf >= 1 << 53 {
        return None;
    }
    let k = shift_rounded(n, sh2, |q| (mf + q) & 1 == 1);
    let k = u64::try_from(k).ok()?;
    Some(f64::from_bits(WIDEN_ABS.to_bits() + k))
}

/// `sm_Ivl`: the closed interval `[lo, hi]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ivl {
    /// The lower end.
    pub lo: f64,
    /// The upper end.
    pub hi: f64,
}

impl From<f64> for Ivl {
    /// `sm_Ivl(double d)`: the point interval `[d, d]`.
    #[inline]
    fn from(d: f64) -> Self {
        Self { lo: d, hi: d }
    }
}

impl Ivl {
    /// `sm_Ivl(double a, double b)`.
    #[must_use]
    pub const fn new(lo: f64, hi: f64) -> Self {
        Self { lo, hi }
    }

    /// `sm_Whole`: the whole line.
    #[must_use]
    pub const fn whole() -> Self {
        Self::new(f64::NEG_INFINITY, f64::INFINITY)
    }

    /// `sm_Checked`: `[a, b]` rounded outward, or the whole line if either is NaN.
    #[must_use]
    #[inline]
    pub fn checked(a: f64, b: f64) -> Self {
        if a.is_nan() || b.is_nan() {
            Self::whole()
        } else {
            Self::new(round_down(a), round_up(b))
        }
    }

    /// `self * Ivl::from(s)`, returning exact `[0.0, 0.0]` when `s == 0.0` and `self` is
    /// finite (avoids `1e-300` widening on exact zero factors).
    #[must_use]
    #[inline]
    pub fn mul_f64(self, s: f64) -> Self {
        if s == 0.0 && self.lo.is_finite() && self.hi.is_finite() {
            return Self::new(0.0, 0.0);
        }
        let p0 = product(self.lo, s);
        let p1 = product(self.hi, s);
        if p0.is_nan() || p1.is_nan() {
            return Self::whole();
        }
        Self::checked(cmin(p0, p1), cmax(p0, p1))
    }

    /// `sm_Positive(const sm_Ivl &)`: every number in it is positive.
    #[must_use]
    pub fn is_positive(self) -> bool {
        self.lo > 0.0
    }

    /// `sm_Sqrt(const sm_Ivl &)`: the square roots of its non-negative part (the whole line
    /// if it has none).
    #[must_use]
    pub fn sqrt(self) -> Self {
        // !(x.hi >= 0.0): a NaN end fails it too
        let has_non_negative = self.hi >= 0.0;
        if !has_non_negative {
            return Self::whole();
        }
        Self::checked(
            crate::geom::vector3d::sqrt(cmax(self.lo, 0.0)),
            crate::geom::vector3d::sqrt(self.hi),
        )
    }

    /// `sm_Mag`: the largest magnitude in it.
    #[must_use]
    #[inline]
    pub fn mag(self) -> f64 {
        cmax(self.lo.abs(), self.hi.abs())
    }

    /// `sm_Mig`: the least magnitude in it, 0 where it holds 0.
    #[must_use]
    pub fn mig(self) -> f64 {
        if self.lo > 0.0 {
            self.lo
        } else if self.hi < 0.0 {
            -self.hi
        } else {
            0.0
        }
    }

    /// `sm_Mid`: its middle.
    #[must_use]
    #[inline]
    pub fn mid(self) -> f64 {
        0.5 * (self.lo + self.hi)
    }

    /// `sm_Hull`: the smallest interval holding both.
    #[must_use]
    #[inline]
    pub fn hull(self, b: Self) -> Self {
        Self::new(cmin(self.lo, b.lo), cmax(self.hi, b.hi))
    }

    /// Both ends are finite and in order.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.lo.is_finite() && self.hi.is_finite() && self.lo <= self.hi
    }

    /// `[lo, hi]` moved outward by one ulp at each end, or the whole line unless both
    /// ends are finite and in order.
    ///
    /// Soundness: one ulp outward covers round-to-nearest for + - * /. A correctly
    /// rounded operation returns the double nearest its exact result, so the exact
    /// result lies between that double's neighbours (an overflow past the largest
    /// double moves the end to infinity, and the result is the whole line).
    ///
    /// This is the tighter sibling of [`Ivl::checked`], whose relative `2.3e-16 |x|`
    /// step can reach two ulps and widens exact zeros by `1e-300`. Proofs that must
    /// close at an exactly attained bound use the `*_ulp` operations built on it.
    #[must_use]
    pub fn outward_ulp(lo: f64, hi: f64) -> Self {
        if lo.is_finite() && hi.is_finite() && lo <= hi {
            Self::new(-next_up(-lo), next_up(hi))
        } else {
            Self::whole()
        }
    }

    /// `self + b` rounded one ulp outward ([`Ivl::outward_ulp`]). Adding an exact 0 is
    /// exact in IEEE arithmetic and is returned unwidened. Not finite: the whole line.
    #[must_use]
    pub fn add_ulp(self, b: Self) -> Self {
        if !self.is_finite() || !b.is_finite() {
            Self::whole()
        } else if self == Self::from(0.0) {
            b
        } else if b == Self::from(0.0) {
            self
        } else {
            Self::outward_ulp(self.lo + b.lo, self.hi + b.hi)
        }
    }

    /// `self - b` rounded one ulp outward. Subtracting an exact 0 is exact, and a point
    /// interval `[x, x]` holds only the double `x`, so `[x, x] - [x, x]` is exactly 0
    /// (IEEE `x - x == 0` for finite `x`). Not finite: the whole line.
    #[must_use]
    pub fn sub_ulp(self, b: Self) -> Self {
        if !self.is_finite() || !b.is_finite() {
            Self::whole()
        } else if self.lo == self.hi && self == b {
            Self::from(0.0)
        } else if b == Self::from(0.0) {
            self
        } else {
            Self::outward_ulp(self.lo - b.hi, self.hi - b.lo)
        }
    }

    /// `self * b` rounded one ulp outward. A product with an exact 0 or 1 is exact and
    /// is returned unwidened. Not finite: the whole line.
    #[must_use]
    pub fn mul_ulp(self, b: Self) -> Self {
        if !self.is_finite() || !b.is_finite() {
            return Self::whole();
        }
        if self == Self::from(0.0) || b == Self::from(0.0) {
            return Self::from(0.0);
        }
        if self == Self::from(1.0) {
            return b;
        }
        if b == Self::from(1.0) {
            return self;
        }
        // Finite operands: a product overflows to infinity but is never NaN.
        let products = [
            self.lo * b.lo,
            self.lo * b.hi,
            self.hi * b.lo,
            self.hi * b.hi,
        ];
        Self::outward_ulp(
            products.into_iter().fold(f64::INFINITY, f64::min),
            products.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    /// `self / b` rounded one ulp outward, for a divisor that excludes 0 (otherwise the
    /// whole line). Dividing by an exact 1, dividing an exact 0, and `[x, x] / [x, x]`
    /// are exact and are returned unwidened. Not finite: the whole line.
    #[must_use]
    pub fn div_ulp(self, b: Self) -> Self {
        let excludes_zero = b.lo > 0.0 || b.hi < 0.0;
        if !self.is_finite() || !b.is_finite() || !excludes_zero {
            return Self::whole();
        }
        if self == Self::from(0.0) || b == Self::from(1.0) {
            return self;
        }
        if self.lo == self.hi && self == b {
            return Self::from(1.0);
        }
        let quotients = [
            self.lo / b.lo,
            self.lo / b.hi,
            self.hi / b.lo,
            self.hi / b.hi,
        ];
        Self::outward_ulp(
            quotients.into_iter().fold(f64::INFINITY, f64::min),
            quotients.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    }
}

impl Add for Ivl {
    type Output = Self;
    #[inline]
    fn add(self, b: Self) -> Self {
        Self::checked(self.lo + b.lo, self.hi + b.hi)
    }
}

impl Sub for Ivl {
    type Output = Self;
    #[inline]
    fn sub(self, b: Self) -> Self {
        Self::checked(self.lo - b.hi, self.hi - b.lo)
    }
}

impl Mul for Ivl {
    type Output = Self;
    #[inline]
    fn mul(self, b: Self) -> Self {
        // A point operand (both ends the same bits, as `Ivl::from` makes) gives two distinct
        // end products, not four: the other two are the same products again, which the min
        // and max below take unchanged, so these are the four-product ends bit for bit.
        if b.lo.to_bits() == b.hi.to_bits() || self.lo.to_bits() == self.hi.to_bits() {
            let (p0, p1) = if b.lo.to_bits() == b.hi.to_bits() {
                (product(self.lo, b.lo), product(self.hi, b.lo))
            } else {
                (product(self.lo, b.lo), product(self.lo, b.hi))
            };
            if p0.is_nan() || p1.is_nan() {
                return Self::whole();
            }
            return Self::checked(cmin(p0, p1), cmax(p0, p1));
        }
        // Sign-separated finite intervals determine their min and max from two products,
        // matching the four-product ends bit for bit.
        if self.lo <= self.hi && b.lo <= b.hi {
            if self.lo > 0.0 && self.hi < f64::INFINITY {
                if b.lo > 0.0 && b.hi < f64::INFINITY {
                    return Self::checked(product(self.lo, b.lo), product(self.hi, b.hi));
                }
                if b.hi < 0.0 && b.lo > f64::NEG_INFINITY {
                    return Self::checked(product(self.hi, b.lo), product(self.lo, b.hi));
                }
            } else if self.hi < 0.0 && self.lo > f64::NEG_INFINITY {
                if b.hi < 0.0 && b.lo > f64::NEG_INFINITY {
                    return Self::checked(product(self.hi, b.hi), product(self.lo, b.lo));
                }
                if b.lo > 0.0 && b.hi < f64::INFINITY {
                    return Self::checked(product(self.lo, b.hi), product(self.hi, b.lo));
                }
            }
        }
        let p0 = product(self.lo, b.lo);
        let rest = [
            product(self.lo, b.hi),
            product(self.hi, b.lo),
            product(self.hi, b.hi),
        ];
        let mut lo = p0;
        let mut hi = p0;
        for pi in rest {
            if pi.is_nan() {
                return Self::whole();
            }
            lo = cmin(lo, pi);
            hi = cmax(hi, pi);
        }
        Self::checked(lo, hi)
    }
}

impl Div for Ivl {
    type Output = Self;
    #[inline]
    fn div(self, b: Self) -> Self {
        let excludes_zero = b.lo > 0.0 || b.hi < 0.0;
        if !excludes_zero {
            return Self::whole();
        }
        self * Self::checked(1.0 / b.hi, 1.0 / b.lo)
    }
}

/// The reciprocals [`Ivl`] division multiplies by for the Taylor steps of
/// [`sin_cos_local`], `k = 2n (2n + 1)` for the sine and `(2n - 1) 2n` for the cosine,
/// `n = 1..=20`: each `Ivl::checked(1 / k, 1 / k)`, the very interval `x / [k, k]` forms
/// (a point divisor excludes 0). A pure function of constants, formed per call (forty
/// divisions, no kept state).
fn taylor_steps() -> [[Ivl; 20]; 2] {
    let step = |k: u32| {
        let k = f64::from(k);
        Ivl::checked(1.0 / k, 1.0 / k)
    };
    // index i is the step n = i + 1
    let n = |i: usize| u32::try_from(i + 1).unwrap_or(u32::MAX);
    [
        std::array::from_fn(|i| step(2 * n(i) * (2 * n(i) + 1))),
        std::array::from_fn(|i| step((2 * n(i) - 1) * 2 * n(i))),
    ]
}

/// Rigorous sine/cosine intervals from Taylor's alternating remainder on |x|<=1.5.
/// Twenty terms are evaluated with outward arithmetic and widened by the next
/// term. This primitive makes no assumption about a platform libm error bound.
fn sin_cos_local(x: Ivl) -> (Ivl, Ivl) {
    if !x.lo.is_finite() || !x.hi.is_finite() || x.lo > x.hi || x.mag() > 1.5 {
        return (Ivl::whole(), Ivl::whole());
    }
    let square = x * x;
    let mut sine = x;
    let mut cosine = Ivl::from(1.0);
    let mut st = x;
    let mut ct = Ivl::from(1.0);
    let [sine_steps, cosine_steps] = taylor_steps();
    for (n, (s_step, c_step)) in (1..=20_u32).zip(sine_steps.iter().zip(&cosine_steps)) {
        // `st * square / k` is `st * square * [1/k]`, its divisor's reciprocal kept
        st = st * square * *s_step;
        ct = ct * square * *c_step;
        if n % 2 == 0 {
            sine = sine + st;
            cosine = cosine + ct;
        } else {
            sine = sine - st;
            cosine = cosine - ct;
        }
    }
    let sr = (st * square / Ivl::from(42.0 * 43.0)).mag();
    let cr = (ct * square / Ivl::from(41.0 * 42.0)).mag();
    (sine + Ivl::new(-sr, sr), cosine + Ivl::new(-cr, cr))
}

/// Sine/cosine with interval-enclosed quadrant reduction. The selected quadrant
/// is an exactly representable integer; the remainder must fit the local Taylor
/// interval. Unproved argument reduction returns the whole line in both outputs.
pub fn sin_cos_certified(angle: Ivl) -> (Ivl, Ivl) {
    let quadrant = (angle.mid() / std::f64::consts::FRAC_PI_2).round();
    // Binary64 represents every integer through 2^52 exactly. This also keeps
    // the conversion to i64 and subsequent modulo operation in their ranges.
    if !quadrant.is_finite() || quadrant.abs() > 4_503_599_627_370_496.0 {
        return (Ivl::whole(), Ivl::whole());
    }
    let tau = std::f64::consts::TAU;
    let reduced = angle - Ivl::from(quadrant) * (Ivl::checked(tau, tau) / Ivl::from(4.0));
    let (s, c) = sin_cos_local(reduced);
    let negative = |x: Ivl| Ivl::from(0.0) - x;
    // `& 3` is the Euclidean remainder by 4 in two's complement.
    match (quadrant as i64) & 3 {
        0 => (s, c),
        1 => (c, negative(s)),
        2 => (negative(s), negative(c)),
        _ => (negative(c), s),
    }
}

#[cfg(test)]
#[path = "interval_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
