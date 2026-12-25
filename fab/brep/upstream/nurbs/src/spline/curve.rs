//! Rational B-spline curves that are valid by construction, and their exact Bézier pieces
//! (#9355). 2D curves are curves with z = 0.
//!
//! A [`NurbsCurve`] is only made by [`NurbsCurve::from_homogeneous`], which checks everything that
//! ties its parts together: the degree, `n + degree + 1` knots for `n` control points, knots that
//! never decrease, room to clamp them, no inner knot repeated more than the degree, a non-empty
//! domain, finite points no further than [`MAX_COORDINATE`] from the origin, positive weights that
//! can be divided by. Arithmetic on a valid curve can still overflow or run out of
//! precision, so its operations return [`SplineResult`].
//!
//! Every piece carries intervals that hold its exact control points ([`super::interval`]): the
//! curve's own, then every knot insertion done in intervals, each factor from knot differences.
//! So what the pieces stand for is exactly the curve as given, whatever rounding happened on the
//! way; their `f64` control points are numbers inside those intervals.

use super::interval::{HInterval, Interval};
use super::{Blend, HPoint, MAX_KNOTS, MAX_SPLINE_DEGREE, SplineError, SplineResult, check_knots, clamp_row, invalid};

/// Furthest a control point may be from the origin along any axis (mm).
const MAX_COORDINATE: f64 = 1e12;

/// A rational B-spline curve of `degree` with `knots` and homogeneous control points, checked when
/// it is made (module documentation).
#[derive(Clone, Debug, PartialEq)]
pub struct NurbsCurve {
    degree: usize,
    knots: Vec<f64>,
    exact: Vec<HInterval>,
}

impl NurbsCurve {
    /// The curve over homogeneous control points `(x·w, y·w, z·w, w)`.
    pub fn from_homogeneous(degree: usize, knots: Vec<f64>, ctrl: &[HPoint]) -> SplineResult<NurbsCurve> {
        let (n, p) = (ctrl.len(), degree);
        if !(1..=MAX_SPLINE_DEGREE).contains(&p) {
            return Err(SplineError::Unsupported(format!("degree {p} (1 to {MAX_SPLINE_DEGREE})")));
        }
        if n <= p || knots.len() != n + p + 1 {
            return invalid(format!("{n} control points of degree {p} need {} knots, not {}", n + p + 1, knots.len()));
        }
        check_knots(&knots)?;
        // Clamping inserts each end of the domain up to `p` times more.
        if knots.len() + 2 * p > MAX_KNOTS {
            return Err(SplineError::TooLarge(format!("{} knots of degree {p} (at most {})", knots.len(), MAX_KNOTS - 2 * p)));
        }
        let (Some(&lo), Some(&hi)) = (knots.get(p), knots.get(n)) else { return invalid("too few knots") };
        if hi <= lo {
            return invalid("the curve's domain is empty");
        }
        for run in knots.get(p + 1..n).unwrap_or_default().chunk_by(|a, b| a == b) {
            // (a let-else plus an if: solidcore's edition, 2021, has no let chains; same test)
            let Some(&u) = run.first() else { continue };
            if run.len() > p && lo < u && u < hi {
                return invalid(format!("the inner knot {u} repeats more than the degree"));
            }
        }
        for h in ctrl {
            if !(h.w.is_finite() && h.w > 0.0) {
                return invalid("weights must be positive numbers");
            }
            if h.w < f64::MIN_POSITIVE {
                return invalid(format!("a weight of {:e} is too small to divide by", h.w));
            }
            let q = h.project().ok_or_else(|| SplineError::Invalid("a control point is not finite".into()))?;
            if q.x.abs().max(q.y.abs()).max(q.z.abs()) > MAX_COORDINATE {
                return Err(SplineError::TooLarge(format!("a control point more than {MAX_COORDINATE} mm from the origin")));
            }
        }
        let exact = ctrl.iter().map(|h| HInterval::point(*h)).collect();
        Ok(NurbsCurve { degree: p, knots, exact })
    }

    /// The curve's Bézier pieces: one per span of non-zero length of its domain, in order. The
    /// curve is clamped on its domain, then split in one pass (NURBS Book A5.6), in work linear in
    /// its length, all in intervals. An inner knot repeated more than the degree (a curve broken
    /// there) is refused when the curve is made; this refuses it too.
    pub fn pieces(&self) -> SplineResult<Vec<CurvePiece>> {
        let p = self.degree;
        let (u, pw) = clamp_row(p, &self.knots, &self.exact)?;
        let bad = || SplineError::Invalid("Bézier decomposition".into());
        let kn = |i: usize| u.get(i).copied().ok_or_else(bad);
        let m = u.len().checked_sub(1).ok_or_else(bad)?;
        let mut piece = pw.get(..=p).ok_or_else(bad)?.to_vec();
        let mut factors = vec![(Interval::ZERO, Interval::ZERO); p];
        let mut out = Vec::new();
        // `a` is the last index of the knot that starts the piece, `b` walks to the one that ends it.
        let (mut a, mut b) = (p, p + 1);
        while b < m {
            let first = b;
            while b < m && kn(b + 1)? == kn(b)? {
                b += 1;
            }
            let mult = b - first + 1;
            let end = b >= m;
            if !end && mult > p {
                return invalid(format!("the inner knot {} repeats more than the degree", kn(b)?));
            }
            let (ua, ub) = (kn(a)?, kn(b)?);
            let mut next = vec![HInterval::ZERO; p + 1];
            if mult < p {
                // Insert `ub` until it repeats `p` times; the piece's points become Bézier points,
                // and the next piece's first ones fall out on the way.
                for j in (mult + 1..=p).rev() {
                    *factors.get_mut(j - mult - 1).ok_or_else(bad)? = HInterval::factors(ua, ub, kn(a + j)?);
                }
                let r = p - mult;
                for j in 1..=r {
                    let s = mult + j;
                    for k in (s..=p).rev() {
                        let (alpha, beta) = *factors.get(k - s).ok_or_else(bad)?;
                        let prev = *piece.get(k - 1).ok_or_else(bad)?;
                        let cur = piece.get_mut(k).ok_or_else(bad)?;
                        *cur = cur.blend(alpha, prev, beta);
                    }
                    if !end {
                        *next.get_mut(r - j).ok_or_else(bad)? = *piece.get(p).ok_or_else(bad)?;
                    }
                }
            }
            if !piece.iter().all(|h| h.is_sound()) {
                return invalid("the curve's points overflow, or its weights lose their precision");
            }
            if !end {
                for i in p - mult..=p {
                    *next.get_mut(i).ok_or_else(bad)? = *pw.get(b - p + i).ok_or_else(bad)?;
                }
                a = b;
                b += 1;
            }
            out.push(CurvePiece { span: [ua, ub], exact: std::mem::replace(&mut piece, next) });
        }
        Ok(out)
    }
}

/// One Bézier piece of a [`NurbsCurve`] over `span` of its parameter: `degree + 1` intervals that
/// hold its exact homogeneous control points.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvePiece {
    span: [f64; 2],
    exact: Vec<HInterval>,
}

impl CurvePiece {
    /// The part of the curve's parameter the piece covers.
    pub fn span(&self) -> [f64; 2] {
        self.span
    }
    /// The homogeneous control points: each a point inside the interval that holds the exact one.
    pub fn ctrl(&self) -> impl Iterator<Item = HPoint> + '_ {
        self.exact.iter().map(|h| h.mid())
    }
}

#[cfg(test)]
#[path = "curve_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
