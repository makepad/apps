//! Splits traced crossing curves where they pass through a singular point of the
//! intersection (WR-77).
//!
//! Upstream: the SolidCraft fork's `source/SMLib/src/SmSurfaceIntersector.cpp`
//! (tangency-labs/smlib@3c9d1d3, replayed on 1.0.1 as 1ff9264; unchanged at 7ac037e);
//! not in the pinned SMLib.
//!
//! | Rust                               | Upstream (fork)                    |
//! |------------------------------------|------------------------------------|
//! | [`split_curves_at_singular_points`] | `sm_SplitCurvesAtSingularPoints`  |
//! | [`end_curves_at_singular_points`] | (solidcore's, #25935: a curve stopped short ends at the singular point) |
//! | `singular_sine` (private)          | `sm_SingularSine`                  |
//! | `piece_deviation` (private)        | (solidcore's: certified piece deviation) |
//! | `singular_point` (private)         | (solidcore's: the split at the singular point) |
//! | `move_end` (private)               | (solidcore's: the pieces end there) |
//! | `uv_curve_in_domain` (private)     | (solidcore's: the moved UV curves proved in their domains) |
//! | `runs_along_a_side` (private)      | (solidcore's: a piece along a side of its domain) |
//! | `null_lines` (private), `branch_lines` (private) | (solidcore's: the branches at the singular point) |
//! | `piece_branch`, `end_leg`, `end_span`, `put_control_point`, `turn_end`, `curve_move`, `shift_end_leg`, `uv_leg_move`, `leave_along_branch` (private) | (solidcore's: each piece leaves it along its branch) |
//!
//! Deviations: the curve arrays are `Vec`s whose UV curves are never `NULL` (the fork's
//! `NULL` skip is the arrays' length check). A failed evaluation in `sm_SingularSine`
//! (`-1`) still propagates [`SolidError::Unported`]; so does a 3D `CreateBySplitCurve`,
//! whose other failures skip that split as the fork's do. The tails of one curve are
//! collected and appended after its splits, in the fork's order (nothing reads the
//! arrays in between). No recursion; the golden-section loop is bounded at 80 steps as
//! the fork's is. Each piece's deviation is certified against its parent
//! (`piece_deviation`) instead of copied: it grows by the bound on the move of `Trim`'s
//! end-span cleanup, and stays the parent's when that move is at most
//! `EFF_ZERO (1 + scale)` (rounding, or a cleanup below that size); a curve whose
//! reshaped piece cannot be bounded is left unsplit. Not the fork's (#19957): the split
//! is at the singular point that the sine's minimum seeds (solved by the tangent tracer),
//! both pieces are moved to end there, by the move's blend along each piece (linear on a
//! non-rational piece, a convex blend of the same shares on a rational one), and
//! a minimum where no singular point solves within the tracer's node reach is not split;
//! the fork split at the minimum and left the pieces where the curve passes. Not the
//! fork's (#25966): where the trace turned there from one branch onto the other (the two
//! pieces' branches differ, `piece_branch`), each piece then leaves the singular point
//! along its own branch, the null line of the two surfaces' second fundamental forms'
//! difference nearest its chord (`branch_lines`), its 3D end tangent turned onto it and each UV curve's end leg moved by
//! the drop of that turn into its parameters (`leave_along_branch`), after every piece is
//! moved onto its singular points (a later move would turn an end off its branch again), and
//! in all three curves or in none; a trace that turned from one branch onto the other there
//! kept one tangent for both, and the pieces hooked onto the branches' bisector; a trace
//! that passes through along one branch already leaves the point along it. The move of a
//! UV curve takes none of its control points out of its domain, or further out than it
//! was, and a curve is kept split only when each moved UV curve is proved inside its domain
//! as the trace takes it, enlarged by the trace's `uv_tol` (`uv_curve_in_domain`);
//! otherwise it is put back. A curve that turned from one branch onto the other, with a
//! piece along a side of a domain (`runs_along_a_side`), whose UV curves were not proved
//! there before the split is kept split all the same: it runs out by the trace's own error
//! along that side, and putting it back would not bring it in. A moved piece's deviation is
//! its 3D curve's: it does not cover how far each surface's image of its UV curve is from
//! it (open: `docs/ssi.md` section 8, item 4).

use crate::blend::fillet_section::interval::Ivl;
use crate::curve::curve::{Curve, CurveKind};
use crate::error::{ignored, Result, SolidError};
use crate::geom::extent2d::Extent2d;
use crate::geom::vector2d::Point2;
use crate::geom::vector3d::{sqrt, Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::EFF_ZERO;
use crate::nurbs::b_spline_curve_n_lib::piece_moves_at_most;
use crate::nurbs::knots::Side;
use crate::nurbs::math::NOW;
use crate::nurbs::nurbs_crv::{is_clamped, nonempty_spans};
use crate::surface::surface::p2::TsectCurveType;
use crate::surface::surface::Surface;

use super::super::surface_drop_lib::boundary_moves::MoveBound;
use super::tangent_curves::node_reach;
use super::tangent_tracer::{SolveMode, TangentTracer, TcPt};

const OP: &str = "intersect::surface_intersector::split_curves_at_singular_points";

/// `sm_SingularSine`: `|n1 x n2|` (the sine of the angle between the unit surface
/// normals) at the parameter `t` the 3D and UV curves share; `-1` when an evaluation
/// fails or a normal is shorter than `SM_EFF_ZERO`.
fn singular_sine(
    k: &Kernel,
    srf1: &Surface,
    srf2: &Surface,
    uv1: &Curve,
    uv2: &Curve,
    t: f64,
) -> Result<f64> {
    let Some(p1) = ignored(uv1.evaluate_point(k, t))? else {
        return Ok(-1.0);
    };
    let Some(p2) = ignored(uv2.evaluate_point(k, t))? else {
        return Ok(-1.0);
    };
    let Some(n1) =
        ignored(srf1.evaluate_normal(k, Point2::new(p1.x, p1.y), Side::Left, Side::Left))?
    else {
        return Ok(-1.0);
    };
    let Some(n2) =
        ignored(srf2.evaluate_normal(k, Point2::new(p2.x, p2.y), Side::Left, Side::Left))?
    else {
        return Ok(-1.0);
    };
    let (l1, l2) = (n1.length(), n2.length());
    if l1 < EFF_ZERO || l2 < EFF_ZERO {
        return Ok(-1.0);
    }
    Ok(n1.cross(n2).length() / (l1 * l2))
}

/// Not in the fork: the deviation of `piece`, a piece split from the 3D curve `parent`
/// of deviation `deviation`. The split ([`Curve::create_by_split_curve`], `Trim`) may drop
/// an end span shorter than the zone tolerance (`N_CrvRemoveDegenSegs`), which reshapes
/// the piece; [`piece_moves_at_most`] bounds, at every parameter, how far the piece lies
/// from the parent, and the deviation grows by that bound, rounded up. A move up to
/// `EFF_ZERO (1 + max |coordinate|)` is not recorded, and the deviation stays the parent's
/// (bit for bit, as the fork copies it): that is the split's rounding, but it can also be
/// a real cleanup of an end span shorter than that (a cut within about `1e-13` of a knot),
/// so the recorded deviation may understate the move by up to that amount. `None` when
/// the piece cannot be bounded (it is rational or not a B-spline) and it lacks a knot of
/// the parent inside its interval: it may be reshaped by an unknown amount. A piece that
/// keeps every parent knot inside its interval keeps the parent's deviation without a
/// certificate. That is argued from `N_CrvRemoveDegenSegs`, not checked: the cleanup
/// rescales or drops the interior knot bounding the span it drops, so a reshaped piece
/// loses a parent knot value, and the knot-end trim is a pure restriction.
///
/// Not the fork's (#19957): `moved` bounds how far the piece was moved after the cut, its
/// ends onto singular points ([`move_end`]). Where the piece is bounded against the parent
/// that move is in the bound already; a piece that keeps the parent's deviation without a
/// certificate gets `moved` added to it, rounded up.
///
/// The deviation is the 3D curve's only: the UV curves' move under the same cleanup is
/// not recorded (as for the joins of `join_through_tangent_points`, #17210), nor is a piece's
/// UV curves' move onto a singular point: on a surface that is not affine their image does
/// not follow the 3D curve's move, and the deviation does not cover the gap between them.
fn piece_deviation(parent: &Curve, piece: &Curve, deviation: f64, moved: f64) -> Option<f64> {
    let (CurveKind::BSpline(whole), CurveKind::BSpline(part)) = (parent.kind(), piece.kind())
    else {
        return None;
    };
    let whole_nurb = whole.nurb.as_ref()?;
    let scale = whole_nurb.cpts().iter().fold(0.0_f64, |m, c| {
        m.max(c.x.abs()).max(c.y.abs()).max(c.z.abs())
    });
    match piece_moves_at_most(whole, part) {
        Some(moved) if moved <= EFF_ZERO * (1.0 + scale) => Some(deviation),
        Some(moved) => {
            let grown = (Ivl::from(deviation) + Ivl::from(moved)).hi;
            grown.is_finite().then_some(grown)
        }
        None => {
            let part_nurb = part.nurb.as_ref()?;
            let (a, b) = (*part_nurb.knots().first()?, *part_nurb.knots().last()?);
            let count = |u: &[f64], t: f64| u.iter().filter(|&&x| x == t).count();
            let keeps_all = whole_nurb
                .knots()
                .iter()
                .filter(|&&t| a < t && t < b)
                .all(|&t| count(part_nurb.knots(), t) >= count(whole_nurb.knots(), t));
            // (no move: the parent's deviation bit for bit)
            let grown = if moved == 0.0 {
                deviation
            } else {
                (Ivl::from(deviation) + Ivl::from(moved)).hi
            };
            (keeps_all && grown.is_finite()).then_some(grown)
        }
    }
}

/// Not the fork's (#19957): the singular point the curve passes at `t`, where the two
/// surfaces meet with parallel normals (`S1 = S2`, `n1 = ±n2`), solved by `tracer` from
/// the curve's UV points there; `None` when the solve finds no such contact within the
/// tracer's node reach ([`node_reach`]) of the curve's point. The sine of the normals is
/// only a measure along the curve: its minimum is where this approximation of the curve
/// comes closest to the singular point, not the point itself. Every branch through a
/// branch point solves to the same contact, so all of them are split at one point.
#[allow(clippy::too_many_arguments)] // the two surfaces, their UV curves and the solver
fn singular_point(
    k: &Kernel,
    tracer: &mut TangentTracer<'_>,
    srf1: &Surface,
    srf2: &Surface,
    uv1: &Curve,
    uv2: &Curve,
    t: f64,
    reach: f64,
) -> Result<Option<TcPt>> {
    let a = uv1.evaluate_point(k, t)?;
    let b = uv2.evaluate_point(k, t)?;
    let (a, b) = (Point2::new(a.x, a.y), Point2::new(b.x, b.y));
    let n1 = srf1.evaluate_normal(k, a, Side::Left, Side::Left)?;
    let n2 = srf2.evaluate_normal(k, b, Side::Left, Side::Left)?;
    let seed = (srf1.evaluate_point(k, a)? + srf2.evaluate_point(k, b)?) * 0.5;
    tracer.sign = if n1.dot(n2) < 0.0 { -1.0 } else { 1.0 };
    tracer.tangent = true;
    let mut x = [a.x, a.y, b.x, b.y];
    let Some(node) = tracer.solve(
        k,
        &mut x,
        SolveMode::Free,
        Vec3::ZERO,
        Vec3::ZERO,
        None,
        0.0,
    )?
    else {
        return Ok(None);
    };
    Ok((node.p.distance(seed) <= reach).then_some(node))
}

/// Not the fork's (#19957): moves the start (`start`) or the end of the clamped B-spline
/// `c` onto `(x, y)`, and onto `z` when given (a UV curve keeps its third coordinates), by
/// the move's blend along the curve; returns a bound, rounded up, on how far any point of
/// the curve moves. Each control point moves by `d` (the move) times `a_i`, the place of
/// its Greville abscissa in the interval `[a, b]` (`1 - a_i` for the start), and the end
/// control point onto the target exactly. For a non-rational curve that is `c(t) + d (t -
/// a) / (b - a)`: a polynomial of degree one is its B-spline with the Greville abscissae as
/// coefficients. A rational curve's control points are homogeneous, `(w P, w)`; each moves
/// by `w d a_i`, so the curve moves by `d` times `sum N_i w_i a_i / sum N_i w_i`, a convex
/// blend of the `a_i` when every weight is positive: 0 at the other end, 1 at this one.
/// Either way the knots and weights stay, the other end stays, and no point moves by more
/// than the largest move of a control point, which is the bound returned (the basis
/// functions, times the weights over their sum for a rational curve, are non-negative and
/// sum to one). Moving the end control point alone confines the move to the last span,
/// which a marcher's dense knots near a singular point make short: an end moved by 4.5e-5
/// over a span of 2.6e-5 kinks the curve.
///
/// A UV curve's move is held in its `domain`: the target lies in it (the tracer clamps
/// every step into the domains), but the blend moves the points between by up to the move,
/// and where the curve runs along a side of the domain with the move pointing out of it
/// they would leave it although both ends are inside. So each coordinate of a moved control
/// point stops at the domain's side, or where the point was when it was outside already:
/// the move takes no control point out of the domain or further out than it was (on a
/// rational curve, to the rounding of the product by its weight), and a curve whose control
/// points were in the domain stays in it (each of its points is a convex combination of
/// them). A held coordinate lies between where it was and where the blend would take it,
/// so no point moves further than the blend would move it.
///
/// `None`, with `c` unchanged, for a curve that is not a B-spline, has no NURB form, is
/// not clamped at both ends, or has a weight that is not finite and positive (no point of
/// the curve is then bounded by its control points); `None` too when the bound is not
/// finite, after the move (the caller then puts the parent curves back). A piece that
/// [`Curve::create_by_split_curve`] cut is clamped at both ends: its `Trim` takes it out
/// with `crv_trim`, which loads both end knots `p + 1` times.
fn move_end(
    c: &mut Curve,
    start: bool,
    x: f64,
    y: f64,
    z: Option<f64>,
    domain: Option<Extent2d>,
) -> Option<f64> {
    let CurveKind::BSpline(b) = c.kind_mut() else {
        return None;
    };
    let nurb = b.nurb.as_mut()?;
    let p = nurb.degree();
    let knots = nurb.knots().to_vec();
    let (&lo, &hi) = (knots.first()?, knots.last()?);
    let clamped = knots.iter().take_while(|&&t| t == lo).count() > p
        && knots.iter().rev().take_while(|&&t| t == hi).count() > p;
    let rational = nurb.cpts().iter().any(|cp| cp.w != NOW);
    let weights_positive = nurb
        .cpts()
        .iter()
        .all(|cp| cp.w == NOW || (cp.w.is_finite() && cp.w > 0.0));
    if !clamped || p == 0 || hi <= lo || (rational && !weights_positive) {
        return None;
    }
    let before = nurb.cpts().to_vec();
    let end = if start { before.first() } else { before.last() };
    let end = *end?;
    // the end's Euclidean point
    let w_end = if rational { end.w } else { 1.0 };
    let d = [
        x - end.x / w_end,
        y - end.y / w_end,
        z.map_or(0.0, |z| z - end.z / w_end),
    ];
    let degree = p as f64;
    let mut abscissae = Vec::new();
    for i in 0..before.len() {
        // the Greville abscissa of control point i
        let span = knots.get(i + 1..=i + p)?;
        abscissae.push(span.iter().sum::<f64>() / degree);
    }
    let last = before.len().checked_sub(1)?;
    for (i, (cp, xi)) in nurb.cpts_mut().iter_mut().zip(abscissae).enumerate() {
        let w = if rational { cp.w } else { 1.0 };
        let along = ((xi - lo) / (hi - lo)).clamp(0.0, 1.0);
        let share = if start { 1.0 - along } else { along };
        if (start && i == 0) || (!start && i == last) {
            // the end itself exactly
            cp.x = w * x;
            cp.y = w * y;
            if let Some(z) = z {
                cp.z = w * z;
            }
            continue;
        }
        cp.x += w * d[0] * share;
        cp.y += w * d[1] * share;
        if z.is_some() {
            cp.z += w * d[2] * share;
        }
        if let (Some(domain), Some(old)) = (domain, before.get(i)) {
            // out of the domain no further than the side, or than the point was
            let held = |c: &mut f64, was: f64, lo: f64, hi: f64| {
                let (now, was) = (*c / w, was / w);
                let (lo, hi) = (lo.min(was), hi.max(was));
                if now < lo {
                    *c = w * lo;
                } else if now > hi {
                    *c = w * hi;
                }
            };
            let (lo, hi) = (domain.min(), domain.max());
            held(&mut cp.x, old.x, lo.x, hi.x);
            held(&mut cp.y, old.y, lo.y, hi.y);
        }
    }
    // the largest move of a control point, in rounded interval arithmetic
    let mut worst = 0.0_f64;
    for (old, new) in before.iter().zip(nurb.cpts()) {
        let w = Ivl::from(if rational { old.w } else { 1.0 });
        let part = |a: f64, b: f64| Ivl::from(b) / w - Ivl::from(a) / w;
        let (dx, dy) = (part(old.x, new.x), part(old.y, new.y));
        let dz = if z.is_some() {
            part(old.z, new.z)
        } else {
            Ivl::from(0.0)
        };
        let moved = (dx * dx + dy * dy + dz * dz).sqrt().hi;
        if !moved.is_finite() {
            return None;
        }
        worst = worst.max(moved);
    }
    Some(worst)
}

/// Not the fork's (#25966): the two null lines of the quadratic form `A c² + 2 B c s + C s²`,
/// each as a pair `(c, s)` that is not `(0, 0)`; `None` unless `B² > A C` (two real lines
/// apart). With `q = -(B + sign(B) sqrt(B² - A C))`, never 0 then (`|q| >= sqrt(B² - A C)`),
/// the lines are `(q, A)` and `(C, q)` (`q² + 2 B q + A C = 0`), taken homogeneous so that
/// neither is a quotient: where `A` or `C` is 0 the line is an axis of the basis (`A = C =
/// 0` gives both axes), and the forms stay the stable ones of the quadratic formula.
fn null_lines(ca: f64, cb: f64, cc: f64) -> Option<[(f64, f64); 2]> {
    let disc = cb * cb - ca * cc;
    if !(disc.is_finite() && disc > 0.0) {
        return None;
    }
    let root = sqrt(disc);
    let qq = -(cb + if cb < 0.0 { -root } else { root });
    Some([(qq, ca), (cc, qq)])
}

/// Not the fork's (#25966): the two lines along which the intersection leaves the singular
/// point `x` (`u1 v1 u2 v2`, the tracer's node), each a unit 3D direction in the common
/// tangent plane; `None` where the contact is no branch point (a touch point, a tangent
/// curve or a coincidence) or a surface cannot be evaluated there.
///
/// Where the normals are parallel each surface is, to second order, the graph of half its
/// second fundamental form over the common tangent plane, both measured along the same
/// normal `n`; the surfaces meet where the two heights agree, so the branches leave along
/// the null lines of the difference `Q(t) = II1(t) - II2(t)` (the indefinite case of the
/// Dupin indicatrices, `docs/ssi.md` section 4.4). `II` of a 3D tangent `t` is
/// `n . (Suu du² + 2 Suv du dv + Svv dv²)`, `(du, dv)` the drop of `t` into the surface's
/// parameters. With `Q = A c² + 2 B c s + C s²` on an orthonormal basis `(a, b)` of the
/// tangent plane, the lines are the real roots of that quadratic, which exist apart when
/// `B² > A C`; each is taken in the numerically stable form.
fn branch_lines(k: &Kernel, tracer: &TangentTracer<'_>, x: &[f64; 4]) -> Result<Option<[Vec3; 2]>> {
    let [u1, v1, u2, v2] = *x;
    let (Some(e1), Some(e2)) = (tracer.eval(k, 0, u1, v1)?, tracer.eval(k, 1, u2, v2)?) else {
        return Ok(None);
    };
    let n = e1.n;
    let seed = if n.x.abs() < 0.6 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let Some((_, a)) = (seed - n * n.dot(seed)).length_and_unit() else {
        return Ok(None);
    };
    let b = n.cross(a);
    // the difference of the two second fundamental forms along `t`
    let q = |t: Vec3| -> Result<Option<f64>> {
        let Some([du1, dv1, du2, dv2]) = tracer.drop_dir(k, x, t)? else {
            return Ok(None);
        };
        let ii = |suu: Vec3, suv: Vec3, svv: Vec3, du: f64, dv: f64| {
            n.dot(suu * (du * du) + suv * (2.0 * du * dv) + svv * (dv * dv))
        };
        Ok(Some(
            ii(e1.suu, e1.suv, e1.svv, du1, dv1) - ii(e2.suu, e2.suv, e2.svv, du2, dv2),
        ))
    };
    let (Some(qa), Some(qb), Some(qab)) = (q(a)?, q(b)?, q(a + b)?) else {
        return Ok(None);
    };
    let Some(pairs) = null_lines(qa, 0.5 * (qab - qa - qb), qb) else {
        return Ok(None);
    };
    let mut lines = [Vec3::ZERO; 2];
    for (line, (c, s)) in lines.iter_mut().zip(pairs) {
        let Some((_, d)) = (a * c + b * s).length_and_unit() else {
            return Ok(None);
        };
        *line = d;
    }
    Ok(Some(lines))
}

/// Not the fork's (#25966): the control point next to the start (`start`) or the end of the
/// clamped B-spline `c`, with what a turn of its end leg needs: its index, its weight (1
/// without weights), its Euclidean point and the end's. `None` for a curve that is not a
/// B-spline, has no NURB form, is not clamped at both ends, is of degree below 2, has fewer
/// than four control points (the one next to this end would also be next to the other end),
/// or has a weight that is not finite and positive (no point of the curve is then bounded by
/// its control points).
fn end_leg(c: &Curve, start: bool) -> Option<(usize, f64, [f64; 3], [f64; 3])> {
    let CurveKind::BSpline(b) = c.kind() else {
        return None;
    };
    let nurb = b.nurb.as_ref()?;
    let p = nurb.degree();
    let knots = nurb.knots();
    let (&lo, &hi) = (knots.first()?, knots.last()?);
    let clamped = knots.iter().take_while(|&&t| t == lo).count() > p
        && knots.iter().rev().take_while(|&&t| t == hi).count() > p;
    let count = nurb.cpts().len();
    let rational = nurb.cpts().iter().any(|cp| cp.w != NOW);
    let weights_positive = nurb
        .cpts()
        .iter()
        .all(|cp| cp.w == NOW || (cp.w.is_finite() && cp.w > 0.0));
    if !clamped || p < 2 || count < 4 || hi <= lo || (rational && !weights_positive) {
        return None;
    }
    let (end_i, next_i) = if start {
        (0, 1)
    } else {
        (count.checked_sub(1)?, count.checked_sub(2)?)
    };
    let end = *nurb.cpts().get(end_i)?;
    let next = *nurb.cpts().get(next_i)?;
    let w_end = if rational { end.w } else { 1.0 };
    let w = if rational { next.w } else { 1.0 };
    let e = [end.x / w_end, end.y / w_end, end.z / w_end];
    let n = [next.x / w, next.y / w, next.z / w];
    Some((next_i, w, n, e))
}

/// Not the fork's (#25966): puts the control point `i` of `c`, of weight `w`, at the
/// Euclidean point `to` (its first two coordinates on a UV curve, `dims` 2), and returns a
/// bound, rounded up, on how far any point of the curve moves: the control point's move, as
/// in [`move_end`] (the basis functions, times the weights over their sum on a rational curve
/// with positive weights, are non-negative and sum to one). `None`, with `c` unchanged, when
/// `to` or the bound is not finite.
fn put_control_point(c: &mut Curve, i: usize, w: f64, to: [f64; 3], dims: usize) -> Option<f64> {
    if !to.iter().take(dims).all(|c| c.is_finite()) {
        return None;
    }
    let CurveKind::BSpline(b) = c.kind_mut() else {
        return None;
    };
    let cp = b.nurb.as_mut()?.cpts_mut().get_mut(i)?;
    let was = *cp;
    cp.x = w * to[0];
    cp.y = w * to[1];
    if dims == 3 {
        cp.z = w * to[2];
    }
    // the control point's move, in rounded interval arithmetic
    let wi = Ivl::from(w);
    let part = |a: f64, b: f64| Ivl::from(b) / wi - Ivl::from(a) / wi;
    let (dx, dy) = (part(was.x, cp.x), part(was.y, cp.y));
    let dz = if dims == 3 {
        part(was.z, cp.z)
    } else {
        Ivl::from(0.0)
    };
    let moved = (dx * dx + dy * dy + dz * dz).sqrt().hi;
    if moved.is_finite() {
        Some(moved)
    } else {
        // put the control point back: `c` unchanged
        *cp = was;
        None
    }
}

/// Not the fork's (#25966): turns the end tangent of the clamped 3D B-spline `c` at its start
/// (`start`) or its end onto the direction `dir`, pointing into the curve: the control point
/// next to the end ([`end_leg`]) moves onto the ray from the end along `dir`, at the distance
/// it had from the end (a clamped curve leaves its end along that control polygon leg,
/// weighted or not). Returns the bound on the curve's move ([`put_control_point`]) and the
/// control point's move. `None`, with `c` unchanged, where [`end_leg`] has no leg or `dir`
/// or the move is not finite.
fn turn_end(c: &mut Curve, start: bool, dir: Vec3) -> Option<(f64, Vec3)> {
    let (i, w, n, e) = end_leg(c, start)?;
    let leg = Vec3::new(n[0] - e[0], n[1] - e[1], n[2] - e[2]);
    let (reach, norm) = (leg.length(), dir.length());
    if !(reach.is_finite() && norm.is_finite() && norm > 0.0) {
        return None;
    }
    let to = Vec3::new(e[0], e[1], e[2]) + dir * (reach / norm);
    let moved = put_control_point(c, i, w, [to.x, to.y, to.z], 3)?;
    Some((moved, to - Vec3::new(n[0], n[1], n[2])))
}

/// Not the fork's (#25966): moves the control point next to the start (`start`) or the end of
/// the clamped UV B-spline `c` ([`end_leg`]) by `(du, dv)`. `None`, with `c` unchanged, where
/// [`end_leg`] has no leg, or where the moved point would leave `domain` further than the side,
/// or than the point was ([`move_end`] holds its points there, but holding this one would turn
/// the leg off the direction it is moved onto).
fn shift_end_leg(c: &mut Curve, start: bool, du: f64, dv: f64, domain: Extent2d) -> Option<f64> {
    let (i, w, n, _) = end_leg(c, start)?;
    let to = [n[0] + du, n[1] + dv, 0.0];
    let (lo, hi) = (domain.min(), domain.max());
    for (t, (was, (lo, hi))) in to.iter().zip(n.iter().zip([(lo.x, hi.x), (lo.y, hi.y)])) {
        if !(lo.min(*was)..=hi.max(*was)).contains(t) {
            return None;
        }
    }
    put_control_point(c, i, w, to, 2)
}

/// Not the fork's (#30928): the first (`start`) or the last knot span of the clamped B-spline
/// `c` over its degree, the parameter length `h` of its end leg: its end derivative is
/// `(P_1 - P_0) / h`. `None` where [`end_leg`] has no leg or the span is empty.
fn end_span(c: &Curve, start: bool) -> Option<f64> {
    end_leg(c, start)?;
    let CurveKind::BSpline(b) = c.kind() else {
        return None;
    };
    let nurb = b.nurb.as_ref()?;
    let (p, knots) = (nurb.degree(), nurb.knots());
    let span = if start {
        knots.get(p + 1)? - knots.first()?
    } else {
        knots.last()? - knots.get(knots.len().checked_sub(p + 2)?)?
    };
    let h = span / p as f64;
    (h.is_finite() && h > 0.0).then_some(h)
}

/// Not the fork's (#30928): the move of the control point next to the start (`start`) or the
/// end of the clamped UV B-spline `uv` that makes its end leg `scale` times `(du, dv)`.
/// With `(du, dv)` the drop of a 3D curve's end leg and `scale` the UV curve's end span over
/// the 3D curve's ([`end_span`]), the UV curve's end derivative is then the drop of the 3D
/// curve's, whatever the UV leg was: the surface's image of the UV curve leaves the end as
/// the 3D curve does, to first order. A
/// UV curve's knots are not always its 3D curve's. On the torus of #30928 the UV curve's
/// last span before the branch point was 7.4e-5 where the 3D curve's was 3.6e-5, its leg
/// 4.9e-5 long and along the branch already where the 3D leg was 1.2e-5 and hooked; moved
/// by the drop of the 3D control point's move the leg left the branch by 3 degrees and the
/// next one turned back by 16, a radius of curvature of 6.4e-5 that the model check
/// refused. `None` where [`end_leg`] has no leg.
fn uv_leg_move(uv: &Curve, start: bool, scale: f64, du: f64, dv: f64) -> Option<(f64, f64)> {
    let (_, _, n, e) = end_leg(uv, start)?;
    Some((e[0] + scale * du - n[0], e[1] + scale * dv - n[1]))
}

/// Not the fork's (#30928): a bound, rounded up, on how far any point of the clamped 3D
/// B-spline `c` moves when its control point next to the start (`start`) or the end
/// ([`end_leg`]) moves by `moved`. A point of the curve moves by `moved` times that control
/// point's basis function (times its weight over the weights' sum on a rational curve),
/// which is 1 at most: `moved` bounds it on any curve. Where the curve has no weights and
/// its end span is a Bézier piece, the knot at the span's inner end of the degree's
/// multiplicity `p` (a marcher's curve: each of its spans is one), that basis function is
/// the Bernstein polynomial `p s (1 - s)^(p - 1)` over the span and 0 past it, at most
/// `(1 - 1/p)^(p - 1)` at `s = 1/p`: 4/9 of `moved` for the degree 3.
fn curve_move(c: &Curve, start: bool, moved: f64) -> f64 {
    let CurveKind::BSpline(b) = c.kind() else {
        return moved;
    };
    let (Some(nurb), Some(_)) = (b.nurb.as_ref(), end_leg(c, start)) else {
        return moved;
    };
    let (p, knots) = (nurb.degree(), nurb.knots());
    // the knots at the end span's inner end
    let inner = if start {
        knots.get(p + 1..=2 * p)
    } else {
        knots
            .len()
            .checked_sub(2 * p + 1)
            .and_then(|from| knots.get(from..from + p))
    };
    let bezier = inner.is_some_and(|ks| ks.first() == ks.last());
    if !bezier || nurb.cpts().iter().any(|cp| cp.w != NOW) {
        return moved;
    }
    let one = Ivl::from(1.0);
    let base = one.sub_ulp(one.div_ulp(Ivl::from(p as f64)));
    let mut bound = Ivl::from(moved);
    for _ in 1..p {
        bound = bound.mul_ulp(base);
    }
    bound.hi
}

/// Not the fork's (#25966): the branch of `lines` that a piece split at the singular point
/// `node` runs along there, as its index in `lines` and its direction signed into the piece;
/// `None` where no branch is clearly its own. It is the line nearest the chord from the node
/// to the piece's 3D curve `c3` at its first knot at least `reach` away from its start
/// (`start`) or its end (its far end when none is), within 30 degrees of it and nearer it
/// than the other line.
fn piece_branch(
    k: &Kernel,
    c3: &Curve,
    lines: [Vec3; 2],
    node: &TcPt,
    reach: f64,
    start: bool,
) -> Result<Option<(usize, Vec3)>> {
    let (knots, _) = c3.knots(k, None)?;
    let mut far = None;
    let mut ordered = knots;
    if !start {
        ordered.reverse();
    }
    for t in ordered {
        let q = c3.evaluate_point(k, t)?;
        far = Some(q);
        if q.distance(node.p) >= reach {
            break;
        }
    }
    let Some(far) = far else {
        return Ok(None);
    };
    let chord = far - node.p;
    let chord = chord - node.n * node.n.dot(chord);
    let Some((_, chord)) = chord.length_and_unit() else {
        return Ok(None);
    };
    let [first, second] = lines.map(|l| if l.dot(chord) < 0.0 { -l } else { l });
    let (index, best, other) = if first.dot(chord) >= second.dot(chord) {
        (0, first, second)
    } else {
        (1, second, first)
    };
    // within 30 degrees, and nearer than the other line
    if best.dot(chord) < 0.866_025_403_784_438_6 || best.dot(chord) <= other.dot(chord) {
        return Ok(None);
    }
    Ok(Some((index, best)))
}

/// Not the fork's (#25966): turns the end of a piece that a split left at the singular
/// point `node` onto the branch it runs along ([`piece_branch`]), and returns the bound on
/// its 3D curve's move ([`turn_end`]); `0.0` with the piece unchanged where no branch is
/// clearly its own.
///
/// The 3D curve's end tangent is turned onto the branch; the control point next to the end
/// of each UV curve moves by the drop of the 3D control point's move into that surface's
/// parameters at the node (the inverse of the surface's first derivatives on the tangent
/// plane), so the surface's image of the UV curve follows the 3D curve's turn to first order,
/// exactly on an affine surface, and the UV curve's end tangent is the drop of the 3D one
/// where it was before. Turning each curve onto its own direction at its own leg length would
/// not do that on a surface that scales its parameters unevenly. That holds for a UV curve
/// whose end span is the 3D curve's, its end leg then the drop of the 3D one. Where the spans
/// differ the legs are not each other's images, and the UV leg is put where its end
/// derivative is the drop of the turned 3D one ([`uv_leg_move`]). The piece is turned in all
/// three curves or in none: `0.0`, with the piece unchanged, where a turn fails or a UV
/// curve's moved control point would leave its domain ([`shift_end_leg`]).
///
/// The trace keeps one tangent at a point where it turns from one branch onto the other
/// (a branch point on the side of a domain, where the branch it came in on leaves it): the
/// tangent `n1 x n2` there, which vanishes, is the limit along neither branch. Both pieces
/// left that tangent at their ends over their last span, a hook of about `1e-5` onto the
/// branches' bisector; the edges made from them read as tangent at the vertex, and a
/// boolean joined them across it into one edge with a corner it could not fit (#25966).
/// Only such pieces are turned (the caller's check that the two pieces at the point run
/// along different branches): a trace that passes through the point along one branch
/// leaves it along that branch already, to the trace's tolerance. And only a hook within
/// that tolerance `tol` is turned: `0.0`, with the piece unchanged, where the turn may
/// move a point of the 3D curve further than `tol` ([`curve_move`]). The hook
/// of #25966 moved its control point by 3.6e-6 at the tolerance 5e-6. The hook of a torus
/// whose seam is the equator a cylinder touches from inside (#30928) moved its control point
/// by 6.0e-6 and its curve, a Bézier piece there, by 4/9 of that, 2.7e-6: left unturned it
/// went on past the side of the torus's domain, and the split was put back. A piece of a
/// circle-to-rectangle loft's shell, which went on along the other branch for 1.2e-4 before
/// it turned onto its own, would have moved its control point by 9e-5 and its offset loop
/// no longer closed within the tolerance.
#[allow(clippy::too_many_arguments)] // the piece's three curves and where they end
fn leave_along_branch(
    k: &Kernel,
    tracer: &TangentTracer<'_>,
    lines: [Vec3; 2],
    node: &TcPt,
    reach: f64,
    tol: f64,
    start: bool,
    pieces: [&mut Curve; 3],
    domains: [Extent2d; 2],
) -> Result<f64> {
    let [c3, uv1, uv2] = pieces;
    let Some((_, best)) = piece_branch(k, c3, lines, node, reach, start)? else {
        return Ok(0.0);
    };
    let [dom1, dom2] = domains;
    let mut turned = [
        c3.clone_for_evaluation()?,
        uv1.clone_for_evaluation()?,
        uv2.clone_for_evaluation()?,
    ];
    let [t3, tuv1, tuv2] = &mut turned;
    let Some((moved, shift)) = turn_end(t3, start, best) else {
        return Ok(0.0);
    };
    // a hook within the trace's tolerance only: a leg further off its branch is the
    // curve's own shape, which the turn would bend
    if curve_move(t3, start, moved) > tol {
        return Ok(0.0);
    }
    // a turn of the control point past the tolerance may part two pieces that run on into each
    // other at the node: left as traced where the caller asks for that, noted where not
    let past = moved > tol;
    if past && k.contact_readings().node_ends() == crate::kernel::NodeEnds::Paired {
        return Ok(0.0);
    }
    let Some([du1, dv1, du2, dv2]) = tracer.drop_dir(k, &node.x, shift)? else {
        return Ok(0.0);
    };
    let mut moves = [(du1, dv1), (du2, dv2)];
    let span = end_span(t3, start);
    let spans = [end_span(tuv1, start), end_span(tuv2, start)];
    if spans.iter().any(|own| *own != span) {
        // a UV curve whose end span is not the 3D curve's: its leg is not the drop of the
        // 3D one, and goes where its end derivative is the drop of the turned 3D one
        let (Some(span), Some((_, _, n, e))) = (span, end_leg(t3, start)) else {
            return Ok(0.0);
        };
        let leg = Vec3::new(n[0] - e[0], n[1] - e[1], n[2] - e[2]);
        let Some([lu1, lv1, lu2, lv2]) = tracer.drop_dir(k, &node.x, leg)? else {
            return Ok(0.0);
        };
        let legs = [(lu1, lv1), (lu2, lv2)];
        let uvs = [&*tuv1, &*tuv2];
        for (((to, uv), own), (lu, lv)) in moves.iter_mut().zip(uvs).zip(spans).zip(legs) {
            if own == Some(span) {
                continue;
            }
            let Some(own) = own else {
                return Ok(0.0);
            };
            let Some(m) = uv_leg_move(uv, start, own / span, lu, lv) else {
                return Ok(0.0);
            };
            *to = m;
        }
    }
    let [(du1, dv1), (du2, dv2)] = moves;
    if shift_end_leg(tuv1, start, du1, dv1, dom1).is_none()
        || shift_end_leg(tuv2, start, du2, dv2, dom2).is_none()
    {
        return Ok(0.0);
    }
    if past {
        k.contact_readings().note_pair_turned();
    }
    let [t3, tuv1, tuv2] = turned;
    *c3 = t3;
    *uv1 = tuv1;
    *uv2 = tuv2;
    Ok(moved)
}

/// How many times [`uv_curve_in_domain`] halves a Bézier piece at most. A halving brings
/// the piece's control polygon four times nearer its curve (de Casteljau: the polygon's
/// distance from the curve is of its second differences, which a halving quarters), so
/// after 26 halvings it has come nearer by `4^-26 = 2^-52`, the relative rounding of the
/// coefficients themselves: deeper halving cannot decide what the rounding hides.
const HALVINGS: usize = 26;

/// How many Bézier pieces [`uv_curve_in_domain`] tries at most for one side of the domain.
/// A piece is halved only while a coefficient is below the side, near where the curve comes
/// closest to it, so a decided case needs a few pieces per halving there.
const PIECES: usize = 4096;

/// Whether every point of the UV curve `c` is proved to lie in `domain`, its whole natural
/// interval (solidcore's, not the fork's: `docs/ssi.md` section 8, item 6).
///
/// Each side of the domain is one inequality, `u >= u_min` say. With the homogeneous control
/// points `(X_i, Y_i, W_i)` (`W_i = 1` without weights), `u(t) - u_min = f(t) / W(t)` with
/// `f = sum N_i (X_i - u_min W_i)` and `W = sum N_i W_i`, the same basis functions. With
/// every weight positive `W > 0`, so the side holds where `f >= 0`: a spline whose
/// coefficients are all non-negative is (the basis functions are). Where one is negative,
/// `f` is taken to its Bézier pieces by inserting each inner knot up to the degree (Boehm)
/// and each piece halved (de Casteljau) until its coefficients are all non-negative, at
/// most [`HALVINGS`] times and [`PIECES`] pieces. The coefficients are enclosed in rounded
/// intervals; each step makes a point between two others (a knot insertion's ratio lies in
/// `[0, 1]`, a halving's is 1/2), so each new coefficient is also held to the hull of its
/// two, and a coefficient that is exactly 0 stays exactly 0. A curve that runs along a side
/// with its control points on it is thereby proved, and so is one whose control points stand
/// past a side while the curve does not. Nothing is sampled.
///
/// `false`, meaning not proved, for a curve that is not a B-spline, has no NURB form, is not
/// clamped at both ends, has a weight that is not finite and positive or a coordinate that is
/// not finite, for one that leaves the domain, and for one not decided within the budget.
///
/// # Errors
///
/// [`SolidError::Cancelled`] when the kernel is cancelled: the cancel token is polled at each
/// knot insertion and each piece.
fn uv_curve_in_domain(k: &Kernel, c: &Curve, domain: &Extent2d) -> Result<bool> {
    let CurveKind::BSpline(b) = c.kind() else {
        return Ok(false);
    };
    let Some(nurb) = b.nurb.as_ref() else {
        return Ok(false);
    };
    let (p, knots, cpts) = (nurb.degree(), nurb.knots(), nurb.cpts());
    let Some(n) = cpts.len().checked_sub(1) else {
        return Ok(false);
    };
    if p == 0 || nonempty_spans(knots, p, n).is_none() || !is_clamped(knots, p) {
        return Ok(false);
    }
    let rational = cpts.iter().any(|cp| cp.w != NOW);
    let mut homogeneous = Vec::new();
    for cp in cpts {
        let w = if rational { cp.w } else { 1.0 };
        if !(w.is_finite() && w > 0.0 && cp.x.is_finite() && cp.y.is_finite()) {
            return Ok(false);
        }
        homogeneous.push((cp.x, cp.y, w));
    }
    let (lo, hi) = (domain.min(), domain.max());
    // each side: the coordinate, its bound, and whether the curve is to stay above it
    for (in_u, bound, above) in [
        (true, lo.x, true),
        (true, hi.x, false),
        (false, lo.y, true),
        (false, hi.y, false),
    ] {
        if bound
            == if above {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }
        {
            continue;
        }
        let coefs = homogeneous.iter().map(|&(u, v, w)| {
            let (x, w) = (Ivl::from(if in_u { u } else { v }), Ivl::from(w));
            let side = Ivl::from(bound).mul_ulp(w);
            if above {
                x.sub_ulp(side)
            } else {
                side.sub_ulp(x)
            }
        });
        if !spline_non_negative(k, p, knots, coefs.collect())? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `a x + (1 - a) y` for `a` in `[0, 1]`, enclosed: the rounded intervals, held to the hull of
/// `x` and `y` (where the point lies, whatever `a` is).
fn between(a: Ivl, x: Ivl, y: Ivl) -> Ivl {
    let a = Ivl::new(a.lo.max(0.0), a.hi.min(1.0));
    let s = a.mul_ulp(x).add_ulp(Ivl::from(1.0).sub_ulp(a).mul_ulp(y));
    Ivl::new(s.lo.max(x.lo.min(y.lo)), s.hi.min(x.hi.max(y.hi)))
}

/// Whether the spline of degree `p` on the clamped `knots` with the enclosed coefficients
/// `coefs` is proved non-negative over its whole domain ([`uv_curve_in_domain`]). The
/// kernel's cancel token is polled at each knot insertion and each piece.
fn spline_non_negative(
    kernel: &Kernel,
    p: usize,
    knots: &[f64],
    mut coefs: Vec<Ivl>,
) -> Result<bool> {
    if coefs.iter().all(|c| c.lo >= 0.0) {
        return Ok(true);
    }
    let mut knots = knots.to_vec();
    let (Some(&first), Some(&last)) = (
        knots.get(p),
        knots.len().checked_sub(p + 1).and_then(|i| knots.get(i)),
    ) else {
        return Ok(false);
    };
    let mut inner: Vec<f64> = knots
        .iter()
        .copied()
        .filter(|&t| first < t && t < last)
        .collect();
    inner.dedup();
    for tau in inner {
        // Boehm's insertion of `tau` into the span `[U_k, U_k+1)` that holds it, up to the degree
        while knots.iter().filter(|&&t| t == tau).count() < p {
            kernel.check_cancelled(OP)?;
            let Some(k) = knots.iter().rposition(|&t| t <= tau) else {
                return Ok(false);
            };
            let Some(from) = k.checked_sub(p) else {
                return Ok(false);
            };
            let mut next = Vec::new();
            for i in 0..=coefs.len() {
                let c = if i <= from {
                    coefs.get(i)
                } else if i > k {
                    coefs.get(i - 1)
                } else {
                    let (Some(&u_i), Some(&u_ip), Some(&c_i), Some(&c_prev)) = (
                        knots.get(i),
                        knots.get(i + p),
                        coefs.get(i),
                        coefs.get(i - 1),
                    ) else {
                        return Ok(false);
                    };
                    let a = Ivl::from(tau)
                        .sub_ulp(Ivl::from(u_i))
                        .div_ulp(Ivl::from(u_ip).sub_ulp(Ivl::from(u_i)));
                    next.push(between(a, c_i, c_prev));
                    continue;
                };
                let Some(&c) = c else {
                    return Ok(false);
                };
                next.push(c);
            }
            coefs = next;
            // `k` came from `rposition`, so the new knot goes right after it (as `insert(k + 1)`)
            knots = knots
                .iter()
                .take(k + 1)
                .copied()
                .chain(std::iter::once(tau))
                .chain(knots.iter().skip(k + 1).copied())
                .collect();
        }
    }
    // each non-empty span's coefficients are now its Bézier piece's
    let Some(spans) = coefs
        .len()
        .checked_sub(1)
        .and_then(|n| nonempty_spans(&knots, p, n))
    else {
        return Ok(false);
    };
    let mut stack = Vec::new();
    for i in spans {
        let Some(piece) = i.checked_sub(p).and_then(|from| coefs.get(from..=i)) else {
            return Ok(false);
        };
        stack.push((piece.to_vec(), 0));
    }
    let mut tried = 0;
    while let Some((piece, depth)) = stack.pop() {
        kernel.check_cancelled(OP)?;
        tried += 1;
        if tried > PIECES {
            return Ok(false);
        }
        if piece.iter().all(|c| c.lo >= 0.0) {
            continue;
        }
        // a piece's end coefficients are the curve's own values there
        let ends = [piece.first(), piece.last()];
        if depth >= HALVINGS || ends.iter().any(|e| e.is_none_or(|e| e.hi < 0.0)) {
            return Ok(false);
        }
        // de Casteljau at 1/2
        let (mut left, mut right, mut row) = (Vec::new(), Vec::new(), piece);
        while let (Some(&l), Some(&r)) = (row.first(), row.last()) {
            left.push(l);
            right.push(r);
            row = row
                .windows(2)
                .filter_map(|w| match w {
                    [a, b] => Some(between(Ivl::from(0.5), *b, *a)),
                    _ => None,
                })
                .collect();
        }
        right.reverse();
        stack.push((left, depth + 1));
        stack.push((right, depth + 1));
    }
    Ok(true)
}

/// Whether the UV curve `c` on `srf` is proved to run along one side of `domain` over its whole
/// length (solidcore's, not the fork's): every point of the surface under it within `tol` of the
/// one with the parameter that is constant on that side put onto it.
///
/// `|S_u|` and `|S_v|` are bounded over the strip about the side ([`MoveBound::speed_over`]), so
/// a parameter no further from the side than `tol` over the bound moves the point by no more than
/// `tol`; the curve is proved inside that strip on its control points ([`uv_curve_in_domain`]).
/// Nothing is sampled. `false`, meaning not proved, for a surface without such a bound.
///
/// # Errors
///
/// As [`uv_curve_in_domain`].
fn runs_along_a_side(
    k: &Kernel,
    srf: &Surface,
    c: &Curve,
    domain: &Extent2d,
    tol: f64,
) -> Result<bool> {
    let Some(bound) = MoveBound::of_refit(k, srf) else {
        return Ok(false);
    };
    let (lo, hi) = (domain.min(), domain.max());
    for (in_u, side) in [(true, lo.x), (true, hi.x), (false, lo.y), (false, hi.y)] {
        if !side.is_finite() {
            continue;
        }
        // the strip `width` to either side of it, and as much past both its ends
        let strip = |width: f64| {
            let mut strip = if in_u {
                Extent2d::from_bounds(side, lo.y, side, hi.y)
            } else {
                Extent2d::from_bounds(lo.x, side, hi.x, side)
            };
            *strip.expand_absolute(width)
        };
        // the speed across the side over that strip
        let speed = |width: f64| {
            let (from, to) = (strip(width).min(), strip(width).max());
            bound
                .speed_over([from.x, to.x], [from.y, to.y])
                .map(|(u, v)| if in_u { u } else { v })
                .filter(|s| *s > 0.0)
        };
        // the width the speed on the side itself allows, then what the speed over that strip
        // does; rounded down
        let Some(first) = speed(0.0).map(|s| tol / s) else {
            continue;
        };
        let Some(width) = speed(first).map(|s| first.min(tol / s) * (1.0 - 4.0 * f64::EPSILON))
        else {
            continue;
        };
        let strip = strip(width);
        if uv_curve_in_domain(k, c, &strip)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn at(v: &[f64], i: usize) -> Result<f64> {
    v.get(i)
        .copied()
        .ok_or_else(|| SolidError::invalid_input(OP, "sample index out of range"))
}

/// `sm_SplitCurvesAtSingularPoints`: splits every crossing or near-tangent B-spline
/// curve (and its two UV curves) where the surface normals turn parallel inside it:
/// `s(t) = |n1 x n2|` is sampled 8 times per knot span, each sharp local minimum is
/// refined by golden section, and the curve is split where `s < 1e-6`, the angle rises
/// above `1e-3` again both between the previous split (or the start) and the point and
/// after it, and the point lies more than `10 * tol_3d` from both ends. Not the fork's
/// (#19957): the split is at the singular point itself ([`singular_point`], solved in
/// `uv_domains` by the tangent tracer of model size `size`), where both pieces' 3D and UV
/// curves are made to end ([`move_end`]); a minimum where no such point solves is no
/// singular point and is not split. The fork split at the sine's minimum, which is where
/// this approximation of the curve passes closest to the singular point: two branches
/// crossing there, each split at its own minimum, ended 1.5e-5 to 4.5e-5 apart, more
/// than the tolerance, and the boolean found no vertex where they meet. The leading part
/// stays in place; each tail is appended to the arrays with the curve's type. Every
/// piece's deviation is `piece_deviation`'s: the parent's, grown by the certified move of
/// its ends onto the singular point and of any end-span cleanup (3D only; the UV curves'
/// move is not recorded); a curve with a piece that has none is left as it was, as is one
/// whose first move failed. The UV curves' moves are held in `uv_domains` ([`move_end`]),
/// and a curve one of whose moved UV curves is not proved inside its domain, enlarged by
/// the trace's `uv_tol` (`EFF_ZERO (1 + max_dimension)`, [`uv_curve_in_domain`]), is left
/// as it was too, unless the trace turned there from one branch onto the other, one of its
/// pieces runs along a side of a domain ([`runs_along_a_side`]) and its UV curves were not
/// proved inside before the split either.
///
/// # Errors
///
/// Those of `GetKnots`, the curve evaluations, `IsDegenerate` and the UV curves'
/// `CreateBySplitCurve` (`SER`); [`SolidError::Unported`] from any evaluation.
#[allow(clippy::too_many_arguments)] // the fork's five curve arrays
pub(crate) fn split_curves_at_singular_points(
    k: &Kernel,
    srf1: &Surface,
    srf2: &Surface,
    tol_3d: f64,
    uv_domains: [Extent2d; 2],
    size: f64,
    curves_3d: &mut Vec<Curve>,
    uv1_curves: &mut Vec<Curve>,
    uv2_curves: &mut Vec<Curve>,
    curve_types: &mut Vec<TsectCurveType>,
    deviations: &mut Vec<f64>,
) -> Result<()> {
    const SAMPLES_PER_SPAN: usize = 8;
    let golden = 0.5 * (sqrt(5.0) - 1.0);
    let mut tracer = TangentTracer::new([srf1, srf2], uv_domains, tol_3d, size);
    let reach = node_reach(tol_3d, size);

    let count = curves_3d.len();
    for ii in 0..count {
        let (Some(c3), Some(uv1), Some(uv2)) =
            (curves_3d.get(ii), uv1_curves.get(ii), uv2_curves.get(ii))
        else {
            continue;
        };
        let curve_type = curve_types
            .get(ii)
            .copied()
            .ok_or_else(|| SolidError::invalid_input(OP, "curve types shorter than curves"))?;
        if curve_type != TsectCurveType::Crossing && curve_type != TsectCurveType::NearTangent {
            continue;
        }
        if !matches!(c3.kind(), CurveKind::BSpline(_)) || c3.is_degenerate(k, EFF_ZERO, None)? {
            continue;
        }

        // sample s(t) on every knot span
        let (knots, _) = c3.knots(k, None)?;
        if knots.len() < 2 {
            continue;
        }
        let mut ts = Vec::new();
        let mut ss = Vec::new();
        for span in knots.windows(2) {
            let (k0, k1) = (at(span, 0)?, at(span, 1)?);
            for jj in 0..SAMPLES_PER_SPAN {
                let t = k0 + (k1 - k0) * (jj as f64) / (SAMPLES_PER_SPAN as f64);
                ts.push(t);
                ss.push(singular_sine(k, srf1, srf2, uv1, uv2, t)?);
            }
        }
        let last_knot = at(&knots, knots.len() - 1)?;
        ts.push(last_knot);
        ss.push(singular_sine(k, srf1, srf2, uv1, uv2, last_knot)?);

        let start = c3.evaluate_point(k, at(&ts, 0)?)?;
        let end = c3.evaluate_point(k, at(&ts, ts.len() - 1)?)?;

        let mut splits = Vec::new();
        let mut last_split_index = 0; // sample index of the previous split (or the curve start)
        for kk in 1..ss.len().saturating_sub(1) {
            let (s_prev, s_k, s_next) = (at(&ss, kk - 1)?, at(&ss, kk)?, at(&ss, kk + 1)?);
            if s_k < 0.0 || s_prev < 0.0 || s_next < 0.0 {
                continue;
            }
            if !(s_k <= s_prev && s_k < s_next) {
                continue;
            }
            // golden section refine on [t(k-1), t(k+1)]
            let (mut a, mut b) = (at(&ts, kk - 1)?, at(&ts, kk + 1)?);
            let mut c = b - golden * (b - a);
            let mut d = a + golden * (b - a);
            let mut fc = singular_sine(k, srf1, srf2, uv1, uv2, c)?;
            let mut fd = singular_sine(k, srf1, srf2, uv1, uv2, d)?;
            let mut it = 0;
            while it < 80 && b - a > EFF_ZERO * (1.0 + a.abs()) {
                if fc < fd {
                    b = d;
                    d = c;
                    fd = fc;
                    c = b - golden * (b - a);
                    fc = singular_sine(k, srf1, srf2, uv1, uv2, c)?;
                } else {
                    a = c;
                    c = d;
                    fc = fd;
                    d = a + golden * (b - a);
                    fd = singular_sine(k, srf1, srf2, uv1, uv2, d)?;
                }
                it += 1;
            }
            let t_star = 0.5 * (a + b);
            let s_star = singular_sine(k, srf1, srf2, uv1, uv2, t_star)?;
            let p = c3.evaluate_point(k, t_star)?;
            // the curve must really cross the point: the intersection angle has to rise
            // again between the previous split (or the curve start) and this point and
            // between this point and the curve end
            let rise = |range: core::ops::Range<usize>| {
                ss.get(range)
                    .unwrap_or_default()
                    .iter()
                    .fold(0.0_f64, |m, &s| if s > m { s } else { m })
            };
            let rise_before = rise(last_split_index..kk);
            let rise_after = rise(kk + 1..ss.len());
            // parallel to numerical precision, a true crossing on both sides, away from
            // the curve ends
            if (0.0..1.0e-6).contains(&s_star)
                && rise_before > 1.0e-3
                && rise_after > 1.0e-3
                && p.distance(start) > 10.0 * tol_3d
                && p.distance(end) > 10.0 * tol_3d
            {
                let Some(node) =
                    singular_point(k, &mut tracer, srf1, srf2, uv1, uv2, t_star, reach)?
                else {
                    continue;
                };
                splits.push((t_star, node));
                last_split_index = kk;
            }
        }

        // split from the last parameter down: the curve keeps the leading part, each new
        // curve is a tail
        if splits.is_empty() {
            continue;
        }
        // the parents stay as they are, for the pieces' deviations and to be put back; the
        // splits work on exact copies (`clone_for_evaluation`: no copy-constructor knot
        // fix-up, so the copies are the parents bit for bit)
        let (Some(c3), Some(uv1), Some(uv2)) = (
            curves_3d.get_mut(ii),
            uv1_curves.get_mut(ii),
            uv2_curves.get_mut(ii),
        ) else {
            continue;
        };
        let (work_3, work_uv1, work_uv2) = (
            c3.clone_for_evaluation()?,
            uv1.clone_for_evaluation()?,
            uv2.clone_for_evaluation()?,
        );
        let parent_3 = core::mem::replace(c3, work_3);
        let parent_uv1 = core::mem::replace(uv1, work_uv1);
        let parent_uv2 = core::mem::replace(uv2, work_uv2);
        let mut tails = Vec::new();
        let mut ended = true;
        // how far the moves onto the singular points may have moved the lead's 3D curve
        let mut lead_moved = 0.0_f64;
        // the singular point the lead now ends at, with its branches (none: the curve's end)
        let mut lead_end: Option<([Vec3; 2], TcPt)> = None;
        for &(split, node) in splits.iter().rev() {
            let (Some(c3), Some(uv1), Some(uv2)) = (
                curves_3d.get_mut(ii),
                uv1_curves.get_mut(ii),
                uv2_curves.get_mut(ii),
            ) else {
                break;
            };
            let Some(tail_3) = ignored(c3.create_by_split_curve(k, split))? else {
                continue;
            };
            let mut tail_uv1 = uv1.create_by_split_curve(k, split)?;
            let mut tail_uv2 = uv2.create_by_split_curve(k, split)?;
            let mut tail_3 = tail_3;
            // both pieces end at the singular point
            let [u1, v1, u2, v2] = node.x;
            let Point3 { x, y, z } = node.p;
            let lead_move = move_end(c3, false, x, y, Some(z), None);
            let tail_move = move_end(&mut tail_3, true, x, y, Some(z), None);
            let [dom1, dom2] = uv_domains;
            for (piece, start, (pu, pv), dom) in [
                (&mut *uv1, false, (u1, v1), dom1),
                (&mut tail_uv1, true, (u1, v1), dom1),
                (&mut *uv2, false, (u2, v2), dom2),
                (&mut tail_uv2, true, (u2, v2), dom2),
            ] {
                ended &= move_end(piece, start, pu, pv, None, Some(dom)).is_some();
            }
            let (Some(lead_move), Some(tail_move)) = (lead_move, tail_move) else {
                ended = false;
                break;
            };
            // the tail carries the lead's earlier moves and its own start's
            let tail_moved = (Ivl::from(lead_moved) + Ivl::from(tail_move)).hi;
            lead_moved = (Ivl::from(lead_moved) + Ivl::from(lead_move)).hi;
            // the branches there, for the turns once every piece is moved (#25966): only
            // where the trace turned there from one branch onto the other, the two pieces
            // running along different branches; a trace that passes through along one
            // branch already leaves the point along it
            let mut lines = None;
            if let Some(found) = branch_lines(k, &tracer, &node.x)? {
                let lead_branch = piece_branch(k, c3, found, &node, reach, false)?;
                let tail_branch = piece_branch(k, &tail_3, found, &node, reach, true)?;
                let turned = matches!(
                    (lead_branch, tail_branch),
                    (Some((lead_i, _)), Some((tail_i, _))) if lead_i != tail_i
                );
                if turned {
                    lines = Some((found, node));
                }
            }
            tails.push((tail_3, tail_uv1, tail_uv2, tail_moved, lines, lead_end));
            lead_end = lines;
        }
        // each piece leaves its singular points along its own branches (#25966), turned
        // after every move onto them: a later split's move of a piece's start reaches the
        // control points of the whole piece, the one next to its end too, and would turn that
        // end off its branch again
        if ended {
            let turn = |pieces: [&mut Curve; 3],
                        start: bool,
                        at: Option<([Vec3; 2], TcPt)>|
             -> Result<f64> {
                let Some((lines, node)) = at else {
                    return Ok(0.0);
                };
                leave_along_branch(
                    k, &tracer, lines, &node, reach, tol_3d, start, pieces, uv_domains,
                )
            };
            if let (Some(c3), Some(uv1), Some(uv2)) = (
                curves_3d.get_mut(ii),
                uv1_curves.get_mut(ii),
                uv2_curves.get_mut(ii),
            ) {
                let turned = turn([c3, uv1, uv2], false, lead_end)?;
                lead_moved = (Ivl::from(lead_moved) + Ivl::from(turned)).hi;
            }
            for (tail_3, tail_uv1, tail_uv2, moved, start_at, end_at) in &mut tails {
                let first = turn(
                    [&mut *tail_3, &mut *tail_uv1, &mut *tail_uv2],
                    true,
                    *start_at,
                )?;
                let last = turn(
                    [&mut *tail_3, &mut *tail_uv1, &mut *tail_uv2],
                    false,
                    *end_at,
                )?;
                *moved = (Ivl::from(*moved) + Ivl::from(first) + Ivl::from(last)).hi;
            }
        }
        // every moved UV curve is proved inside its domain, or the parents go back: holding
        // the control points keeps in only a curve whose control points were in. The
        // domain is the trace's: each enlarged by `EFF_ZERO (1 + its largest coordinate)`,
        // the `uv_tol` within which `trace_curve_with` takes a traced point to be in it
        // (`check_in_domains`); the traced parents themselves touch a side from just past it
        let [dom1, dom2] = uv_domains.map(|mut dom| {
            let uv_tol = EFF_ZERO * (1.0 + dom.max_dimension());
            *dom.expand_absolute(uv_tol)
        });
        let inside = |uv1: Option<&Curve>, uv2: Option<&Curve>| -> Result<bool> {
            let (Some(uv1), Some(uv2)) = (uv1, uv2) else {
                return Ok(false);
            };
            Ok(uv_curve_in_domain(k, uv1, &dom1)? && uv_curve_in_domain(k, uv2, &dom2)?)
        };
        // Parents not proved inside themselves do not hold their pieces to it where the trace
        // turned from one branch onto the other and one of the pieces runs along a side: it runs
        // past the side by the trace's own error (1e-7 on a box's edge), a cut and the moves take
        // no control point further out than it was, and putting such parents back would only
        // bring back the bend from one branch onto the other
        let mut held = true;
        if ended
            && tails.iter().any(|(_, _, _, _, lines, _)| lines.is_some())
            && !inside(Some(&parent_uv1), Some(&parent_uv2))?
        {
            let leads = uv1_curves.get(ii).zip(uv2_curves.get(ii));
            let pieces = leads.into_iter().chain(tails.iter().map(|t| (&t.1, &t.2)));
            let [side1, side2] = uv_domains;
            for (uv1, uv2) in pieces {
                if runs_along_a_side(k, srf1, uv1, &side1, tol_3d)?
                    || runs_along_a_side(k, srf2, uv2, &side2, tol_3d)?
                {
                    held = false;
                    break;
                }
            }
        }
        if ended && held {
            ended = inside(uv1_curves.get(ii), uv2_curves.get(ii))?;
            for (_, uv1, uv2, ..) in &tails {
                ended = ended && inside(Some(uv1), Some(uv2))?;
            }
        }
        let deviation = deviations
            .get(ii)
            .copied()
            .ok_or_else(|| SolidError::invalid_input(OP, "deviations shorter than curves"))?;
        // each piece's deviation, certified against its parent (solidcore's, not the
        // fork's copy): `None` puts the parents back, as for a curve none of whose cuts held
        // or whose first move failed after its cut (no tail then; its working copies may be
        // cut and moved). Once one piece has none, no other piece's is taken.
        let lead_dev = curves_3d
            .get(ii)
            .filter(|_| ended && !tails.is_empty())
            .and_then(|lead| piece_deviation(&parent_3, lead, deviation, lead_moved));
        let devs = lead_dev.and_then(|lead_dev| {
            let tail_devs: Option<Vec<f64>> = tails
                .iter()
                .map(|(tail_3, _, _, moved, ..)| {
                    piece_deviation(&parent_3, tail_3, deviation, *moved)
                })
                .collect();
            Some((lead_dev, tail_devs?))
        });
        let Some((lead_dev, tail_devs)) = devs else {
            if let (Some(c3), Some(uv1), Some(uv2)) = (
                curves_3d.get_mut(ii),
                uv1_curves.get_mut(ii),
                uv2_curves.get_mut(ii),
            ) {
                *c3 = parent_3;
                *uv1 = parent_uv1;
                *uv2 = parent_uv2;
            }
            continue;
        };
        if let Some(d) = deviations.get_mut(ii) {
            *d = lead_dev;
        }
        for ((tail_3, tail_uv1, tail_uv2, ..), tail_dev) in tails.into_iter().zip(tail_devs) {
            curves_3d.push(tail_3);
            uv1_curves.push(tail_uv1);
            uv2_curves.push(tail_uv2);
            curve_types.push(curve_type);
            deviations.push(tail_dev);
        }
    }
    Ok(())
}

/// Not the fork's (#25935): ends each crossing curve that stopped short of a singular point
/// on that point. An intersection curve of two faces ends on a side of a domain, at a
/// singular point (where the surfaces meet with parallel normals and branches of the
/// intersection meet), or closes. A marcher cannot step onto a singular point, so a traced
/// curve that runs into one stops a little before it, inside both domains: a ruling of a loft's
/// wall lying in a plane that also holds the wall's top edge stopped 2e-5 below the point
/// where the two meet, and the boolean found no vertex there (the loop left open). So at each
/// end of a crossing curve that lies inside both domains (off each side by more than the
/// trace's `uv_tol`), the singular point is solved from the end's UV points
/// ([`singular_point`], within the tracer's node reach) and, where one solves at a touching
/// point the intersection reported (within `tol_3d`) and the end is not on it already, the
/// curve's 3D and UV curves are made to end there ([`move_end`]): the curve and the point are
/// two results of one intersection that meet. The intersection's domains reach past the
/// faces', so an end inside them can still be on a face's edge: a curve ending near a
/// singular point that the intersection did not report is left as traced (the offsets of a
/// shell's tangent walls end on their faces' edges 1.2e-5 from where they cross, and moving
/// them there made the shell invalid). A curve that closes has no end. As for a split, the curve's
/// deviation grows by the certified move ([`piece_deviation`]), and the curve is put back as
/// it was when a move fails, its deviation cannot be bounded, or a moved UV curve is not
/// proved inside its domain enlarged by `uv_tol` ([`uv_curve_in_domain`]).
///
/// # Errors
///
/// Those of the curve evaluations and of [`singular_point`] and [`uv_curve_in_domain`].
#[allow(clippy::too_many_arguments)] // the fork's curve arrays, as the split's
pub(crate) fn end_curves_at_singular_points(
    k: &Kernel,
    srf1: &Surface,
    srf2: &Surface,
    tol_3d: f64,
    uv_domains: [Extent2d; 2],
    size: f64,
    curves_3d: &mut [Curve],
    uv1_curves: &mut [Curve],
    uv2_curves: &mut [Curve],
    curve_types: &[TsectCurveType],
    deviations: &mut [f64],
) -> Result<()> {
    let mut tracer = TangentTracer::new([srf1, srf2], uv_domains, tol_3d, size);
    let reach = node_reach(tol_3d, size);
    // the trace's domains, each enlarged by its `uv_tol` (as the split proves its pieces in)
    let enlarged = uv_domains.map(|mut dom| {
        let uv_tol = EFF_ZERO * (1.0 + dom.max_dimension());
        (*dom.expand_absolute(uv_tol), uv_tol)
    });
    // whether a UV point lies inside its domain, off every side by more than `uv_tol`
    let inside = |p: Point3, (dom, uv_tol): (Extent2d, f64)| {
        let (lo, hi) = (dom.min(), dom.max());
        p.x > lo.x + 2.0 * uv_tol
            && p.x < hi.x - 2.0 * uv_tol
            && p.y > lo.y + 2.0 * uv_tol
            && p.y < hi.y - 2.0 * uv_tol
    };
    // the touching points the intersection reported (degenerate curves): a curve end is moved
    // only onto one of these, joining two of the intersection's own results
    let mut touching = Vec::new();
    for (c, kind) in curves_3d.iter().zip(curve_types) {
        if *kind == TsectCurveType::Touching {
            touching.push(c.evaluate_point(k, c.natural_interval().min())?);
        }
    }
    if touching.is_empty() {
        return Ok(());
    }
    for ii in 0..curves_3d.len() {
        let crossing = matches!(
            curve_types.get(ii),
            Some(TsectCurveType::Crossing | TsectCurveType::NearTangent)
        );
        let (Some(c3), Some(uv1), Some(uv2)) = (
            curves_3d.get_mut(ii),
            uv1_curves.get_mut(ii),
            uv2_curves.get_mut(ii),
        ) else {
            continue;
        };
        if !crossing
            || !matches!(c3.kind(), CurveKind::BSpline(_))
            || c3.is_degenerate(k, EFF_ZERO, None)?
        {
            continue;
        }
        // a curve that closes has no end: its start and end lie inside the domains together
        // (a small loop round a tangent contact), and neither stopped short
        if c3.is_closed(k, &c3.natural_interval(), tol_3d)? {
            continue;
        }
        for start in [true, false] {
            let ivl = c3.natural_interval();
            let t = if start { ivl.min() } else { ivl.max() };
            let (a, b) = (uv1.evaluate_point(k, t)?, uv2.evaluate_point(k, t)?);
            if !(inside(a, enlarged[0]) && inside(b, enlarged[1])) {
                continue;
            }
            let Some(node) = singular_point(k, &mut tracer, srf1, srf2, uv1, uv2, t, reach)? else {
                continue;
            };
            if node.p == c3.evaluate_point(k, t)?
                || !touching.iter().any(|q| q.distance(node.p) <= tol_3d)
            {
                continue;
            }
            let deviation = deviations
                .get(ii)
                .copied()
                .ok_or_else(|| SolidError::invalid_input(OP, "deviations shorter than curves"))?;
            // the move works on exact copies; the parents go back when it does not hold
            let parent_3 = core::mem::replace(c3, c3.clone_for_evaluation()?);
            let parent_uv1 = core::mem::replace(uv1, uv1.clone_for_evaluation()?);
            let parent_uv2 = core::mem::replace(uv2, uv2.clone_for_evaluation()?);
            let [u1, v1, u2, v2] = node.x;
            let Point3 { x, y, z } = node.p;
            let moved = move_end(c3, start, x, y, Some(z), None);
            let ended = move_end(uv1, start, u1, v1, None, Some(uv_domains[0])).is_some()
                && move_end(uv2, start, u2, v2, None, Some(uv_domains[1])).is_some()
                && uv_curve_in_domain(k, uv1, &enlarged[0].0)?
                && uv_curve_in_domain(k, uv2, &enlarged[1].0)?;
            let grown = moved
                .filter(|_| ended)
                .and_then(|moved| piece_deviation(&parent_3, c3, deviation, moved));
            if let (Some(grown), Some(d)) = (grown, deviations.get_mut(ii)) {
                *d = grown;
            } else {
                *c3 = parent_3;
                *uv1 = parent_uv1;
                *uv2 = parent_uv2;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "singular_splits_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
