//! Knot vectors and B-spline basis functions: span search, multiplicity, validity
//! checks and evaluation of the non-vanishing basis functions and their derivatives.
//!
//! Upstream: `source/SMLib/src/NL_BasisBasic.cpp` (declarations in
//! `source/SMLib/inc/NL_BasisBasic.h`, `NL_KNOTVECTOR` in `source/SMLib/inc/NL_Nurbsdef.h`).
//!
//! | Rust                                   | Upstream                          |
//! |----------------------------------------|-----------------------------------|
//! | [`KnotVector`]                         | `NL_KNOTVECTOR`                   |
//! | [`KnotVector::new`]                    | `N_KnotVectorFromRealArray`       |
//! | [`KnotVector::from_slice`]             | `N_KnotVectorFromRealArray` (`m = len-1`) |
//! | [`KnotVector::knots`], [`KnotVector::last_index`] | `N_KnotVectorGetKnots` |
//! | [`KnotVector::set_last_index`]         | `N_SetKnotIndex`                  |
//! | [`KnotVector::is_param_out_of_bounds`] | `N_KnotVectorIsParamOutOfBounds`  |
//! | [`KnotVector::is_end_param`]           | `N_KnotVectorIsEndParam`          |
//! | [`KnotVector::validate`] | `N_KnotVectorIsValid` |
//! | [`KnotVector::find_span`]              | `N_BasisFindSpan`                 |
//! | [`KnotVector::find_span_and_mult`]     | `N_BasisFindSpanAndMult`          |
//! | [`KnotVector::span_count`]             | `N_BasisGetSpanCount`             |
//! | [`KnotVector::basis_eval`]             | `N_BasisEval`                     |
//! | [`KnotVector::basis_eval_into`]        | `N_BasisEval` (caller's `N` array) |
//! | [`KnotVector::basis_i_eval`]           | `N_BasisIEval`                    |
//! | [`KnotVector::basis_i_derivs`]         | `N_BasisIDerivs`                  |
//! | [`Side`]                               | `NL_LEFT` / `NL_RIGHT` flags      |
//! | [`MAX_DEGREE`]                         | `NL_MAXDEG`                       |
//! | [`clamped_uniform`]                    | none (not upstream)               |
//! | [`periodic_uniform`]                   | none (not upstream)               |
//! | [`is_periodic`]                        | none (not upstream)               |
//! | [`joints`]                             | none (not upstream)               |
//! | [`span_midpoints`]                     | none (not upstream)               |
//!
//! Deviations:
//! - Out-params become return values ([`Basis`], tuples, `Vec`s sized by the callee).
//! - Errors are [`SolidError::Failed`] values (a [`NurbsFailure`] reason) carrying the upstream `NL_*_ERR` number
//!   instead of a flag plus the global `NL_ERROR` record. The boolean checks
//!   (`is_param_out_of_bounds`, `is_end_param`) return `bool` and record nothing.
//! - The `NL_LEFT`/`NL_RIGHT` flag is the [`Side`] enum, so upstream's `NL_CAL_ERR`
//!   path for any other flag value cannot occur. (Upstream `N_BasisEval` ignores that
//!   error and reads an uninitialised span index.)
//! - Every array access is bounds checked. Where upstream would read or write outside
//!   its arrays (knot vectors that are too short for the degree, `m < 2p+1`), the Rust
//!   functions return [`SolidError::InvalidInput`] instead of undefined behaviour. For
//!   every input that upstream handles without undefined behaviour, the results are the
//!   same, bit for bit (same operations in the same order).
//! - `N_BasisEval` keeps its `left`/`right` scratch arrays on the stack as upstream
//!   (`NL_MAXDEG + 2` entries), so it returns `InvalidInput` for `p > NL_MAXDEG + 1`,
//!   where upstream would overflow them.
//! - On `NL_NUM_ERR` upstream leaves `N` partly computed; [`KnotVector::basis_eval`]
//!   returns only the error.
//! - [`KnotVector::validate`] requires at least one strictly positive parameter span
//!   (`WR-24`); upstream `N_KnotVectorIsValid` accepts degenerate `(p + 1)`-knot vectors
//!   with no span.

use crate::blend::fillet_section::interval::Ivl;
use crate::error::{nurbs::NurbsFailure, Result, SolidError};
use crate::nurbs::math::{gamma, UNIT};

/// Upstream `NL_MAXDEG`: the largest degree NLib supports.
pub const MAX_DEGREE: usize = 17;

/// Mask for debiting work and checking cancellation every 256 entries during extraction.
pub(crate) const BEZIER_POLL_MASK: usize = 256 - 1;

/// Absolute rounding error of each linear B-spline basis quotient on one span.
/// [`KnotVector::basis_eval_into`] computes L=t-k0, R=k1-t, D=L+R, then L/D and R/D.
/// For t in [k0,k1], nonnegative operands give
/// `E_D <= gamma_2*width+4*eta` and `E_numerator <= UNIT*width+eta`,
/// where eta is the smallest subnormal (including propagated underflow).
/// The quotient perturbation and its final rounding give the returned bound.
/// A denominator not proved finite, normal and positive returns the whole line.
pub(crate) fn linear_basis_quotient_rounding(width: Ivl) -> Ivl {
    if width.lo <= 0.0 || !width.lo.is_finite() || !width.hi.is_finite() {
        return Ivl::whole();
    }
    let tiny = Ivl::from(f64::from_bits(1));
    let unit = Ivl::from(UNIT);
    // For n=2 the shared gamma's numerator and denominator are exact; enclose
    // its single rounded division before using it in interval arithmetic.
    let g = gamma(2);
    let edelta = Ivl::checked(g, g) * width + Ivl::from(4.0) * tiny;
    let numerator = unit * width + tiny;
    let delta = width - edelta;
    if delta.lo < f64::MIN_POSITIVE || !(width + edelta).hi.is_finite() {
        return Ivl::whole();
    }
    (numerator + edelta) / delta + unit * (width + numerator) / delta + tiny
}

/// Which side of a knot a parameter is assigned to (upstream `NL_LEFT` / `NL_RIGHT`).
///
/// Where the parameter `u` equals an interior knot, the side picks the span:
/// [`Side::Left`] finds `spn` with `U[spn] <= u < U[spn+1]` (the span starting at
/// `u`), [`Side::Right`] finds `U[spn] < u <= U[spn+1]` (the span ending at `u`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// `NL_LEFT` (1): half-open span `[U[spn], U[spn+1])`.
    Left,
    /// `NL_RIGHT` (2): half-open span `(U[spn], U[spn+1]]`.
    Right,
}

impl Side {
    /// The upstream flag value (`NL_LEFT = 1`, `NL_RIGHT = 2`).
    #[must_use]
    pub fn flag(self) -> i32 {
        match self {
            Side::Left => 1,
            Side::Right => 2,
        }
    }
}

/// The non-vanishing basis functions at a parameter, as returned by
/// [`KnotVector::basis_eval`].
#[derive(Debug, Clone, PartialEq)]
pub struct Basis {
    /// Index of the knot span (`U[span]` is the low end of the span containing `u`).
    pub span: usize,
    /// `N[span-p+j, p](u)` for `j = 0..=p`.
    pub values: Vec<f64>,
}

/// A borrowed knot vector `U[0..=m]` (upstream `NL_KNOTVECTOR`: a knot pointer plus
/// the highest index `m`, memory owned by the caller).
///
/// The knots in use are a prefix of a caller-owned buffer, so
/// [`KnotVector::set_last_index`] can shrink or regrow the vector within that buffer,
/// as upstream `N_SetKnotIndex` does. A `KnotVector` always holds at least one knot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KnotVector<'a> {
    /// Whole caller buffer; `knots` is a prefix of it.
    buf: &'a [f64],
    /// `U[0..=m]`.
    knots: &'a [f64],
}

const OP_NEW: &str = "nurbs::knots::KnotVector::new";
const OP_SET_LAST: &str = "nurbs::knots::KnotVector::set_last_index";
const OP_VALIDATE: &str = "nurbs::knots::KnotVector::validate";
const OP_FIND_SPAN: &str = "nurbs::knots::KnotVector::find_span";
const OP_FIND_SPAN_MULT: &str = "nurbs::knots::KnotVector::find_span_and_mult";
const OP_BASIS_EVAL: &str = "nurbs::knots::KnotVector::basis_eval";
const OP_BASIS_I_EVAL: &str = "nurbs::knots::KnotVector::basis_i_eval";
const OP_BASIS_I_DERIVS: &str = "nurbs::knots::KnotVector::basis_i_derivs";

/// Error for an array access that upstream would make out of bounds.
fn out_of_range(operation: &'static str) -> SolidError {
    SolidError::InvalidInput {
        operation,
        reason: "index out of range (knot vector too short for the degree?)",
    }
}

/// `p > NL_MAXDEG + 1`: upstream's `N_BasisEval` scratch arrays would overflow.
fn degree_too_high(operation: &'static str) -> SolidError {
    SolidError::InvalidInput {
        operation,
        reason: "degree above one more than the largest degree the NURBS routines handle",
    }
}

/// `a[i]`, or `InvalidInput` when out of range.
#[inline]
fn rd(a: &[f64], i: usize, op: &'static str) -> Result<f64> {
    a.get(i).copied().ok_or_else(|| out_of_range(op))
}

/// `a[i] = v`, or `InvalidInput` when out of range.
#[inline]
fn wr(a: &mut [f64], i: usize, v: f64, op: &'static str) -> Result<()> {
    let slot = a.get_mut(i).ok_or_else(|| out_of_range(op))?;
    *slot = v;
    Ok(())
}

/// A zero-filled scratch or output array of `len` entries; `InvalidInput` instead of an
/// allocation abort when `len` is absurd.
fn zeros(len: Option<usize>, op: &'static str) -> Result<Vec<f64>> {
    let too_big = || SolidError::InvalidInput {
        operation: op,
        reason: "array size overflow",
    };
    let len = len.ok_or_else(too_big)?;
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| too_big())?;
    v.resize(len, 0.0);
    Ok(v)
}

/// `a - b` on indices, or `InvalidInput` where upstream's signed index would go negative.
#[inline]
fn sub(a: usize, b: usize, op: &'static str) -> Result<usize> {
    a.checked_sub(b).ok_or_else(|| out_of_range(op))
}

impl<'a> KnotVector<'a> {
    /// Knot vector `U[0..=m]` over the first `m + 1` entries of `buf`
    /// (upstream `N_KnotVectorFromRealArray(knt, U, m)`).
    ///
    /// Errors with `InvalidInput` when `buf` has fewer than `m + 1` entries.
    pub fn new(buf: &'a [f64], m: usize) -> Result<Self> {
        let end = m.checked_add(1).ok_or_else(|| out_of_range(OP_NEW))?;
        let knots = buf.get(..end).ok_or_else(|| out_of_range(OP_NEW))?;
        Ok(Self { buf, knots })
    }

    /// Knot vector over all of `knots` (`m = knots.len() - 1`).
    ///
    /// Errors with `InvalidInput` when `knots` is empty.
    pub fn from_slice(knots: &'a [f64]) -> Result<Self> {
        let m = knots.len().checked_sub(1).ok_or(SolidError::InvalidInput {
            operation: OP_NEW,
            reason: "empty knot vector",
        })?;
        Self::new(knots, m)
    }

    /// The knots `U[0..=m]` (upstream `N_KnotVectorGetKnots`, `U` output).
    #[must_use]
    pub fn knots(&self) -> &'a [f64] {
        self.knots
    }

    /// The highest knot index `m` (upstream `N_KnotVectorGetKnots`, `m` output).
    #[must_use]
    pub fn last_index(&self) -> usize {
        // Constructors guarantee at least one knot.
        self.knots.len().saturating_sub(1)
    }

    /// Sets the highest knot index to `m` (upstream `N_SetKnotIndex`). The knot vector
    /// may grow up to the size of the buffer it was created over.
    ///
    /// Errors with `InvalidInput` when the buffer has fewer than `m + 1` entries.
    pub fn set_last_index(&mut self, m: usize) -> Result<()> {
        let end = m.checked_add(1).ok_or_else(|| out_of_range(OP_SET_LAST))?;
        self.knots = self
            .buf
            .get(..end)
            .ok_or_else(|| out_of_range(OP_SET_LAST))?;
        Ok(())
    }

    /// `U[0]`.
    fn first(&self) -> f64 {
        // Constructors guarantee at least one knot; NaN is never observed.
        self.knots.first().copied().unwrap_or(f64::NAN)
    }

    /// `U[m]`.
    fn last(&self) -> f64 {
        // Constructors guarantee at least one knot; NaN is never observed.
        self.knots.last().copied().unwrap_or(f64::NAN)
    }

    /// `true` when `u < U[0]` or `u > U[m]` (upstream `N_KnotVectorIsParamOutOfBounds`,
    /// which also records `NL_PAR_ERR`).
    #[must_use]
    pub fn is_param_out_of_bounds(&self, u: f64) -> bool {
        u < self.first() || u > self.last()
    }

    /// `true` when `u <= U[0]` or `u >= U[m]`, i.e. `u` is on or outside the ends of
    /// the knot vector (upstream `N_KnotVectorIsEndParam`).
    #[must_use]
    pub fn is_end_param(&self, u: f64) -> bool {
        u <= self.first() || u >= self.last()
    }

    /// Checks that this is a valid clamped knot vector for degree `p`
    /// (upstream `N_KnotVectorIsValid`): both end knots have multiplicity exactly
    /// `p + 1`, the knots do not decrease, and no interior knot has multiplicity
    /// above `p`.
    ///
    /// It also requires (WR-24) `m >= 2 * p + 1` (at least
    /// `2 * p + 2` knots so the start and end `(p + 1)`-knot clamps do not overlap) and
    /// `U[0] < U[m]` (rejecting all-equal and `NaN` end knots), and checks interior-knot
    /// multiplicity (`<= p`) only on interior knots (`i < m - p`, so degree-`0` vectors
    /// such as `[0.0, 1.0]` with no interior knots pass).
    ///
    /// Errors with [`NurbsFailure::Knots`] (`NL_KNT_ERR`) when a check fails.
    pub fn validate(&self, p: usize) -> Result<()> {
        const OP: &str = OP_VALIDATE;
        let knot_err = SolidError::nurbs(OP, NurbsFailure::Knots);
        let u = self.knots;
        let m = self.last_index();

        if p.checked_mul(2)
            .and_then(|v| v.checked_add(1))
            .is_none_or(|min_m| m < min_m)
        {
            return Err(knot_err);
        }
        let u0 = rd(u, 0, OP)?;
        let um = rd(u, m, OP)?;
        if u0.is_nan() || um.is_nan() || u0 >= um {
            return Err(knot_err);
        }

        // Check end knots.
        let mut i = 0;
        while i < m && rd(u, i, OP)? == rd(u, i + 1, OP)? {
            i += 1;
        }
        if i != p {
            return Err(knot_err);
        }

        i = m;
        while i > 0 && rd(u, i, OP)? == rd(u, i - 1, OP)? {
            i -= 1;
        }
        if m - i != p {
            return Err(knot_err);
        }

        // Check internal knots. Here p <= m (the first loop stopped at i = p <= m).
        let mut is = p;
        let mut ie = p + 1;
        let end = m - p;
        while ie <= end {
            if rd(u, is, OP)? > rd(u, ie, OP)? {
                return Err(SolidError::nurbs(
                    OP,
                    NurbsFailure::KnotsDecrease { index: ie },
                ));
            }
            i = ie;
            while ie < end && rd(u, ie, OP)? == rd(u, ie + 1, OP)? {
                ie += 1;
            }
            if i < end && ie - i + 1 > p {
                return Err(knot_err);
            }
            is = ie;
            ie += 1;
        }
        Ok(())
    }

    /// Finds the knot span containing `u` for degree `p` (upstream `N_BasisFindSpan`).
    ///
    /// Returns `spn` in `p..=m-p-1` with `U[spn] <= u < U[spn+1]` ([`Side::Left`]) or
    /// `U[spn] < u <= U[spn+1]` ([`Side::Right`]). Parameters at or beyond the ends are
    /// assigned silently to the first or last span; the end spans are moved inwards past
    /// zero-length spans (`U[spn+1] < U[spn] + 1e-12`), so evaluators never divide by a
    /// zero knot difference.
    ///
    /// Errors with `InvalidInput` only where upstream would index outside the knots
    /// (fewer than `2p + 2` knots).
    pub fn find_span(&self, p: usize, u: f64, side: Side) -> Result<usize> {
        const OP: &str = OP_FIND_SPAN;
        // cbiTol: just meant to avoid a zero divide.
        let knot_tol = 1.0e-12;
        let uk = self.knots;
        let m = self.last_index();

        let mut low = p;
        let mut high = sub(m, p, OP)?;
        let mut mid = (low + high) / 2;
        let mut lastmid = mid;

        // u greater than or equal to the domain end: last non-degenerate span.
        if u >= rd(uk, m - p, OP)? {
            let mut i_temp = sub(m - p, 1, OP)?;
            while rd(uk, i_temp + 1, OP)? < rd(uk, i_temp, OP)? + knot_tol && i_temp > p {
                i_temp -= 1;
            }
            return Ok(i_temp);
        }

        // u less than or equal to the domain start: first non-degenerate span.
        if u <= rd(uk, p, OP)? {
            let mut i_temp = p;
            let last_span = sub(m - p, 1, OP)?;
            while rd(uk, i_temp + 1, OP)? < rd(uk, i_temp, OP)? + knot_tol && i_temp < last_span {
                i_temp += 1;
            }
            return Ok(i_temp);
        }

        match side {
            Side::Left => {
                while u < rd(uk, mid, OP)? || u >= rd(uk, mid + 1, OP)? {
                    if u < rd(uk, mid, OP)? {
                        high = mid;
                    } else {
                        low = mid;
                    }
                    mid = (low + high) / 2;
                    if mid == lastmid {
                        break;
                    }
                    lastmid = mid;
                }
            }
            Side::Right => {
                while u <= rd(uk, mid, OP)? || u > rd(uk, mid + 1, OP)? {
                    if u > rd(uk, mid, OP)? {
                        low = mid;
                    } else {
                        high = mid;
                    }
                    mid = (low + high) / 2;
                    if mid == lastmid {
                        break;
                    }
                    lastmid = mid;
                }
            }
        }
        Ok(mid)
    }

    /// Finds the knot span containing `u` (as [`KnotVector::find_span`]) and the
    /// multiplicity of `u` in the knot vector, `0` when `u` is not a knot
    /// (upstream `N_BasisFindSpanAndMult`). Returns `(span, multiplicity)`.
    ///
    /// Upstream reports multiplicity `p + 1` when `u` equals the domain end
    /// (`U[m-p]`, [`Side::Left`]) or start (`U[p]`, [`Side::Right`]).
    pub fn find_span_and_mult(&self, p: usize, u: f64, side: Side) -> Result<(usize, usize)> {
        const OP: &str = OP_FIND_SPAN_MULT;
        let uk = self.knots;
        let m = self.last_index();

        let k = self.find_span(p, u, side)?;
        let spn = k;
        let mut s = 0;

        match side {
            Side::Left => {
                if u == rd(uk, sub(m, p, OP)?, OP)? {
                    return Ok((spn, p + 1));
                }
                // while (k >= 0 && u == U[k--]) s++;
                let mut k = Some(k);
                while let Some(kk) = k {
                    if u != rd(uk, kk, OP)? {
                        break;
                    }
                    s += 1;
                    k = kk.checked_sub(1);
                }
            }
            Side::Right => {
                if u == rd(uk, p, OP)? {
                    return Ok((spn, p + 1));
                }
                // k++; while (k <= m && u == U[k++]) s++;
                let mut k = k + 1;
                while k <= m && u == rd(uk, k, OP)? {
                    k += 1;
                    s += 1;
                }
            }
        }
        Ok((spn, s))
    }

    /// Number of non-zero-length spans `U[i] != U[i+1]` for `i` in `p..m-p`
    /// (upstream `N_BasisGetSpanCount`).
    #[must_use]
    pub fn span_count(&self, p: usize) -> usize {
        self.span_count_with_poll(p, || Ok(())).unwrap_or(0)
    }

    pub(crate) fn span_count_with_poll(
        &self,
        p: usize,
        poll: impl Fn() -> Result<()>,
    ) -> Result<usize> {
        let m = self.last_index();
        let Some(knots) = m.checked_sub(p).and_then(|end| self.knots.get(p..=end)) else {
            return Ok(0);
        };
        let mut count = 0;
        for (i, pair) in knots.windows(2).enumerate() {
            if i & BEZIER_POLL_MASK == 0 {
                poll()?;
            }
            count += usize::from(matches!(pair, [a, b] if a != b));
        }
        Ok(count)
    }

    /// All non-vanishing basis functions of degree `p` at `u`
    /// (upstream `N_BasisEval`): `N[span-p+j, p](u)` for `j = 0..=p`.
    ///
    /// At `u == U[p]` returns `span = p` and `N = [1, 0, .., 0]`; at `u == U[m-p]`
    /// returns `span = m-p-1` and `N = [0, .., 0, 1]`. Parameters outside the domain
    /// are evaluated in the end spans.
    ///
    /// Errors: [`NurbsFailure::Numerical`] when a knot difference is below `1e-24`
    /// (more than `p + 1` equal knots); `InvalidInput` where upstream would index out
    /// of bounds (fewer than `2p + 2` knots, `p > MAX_DEGREE + 1`).
    pub fn basis_eval(&self, p: usize, u: f64, side: Side) -> Result<Basis> {
        const OP: &str = OP_BASIS_EVAL;
        if p > MAX_DEGREE + 1 {
            return Err(degree_too_high(OP));
        }
        let mut n = zeros(Some(p + 1), OP)?;
        let span = self.basis_eval_into(p, u, side, &mut n)?;
        Ok(Basis { span, values: n })
    }

    /// [`KnotVector::basis_eval`] into a caller buffer: zeroes `n[0..=p]`, writes the
    /// values there and returns the span (same values and errors; `InvalidInput` when
    /// `n` has fewer than `p + 1` entries). Lets hot evaluators keep `N` on the stack
    /// (`[f64; MAX_DEGREE + 2]` fits every valid degree), as upstream does.
    pub fn basis_eval_into(&self, p: usize, u: f64, side: Side, n: &mut [f64]) -> Result<usize> {
        const OP: &str = OP_BASIS_EVAL;
        // Divide by zero? The denominator is the sum of the two values multiplied
        // by it, so the quotients never exceed 1; only an exactly-zero delta (more
        // than degree+1 equal knots) is a problem. Guard with something tiny.
        let zero_tol = 1e-24;
        let uk = self.knots;
        let m = self.last_index();
        if p > MAX_DEGREE + 1 {
            return Err(degree_too_high(OP));
        }
        n.get_mut(..=p).ok_or_else(|| out_of_range(OP))?.fill(0.0);

        // Special cases for end values, where the knots are clamped there (the end knot
        // repeated p + 1 times): only the end basis function is non-zero. On unclamped knots
        // (a periodic loop on its own knots) several functions are non-zero at the domain's
        // ends; those go on to the general case, which is exact there too.
        if u == rd(uk, p, OP)? && rd(uk, 0, OP)? == u {
            wr(n, 0, 1.0, OP)?;
            return Ok(p);
        }
        let end = sub(m, p, OP)?;
        if u == rd(uk, end, OP)? && rd(uk, m, OP)? == u {
            wr(n, p, 1.0, OP)?;
            return sub(end, 1, OP);
        }

        // Find the knot span u is in.
        let i = self.find_span(p, u, side)?;

        // Compute the non-vanishing B-splines.
        let mut left = [0.0_f64; MAX_DEGREE + 2];
        let mut right = [0.0_f64; MAX_DEGREE + 2];
        wr(n, 0, 1.0, OP)?;
        for k in 1..=p {
            wr(&mut left, k, u - rd(uk, sub(i + 1, k, OP)?, OP)?, OP)?;
            wr(&mut right, k, rd(uk, i + k, OP)? - u, OP)?;
            let mut saved = 0.0;
            for l in 0..k {
                let r = rd(&right, l + 1, OP)?;
                let lf = rd(&left, k - l, OP)?;
                let delta = r + lf;
                if delta < zero_tol {
                    return Err(SolidError::nurbs(OP, NurbsFailure::Numerical));
                }
                let temp = rd(n, l, OP)?;
                // Keep the divisions inside the parentheses: dividing N[l] by the
                // knot difference can be huge.
                wr(n, l, saved + temp * (r / delta), OP)?;
                saved = temp * (lf / delta);
            }
            wr(n, k, saved, OP)?;
        }
        Ok(i)
    }

    /// The single basis function `N[i, p](u)` (upstream `N_BasisIEval`).
    ///
    /// Errors: [`NurbsFailure::ParameterOutside`] when `u` is outside `[U[0], U[m]]`;
    /// [`NurbsFailure::IndexOutOfRange`] when `i > m - p - 1`; `InvalidInput` where upstream would
    /// index out of bounds.
    pub fn basis_i_eval(&self, i: usize, p: usize, u: f64, side: Side) -> Result<f64> {
        const OP: &str = OP_BASIS_I_EVAL;
        let uk = self.knots;
        let m = self.last_index();

        // Check parameter and index.
        if self.is_param_out_of_bounds(u) {
            return Err(SolidError::nurbs(
                OP,
                NurbsFailure::ParameterOutside {
                    parameter: u,
                    lo: rd(uk, 0, OP)?,
                    hi: rd(uk, m, OP)?,
                },
            ));
        }
        // n = m - p - 1 (may be negative upstream: then every i is out of range).
        // Subtract in checked steps to avoid overflowing p + 1.
        let n = match m.checked_sub(p).and_then(|n| n.checked_sub(1)) {
            Some(n) if i <= n => n,
            _ => {
                return Err(SolidError::nurbs(
                    OP,
                    NurbsFailure::IndexOutOfRange {
                        index: i,
                        len: m.saturating_sub(p),
                    },
                ))
            }
        };

        // Special cases for end values, on clamped ends only (see [`KnotVector::basis_eval_into`]).
        if u == rd(uk, p, OP)? && rd(uk, 0, OP)? == u {
            return Ok(if i == 0 { 1.0 } else { 0.0 });
        }
        if u == rd(uk, m - p, OP)? && rd(uk, m, OP)? == u {
            return Ok(if i == n { 1.0 } else { 0.0 });
        }

        let mut na = zeros(Some(p + 1), OP)?;

        // Compute degree zero B-splines.
        match side {
            Side::Left => {
                if u < rd(uk, i, OP)? || u >= rd(uk, i + p + 1, OP)? {
                    return Ok(0.0);
                }
                for j in 0..=p {
                    let v = if u >= rd(uk, i + j, OP)? && u < rd(uk, i + j + 1, OP)? {
                        1.0
                    } else {
                        0.0
                    };
                    wr(&mut na, j, v, OP)?;
                }
            }
            Side::Right => {
                if u <= rd(uk, i, OP)? || u > rd(uk, i + p + 1, OP)? {
                    return Ok(0.0);
                }
                for j in 0..=p {
                    let v = if u > rd(uk, i + j, OP)? && u <= rd(uk, i + j + 1, OP)? {
                        1.0
                    } else {
                        0.0
                    };
                    wr(&mut na, j, v, OP)?;
                }
            }
        }

        // Compute the i-th B-spline using a triangular array.
        for k in 1..=p {
            let na0 = rd(&na, 0, OP)?;
            let mut saved = if na0 == 0.0 {
                0.0
            } else {
                let ui = rd(uk, i, OP)?;
                ((u - ui) * na0) / (rd(uk, i + k, OP)? - ui)
            };
            for j in 0..=(p - k) {
                let ur = rd(uk, i + j + k + 1, OP)?;
                let ul = rd(uk, i + j + 1, OP)?;
                let next = rd(&na, j + 1, OP)?;
                if next == 0.0 {
                    wr(&mut na, j, saved, OP)?;
                    saved = 0.0;
                } else {
                    let temp = next / (ur - ul);
                    wr(&mut na, j, saved + (ur - u) * temp, OP)?;
                    saved = (u - ul) * temp;
                }
            }
        }
        rd(&na, 0, OP)
    }

    /// The basis function `N[i, p]` and its derivatives up to order `der` at `u`
    /// (upstream `N_BasisIDerivs`). Returns `der + 1` values; derivatives above `p`
    /// are zero.
    ///
    /// For a left derivative at the domain end pass [`Side::Left`]; at `u == U[m-p]`
    /// the last `p + 1` functions are then evaluated on the span ending at `u`
    /// (and symmetrically for [`Side::Right`] at `u == U[p]`).
    ///
    /// Errors: [`NurbsFailure::ParameterOutside`] when `u` is outside `[U[0], U[m]]`;
    /// [`NurbsFailure::IndexOutOfRange`] when `i > m - p - 1`; `InvalidInput` where upstream would
    /// index out of bounds.
    #[allow(clippy::too_many_lines)] // one upstream routine, kept in its original shape
    pub fn basis_i_derivs(
        &self,
        i: usize,
        p: usize,
        u: f64,
        side: Side,
        der: usize,
    ) -> Result<Vec<f64>> {
        const OP: &str = OP_BASIS_I_DERIVS;
        let uk = self.knots;
        let m = self.last_index();

        // Check parameter and index.
        if self.is_param_out_of_bounds(u) {
            return Err(SolidError::nurbs(
                OP,
                NurbsFailure::ParameterOutside {
                    parameter: u,
                    lo: rd(uk, 0, OP)?,
                    hi: rd(uk, m, OP)?,
                },
            ));
        }
        // n = m - p - 1 (may be negative upstream: then every i is out of range).
        // Subtract in checked steps to avoid overflowing p + 1.
        let n = match m.checked_sub(p).and_then(|n| n.checked_sub(1)) {
            Some(n) if i <= n => n,
            _ => {
                return Err(SolidError::nurbs(
                    OP,
                    NurbsFailure::IndexOutOfRange {
                        index: i,
                        len: m.saturating_sub(p),
                    },
                ))
            }
        };

        let mut nd_out = zeros(der.checked_add(1), OP)?;
        // nt[j][k], j, k in 0..=p, stored row-major (p < m here, so w is bounded).
        let w = p + 1;
        let mut nt = zeros(w.checked_mul(w), OP)?;
        let mut nd = zeros(Some(w), OP)?;

        // Compute the degree zero B-splines.
        match side {
            Side::Left => {
                // u == U[m-p] && i >= n - p  (n - p may be negative upstream)
                if u == rd(uk, m - p, OP)? && n.checked_sub(p).is_none_or(|np| i >= np) {
                    for j in 0..=p {
                        let v = if u > rd(uk, i + j, OP)? && u <= rd(uk, i + j + 1, OP)? {
                            1.0
                        } else {
                            0.0
                        };
                        wr(&mut nt, j * w, v, OP)?;
                    }
                } else {
                    if u < rd(uk, i, OP)? || u >= rd(uk, i + p + 1, OP)? {
                        return Ok(nd_out);
                    }
                    for j in 0..=p {
                        let v = if u >= rd(uk, i + j, OP)? && u < rd(uk, i + j + 1, OP)? {
                            1.0
                        } else {
                            0.0
                        };
                        wr(&mut nt, j * w, v, OP)?;
                    }
                }
            }
            Side::Right => {
                if u == rd(uk, p, OP)? && i <= p {
                    for j in 0..=p {
                        let v = if u >= rd(uk, i + j, OP)? && u < rd(uk, i + j + 1, OP)? {
                            1.0
                        } else {
                            0.0
                        };
                        wr(&mut nt, j * w, v, OP)?;
                    }
                } else {
                    if u <= rd(uk, i, OP)? || u > rd(uk, i + p + 1, OP)? {
                        return Ok(nd_out);
                    }
                    for j in 0..=p {
                        let v = if u > rd(uk, i + j, OP)? && u <= rd(uk, i + j + 1, OP)? {
                            1.0
                        } else {
                            0.0
                        };
                        wr(&mut nt, j * w, v, OP)?;
                    }
                }
            }
        }

        // Compute the full triangular array.
        for k in 1..=p {
            let nt0 = rd(&nt, k - 1, OP)?;
            let mut saved = if nt0 == 0.0 {
                0.0
            } else {
                let ui = rd(uk, i, OP)?;
                ((u - ui) * nt0) / (rd(uk, i + k, OP)? - ui)
            };
            for j in 0..=(p - k) {
                let ur = rd(uk, i + j + k + 1, OP)?;
                let ul = rd(uk, i + j + 1, OP)?;
                let next = rd(&nt, (j + 1) * w + k - 1, OP)?;
                if next == 0.0 {
                    wr(&mut nt, j * w + k, saved, OP)?;
                    saved = 0.0;
                } else {
                    let temp = next / (ur - ul);
                    wr(&mut nt, j * w + k, saved + (ur - u) * temp, OP)?;
                    saved = (u - ul) * temp;
                }
            }
        }

        // Compute derivatives.
        wr(&mut nd_out, 0, rd(&nt, p, OP)?, OP)?;
        let mder = p.min(der);
        for k in (p + 1)..=der {
            wr(&mut nd_out, k, 0.0, OP)?;
        }

        for k in 1..=mder {
            // Load the appropriate column into the derivative array.
            for j in 0..=k {
                wr(&mut nd, j, rd(&nt, j * w + (p - k), OP)?, OP)?;
            }

            // Compute the triangular table of width k.
            for l in 1..=k {
                let nd0 = rd(&nd, 0, OP)?;
                let mut saved = if nd0 == 0.0 {
                    0.0
                } else {
                    nd0 / (rd(uk, i + p - k + l, OP)? - rd(uk, i, OP)?)
                };
                // (NL_REAL)p - (NL_REAL)k + l
                let factor = (p as f64 - k as f64) + l as f64;
                for j in 0..=(k - l) {
                    let ur = rd(uk, p - k + l + i + j + 1, OP)?;
                    let ul = rd(uk, i + j + 1, OP)?;
                    let next = rd(&nd, j + 1, OP)?;
                    if next == 0.0 {
                        wr(&mut nd, j, factor * saved, OP)?;
                        saved = 0.0;
                    } else {
                        let temp = next / (ur - ul);
                        wr(&mut nd, j, factor * (saved - temp), OP)?;
                        saved = temp;
                    }
                }
            }
            wr(&mut nd_out, k, rd(&nd, 0, OP)?, OP)?;
        }
        Ok(nd_out)
    }
}

/// The clamped uniform knot vector of `count` control points of `degree` on `[0, 1]`: `degree +
/// 1` zeros, the interior knots `i / (count - degree)` for `i` in `1..count - degree`, and
/// `degree + 1` ones (Piegl and Tiller, *The NURBS Book*, 2nd ed., §2.2: a non-periodic,
/// uniform knot vector).
///
/// Not upstream: the knots of a curve made from control points alone.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a degree of 0 or past [`MAX_DEGREE`], or fewer than
/// `degree + 1` points.
pub fn clamped_uniform(count: usize, degree: usize) -> Result<Vec<f64>> {
    if degree == 0 || degree > MAX_DEGREE || count < degree + 1 {
        return Err(SolidError::invalid_input(
            "nurbs::knots::clamped_uniform",
            "a degree of 0 or past the most, or too few points for it",
        ));
    }
    let spans = count - degree;
    let mut knots = vec![0.0; degree + 1];
    knots.extend((1..spans).map(|i| i as f64 / spans as f64));
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    Ok(knots)
}

/// The uniform knots of a closed (periodic) curve of `count` control points of `degree`,
/// whose control polygon repeats its first `degree` points after its last (`count + degree`
/// points in all): `count + 2 degree + 1` knots `(i - degree) / count`, evenly spaced, so the
/// curve's domain `[knots[degree], knots[count + degree]]` is `[0, 1]` and it joins itself
/// there with continuity `degree - 1` (Piegl and Tiller, *The NURBS Book*, 2nd ed., §12.2:
/// a periodic, uniform knot vector, unclamped).
///
/// Not a clamped vector, so not one for the routines that take only those:
/// [`KnotVector::validate`] (upstream's clamped check) refuses it ([`is_periodic`] is its
/// check), and [`KnotVector::basis_eval`] (upstream's `N_BasisEval`, kept for parity) reads the
/// domain's ends as clamped ones, so the NLib curve's `eval` is wrong at them: evaluate such a
/// curve with the general basis ([`crate::eval`]'s evaluator, or the NLib curve's `derivs`).
///
/// Not upstream: the knots of a closed curve made from control points alone.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a degree of 0 or past [`MAX_DEGREE`], fewer than
/// `degree + 1` points, or more knots than [`crate::limits::MAX_ALLOC_BYTES`] holds;
/// [`NurbsFailure::Memory`] when they cannot be reserved.
pub fn periodic_uniform(count: usize, degree: usize) -> Result<Vec<f64>> {
    if degree == 0 || degree > MAX_DEGREE || count < degree + 1 {
        return Err(SolidError::invalid_input(
            "nurbs::knots::periodic_uniform",
            "a degree of 0 or past the most, or too few points for it",
        ));
    }
    let len = count
        .checked_add(2 * degree + 1)
        .filter(|&len| crate::limits::fits::<f64>(len))
        .ok_or_else(|| {
            SolidError::invalid_input("nurbs::knots::periodic_uniform", "too many points")
        })?;
    let mut knots = Vec::new();
    if !crate::limits::try_reserve_total(&mut knots, len) {
        return Err(SolidError::nurbs(
            "nurbs::knots::periodic_uniform",
            NurbsFailure::Memory,
        ));
    }
    let n = count as f64;
    let p = degree as f64;
    knots.extend((0..len).map(|i| (i as f64 - p) / n));
    Ok(knots)
}

/// Whether `knots` are a periodic curve's of `degree`: unclamped (`U[0] < U[p]`), and every
/// knot `n` places on, `n = len - 2 degree - 1` the curve's distinct control points, one
/// period `T = U[n + p] - U[p]` (the domain's length) past it: `U[i + n] - U[i] = T` for
/// `i = 0..=2 degree`, within the rounding of knots computed on the domain (8 ε of the
/// largest knot and the period). Then a polygon that repeats its first `degree` points after
/// its last closes on itself with continuity `degree - 1` (Piegl and Tiller, *The NURBS Book*,
/// 2nd ed., §12.2); repeated points on other knots do not.
///
/// Not upstream.
#[must_use]
pub fn is_periodic(knots: &[f64], degree: usize) -> bool {
    if degree == 0 || degree > MAX_DEGREE || !knots.iter().all(|k| k.is_finite()) {
        return false;
    }
    let Some(n) = knots.len().checked_sub(2 * degree + 1).filter(|&n| n > 0) else {
        return false;
    };
    let (Some(&u0), Some(&up), Some(&unp)) =
        (knots.first(), knots.get(degree), knots.get(n + degree))
    else {
        return false;
    };
    let period = unp - up;
    if !(u0 < up && period > 0.0) {
        return false;
    }
    let largest = knots.iter().fold(0.0_f64, |m, k| m.max(k.abs()));
    let slack = 8.0 * f64::EPSILON * (largest + period);
    (0..=2 * degree).all(|i| match (knots.get(i), knots.get(i + n)) {
        (Some(&a), Some(&b)) => (b - a - period).abs() <= slack,
        _ => false,
    })
}

/// The joints of a B-spline of `degree` on `knots` strictly inside `(t0, t1)`: each distinct
/// knot there that `knots` holds at least `degree` times, in order. A B-spline is `degree − m`
/// times continuously differentiable at a knot of multiplicity `m` (Piegl and Tiller, *The NURBS
/// Book*, 2nd ed., §2.2, P2.5), so at a joint it is at most continuous: where the pieces of a
/// chain meet, and where it can turn a corner. Equal knots count together where they are next
/// to each other, as a knot vector, which never decreases, holds them.
///
/// Not upstream.
#[must_use]
pub fn joints(knots: &[f64], degree: usize, [t0, t1]: [f64; 2]) -> Vec<f64> {
    knots
        .chunk_by(|a, b| a == b)
        .filter_map(|run| match *run {
            [k, ..] if k > t0 && k < t1 && run.len() >= degree => Some(k),
            _ => None,
        })
        .collect()
}

/// The middle of each span of `knots` inside `[t0, t1]` (each pair of neighbouring knots with
/// room between them), in order: the knots that, inserted once each, halve every span of a
/// B-spline on `knots` over that interval (the same curve, twice the spans).
///
/// Not upstream.
#[must_use]
pub fn span_midpoints(knots: &[f64], [t0, t1]: [f64; 2]) -> Vec<f64> {
    knots
        .windows(2)
        .filter_map(|w| match *w {
            // Halved first: `a + z` overflows for knots near the largest finite number.
            [a, z] if z > a && a >= t0 && z <= t1 => Some(0.5 * a + 0.5 * z),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
#[path = "knots_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
