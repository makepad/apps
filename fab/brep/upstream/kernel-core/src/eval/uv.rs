//! Parameters of points on an [`EvalSurface`], on the evaluator's own surface form: a
//! surface's parameter box and periods, the parameters of a point on it (closed form on a plane,
//! damped Gauss–Newton elsewhere), unwrapping across a period, and its poles.
//!
//! A spline that closes on itself along a direction (its first and last control rows coincide,
//! weights included, and its knots are clamped there: a NURBS cylinder, a fillet ring round a
//! hole's rim) is periodic along it, one active knot interval per period: the record stays as it
//! is, and parameters outside the interval are evaluated a whole number of periods back inside
//! it ([`EvalSurface::derivs`]). So is a revolution along a profile closed on itself (a torus's
//! whole circle).

#![allow(clippy::neg_cmp_op_on_partial_ord)] // NaN-refusing tests

use super::collapse::collapsed;
use super::spline::{EvalCurve, EvalSurface};
use super::vec::VecExt;
use super::EvalError;
use crate::math::Vec3;

/// The parameter box of a surface and its periods.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Domain {
    /// Bounded ranges (`None`: unbounded, as a plane's).
    pub range: [Option<(f64, f64)>; 2],
    /// Periods (`None`: not periodic).
    pub period: [Option<f64>; 2],
}

/// The parameter box and periods of `s`.
pub fn domain(s: &EvalSurface) -> Domain {
    let tau = std::f64::consts::TAU;
    match s {
        EvalSurface::Plane { .. } => Domain {
            range: [None, None],
            period: [None, None],
        },
        EvalSurface::Nurbs(n) => {
            let range = [s.interval(0), s.interval(1)];
            let [r0, r1] = range;
            let [c0, c1] = n.closed();
            let period = [(r0, c0), (r1, c1)]
                .map(|(r, shut)| r.filter(|_| shut).map(|(a, b)| b - a).filter(|p| *p > 0.0));
            Domain { range, period }
        }
        EvalSurface::Revolved { profile, swap, .. } => {
            let r = profile.interval();
            // A profile closed on itself (a whole circle: a torus as another kernel writes it)
            // is periodic along the profile too.
            let along = r
                .filter(|_| closed_curve(profile))
                .map(|(a, b)| b - a)
                .filter(|p| *p > 0.0);
            let (a, b) = ((r, along), (Some((0.0, tau)), Some(tau)));
            let (u, v) = if *swap { (b, a) } else { (a, b) };
            Domain {
                range: [u.0, v.0],
                period: [u.1, v.1],
            }
        }
    }
}

/// Relative closeness of a spline's first and last control rows that makes it closed: control
/// points within this fraction of the control net's extent, weights within this fraction of
/// their size. Rows written as one (a producer's exact copy) pass; a surface whose ends merely
/// come near each other does not.
const CLOSED: f64 = 1e-9;

/// Whether a spline curve closes on itself: its knots clamped at both ends and its first and
/// last control points the same, weights included ([`closed`] for a curve).
pub fn closed_curve(c: &EvalCurve) -> bool {
    let ctrl = c.ctrl();
    let Some(extent) = net_extent(ctrl) else {
        return false;
    };
    ctrl.len() >= 2
        && clamped(c.degree(), ctrl.len(), c.knots())
        && same_point(ctrl.first(), ctrl.last(), extent)
}

/// Whether the tensor spline closes on itself along each direction: its knots clamped at both
/// ends of that direction (so its boundary rows are its edges) and its first and last control
/// rows the same points with the same weights. Control point `(i, j)` is `ctrl[j·count[0] + i]`.
/// A degree whose required knot count overflows cannot close in that direction.
pub fn closed(
    degree: [usize; 2],
    knots: &[Vec<f64>; 2],
    count: [usize; 2],
    ctrl: &[[f64; 4]],
) -> [bool; 2] {
    let [nu, nv] = count;
    if nu.checked_mul(nv) != Some(ctrl.len()) || nu < 2 || nv < 2 {
        return [false; 2];
    }
    let Some(extent) = net_extent(ctrl) else {
        return [false; 2];
    };
    let same = |a, b| same_point(ctrl.get(a), ctrl.get(b), extent);
    let u = clamped(degree[0], nu, &knots[0]) && (0..nv).all(|j| same(j * nu, j * nu + nu - 1));
    let v = clamped(degree[1], nv, &knots[1]) && (0..nu).all(|i| same(i, (nv - 1) * nu + i));
    [u, v]
}

fn cartesian(c: &[f64; 4]) -> Option<Vec3> {
    (c[3] != 0.0).then(|| Vec3::new(c[0] / c[3], c[1] / c[3], c[2] / c[3]))
}

/// The diagonal of a control net's box; `None` when a weight vanishes or the net is a point.
fn net_extent(ctrl: &[[f64; 4]]) -> Option<f64> {
    let (mut lo, mut hi) = (
        Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY),
        Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    for c in ctrl {
        let p = cartesian(c)?;
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    let extent = hi.dist(lo);
    (extent.is_finite() && extent > 0.0).then_some(extent)
}

/// Two control points the same within [`CLOSED`] of the net's extent, weights included.
fn same_point(a: Option<&[f64; 4]>, b: Option<&[f64; 4]>, extent: f64) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            matches!((cartesian(a), cartesian(b)), (Some(p), Some(q)) if p.dist(q) <= CLOSED * extent)
                && (a[3] - b[3]).abs() <= CLOSED * a[3].abs().max(b[3].abs())
        }
        _ => false,
    }
}

/// Knots of degree `p` over `n` control points, clamped at both ends: the spline starts at its
/// first control point and ends at its last, its interval `[k[p], k[n]]` ending on knots of
/// multiplicity `p` within it. The outermost knots (`k[0]`, `k[n + p]`) take no part in the
/// spline over its interval, so they need not repeat: a periodic quadratic circle written with
/// knot multiplicities `1, 2, …, 2, 1` (as some writers do) is clamped.
fn clamped(p: usize, n: usize, k: &[f64]) -> bool {
    let Some(last) = n.checked_add(p) else {
        return false;
    };
    let ends = |r: std::ops::RangeInclusive<usize>| {
        k.get(r)
            .is_some_and(|s| s.windows(2).all(|w| w.first() == w.get(1)))
    };
    p >= 1 && last.checked_add(1) == Some(k.len()) && ends(1..=p) && ends(n..=last - 1)
}

/// How far past an end of the interval, relative to its size, a parameter is still that end:
/// rounding, not a period away.
const WRAP_SLACK: f64 = 1e-12;

/// `x` moved by whole periods `b − a` into `[a, b]` when it lies outside. A parameter a rounding
/// past an end (a pcurve ending on the seam one ulp beyond it) is that end, not moved a period
/// to the other one: a plan's node there would put its triangles across the whole period.
pub(crate) fn wrap_into(x: f64, (a, b): (f64, f64)) -> f64 {
    let period = b - a;
    if (a..=b).contains(&x) || !(period > 0.0) {
        return x;
    }
    let slack = WRAP_SLACK * period.max(a.abs()).max(b.abs());
    if x > b && x - b <= slack {
        return b;
    }
    if x < a && a - x <= slack {
        return a;
    }
    let w = x - ((x - a) / period).floor() * period;
    w.clamp(a, b)
}

impl Domain {
    /// `uv` clamped into the bounded ranges of directions that are not periodic.
    /// Any NaN bound produces NaN in that direction instead of selecting the finite endpoint.
    #[must_use]
    pub fn clamp(&self, uv: [f64; 2]) -> [f64; 2] {
        let mut out = uv;
        for ((x, range), period) in out.iter_mut().zip(self.range).zip(self.period) {
            if let (Some((a, b)), None) = (range, period) {
                *x = if a.is_nan() || b.is_nan() {
                    f64::NAN
                } else {
                    x.clamp(a.min(b), a.max(b))
                };
            }
        }
        out
    }
}

/// Damped Gauss–Newton (Levenberg–Marquardt) for the parameters nearest to `p`, from `start`.
/// Returns the parameters and their distance to `p`.
fn newton(s: &EvalSurface, dom: &Domain, p: Vec3, start: [f64; 2]) -> Option<([f64; 2], f64)> {
    let mut uv = dom.clamp(start);
    let (mut q, mut su, mut sv) = s.derivs(uv[0], uv[1])?;
    let mut dist = q.dist(p);
    let mut lambda = 1e-6;
    for _ in 0..60 {
        let r = p - q;
        let (a, b, c) = (su.len2(), su.dot(sv), sv.len2());
        let (g0, g1) = (su.dot(r), sv.dot(r));
        let scale = a + c;
        if !(scale > 0.0) || !scale.is_finite() {
            break;
        }
        let (a2, c2) = (a + lambda * scale, c + lambda * scale);
        let det = a2 * c2 - b * b;
        if !(det.abs() > 0.0) {
            break;
        }
        let step = [(c2 * g0 - b * g1) / det, (a2 * g1 - b * g0) / det];
        let next = dom.clamp([uv[0] + step[0], uv[1] + step[1]]);
        let Some((nq, nsu, nsv)) = s.derivs(next[0], next[1]) else {
            break;
        };
        let nd = nq.dist(p);
        if nd <= dist {
            let moved = (next[0] - uv[0]).abs() + (next[1] - uv[1]).abs();
            (uv, q, su, sv, dist) = (next, nq, nsu, nsv, nd);
            lambda = (lambda * 0.1).max(1e-12);
            if moved <= 1e-15 * (1.0 + uv[0].abs() + uv[1].abs()) {
                break;
            }
        } else {
            lambda *= 10.0;
            if lambda > 1e8 {
                break;
            }
        }
    }
    Some((uv, dist))
}

/// The grid of surface points [`project`] searches from when it has no hint that converges: up to
/// [`MAX_STARTS`] evaluations of the surface, the same for every point, so a caller projecting
/// many points onto one surface (a face's pcurves, its boundary) keeps one `Starts` for it and
/// the grid is evaluated once, on first use ([`project_with`]).
#[derive(Clone, Debug, Default)]
pub struct Starts(std::sync::OnceLock<Vec<(Vec3, [f64; 2])>>);

/// A cache of the surface's own points: any two are alike.
impl PartialEq for Starts {
    fn eq(&self, _: &Starts) -> bool {
        true
    }
}

impl Starts {
    /// The grid over `dom` ([`starts_along`] in each direction, thinned to [`MAX_STARTS`]):
    /// each start's point and parameters. Empty where a direction is unbounded.
    fn of(&self, s: &EvalSurface, dom: &Domain) -> &[(Vec3, [f64; 2])] {
        self.0.get_or_init(|| {
            let (Some(ru), Some(rv)) = (dom.range[0], dom.range[1]) else {
                return Vec::new();
            };
            let (mut us, mut vs) = (starts_along(s, 0, ru), starts_along(s, 1, rv));
            // Thin the longer list (every other start, its ends kept) until the grid fits.
            while us.len().saturating_mul(vs.len()) > MAX_STARTS {
                let longer = if us.len() >= vs.len() {
                    &mut us
                } else {
                    &mut vs
                };
                let last = longer.last().copied();
                *longer = longer.iter().step_by(2).copied().chain(last).collect();
                longer.dedup();
            }
            let mut grid = Vec::with_capacity(us.len() * vs.len());
            for &u in &us {
                for &v in &vs {
                    if let Some((q, _, _)) = s.derivs(u, v) {
                        grid.push((q, [u, v]));
                    }
                }
            }
            grid
        })
    }
}

/// Parameters of `p` (a point on the surface within `accept`), from `hint` when that
/// converges, else from the best starts of a grid over the surface's domain, as fine as its
/// knot spans ([`starts_along`]).
pub fn project(
    s: &EvalSurface,
    dom: &Domain,
    p: Vec3,
    hint: Option<[f64; 2]>,
    accept: f64,
) -> Option<[f64; 2]> {
    if let EvalSurface::Nurbs(n) = s {
        // The spline keeps one grid, over its own domain: a restricted domain gets its own.
        if *dom == domain(s) {
            return project_with(s, dom, n.starts(), p, hint, accept);
        }
    }
    project_with(s, dom, &Starts::default(), p, hint, accept)
}

/// [`project`] with the grid kept in `starts`, which must have been used with this surface and
/// domain only.
pub fn project_with(
    s: &EvalSurface,
    dom: &Domain,
    starts: &Starts,
    p: Vec3,
    hint: Option<[f64; 2]>,
    accept: f64,
) -> Option<[f64; 2]> {
    if let EvalSurface::Plane { origin, du, dv } = s {
        let r = p - *origin;
        let (a, b, c) = (du.len2(), du.dot(*dv), dv.len2());
        let det = a * c - b * b;
        if !(det.abs() > 0.0) {
            return None;
        }
        let (g0, g1) = (du.dot(r), dv.dot(r));
        let uv = [(c * g0 - b * g1) / det, (a * g1 - b * g0) / det];
        return (uv[0].is_finite() && uv[1].is_finite()).then_some(uv);
    }
    let mut best: Option<([f64; 2], f64)> = None;
    if let Some((uv, d)) = hint.and_then(|h| newton(s, dom, p, h)) {
        if d <= accept {
            return Some(uv);
        }
        best = Some((uv, d));
    }
    if dom.range.iter().any(Option::is_none) {
        return None;
    }
    let grid = starts.of(s, dom);
    if grid.is_empty() {
        return best.filter(|(_, d)| *d <= accept).map(|(uv, _)| uv);
    }
    let by_distance = |a: &(f64, usize), b: &(f64, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
    // Fast path: when `accept.is_finite()`, try the single closest grid point first (exact same
    // tie-break as sorting `near`) so the common case where the nearest start converges avoids
    // allocating and partially sorting up to `MAX_STARTS` entries.
    let mut tried_first: Option<usize> = None;
    if accept.is_finite() {
        let mut first_best: Option<(f64, usize)> = None;
        for (i, (q, _)) in grid.iter().enumerate() {
            let cand = ((*q - p).len2(), i);
            if first_best.is_none_or(|cur| by_distance(&cand, &cur).is_lt()) {
                first_best = Some(cand);
            }
        }
        if let Some((_, idx)) = first_best {
            tried_first = Some(idx);
            if let Some((_, start)) = grid.get(idx) {
                if let Some((uv, d)) = newton(s, dom, p, *start) {
                    if best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((uv, d));
                    }
                }
                if best.is_some_and(|(_, d)| d <= accept) {
                    return best.map(|(uv, _)| uv);
                }
            }
        }
    }
    // The nearest starts first (in grid order where equally near), until one converges within
    // `accept`: where turns of a surface pass close to each other (a thread's root band a tenth
    // of a millimetre from the next turn's), the nearest few can all lie on the wrong turn.
    let mut near: Vec<(f64, usize)> = grid
        .iter()
        .enumerate()
        .map(|(i, (q, _))| ((*q - p).len2(), i))
        .collect();
    if near.len() > NEWTON_STARTS {
        near.select_nth_unstable_by(NEWTON_STARTS, by_distance);
        near.truncate(NEWTON_STARTS);
    }
    near.sort_by(by_distance);
    for (_, i) in &near {
        if tried_first == Some(*i) {
            continue;
        }
        let Some((_, start)) = grid.get(*i) else {
            continue;
        };
        if let Some((uv, d)) = newton(s, dom, p, *start) {
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((uv, d));
            }
        }
        if accept.is_finite() && best.is_some_and(|(_, d)| d <= accept) {
            break;
        }
    }
    best.filter(|(_, d)| *d <= accept).map(|(uv, _)| uv)
}

/// Evenly spaced starts along each direction of [`project`]'s search of the whole surface.
const EVEN_STARTS: usize = 16;
/// Starts per knot span of a direction where the surface has its own knots.
const SPAN_STARTS: usize = 2;
/// Most points of the surface the search measures.
const MAX_STARTS: usize = 1 << 14;
/// Most of them it runs Gauss–Newton from.
const NEWTON_STARTS: usize = 32;

/// The parameters along direction `d` (over `range`) that [`project`] starts from when it has no
/// hint: even steps across the range, and where the surface has its own knots along `d` (a
/// spline's, a revolution's profile's) each span's start and points inside it, so a surface that
/// winds several turns along `d` (a thread's flank, one turn every few spans) is searched on
/// every turn and a point is never taken to the turn beside its own.
fn starts_along(s: &EvalSurface, d: usize, (a, b): (f64, f64)) -> Vec<f64> {
    let knots = match s {
        EvalSurface::Plane { .. } => None,
        EvalSurface::Nurbs(n) => n.knots().get(d).map(Vec::as_slice),
        EvalSurface::Revolved { profile, swap, .. } => {
            (usize::from(*swap) == d).then_some(profile.knots())
        }
    };
    let (lo, hi) = (a.min(b), a.max(b));
    let mut out: Vec<f64> = (0..=EVEN_STARTS)
        .map(|k| a + (b - a) * k as f64 / EVEN_STARTS as f64)
        .collect();
    if let Some(knots) = knots {
        let inside = knots.iter().copied().filter(|k| *k > lo && *k < hi);
        let mut ends: Vec<f64> = std::iter::once(lo)
            .chain(inside)
            .chain(std::iter::once(hi))
            .collect();
        ends.dedup();
        for w in ends.windows(2).take(MAX_STARTS) {
            let (Some(&k0), Some(&k1)) = (w.first(), w.get(1)) else {
                continue;
            };
            out.extend(
                (0..SPAN_STARTS).map(|j| k0 + (k1 - k0) * (j as f64 + 0.5) / SPAN_STARTS as f64),
            );
            out.push(k0);
        }
    }
    out.retain(|x| x.is_finite());
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// `x` moved by whole periods to lie within half a period of `near`.
pub fn unwrap(x: f64, near: f64, period: Option<f64>) -> f64 {
    match period {
        Some(p) if p > 0.0 => x - ((x - near) / p).round() * p,
        _ => x,
    }
}

/// Whether `s` is collapsed along direction `d` (0: u, 1: v) at `uv`: a pole, where moving
/// along `d` does not move the point ([`super::collapse::collapse`] at no reach). Refused with
/// a typed error where that cannot be decided, and for `d` past v.
pub fn degenerate(s: &EvalSurface, uv: [f64; 2], d: usize) -> Result<bool, EvalError> {
    collapsed(s, uv, d, 0.0)
}

/// [`degenerate`], or collapsed to within `reach` mm: moving along `d` across the iso-line's
/// whole range moves the point by no more than `reach`, certified ([`super::collapse`]): a
/// boundary point on a patch side collapsed to within a tolerance, not to a point, where its
/// parameter along `d` is as free as at a pole.
pub fn degenerate_within(
    s: &EvalSurface,
    uv: [f64; 2],
    d: usize,
    reach: f64,
) -> Result<bool, EvalError> {
    collapsed(s, uv, d, reach)
}

#[cfg(test)]
#[path = "uv_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
