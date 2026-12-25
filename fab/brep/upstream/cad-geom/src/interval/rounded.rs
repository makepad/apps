//! Rounded interval arithmetic for certified bounds (the G^n section's certificate, the kernel's
//! proofs and an application's, such as a shaft spline's tooth bounds): every result widened
//! outward past its rounding error, so it holds the exact result of the operation on any
//! numbers in the operands. An empty or undefined result (a division by an interval holding
//! 0, a NaN) is the whole line, which no test passes.
//!
//! Fork: `sm_Ivl` and its helpers in `source/SMLib/src/SmFilletSection.cpp`
//! (tangency-labs/smlib@11ea2d9); solidcore's `blend::fillet_section` lists it in its table.
//!
//! Deviations: the widening and the products whose result is subnormal are computed where
//! the floating operation would be subnormal on numbers scaled into the normal range, bit
//! for bit the same values (an Intel core's microcode assist on every subnormal result made
//! them 17 to 25 times slower; [`round_up`], `product`).

use core::ops::{Add, Div, Mul, Sub};

use solidcore_numerics::next_up;

/// The unit roundoff of `f64`, `2^-53` (half [`f64::EPSILON`]), for rounding to nearest.
pub const UNIT: f64 = f64::EPSILON * 0.5;

/// `gamma_n = n u / (1 - n u)` with `u` = [`UNIT`]: the relative error bound of a chain of `n`
/// correctly rounded floating operations.
#[must_use]
pub fn gamma(n: usize) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let nu = n as f64 * UNIT;
    nu / (1.0 - nu)
}

/// `std::min(a, b)`: `(b < a) ? b : a` (a NaN `a` is kept).
#[inline]
pub fn cmin(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `std::max(a, b)`: `(a < b) ? b : a` (a NaN `a` is kept).
#[inline]
pub fn cmax(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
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
/// Below this, `|x| * WIDEN_REL` is strictly under half an ulp of [`WIDEN_ABS`]
/// (`2^-1050 ~= 8.29e-317`; `1.7e-301 * 2.3e-16 = 3.91e-317`), so
/// `|x| * WIDEN_REL + WIDEN_ABS == WIDEN_ABS` bit for bit.
const WIDEN_ABS_FLOOR: f64 = 1.7e-301;
/// Exact bit pattern of [`widening_tiny`] at [`WIDEN_ABS`] (`1.0e-300`), the most frequent
/// tiny interval endpoint (produced by `round_down(0.0)` / `round_up(0.0)`).
const WIDEN_AT_ABS: f64 = f64::from_bits(0x01a5_6e1f_c2f8_f35a);
/// Exact bit pattern of [`widening_tiny`] at `2.0 * WIDEN_ABS`.
const WIDEN_AT_2ABS: f64 = f64::from_bits(0x01a5_6e1f_c2f8_f35c);
/// Normal-range product fast-path threshold: `1.5e-154 * 1.5e-154 = 2.25e-308 > f64::MIN_POSITIVE`,
/// so two finite factors with magnitudes `>= PRODUCT_NORMAL_FLOOR` never produce a subnormal.
const PRODUCT_NORMAL_FLOOR: f64 = 1.5e-154;

/// `|x| * 2.3e-16 + 1.0e-300`, bit for bit, the amount [`round_down`] and [`round_up`]
/// move `x` by (not the fork's, which writes the expression; the value is the same).
///
/// For `0 < |x| <` [`WIDEN_TINY`] (every end of an interval that holds 0 is about 1e-300
/// from it) the product `|x| * 2.3e-16` is subnormal, and an Intel core takes a microcode
/// assist for every subnormal result: 28 ns against 1.6 ns for a normal one, which was
/// most of a G^n certificate's time. There it is computed on numbers scaled into the
/// normal range, as the floating operations round it ([`widening_tiny`]). Every other `x`
/// (0, a normal product, infinities, NaN) takes the expression itself.
#[inline]
fn widening(x: f64) -> f64 {
    let a = x.abs();
    if a >= WIDEN_TINY {
        return a * WIDEN_REL + WIDEN_ABS;
    }
    if a <= WIDEN_ABS_FLOOR {
        return WIDEN_ABS;
    }
    if a == WIDEN_ABS {
        return WIDEN_AT_ABS;
    }
    if a == 2.0 * WIDEN_ABS {
        return WIDEN_AT_2ABS;
    }
    if a < WIDEN_TINY {
        return widening_tiny(a);
    }
    // NaN (neither `>= WIDEN_TINY` nor `< WIDEN_TINY`)
    a * WIDEN_REL + WIDEN_ABS
}

/// `2^n` for `-1022 <= n <= 1023`, exactly.
const fn pow2(n: i64) -> f64 {
    #[allow(clippy::cast_sign_loss)]
    f64::from_bits(((1023 + n) as u64) << 52)
}

/// Veltkamp's splitter for `f64`, `2^27 + 1`.
const SPLITTER: f64 = 134_217_729.0;

/// `x` as a high part of 26 bits and the rest, `x = hi + lo` exactly (Veltkamp), for `|x|`
/// under `2^995`.
#[inline]
fn split(x: f64) -> (f64, f64) {
    let t = SPLITTER * x;
    let hi = t - (t - x);
    (hi, x - hi)
}

/// `x y` as its rounded product and that product's error, `x y = p + e` exactly (Dekker),
/// for `|x|`, `|y|` under `2^995` with `|x y|` at least `2^-900`: every partial product is
/// then 0 or at least about `2^-106 |x y|`, a normal number, so none is rounded.
#[inline]
fn two_product(x: f64, y: f64) -> (f64, f64) {
    let p = x * y;
    let (xh, xl) = split(x);
    let (yh, yl) = split(y);
    (p, ((xh * yh - p) + xh * yl + xl * yh) + xl * yl)
}

/// `a * b`, bit for bit (not the fork's, which writes the product). Where the product is
/// subnormal, an Intel core takes a microcode assist (41 ns against 2 ns; a G^n
/// certificate meets one wherever an end about 1e-300 from 0 meets a number under about
/// 2e-8): there it is the product of the factors scaled into the normal range, rounded once
/// to the subnormal grid `2^-1074` scaled alike (ties to even; [`product_subnormal`]). Every
/// other product is the floating one.
#[inline]
fn product(a: f64, b: f64) -> f64 {
    // Pure FP fast path avoids XMM->GPR `to_bits()` stalls for normal non-subnormal products
    // and exact zeros (NaN fails `>=` and `==` and falls through to `a * b`).
    if (a.abs() >= PRODUCT_NORMAL_FLOOR && b.abs() >= PRODUCT_NORMAL_FLOOR) || a == 0.0 || b == 0.0
    {
        return a * b;
    }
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

/// `x y`, positive, whose exact value is under `2^52` units of the grid it is scaled to,
/// rounded to that grid's nearest integer, ties to even: `p` is the rounded product scaled
/// to the grid (`x y 2^s` for a power of two `2^s`, so exactly the rounded `x y 2^s`) and
/// `e` the sign of the product's error. The grid's half units are `f64`s where `p` lies
/// (`p < 2^52`), so rounding the exact product to 53 bits never passes one: the two round
/// alike except where `p` is a half unit itself and the exact product lies off it, to the
/// side `e` says.
#[inline]
fn grid_rounded(p: f64, e: f64) -> f64 {
    // 2^52: adding it rounds a number in [0, 2^52) to an integer, ties to even
    const INTEGER: f64 = 4_503_599_627_370_496.0;
    let n = (p + INTEGER) - INTEGER;
    if e != 0.0 && (p - n).abs() == 0.5 {
        if e > 0.0 { p + 0.5 } else { p - 0.5 }
    } else {
        n
    }
}

/// [`product`] where it may be subnormal, for normal `a`, `b` with `969 < ea + eb < 1024`;
/// `None` where the product is not under the normal range after all (the caller's floating
/// product is then normal). Both factors are scaled by `2^300`, so the product, its error
/// and the grid `2^-1074` (now `2^-474`) are normal numbers, rounded once to that grid as
/// the floating product is (ties to even). Dekker's `two_product` error term is only needed
/// when `units` lands on an exact half-integer tie.
#[cold]
#[inline(never)]
fn product_subnormal(a: f64, b: f64) -> Option<f64> {
    const INTEGER: f64 = 4_503_599_627_370_496.0;
    let sa = a.abs() * pow2(300);
    let sb = b.abs() * pow2(300);
    let p = sa * sb;
    let units = p * pow2(474);
    if units >= pow2(52) {
        return None;
    }
    let rounded = (units + INTEGER) - INTEGER;
    let n = if (units - rounded).abs() == 0.5 {
        let (_, e) = two_product(sa, sb);
        grid_rounded(units, e)
    } else {
        rounded
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = n as u64;
    let sign = (a.to_bits() ^ b.to_bits()) & (1 << 63);
    Some(f64::from_bits(sign | n))
}

/// [`widening`] for a positive finite `a` under [`WIDEN_TINY`]: `a WIDEN_REL` rounded once
/// to the subnormal grid `2^-1074` (ties to even), then its sum with [`WIDEN_ABS`] rounded,
/// as the floating operations round them. Everything is scaled by `2^600`, so no operation
/// meets a subnormal number. Dekker's `two_product` error term is only evaluated on the rare
/// exact half-unit tie `(units - rounded).abs() == 0.5`.
#[cold]
#[inline(never)]
fn widening_tiny(a: f64) -> f64 {
    const INTEGER: f64 = 4_503_599_627_370_496.0;
    const WIDEN_ABS_SCALED: f64 = WIDEN_ABS * pow2(600);
    let sa = a * pow2(600);
    let p = sa * WIDEN_REL;
    let units = p * pow2(474);
    let rounded = (units + INTEGER) - INTEGER;
    let n = if (units - rounded).abs() == 0.5 {
        widening_tiny_tie(sa, units)
    } else {
        rounded
    };
    let t = n * pow2(-474);
    (t + WIDEN_ABS_SCALED) * pow2(-600)
}

#[cold]
#[inline(never)]
fn widening_tiny_tie(sa: f64, units: f64) -> f64 {
    let (_, e) = two_product(sa, WIDEN_REL);
    grid_rounded(units, e)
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
            crate::vector::non_negative_sqrt(cmax(self.lo, 0.0)),
            crate::vector::non_negative_sqrt(self.hi),
        )
    }

    /// The range of the square, with zero as its lower bound where the interval spans zero.
    #[must_use]
    #[inline]
    pub fn square(self) -> Self {
        if !self.is_finite() {
            return Self::whole();
        }
        let lower = Self::from(self.mig()) * Self::from(self.mig());
        let upper = Self::from(self.mag()) * Self::from(self.mag());
        Self::new(lower.lo.max(0.0), upper.hi)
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

    /// Square roots of the non-negative part, one ulp outward, without the absolute
    /// widening floor of [`Ivl::sqrt`]. An exact zero stays zero.
    #[must_use]
    pub fn sqrt_ulp(self) -> Self {
        if !self.is_finite() || self.hi < 0.0 {
            return Self::whole();
        }
        if self.hi == 0.0 {
            return Self::from(0.0);
        }
        let root = Self::outward_ulp(
            crate::vector::non_negative_sqrt(self.lo),
            crate::vector::non_negative_sqrt(self.hi),
        );
        Self::new(root.lo.max(0.0), root.hi)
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

/// Upper bound on a three-vector's Euclidean length, or infinity if no finite
/// bound is obtained. Scaling before squaring keeps extreme lengths
/// in range; directed operations enclose positive results that round to zero.
#[must_use]
pub fn norm3_upper(v: [f64; 3]) -> f64 {
    if !v.iter().all(|x| x.is_finite()) {
        return f64::INFINITY;
    }
    let m = v[0].abs().max(v[1].abs()).max(v[2].abs());
    if m == 0.0 {
        return 0.0;
    }
    let scale = Ivl::from(m);
    let squared = |x: f64| {
        let t = Ivl::from(x.abs()).div_ulp(scale);
        t.mul_ulp(t)
    };
    squared(v[0])
        .add_ulp(squared(v[1]))
        .add_ulp(squared(v[2]))
        .sqrt_ulp()
        .mul_ulp(scale)
        .hi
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
        // Select the two endpoint pairs `(x0, y0)` and `(x1, y1)` whose products give the
        // exact four-product `[lo, hi]` whenever either operand is a point or both are finite
        // and at least one does not strictly straddle zero. Sharing a single `product` +
        // `checked` tail keeps the code tiny enough to inline cleanly into hot loops.
        if b.lo == b.hi {
            let p0 = product(self.lo, b.lo);
            let p1 = product(self.hi, b.lo);
            if p0.is_nan() || p1.is_nan() {
                return Self::whole();
            }
            return Self::checked(cmin(p0, p1), cmax(p0, p1));
        }
        if self.lo == self.hi {
            let p0 = product(self.lo, b.lo);
            let p1 = product(self.lo, b.hi);
            if p0.is_nan() || p1.is_nan() {
                return Self::whole();
            }
            return Self::checked(cmin(p0, p1), cmax(p0, p1));
        }
        if self.lo <= self.hi
            && b.lo <= b.hi
            && self.lo > f64::NEG_INFINITY
            && self.hi < f64::INFINITY
            && b.lo > f64::NEG_INFINITY
            && b.hi < f64::INFINITY
        {
            let pair = if self.lo >= 0.0 {
                if b.lo >= 0.0 {
                    Some((self.lo, b.lo, self.hi, b.hi))
                } else if b.hi <= 0.0 {
                    Some((self.hi, b.lo, self.lo, b.hi))
                } else {
                    Some((self.hi, b.lo, self.hi, b.hi))
                }
            } else if self.hi <= 0.0 {
                if b.hi <= 0.0 {
                    Some((self.hi, b.hi, self.lo, b.lo))
                } else if b.lo >= 0.0 {
                    Some((self.lo, b.hi, self.hi, b.lo))
                } else {
                    Some((self.lo, b.hi, self.lo, b.lo))
                }
            } else if b.lo >= 0.0 {
                Some((self.lo, b.hi, self.hi, b.hi))
            } else if b.hi <= 0.0 {
                Some((self.hi, b.lo, self.lo, b.lo))
            } else {
                None
            };
            if let Some((x0, y0, x1, y1)) = pair {
                return Self::checked(product(x0, y0), product(x1, y1));
            }
        }
        Self::mul_four(self, b)
    }
}

impl Ivl {
    #[cold]
    #[inline(never)]
    fn mul_four(self, b: Self) -> Self {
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

/// Tangent on an interval inside [-1.5, 1.5]. Monotonic endpoint evaluation uses
/// the local Taylor enclosures for sine and cosine. If the interval exceeds the
/// local range or a positive cosine cannot be proved, return the whole line.
#[must_use]
pub fn tan_certified(x: Ivl) -> Ivl {
    if !x.is_finite() || x.mag() > 1.5 {
        return Ivl::whole();
    }
    let endpoint = |x: f64| {
        let (s, c) = sin_cos_local(Ivl::from(x));
        (c.lo > 0.0).then(|| s / c)
    };
    match (endpoint(x.lo), endpoint(x.hi)) {
        (Some(lo), Some(hi)) => Ivl::new(lo.lo, hi.hi),
        _ => Ivl::whole(),
    }
}

#[cfg(test)]
#[path = "rounded_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
