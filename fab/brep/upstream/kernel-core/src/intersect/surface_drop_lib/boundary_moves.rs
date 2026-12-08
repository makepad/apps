//! Keeps a dropped UV curve inside its domain without moving it off its 3D curve by more
//! than the tolerance the drop has left: a certified form of the boundary fix-up of
//! [`super::p1::fix_boundary_curves`] (not upstream).
//!
//! Upstream: `sm_FixBoundaryCurves` (`source/SMLib/src/SmSurfaceDropLib.cpp`), which this
//! replaces where the surface is a B-spline or an offset of one.
//!
//! | Rust                            | Upstream               |
//! |---------------------------------|------------------------|
//! | [`fix_boundary_curves_bounded`] | `sm_FixBoundaryCurves` |
//! | [`MoveBound`]                   | none                   |
//!
//! **The defect.** `sm_FixBoundaryCurves` moves both control-polygon neighbours of an
//! interior knot point within the UV tolerance of a domain boundary onto the knot's
//! coordinate, however far they are from it. For a curve running along the boundary that
//! makes it an exact isoline. A curve that only reaches the boundary at a shallow angle is
//! flattened onto it over a whole span instead. That happened to the mated crease edge of
//! the `HoodCorner` sheet thickened by 2 (tangency-labs/solidcraft#15282): it runs into the
//! corner of each face's shrunk surface, and its UV trims came out 4.5e-4 off the 3D curve
//! at a 2e-5 tolerance. Where the drop's own tangent fix-up (`FixBoundaryTangents`) had
//! zeroed the cross-boundary tangent of the short last span only, the flattening was what
//! kept the polygon collinear through the knot.
//!
//! **When it applies.** Upstream's fix-up is made first. It is kept as it is where every
//! span it moved is proved within the budget (below), and the largest of those bounds is
//! reported ([`MoveBound::spent`]) for the drop to add to the deviation it returns: no
//! move is kept unbounded or uncounted. Where the trace already accepted a short span over
//! the tolerance (a negative budget), no move can bring the curve back within it, and the
//! drop already reports a deviation over the tolerance: upstream's fix-up is then kept
//! where every span it moved is proved at all, and that bound is counted the same way, so
//! the reported deviation still bounds the curve. Otherwise the rule below replaces it; for the
//! `HoodCorner` crease the flattened span moved 4.5e-4 at a 2e-5 tolerance. The kernel's
//! cancel token is polled between spans and before each enclosure.
//!
//! **The rule here.** A polygon holding a number that is not finite, or a domain that is
//! empty or not a number, is refused. Then:
//! 1. knot points outside the domain are snapped onto it, and the inner neighbour of an end
//!    knot point on a boundary is clamped into the domain, as upstream does;
//! 2. at an interior knot point within the UV tolerance of a boundary, in the coordinate
//!    across it, upstream's move (both neighbours onto the knot's coordinate: an exact
//!    isoline, collinear through the knot) is made when its bound fits what is left of the
//!    budget of both spans — except where the knot lies strictly inside the domain and both
//!    traced neighbours stay inside the domain strictly on opposite sides of the knot (an
//!    oblique monotone crossing, which flattening would bend into an S-cusp);
//! 3. otherwise the polygon is made collinear through the knot again, C1 with the knots'
//!    spacing (`(B - K) h_prev = (K - A) h_next` in that coordinate), by moving one
//!    neighbour onto the line through the knot and the other neighbour: the one of the two
//!    choices that stays in the domain and fits the budget, the smaller bound first;
//! 4. otherwise neither neighbour moves for the collinearity;
//! 5. every control point still outside the domain is clamped into it, so the curve (in the
//!    convex hull of its control points) lies in the domain, as upstream's moves left it;
//! 6. the polygon's total move is bounded span by span against the polygon as traced; a
//!    span that moved and whose bound is not proved or does not fit the budget (which is
//!    negative where the trace accepted a short span over the tolerance; an unmoved span
//!    needs nothing proved) refuses the whole curve
//!    (an error: the drop fails, and its callers' recoveries run), and the largest span
//!    bound is reported ([`MoveBound::spent`]) for the drop to add to the deviation it
//!    returns.
//!
//! **The bound.** Moving control point `P_j` of a cubic Bezier span by `delta_j` moves its
//! UV point at `t` by at most `sum_j b_j |delta_j|`, `b_j = max B_j` (1 for the ends, 4/9
//! inside). The drop's deviation is measured on the traced span with points outside the
//! domain clamped into it (`DropPt::test_span_accuracy`), so the moved span `c'` is compared
//! with the clamped traced span `clamp(c)`: both lie in the domain and in the bounding box
//! `X` of the old and new control points, so the segment between their points lies in
//! `X` intersected with the domain, and clamping does not lengthen a distance (the
//! domain is convex):
//! `|S(c'(t)) - S(clamp(c(t)))| <= sup |S_u| sum_j b_j |du_j| + sup |S_v| sum_j b_j |dv_j|`,
//! suprema over that box. They come from the B-spline net's first partials enclosed in
//! rounded interval arithmetic ([`crate::mass::enclosure::partials_over`]); for an offset
//! `S + d n` of a net (the drop runs on offset faces before they are made B-splines),
//! `|d| |N_axis| / |N|` is added (`N = S_u x S_v`; `n_axis` is `N_axis` less its part
//! along `n`, over `|N|`), from the net's second partials with `|N|` proved positive, and
//! only over the net's own domain and over boxes holding no C0 knot of the net inside
//! them (the normal jumps across one). A surface, or an offset's base, that carries a
//! procedural definition is evaluated exactly, not through its net, so it has no bound.
//! Its drop instead preserves the traced Hermite jets and proves the whole UV control
//! polygon inside the domain (`p2::BoundaryPolicy::Preserve`, #17016); it never uses an
//! unbounded boundary flattening. The budget is the drop's 3D tolerance less the largest
//! deviation it measured while tracing (that deviation is sampled, as upstream's span test
//! samples it; only the moves are bounded).
//!
//! Not bounded: the straightening of a dog-leg span that starts or ends on a pole
//! (`sm_AddToCurve`'s pole fix-up, upstream code in
//! [`super::p2::add_to_curve_bounded`]) moves the span before the polygon is fixed up
//! here, and its move is not part of the bound.
//!
//! Deviations: not upstream (above). Used for B-spline surfaces and offsets of them;
//! other nonprocedural surfaces keep upstream's [`super::p1::fix_boundary_curves`].

use crate::blend::fillet_section::interval::{round_down, round_up, Ivl};
use crate::blend::fillet_section::series::V3;
use crate::blend::fillet_section::station::Nurbs;
use crate::error::intersect::IntersectFailure;
use crate::error::{Result, SolidError};
use crate::geom::extent2d::Extent2d;
use crate::geom::vector3d::Point3;
use crate::kernel::Kernel;
use crate::mass::enclosure::partials_over;
use crate::surface::surface::p2::SurfaceKind;
use crate::surface::surface::Surface;

use super::p1::fix_boundary_curves;
use core::cell::Cell;

const OP: &str = "intersect::surface_drop_lib::fix_boundary_curves_bounded";

/// The largest Bernstein basis value of an interior control point of a cubic Bezier span
/// (`B_1(1/3) = B_2(2/3) = 4/9`), rounded up.
fn interior_basis_max() -> f64 {
    round_up(4.0 / 9.0)
}

/// What [`fix_boundary_curves_bounded`] may move a span by: the surface's net, for its
/// partials, and the 3D distance a span may move in all.
pub struct MoveBound {
    net: Nurbs,
    /// `Some((d, domain))` for an offset by `d` of the net, whose bound holds over the
    /// net's own domain only (outside it the offset may evaluate an extension).
    offset: Option<(f64, Extent2d)>,
    /// The 3D distance a span may be moved by, all its moves together: the drop's
    /// tolerance less the deviation it measured while tracing.
    pub budget: f64,
    /// The largest bound of a span's total move in the last fix-up.
    spent: Cell<f64>,
    /// Whether a fix-up refused its curve.
    refused: Cell<bool>,
    /// The pending polygon contains a span proved within tolerance before its fix-up.
    proved_span: Cell<bool>,
}

type IV3 = V3<Ivl>;

/// An upper bound of `|v|`, rounding included.
fn norm_up(v: IV3) -> f64 {
    let (x, y, z) = (v.x.mag(), v.y.mag(), v.z.mag());
    round_up(round_up(round_up(x * x + y * y) + z * z).sqrt())
}

/// A lower bound of `|v|`, rounding included (0 where a component's enclosure holds 0
/// in every component).
fn norm_down(v: IV3) -> f64 {
    let sq = |c: Ivl| {
        if c.lo > 0.0 {
            round_down(c.lo * c.lo)
        } else if c.hi < 0.0 {
            round_down(c.hi * c.hi)
        } else {
            0.0
        }
    };
    let s = round_down(round_down(sq(v.x) + sq(v.y)) + sq(v.z));
    if s > 0.0 {
        round_down(s.sqrt())
    } else {
        0.0
    }
}

fn cross(a: IV3, b: IV3) -> IV3 {
    V3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}

/// Whether a knot of multiplicity at least `degree` (the surface is only C0 across it)
/// lies strictly inside `i`. A degree-0 or non-finite knot vector counts as one.
fn has_c0_knot_inside(knots: &[f64], degree: usize, i: Ivl) -> bool {
    if degree == 0 {
        return true;
    }
    let mut run = 0usize;
    let mut last = f64::NAN;
    for &k in knots {
        if !k.is_finite() {
            return true;
        }
        run = if k == last { run + 1 } else { 1 };
        last = k;
        if run >= degree && i.lo < k && k < i.hi {
            return true;
        }
    }
    false
}

fn plus(a: IV3, b: IV3) -> IV3 {
    V3 {
        x: a.x + b.x,
        y: a.y + b.y,
        z: a.z + b.z,
    }
}

impl MoveBound {
    /// The bound of a B-spline surface, or of an offset of one (its own parameters are
    /// its net's); `None` for any other kind, a net that does not agree, or a surface (or
    /// an offset's base) that carries a procedural definition: the kernel evaluates that
    /// exactly, not its net, so a bound on the net would not hold for it (as
    /// `offset_executive::face` guards). The procedural drop preserves its traced jets
    /// with a whole-polygon domain proof; other surfaces without a bound keep the
    /// upstream fix-up.
    #[must_use]
    pub fn of(k: &Kernel, surface: &Surface, budget: f64) -> Option<Self> {
        if surface.procedural_definition().is_some() {
            return None;
        }
        match surface.kind() {
            SurfaceKind::BSpline(b) => Nurbs::of(b).ok().map(|net| Self {
                net,
                offset: None,
                budget,
                spent: Cell::new(0.0),
                refused: Cell::new(false),
                proved_span: Cell::new(false),
            }),
            SurfaceKind::OffsetSurface(o) => {
                if o.base_surface().procedural_definition().is_some() {
                    return None;
                }
                let SurfaceKind::BSpline(b) = o.base_surface().kind() else {
                    return None;
                };
                let d = o.offset_distance();
                let domain = o.base_surface().natural_uv_domain_with_nurb(k).ok()?;
                (d.is_finite())
                    .then(|| Nurbs::of(b).ok())
                    .flatten()
                    .map(|net| Self {
                        net,
                        offset: Some((d, domain)),
                        budget,
                        spent: Cell::new(0.0),
                        refused: Cell::new(false),
                        proved_span: Cell::new(false),
                    })
            }
            _ => None,
        }
    }

    /// Upper bounds of `|S_u|` and `|S_v|` over the box `[u0, u1] x [v0, v1]` (rounding
    /// included), or `None` where they are not proved ([`MoveBound::lipschitz`]'s cases: a box
    /// outside an offset's net, or holding a C0 knot of it, or weights or `|N|` not proved
    /// positive). Read by [`crate::intersect::trace_refit`] to turn a 3D budget into a UV one.
    #[must_use]
    pub fn speed_over(&self, [u0, u1]: [f64; 2], [v0, v1]: [f64; 2]) -> Option<(f64, f64)> {
        if !(u0 <= u1 && v0 <= v1) {
            return None;
        }
        self.lipschitz(Ivl::new(u0, u1), Ivl::new(v0, v1))
    }

    /// Upper bounds of `|S_u|` and `|S_v|` over the box: the net's first partials, and for
    /// an offset `S + d n` also `|d| |N_u| / |N|` and `|d| |N_v| / |N|` (`N = S_u x S_v`,
    /// `n_u` is `N_u` less its part along `n`, over `|N|`), from its second partials;
    /// `None` where they are not proved (a box outside an offset's net, weights or `|N|`
    /// not proved positive, or, for an offset, a box holding a C0 knot of the net inside
    /// it: the normal jumps there, which no bound on its derivatives covers; the net itself
    /// is continuous, so its own bound holds across one).
    fn lipschitz(&self, u: Ivl, v: Ivl) -> Option<(f64, f64)> {
        let order = if self.offset.is_some() { 2 } else { 1 };
        if let Some((_, dom)) = &self.offset {
            if u.lo < dom.u_min() || u.hi > dom.u_max() || v.lo < dom.v_min() || v.hi > dom.v_max()
            {
                return None;
            }
            if has_c0_knot_inside(&self.net.u, self.net.p, u)
                || has_c0_knot_inside(&self.net.v, self.net.q, v)
            {
                return None;
            }
        }
        let p = partials_over(&self.net, u, v, order).ok().flatten()?;
        let (su, sv) = (p.at(1, 0), p.at(0, 1));
        let (mut lu, mut lv) = (norm_up(su), norm_up(sv));
        if let Some((d, _)) = self.offset {
            let (suu, suv, svv) = (p.at(2, 0), p.at(1, 1), p.at(0, 2));
            let n_lo = norm_down(cross(su, sv));
            if n_lo <= 0.0 {
                return None;
            }
            let nu = norm_up(plus(cross(suu, sv), cross(su, suv)));
            let nv = norm_up(plus(cross(suv, sv), cross(su, svv)));
            lu = round_up(lu + round_up(round_up(d.abs() * nu) / n_lo));
            lv = round_up(lv + round_up(round_up(d.abs() * nv) / n_lo));
        }
        (lu.is_finite() && lv.is_finite()).then_some((lu, lv))
    }

    /// The largest bound of a span's total move in the last fix-up (0 before one), for the
    /// drop to add to the deviation it measured, and clears it.
    pub fn spent(&self) -> f64 {
        self.spent.replace(0.0)
    }

    /// Whether a fix-up refused its curve since this was made.
    #[must_use]
    pub fn refused(&self) -> bool {
        self.refused.get()
    }

    /// Protect a proved span from moves on a curve whose other spans used up the budget.
    pub(super) fn note_proved_span(&self) {
        self.proved_span.set(true);
    }

    pub(super) fn clear_proved_span(&self) {
        self.proved_span.set(false);
    }

    /// A bound of how far the surface image of a cubic Bezier span moves from the traced
    /// span `old` (points outside `dom` clamped) to `new` (module docs): 0 where nothing
    /// moves, `None` where the partials are not proved over the box or the bound is not
    /// finite.
    fn span_bound(&self, old: [Point3; 4], new: [Point3; 4], dom: &Extent2d) -> Option<f64> {
        let interior = interior_basis_max();
        let b_max: [f64; 4] = [1.0, interior, interior, 1.0];
        if old == new {
            return Some(0.0);
        }
        // a coordinate that does not move adds exactly nothing
        let term = |b: f64, d: f64| {
            if d == 0.0 {
                0.0
            } else {
                round_up(b * round_up(d.abs()))
            }
        };
        let (mut su, mut sv) = (0.0_f64, 0.0_f64);
        for ((o, n), b) in old.iter().zip(&new).zip(b_max) {
            su = round_up(su + term(b, n.x - o.x));
            sv = round_up(sv + term(b, n.y - o.y));
        }
        if !(su.is_finite() && sv.is_finite()) {
            return None;
        }
        let (mut lo_u, mut hi_u, mut lo_v, mut hi_v) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for p in old.iter().chain(&new) {
            lo_u = lo_u.min(p.x);
            hi_u = hi_u.max(p.x);
            lo_v = lo_v.min(p.y);
            hi_v = hi_v.max(p.y);
        }
        let (lo_u, hi_u) = (lo_u.max(dom.u_min()), hi_u.min(dom.u_max()));
        let (lo_v, hi_v) = (lo_v.max(dom.v_min()), hi_v.min(dom.v_max()));
        if !(lo_u <= hi_u && lo_v <= hi_v) {
            return None;
        }
        let (lu, lv) = self.lipschitz(Ivl::new(lo_u, hi_u), Ivl::new(lo_v, hi_v))?;
        let bound = round_up(round_up(su * lu) + round_up(sv * lv));
        bound.is_finite().then_some(bound)
    }
}

/// One parameter axis of a UV point (`x` = u, `y` = v).
#[derive(Clone, Copy)]
enum Axis {
    U,
    V,
}

fn coord(p: Point3, axis: Axis) -> f64 {
    match axis {
        Axis::U => p.x,
        Axis::V => p.y,
    }
}

fn with_coord(mut p: Point3, axis: Axis, c: f64) -> Point3 {
    match axis {
        Axis::U => p.x = c,
        Axis::V => p.y = c,
    }
    p
}

/// [`super::p1::fix_boundary_curves`] with every move bounded as the module docs say;
/// `knots` are the breakpoints (one per knot point of the polygon). Returns whether a
/// boundary adjustment was made (set where upstream sets it).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a polygon of `3k` points (as
/// [`super::p1::fix_boundary_curves`]) or a breakpoint count other than its knot points';
/// an intersection failure where the curve is refused (a number not finite, or a span's
/// move not proved within the budget; [`MoveBound::refused`] is then set);
/// [`SolidError::Cancelled`] when the kernel's cancel token fires (polled between spans and
/// before each enclosure).
pub fn fix_boundary_curves_bounded(
    k: &Kernel,
    ctrl_poly: &mut [Point3],
    knots: &[f64],
    uv_domain: &Extent2d,
    uv_tol_x: f64,
    uv_tol_y: f64,
    bound: &MoveBound,
) -> Result<bool> {
    let num_pts = ctrl_poly.len();
    if num_pts < 4 {
        return Ok(false);
    }
    let num_spans = num_pts / 3;
    if 3 * num_spans >= num_pts {
        return Err(SolidError::invalid_input(
            OP,
            "control polygon of 3k points reads past its end",
        ));
    }
    if knots.len() != num_spans + 1 {
        return Err(SolidError::invalid_input(
            OP,
            "a breakpoint count other than the polygon's knot points",
        ));
    }
    let refuse = |cause: IntersectFailure| {
        bound.refused.set(true);
        SolidError::intersect(OP, cause)
    };
    let (dlo, dhi) = (uv_domain.min(), uv_domain.max());
    if !(dlo.x <= dhi.x && dlo.y <= dhi.y) {
        // the caller's domain (rule 9)
        return Err(refuse(IntersectFailure::EmptyDomain));
    }
    if ctrl_poly
        .iter()
        .any(|p| !(p.x.is_finite() && p.y.is_finite()))
    {
        // the caller's polygon (rule 9)
        return Err(refuse(IntersectFailure::NotFinite));
    }
    let bad = || SolidError::invalid_input(OP, "control point index");
    let (lo, hi) = (uv_domain.min(), uv_domain.max());
    let traced = ctrl_poly.to_vec();

    // 0. upstream's fix-up, kept where every span it moved is proved within the budget, or
    // proved at all where the trace already left the tolerance (a negative budget), and it
    // does not flatten a strictly monotone in-domain crossing at an interior knot into an
    // S-bend; the largest of those bounds is counted (module docs)
    let mut upstream = traced.clone();
    let upstream_changed = fix_boundary_curves(&mut upstream, uv_domain, uv_tol_x, uv_tol_y)?;
    let limit = if bound.proved_span.get() {
        bound.budget.max(0.0)
    } else if bound.budget < 0.0 {
        f64::INFINITY
    } else {
        bound.budget
    };
    if !flattens_monotone_crossing(&traced, &upstream, uv_domain) {
        if let Some(spent) = polygon_bound(k, bound, &traced, &upstream, uv_domain, limit)? {
            for (p, q) in ctrl_poly.iter_mut().zip(upstream) {
                *p = q;
            }
            bound.spent.set(bound.spent.get().max(spent));
            return Ok(upstream_changed);
        }
    }

    let mut changed = false;

    // 1. upstream's knot snaps and end clamps
    for ii in 0..=num_spans {
        let this_pt = 3 * ii;
        let knot = {
            let k = ctrl_poly.get_mut(this_pt).ok_or_else(bad)?;
            k.x = uv_domain.u_interval().clamp_value(k.x);
            k.y = uv_domain.v_interval().clamp_value(k.y);
            *k
        };
        if ii == 0 || ii == num_spans {
            let n = if ii == 0 { this_pt + 1 } else { this_pt - 1 };
            let next = ctrl_poly.get_mut(n).ok_or_else(bad)?;
            if knot.x < lo.x + uv_tol_x || knot.x > hi.x - uv_tol_x {
                next.x = uv_domain.u_interval().clamp_value(next.x);
                changed = true;
            }
            if knot.y < lo.y + uv_tol_y || knot.y > hi.y - uv_tol_y {
                next.y = uv_domain.v_interval().clamp_value(next.y);
                changed = true;
            }
        }
    }

    // 2.-4. the interior knot points on a boundary
    for ii in 1..num_spans {
        let knot = *ctrl_poly.get(3 * ii).ok_or_else(bad)?;
        let (h_prev, h_next) = match (knots.get(ii - 1), knots.get(ii), knots.get(ii + 1)) {
            (Some(a), Some(b), Some(c)) => (b - a, c - b),
            _ => return Err(bad()),
        };
        for (axis, l, h, tol) in [
            (Axis::U, lo.x, hi.x, uv_tol_x),
            (Axis::V, lo.y, hi.y, uv_tol_y),
        ] {
            let kc = coord(knot, axis);
            if !(kc < l + tol || kc > h - tol) {
                continue;
            }
            // upstream sets the flag whenever the knot is on a boundary
            changed = true;
            fix_interior(
                k,
                ctrl_poly,
                &traced,
                ii,
                axis,
                (l, h),
                (h_prev, h_next),
                uv_domain,
                bound,
            )?;
        }
    }

    // 5. every control point into the domain
    for p in ctrl_poly.iter_mut() {
        let (x, y) = (
            uv_domain.u_interval().clamp_value(p.x),
            uv_domain.v_interval().clamp_value(p.y),
        );
        if x != p.x || y != p.y {
            p.x = x;
            p.y = y;
            changed = true;
        }
    }

    // 6. the total move of every span, against the traced polygon
    let Some(spent) = polygon_bound(k, bound, &traced, ctrl_poly, uv_domain, bound.budget)? else {
        // a measured refusal: the move does not fit what is left of the tolerance
        return Err(refuse(IntersectFailure::MoveNotProved {
            budget: bound.budget,
        }));
    };
    bound.spent.set(bound.spent.get().max(spent));
    Ok(changed)
}

/// The largest bound of a span's move from `traced` to `moved`, `None` where a span that
/// moved is not proved within `limit` (a span that did not move needs nothing
/// certified, whatever the limit). Polls the cancel token before each span's enclosure.
fn polygon_bound(
    k: &Kernel,
    bound: &MoveBound,
    traced: &[Point3],
    moved: &[Point3],
    dom: &Extent2d,
    limit: f64,
) -> Result<Option<f64>> {
    let mut spent = 0.0_f64;
    for s in 0..traced.len() / 3 {
        k.check_cancelled(OP)?;
        let (Some(old), Some(new)) = (span_of(traced, s), span_of(moved, s)) else {
            return Err(SolidError::invalid_input(OP, "control point index"));
        };
        match bound.span_bound(old, new, dom) {
            Some(b) if b == 0.0 || (b.is_finite() && b <= limit) => spent = spent.max(b),
            _ => return Ok(None),
        }
    }
    Ok(Some(spent))
}

/// Whether flattening both neighbours of interior knot `k_pt` (`prev_span = [_, _, a_pt, k_pt]`,
/// `next_span = [k_pt, b_pt, _, _]`) onto `k_pt`'s coordinate along `axis` would bend a strictly
/// monotone in-domain crossing into a cusp-scale curve.
///
/// Moving `a_pt` onto `k_pt` across `axis` adds `6 * |kc - a|` to the previous cubic span's
/// second derivative at the knot, inducing a curvature radius of `3 * da_along^2 / (2 * |kc - a|)`
/// (and symmetrically `3 * db_along^2 / (2 * |b - kc|)` on the next span). A crossing whose
/// induced radius falls below `1e-4` of the along-axis domain extent (Test #13's cusp scale)
/// is kept from flattening; gentle isolines and sub-tolerance numerical drift are not.
fn flattening_would_cusp(
    prev_span: [Point3; 4],
    next_span: [Point3; 4],
    axis: Axis,
    dom: &Extent2d,
) -> bool {
    let (lo, hi) = (dom.min(), dom.max());
    let (l, h, along_axis, along_dom) = match axis {
        Axis::U => (lo.x, hi.x, Axis::V, hi.y - lo.y),
        Axis::V => (lo.y, hi.y, Axis::U, hi.x - lo.x),
    };
    if !(along_dom.is_finite() && along_dom > 0.0) {
        return false;
    }
    let [_, _, a_pt, k_pt] = prev_span;
    let [_, b_pt, _, _] = next_span;
    let (a, kc, b) = (coord(a_pt, axis), coord(k_pt, axis), coord(b_pt, axis));
    let monotone_in_domain =
        l < kc && kc < h && l <= a && a <= h && l <= b && b <= h && (kc - a) * (b - kc) > 0.0;
    if !monotone_in_domain {
        return false;
    }
    let cusp_scale = along_dom * 1e-4;
    let da_along = (coord(k_pt, along_axis) - coord(a_pt, along_axis)).abs();
    let db_along = (coord(b_pt, along_axis) - coord(k_pt, along_axis)).abs();
    let a_move = (kc - a).abs();
    let b_move = (b - kc).abs();
    3.0 * da_along * da_along < 2.0 * a_move * cusp_scale
        || 3.0 * db_along * db_along < 2.0 * b_move * cusp_scale
}

/// Whether `moved` flattened at least one interior knot of `traced` where doing so would bend a
/// strictly monotone in-domain crossing into a cusp-scale curve ([`flattening_would_cusp`]).
fn flattens_monotone_crossing(traced: &[Point3], moved: &[Point3], dom: &Extent2d) -> bool {
    let num_spans = traced.len() / 3;
    for ii in 1..num_spans {
        let idx = 3 * ii;
        let (Some(prev_span), Some(next_span)) = (span_of(traced, ii - 1), span_of(traced, ii))
        else {
            continue;
        };
        let (Some(&ma), Some(&mk), Some(&mb)) =
            (moved.get(idx - 1), moved.get(idx), moved.get(idx + 1))
        else {
            continue;
        };
        for axis in [Axis::U, Axis::V] {
            if flattening_would_cusp(prev_span, next_span, axis, dom)
                && (coord(ma, axis) == coord(mk, axis) || coord(mb, axis) == coord(mk, axis))
            {
                return true;
            }
        }
    }
    false
}

/// The four control points of span `s`.
fn span_of(poly: &[Point3], s: usize) -> Option<[Point3; 4]> {
    match poly.get(3 * s..3 * s + 4) {
        Some(&[a, b, c, d]) => Some([a, b, c, d]),
        _ => None,
    }
}

/// The moves of the neighbours of interior knot point `ii` across one boundary (module
/// docs, steps 2 to 4), each tried against the span as traced (`traced`).
#[allow(clippy::too_many_arguments)] // one knot's geometry, the domain and the bound
fn fix_interior(
    k: &Kernel,
    ctrl_poly: &mut [Point3],
    traced: &[Point3],
    ii: usize,
    axis: Axis,
    (l, h): (f64, f64),
    (h_prev, h_next): (f64, f64),
    dom: &Extent2d,
    bound: &MoveBound,
) -> Result<()> {
    let bad = || SolidError::invalid_input(OP, "control point index");
    let this_pt = 3 * ii;
    let (Some(prev_span), Some(next_span)) = (span_of(ctrl_poly, ii - 1), span_of(ctrl_poly, ii))
    else {
        return Err(bad());
    };
    let (Some(old_prev), Some(old_next)) = (span_of(traced, ii - 1), span_of(traced, ii)) else {
        return Err(bad());
    };
    let [_, _, a_pt, k_pt] = prev_span;
    let [_, b_pt, _, _] = next_span;
    let (kc, a, b) = (coord(k_pt, axis), coord(a_pt, axis), coord(b_pt, axis));
    let set = |poly: &mut [Point3], i: usize, c: f64| -> Result<()> {
        let p = poly.get_mut(i).ok_or_else(bad)?;
        *p = with_coord(*p, axis, c);
        Ok(())
    };
    // the bound of a span moved to `new`, if it fits (the cancel token polled first)
    let fits = |old: [Point3; 4], new: [Point3; 4]| -> Result<Option<f64>> {
        k.check_cancelled(OP)?;
        Ok(bound
            .span_bound(old, new, dom)
            .filter(|c| *c == 0.0 || *c <= bound.budget))
    };
    let with = |span: [Point3; 4], j: usize, c: f64| {
        let mut out = span;
        if let Some(p) = out.get_mut(j) {
            *p = with_coord(*p, axis, c);
        }
        out
    };

    // 2. upstream's move: both neighbours onto the knot's coordinate, except where doing so
    // would bend a strictly monotone in-domain crossing into a cusp-scale curve
    if !flattening_would_cusp(prev_span, next_span, axis, dom) {
        let flat_a = fits(old_prev, with(prev_span, 2, kc))?;
        let flat_b = fits(old_next, with(next_span, 1, kc))?;
        if flat_a.is_some() && flat_b.is_some() {
            set(ctrl_poly, this_pt - 1, kc)?;
            set(ctrl_poly, this_pt + 1, kc)?;
            return Ok(());
        }
    }

    // 3. collinear through the knot again, C1 with the knots' spacing
    if !(h_prev > 0.0 && h_next > 0.0 && h_prev.is_finite() && h_next.is_finite()) {
        return Ok(());
    }
    let inside = |c: f64| c.is_finite() && l <= c && c <= h;
    let new_b = kc + (kc - a) * (h_next / h_prev);
    let new_a = kc - (b - kc) * (h_prev / h_next);
    let move_b = if inside(new_b) && inside(a) {
        fits(old_next, with(next_span, 1, new_b))?
    } else {
        None
    };
    let move_a = if inside(new_a) && inside(b) {
        fits(old_prev, with(prev_span, 2, new_a))?
    } else {
        None
    };
    match (move_a, move_b) {
        (Some(ca), Some(cb)) if ca < cb => {
            set(ctrl_poly, this_pt - 1, new_a)?;
        }
        (_, Some(_)) => set(ctrl_poly, this_pt + 1, new_b)?,
        (Some(_), None) => set(ctrl_poly, this_pt - 1, new_a)?,
        // 4. nothing fits: no move for the collinearity
        (None, None) => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "boundary_moves_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
