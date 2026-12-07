//! An exact fraction, the Rust form of Python's `fractions.Fraction` as the rule modules use it
//! (`rule_isopipe.py`, `rule_uspipe.py`): a rule is worked in exact fractions (a pitch of 1/11.5 in is 2/23 in) and
//! rounded once, at the end, to the places the standard prints.
//!
//! The pipe family works its tapers and straight threads in it, and the hose family builds on the NPT basic
//! dimensions in the same arithmetic (`rule_uspipe.hose_rules` rounds the unrounded E1 to four places). Every
//! operation is checked: `None` where an `i128` numerator or denominator would overflow, which only absurd inputs
//! reach.

use core::cmp::Ordering;
use core::fmt;

/// How a tie is rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tie {
    /// A tie goes to the even digit (`rule_uspipe.rnd`, the default of both rule modules' American tables).
    Even,
    /// A tie goes away from zero (`ROUND_HALF_UP`, the convention of ISO 7-1 and ISO 228-1 in `rule_isopipe.rnd`).
    Up,
}

/// An exact fraction `numerator / denominator`, always reduced, the denominator positive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ratio {
    num: i128,
    den: i128,
}

/// The greatest common divisor of two magnitudes: `b` when `a` is 0, `a` when `b` is 0.
fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    // At most about 180 steps for 128-bit numbers (Euclid's algorithm halves every two steps).
    for _ in 0..400 {
        // `None` once b is 0, when a is the greatest common divisor.
        let Some(t) = a.checked_rem(b) else { break };
        a = b;
        b = t;
    }
    a
}

fn gcd(a: i128, b: i128) -> i128 {
    // Every caller passes a denominator, above zero, so the divisor is no larger than it and fits.
    i128::try_from(gcd_u128(a.unsigned_abs(), b.unsigned_abs())).unwrap_or(1)
}

impl Ratio {
    /// Zero.
    pub const ZERO: Ratio = Ratio { num: 0, den: 1 };

    /// `numerator / denominator`, reduced on the magnitudes of the two, so that `i128::MIN` reduces as any other
    /// value does: 0/`i128::MIN` is 0/1 and `i128::MIN`/`i128::MIN` is 1/1. `None` for a zero denominator or where a
    /// reduced part does not fit (1/`i128::MIN`, whose positive denominator would be 2^127, and `i128::MIN`/-1).
    pub fn new(numerator: i128, denominator: i128) -> Option<Ratio> {
        if denominator == 0 {
            return None;
        }
        let (n, d) = (numerator.unsigned_abs(), denominator.unsigned_abs());
        let g = gcd_u128(n, d); // at least 1, as d is not 0
        let (n, d) = (n.checked_div(g)?, d.checked_div(g)?);
        let num = if (numerator < 0) == (denominator < 0) {
            i128::try_from(n).ok()?
        } else {
            0i128.checked_sub_unsigned(n)?
        };
        Some(Ratio {
            num,
            den: i128::try_from(d).ok()?,
        })
    }

    /// A whole number.
    pub fn int(n: i64) -> Ratio {
        Ratio {
            num: i128::from(n),
            den: 1,
        }
    }

    /// The numerator (reduced).
    pub fn numerator(self) -> i128 {
        self.num
    }

    /// The denominator (reduced, positive).
    pub fn denominator(self) -> i128 {
        self.den
    }

    /// Reads a decimal (`0.640327`, `-1.5`), a fraction (`3/8`), or a whole number and a fraction (`1 1/4`), as
    /// `fractions.Fraction` and the rule modules' `tf` read them. `None` for anything else or beyond 30 digits: the
    /// whole number of a mixed number is digits only (`1/2 1/4` and `1.5 1/4` are `None`).
    pub fn parse(text: &str) -> Option<Ratio> {
        let t = text.trim();
        if let Some((whole, frac)) = t.split_once(' ') {
            let w = parse_digits(whole, false)?;
            let f = Ratio::parse_plain(frac.trim())?;
            if !frac.contains('/') || f.num < 0 {
                return None;
            }
            return Ratio { num: w, den: 1 }.checked_add(f);
        }
        Ratio::parse_plain(t)
    }

    fn parse_plain(t: &str) -> Option<Ratio> {
        if let Some((a, b)) = t.split_once('/') {
            let n = parse_digits(a, true)?;
            let d = parse_digits(b, false)?;
            return Ratio::new(n, d);
        }
        let (negative, body) = match t.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, t),
        };
        let (int_part, frac_part) = body.split_once('.').unwrap_or((body, ""));
        if int_part.is_empty() && frac_part.is_empty() {
            return None;
        }
        if !int_part.bytes().all(|c| c.is_ascii_digit())
            || !frac_part.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        if int_part.len() + frac_part.len() > 30 {
            return None;
        }
        let mut n: i128 = 0;
        for c in int_part.bytes().chain(frac_part.bytes()) {
            n = n.checked_mul(10)?.checked_add(i128::from(c - b'0'))?;
        }
        let d = pow10(u32::try_from(frac_part.len()).ok()?)?;
        Ratio::new(if negative { n.checked_neg()? } else { n }, d)
    }

    /// The fraction a float's shortest text stands for (Python's `Fraction(repr(x))`, as the rule modules read a
    /// stored number): `0.1` is 1/10, not the binary value. The text is the one Python's `repr` writes, as for
    /// `Decimal::from_f64_repr`: of two shortest texts as near to the float, the one whose last digit is even.
    /// `None` for a non-finite value or one whose text has more than 30 digits (about 1e30 and up, or tiny values).
    pub fn from_f64_repr(x: f64) -> Option<Ratio> {
        Ratio::parse(&super::repr_text(x)?)
    }

    /// The sum, `None` on overflow.
    pub fn checked_add(self, o: Ratio) -> Option<Ratio> {
        let g = gcd(self.den, o.den);
        let a = self.num.checked_mul(o.den.checked_div(g)?)?;
        let b = o.num.checked_mul(self.den.checked_div(g)?)?;
        Ratio::new(
            a.checked_add(b)?,
            self.den.checked_div(g)?.checked_mul(o.den)?,
        )
    }

    /// The difference, `None` on overflow.
    pub fn checked_sub(self, o: Ratio) -> Option<Ratio> {
        self.checked_add(Ratio {
            num: o.num.checked_neg()?,
            den: o.den,
        })
    }

    /// The product, `None` on overflow.
    pub fn checked_mul(self, o: Ratio) -> Option<Ratio> {
        let g1 = gcd(self.num, o.den).max(1);
        let g2 = gcd(o.num, self.den).max(1);
        let n = self
            .num
            .checked_div(g1)?
            .checked_mul(o.num.checked_div(g2)?)?;
        let d = self
            .den
            .checked_div(g2)?
            .checked_mul(o.den.checked_div(g1)?)?;
        Ratio::new(n, d)
    }

    /// The quotient, `None` for a zero divisor or on overflow.
    pub fn checked_div(self, o: Ratio) -> Option<Ratio> {
        if o.num == 0 {
            return None;
        }
        self.checked_mul(Ratio::new(o.den, o.num)?)
    }

    /// Rounded to `places` decimals, a tie as `tie` says (`rule_uspipe.rnd` and `rule_isopipe.rnd`). `None` on
    /// overflow or for more than 30 places.
    pub fn round(self, places: u32, tie: Tie) -> Option<Ratio> {
        let k = pow10(places)?;
        let q = self.checked_mul(Ratio::new(k, 1)?)?;
        let floor = q.num.checked_div_euclid(q.den)?;
        let rem = q.num.checked_sub(floor.checked_mul(q.den)?)?; // 0 <= rem < den
        let twice = rem.checked_mul(2)?;
        let up = match twice.cmp(&q.den) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => match tie {
                Tie::Even => floor.rem_euclid(2) == 1,
                // Away from zero: for a negative value the floor is the larger magnitude already.
                Tie::Up => floor >= 0,
            },
        };
        let n = if up { floor.checked_add(1)? } else { floor };
        Ratio::new(n, k)
    }

    /// The nearest `f64`. Exact decimals of up to 15 digits (every rounded value of the rules) give the same float
    /// as Python's `float()` of their text, because the division of two exactly held whole numbers is correctly
    /// rounded. `None` where the numerator or denominator is beyond 2^53 (not an exactly held decimal).
    pub fn to_f64(self) -> Option<f64> {
        const LIMIT: i128 = 1 << 53;
        if self.num.unsigned_abs() > LIMIT.unsigned_abs() || self.den > LIMIT {
            return None;
        }
        // Both are whole numbers below 2^53, so the conversions are exact.
        #[allow(clippy::cast_precision_loss)]
        let v = self.num as f64 / self.den as f64;
        Some(v)
    }

    /// Whether the value is below zero.
    pub fn is_negative(self) -> bool {
        self.num < 0
    }
}

impl PartialOrd for Ratio {
    fn partial_cmp(&self, other: &Ratio) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ratio {
    /// By value, exactly, for every pair, so that two values compare equal only when they are equal.
    fn cmp(&self, other: &Ratio) -> Ordering {
        // a/b against c/d with b, d > 0: a*d against c*b where both products fit; otherwise (only absurd values) by
        // the sign and then the magnitudes.
        if let (Some(l), Some(r)) = (
            self.num.checked_mul(other.den),
            other.num.checked_mul(self.den),
        ) {
            return l.cmp(&r);
        }
        let magnitudes = |x: &Ratio, y: &Ratio| {
            cmp_magnitudes(
                x.num.unsigned_abs(),
                x.den.unsigned_abs(),
                y.num.unsigned_abs(),
                y.den.unsigned_abs(),
            )
        };
        match (self.num < 0, other.num < 0) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => magnitudes(self, other),
            // Both below zero: the larger magnitude is the smaller value.
            (true, true) => magnitudes(other, self),
        }
    }
}

/// `a/b` against `c/d` for magnitudes with `b` and `d` above zero, exactly and without a product: the whole parts
/// first, then the remainders `r/b` against `s/d` (both between 0 and 1) as their reciprocals the other way round,
/// `d/s` against `b/r`. Each round is a step of Euclid's algorithm on both fractions (the terms of their continued
/// fractions), so a zero remainder ends it within about 190 rounds on 128-bit numbers.
fn cmp_magnitudes(mut a: u128, mut b: u128, mut c: u128, mut d: u128) -> Ordering {
    for _ in 0..400 {
        // `None` only for a zero denominator, which no round makes: a zero remainder ends the comparison first.
        let (Some(p), Some(r), Some(q), Some(s)) = (
            a.checked_div(b),
            a.checked_rem(b),
            c.checked_div(d),
            c.checked_rem(d),
        ) else {
            break;
        };
        if p != q {
            return p.cmp(&q);
        }
        match (r == 0, s == 0) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (false, false) => {}
        }
        (a, b, c, d) = (d, s, b, r);
    }
    // Not reached (see above).
    Ordering::Equal
}

impl fmt::Display for Ratio {
    /// `n/d`, or `n` for a whole number.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

fn parse_digits(t: &str, signed: bool) -> Option<i128> {
    let (negative, body) = match t.strip_prefix('-') {
        Some(rest) if signed => (true, rest),
        _ => (false, t),
    };
    if body.is_empty() || body.len() > 30 || !body.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut n: i128 = 0;
    for c in body.bytes() {
        n = n.checked_mul(10)?.checked_add(i128::from(c - b'0'))?;
    }
    if negative {
        n.checked_neg()
    } else {
        Some(n)
    }
}

fn pow10(n: u32) -> Option<i128> {
    if n > 30 {
        return None;
    }
    10i128.checked_pow(n)
}

/// A fraction that carries an overflow through a chain of operations, so that a rule reads like its formula:
/// `d - (q(5, 100) * d + q(11, 10)) / n`, and `?` is applied once at the end with [`Q::get`].
///
/// It is `pub` in this private module only because the operators on the public [`Ratio`] return it; outside the
/// crate it cannot be named, and [`Q::get`] gives the result (`None` on overflow). Inside the crate it is
/// `crate::threads::num::Q`, made by the crate-wide checked constructor `crate::threads::num::q`.
#[derive(Clone, Copy, Debug)]
pub struct Q(pub(crate) Option<Ratio>);

/// `n / d` as a [`Q`]: the crate-wide checked constructor of a fraction in a chain of operations (a zero
/// denominator carries through as an overflow does, and [`Q::get`] gives `None`).
pub(crate) fn q(n: i128, d: i128) -> Q {
    Q(Ratio::new(n, d))
}

impl Q {
    /// The result, `None` where an operation overflowed or divided by zero.
    pub fn get(self) -> Option<Ratio> {
        self.0
    }

    /// Rounded as [`Ratio::round`].
    pub fn round(self, places: u32, tie: Tie) -> Q {
        Q(self.0.and_then(|r| r.round(places, tie)))
    }
}

impl From<Ratio> for Q {
    fn from(r: Ratio) -> Q {
        Q(Some(r))
    }
}

macro_rules! q_op {
    ($tr:ident, $f:ident, $m:ident) => {
        impl core::ops::$tr<Q> for Q {
            type Output = Q;
            fn $f(self, o: Q) -> Q {
                Q(match (self.0, o.0) {
                    (Some(a), Some(b)) => a.$m(b),
                    _ => None,
                })
            }
        }
        impl core::ops::$tr<Ratio> for Q {
            type Output = Q;
            fn $f(self, o: Ratio) -> Q {
                core::ops::$tr::$f(self, Q(Some(o)))
            }
        }
        impl core::ops::$tr<Q> for Ratio {
            type Output = Q;
            fn $f(self, o: Q) -> Q {
                core::ops::$tr::$f(Q(Some(self)), o)
            }
        }
        impl core::ops::$tr<Ratio> for Ratio {
            type Output = Q;
            fn $f(self, o: Ratio) -> Q {
                core::ops::$tr::$f(Q(Some(self)), Q(Some(o)))
            }
        }
    };
}

q_op!(Add, add, checked_add);
q_op!(Sub, sub, checked_sub);
q_op!(Mul, mul, checked_mul);
q_op!(Div, div, checked_div);

#[cfg(test)]
#[path = "ratio_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
