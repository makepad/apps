//! Not upstream: a certified lower bound of the distance from a point to a surface, by the
//! convex hull property of its NURBS form's Bézier patches (Piegl and Tiller, *The NURBS
//! Book*, 2nd ed., §4.4: with positive weights a rational patch lies in the convex hull of
//! its Euclidean control points), tightened by de Casteljau subdivision (Farouki and Rajan
//! 1987) on the Bernstein algebra of [`crate::offset::construction::bernstein`].
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`surface_distance_lower_bound`] | none |
//!
//! The face is bounded by its surface over the face's UV box (its trims lie inside it), so
//! the bound is the distance to a superset of the face: never more than the face's
//! distance. Rounding is carried as a derived absolute error on every homogeneous
//! coefficient (`gamma_k` of Higham, *Accuracy and Stability of Numerical Algorithms*,
//! 2nd ed., §3.1, for the translation to the point and each de Casteljau level), so each
//! patch's box is widened by the error its Euclidean points can carry, and the box's
//! distance is rounded down. No tolerance of its own: the bound is what the arithmetic
//! proves.
//!
//! Deviations: none (no upstream counterpart). No recursion: the patches wait on a heap,
//! at most [`MAX_PATCHES`] of them.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use cad_geom::interval::norm3_upper;

use crate::blend::fillet_section::interval::{round_down, round_up, Ivl};
use crate::blend::fillet_section::station::as_b_spline;
use crate::error::query::QueryFailure;
use crate::geom::certified::above;
use crate::geom::extent2d::Extent2d;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::nurbs::knots::BEZIER_POLL_MASK;
use crate::nurbs::math::{gamma, NOW, NOZ};
use crate::nurbs::srf_tool::p1::decompose_to_bez_with_poll;
use crate::offset::construction::bernstein::Bernstein2;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::surface::surface_cache::p3::definition_bound;
use crate::{Result, SolidError};

const OP: &str = "query::distance_bound::face_distance_lower_bound";

/// The most patches subdivided for one bound.
pub const MAX_PATCHES: usize = 4096;

/// A piece of a face's surface: its homogeneous coordinates about the point, as Bernstein
/// polynomials on the unit square, and the absolute error each coefficient may carry.
#[derive(Debug, Clone)]
pub struct Piece {
    /// `X W - p W`, `Y W - p W`, `Z W - p W`, `W`.
    pub h: [Bernstein2; 4],
    /// The bound on every coefficient's error.
    pub err: f64,
    /// The certified lower bound of the piece's distance from the point.
    pub lower: f64,
    /// Its subdivision depth.
    pub depth: usize,
    /// Its rectangle in the surface's NURB parameters, `[u0, u1, v0, v1]` (to the rounding
    /// of the splits that made it).
    pub uv: [f64; 4],
}

impl PartialEq for Piece {
    fn eq(&self, o: &Self) -> bool {
        self.lower.total_cmp(&o.lower) == Ordering::Equal
    }
}
impl Eq for Piece {}
impl PartialOrd for Piece {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Piece {
    // the heap pops the smallest bound first
    fn cmp(&self, o: &Self) -> Ordering {
        o.lower.total_cmp(&self.lower)
    }
}

impl Piece {
    /// The piece with its bound, the coefficients `h` within `err` each, over `uv`.
    fn new(h: [Bernstein2; 4], err: f64, depth: usize, uv: [f64; 4]) -> Result<Self> {
        let lower = hull_bound(&h, err)?;
        Ok(Self {
            h,
            err,
            lower,
            depth,
            uv,
        })
    }

    /// The box of its Euclidean control points about the point, each coordinate widened
    /// by the error a quotient of coefficients within `err` can carry: every point of the
    /// piece lies in it (the hull, with positive weights).
    pub fn widened_box(&self) -> Result<([f64; 3], [f64; 3])> {
        let (lo, hi, widen) = euclid_box(&self.h, self.err)?;
        Ok((lo.map(|l| l - widen), hi.map(|u| u + widen)))
    }

    /// Its centre's Euclidean point about the point, and the centre's parameters.
    pub(crate) fn centre(&self) -> ([f64; 3], [f64; 2]) {
        let [x, y, z, w] = &self.h;
        let wc = w.eval(0.5, 0.5);
        let [u0, u1, v0, v1] = self.uv;
        (
            [
                x.eval(0.5, 0.5) / wc,
                y.eval(0.5, 0.5) / wc,
                z.eval(0.5, 0.5) / wc,
            ],
            [0.5 * (u0 + u1), 0.5 * (v0 + v1)],
        )
    }

    /// The certified range of `x . u` over the piece, for a direction `u`: the least and
    /// largest of its Euclidean control points' (its hull), each moved out by the widening
    /// along `u` and the products' rounding.
    pub(crate) fn extent_along(&self, u: [f64; 3]) -> Result<(f64, f64)> {
        let (lo, hi, widen) = euclid_box(&self.h, self.err)?;
        let size = lo.iter().chain(&hi).fold(0.0_f64, |m, v| m.max(v.abs())) + widen;
        let norm1 = u[0].abs() + u[1].abs() + u[2].abs();
        let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
        for e in euclid_points(&self.h) {
            let d = e[0] * u[0] + e[1] * u[1] + e[2] * u[2];
            least = least.min(d);
            most = most.max(d);
        }
        let slack = widen * norm1 + gamma(3) * size * norm1;
        Ok((least - slack, most + slack))
    }

    /// Its four quarters: one de Casteljau level each way, which adds the rounding of a
    /// convex combination per level (`gamma` of twice the degree plus two) of the largest
    /// coefficient.
    pub fn quarters(&self) -> Result<[Self; 4]> {
        let largest = self
            .h
            .iter()
            .map(Bernstein2::max_abs_coefficient)
            .fold(0.0_f64, f64::max);
        let (du, dv) = self.h[3].degrees();
        let err = self.err + gamma(2 * (du + dv) + 4) * (largest + self.err);
        let split = |h: &Bernstein2| {
            let (l, r) = h.split_u(0.5);
            let (ll, lr) = l.split_v(0.5);
            let (rl, rr) = r.split_v(0.5);
            [ll, lr, rl, rr]
        };
        let [x0, x1, x2, x3] = split(&self.h[0]);
        let [y0, y1, y2, y3] = split(&self.h[1]);
        let [z0, z1, z2, z3] = split(&self.h[2]);
        let [w0, w1, w2, w3] = split(&self.h[3]);
        let [u0, u1, v0, v1] = self.uv;
        let (um, vm) = (0.5 * (u0 + u1), 0.5 * (v0 + v1));
        let depth = self.depth + 1;
        Ok([
            Self::new([x0, y0, z0, w0], err, depth, [u0, um, v0, vm])?,
            Self::new([x1, y1, z1, w1], err, depth, [u0, um, vm, v1])?,
            Self::new([x2, y2, z2, w2], err, depth, [um, u1, v0, vm])?,
            Self::new([x3, y3, z3, w3], err, depth, [um, u1, vm, v1])?,
        ])
    }
}

/// The certified lower bound of the distance from the origin (the point) to the patch whose
/// homogeneous coefficients `h` carry at most `err` each, from the hull of its Euclidean
/// control points, each widened by the error a quotient of coefficients within `err` can
/// carry: the larger of two bounds, each rounded down. The box's distance; and the hull's
/// support along `u`, the direction of the points' mean (for X in the hull, X . u is at
/// least the least P . u, and |X| >= X . u / |u|), which, unlike the box, tightens with the
/// square of the piece's size on a piece tilted to the axes.
fn hull_bound(h: &[Bernstein2; 4], err: f64) -> Result<f64> {
    let (lo, hi, widen) = euclid_box(h, err)?;
    let points = euclid_points(h);
    let size = lo.iter().chain(&hi).fold(0.0_f64, |m, v| m.max(v.abs()));
    let mut sum_points = [0.0_f64; 3];
    for e in &points {
        for (t, v) in sum_points.iter_mut().zip(e) {
            *t += v;
        }
    }
    let mut sum = 0.0_f64;
    for (l, u) in lo.into_iter().zip(hi) {
        let out = (l - widen).max(-(u + widen)).max(0.0);
        // (each difference rounded up by at most gamma_1 of its terms' size)
        let out = (out - gamma(1) * (l.abs().max(u.abs()) + widen)).max(0.0);
        sum += out * out;
    }
    let by_box = sum.sqrt() * (1.0 - gamma(5));
    // the support along u: each P . u rounded within gamma_3 |P| |u|, each P within widen
    // per coordinate of the true point (sqrt 3 widen in length, under 2 widen)
    let [sx, sy, sz] = sum_points;
    let len = (sx * sx + sy * sy + sz * sz).sqrt();
    let mut by_support = 0.0_f64;
    if len > 0.0 && len.is_finite() {
        let u = [sx / len, sy / len, sz / len];
        let u_len = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt() * (1.0 + gamma(6));
        let least = points
            .iter()
            .map(|e| e[0] * u[0] + e[1] * u[1] + e[2] * u[2])
            .fold(f64::INFINITY, f64::min);
        let slack = 2.0 * widen * u_len + gamma(3) * size * 3.0 * u_len;
        let lower = (least - slack) / u_len * (1.0 - gamma(2));
        if lower.is_finite() {
            by_support = lower.max(0.0);
        }
    }
    let bound = by_box.max(by_support);
    if !bound.is_finite() {
        return Err(SolidError::Unsupported {
            operation: OP,
            reason: "a patch's box is not finite",
        });
    }
    Ok(bound.max(0.0))
}

/// The Euclidean control points of the homogeneous coefficients `h`.
fn euclid_points(h: &[Bernstein2; 4]) -> Vec<[f64; 3]> {
    let [x, y, z, w] = h;
    x.coefficients()
        .iter()
        .zip(y.coefficients())
        .zip(z.coefficients())
        .zip(w.coefficients())
        .map(|(((&a, &b), &c), &wi)| [a / wi, b / wi, c / wi])
        .collect()
}

/// How far a computed quotient `v / w` of coefficients within `err` may be from the exact one, the
/// least weight `w_min` and the largest quotient `size`; `None` for weights not proved positive.
pub fn quotient_error(err: f64, w_min: f64, size: f64) -> Option<f64> {
    // |(v + dv) / (w + dw) - v / w| <= err (1 + |v / w|) / (w - err), and the quotient's
    // own rounding. The formula's own seven operations round as well, each by a share of a
    // term no larger than the whole: it is taken up by gamma_8.
    above(w_min - err, 0.0)
        .then(|| (err * (1.0 + size) / (w_min - err) + gamma(2) * size) * (1.0 + gamma(8)))
}

/// The box of the Euclidean control points of `h`, and how far each coordinate is to be
/// widened for coefficients within `err` (and the quotients' own rounding): `(lo, hi,
/// widen)`.
fn euclid_box(h: &[Bernstein2; 4], err: f64) -> Result<([f64; 3], [f64; 3], f64)> {
    let [x, y, z, w] = h;
    let (xs, ys, zs, ws) = (
        x.coefficients(),
        y.coefficients(),
        z.coefficients(),
        w.coefficients(),
    );
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut size = 0.0_f64;
    for (((&a, &b), &c), &wi) in xs.iter().zip(ys).zip(zs).zip(ws) {
        let e = [a / wi, b / wi, c / wi];
        for (k, v) in e.into_iter().enumerate() {
            size = size.max(v.abs());
            if let (Some(l), Some(u)) = (lo.get_mut(k), hi.get_mut(k)) {
                *l = l.min(v);
                *u = u.max(v);
            }
        }
    }
    let w_min = ws.iter().copied().fold(f64::INFINITY, f64::min);
    let widen = quotient_error(err, w_min, size).ok_or(SolidError::Unsupported {
        operation: OP,
        reason: "a patch's weights are not proved positive",
    })?;
    if !(widen.is_finite() && lo.iter().chain(&hi).all(|v| v.is_finite())) {
        return Err(SolidError::Unsupported {
            operation: OP,
            reason: "a patch's box is not finite",
        });
    }
    Ok((lo, hi, widen))
}

/// The far point of an analytic surface's definition its NURB's constants are computed about:
/// the placement origin of a plane, cone, sphere or torus, the axis point of a revolution, the
/// origin of an extrusion; `None` for a surface that evaluates on its net (a B-spline, a
/// patch, a blend's net).
fn analytic_origin(k: &Kernel, surf: &Surface) -> Result<Option<Point3>> {
    use crate::surface::implicit::AnalyticSupport as A;
    Ok(match surf.kind_with_nurb(k)? {
        SurfaceKind::Plane(p) => Some(p.position().origin()),
        SurfaceKind::Cone(c) => Some(c.canonical().origin.origin()),
        SurfaceKind::Sphere(_) | SurfaceKind::Torus(_) => match A::of(surf) {
            Some(A::Sphere { placement, .. } | A::Torus { placement, .. }) => {
                Some(placement.origin())
            }
            // (a sphere or torus without its analytic data: refused by the caller)
            _ => None,
        },
        SurfaceKind::SurfOfRevolution(r) => Some(r.position.origin()),
        SurfaceKind::SurfOfExtrusion(e) => Some(e.origin),
        _ => None,
    })
}

/// Whether [`surface_distance_lower_bound`] can bound the distance to `surf`: it has a NURBS
/// form, three-dimensional, every coefficient finite, every weight positive (the hull holds
/// with positive weights, and subdivision keeps them so). The one test the bound and the
/// callers that must refuse before a search ([`crate::offset::wall_room`]) share.
///
/// # Errors
///
/// Those of making the NURB.
pub fn measurable(k: &Kernel, surf: &Surface) -> Result<bool> {
    measurable_with_poll(k, surf, || Ok(()))
}

fn measurable_with_poll(k: &Kernel, surf: &Surface, poll: impl Fn() -> Result<()>) -> Result<bool> {
    let Some(form) = as_b_spline(k, surf)? else {
        return Ok(false);
    };
    let Some(nurb) = form.gw_nurb() else {
        return Ok(false);
    };
    for row in nurb.rows() {
        for (i, q) in row.iter().enumerate() {
            if i & BEZIER_POLL_MASK == 0 {
                poll()?;
            }
            let w = if q.w == NOW { 1.0 } else { q.w };
            let finite = q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && w.is_finite();
            if q.z == NOZ || !finite || !above(w, 0.0) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn validate_distance_request(p: Point3, want: f64) -> Result<()> {
    if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
        return Err(SolidError::invalid_input(OP, "point not finite"));
    }
    if !(want.is_finite() && want >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "the bound asked for is finite and not negative",
        ));
    }
    Ok(())
}

/// A certified lower bound in the parameters used by a surface-point solve.
/// Curve-bounded wrappers evaluate their basis at the same parameters. A STEP
/// wrapper does so only for kinds whose STEP evaluation is their native evaluation;
/// the other parameter maps are not inferred. An unsupported or unproved domain
/// returns `None`, which must not authorize dropping a candidate.
///
/// Planes use their full affine point set, so unbounded/extrapolated domains are
/// covered too. Every other supported case uses the existing finite-patch bound.
///
/// # Errors
///
/// An invalid query point or requested bound, cancellation, missing dependencies and
/// preparation failures during certification.
pub fn surface_solve_distance_lower_bound(
    k: &Kernel,
    surface: &Surface,
    domain: &Extent2d,
    point: Point3,
    want: f64,
) -> Result<Option<f64>> {
    validate_distance_request(point, want)?;
    let mut surface = surface;
    for _ in 0..crate::surface::surface::p2::MAX_GEOMETRY_NESTING {
        surface = match surface.kind() {
            SurfaceKind::CurveBounded(boundary) => boundary.basis(),
            SurfaceKind::Step(step) => {
                let Some(base) = step.surface() else {
                    return Ok(None);
                };
                if matches!(
                    base.geometry().kind(),
                    SurfaceKind::Cone(_)
                        | SurfaceKind::Sphere(_)
                        | SurfaceKind::Torus(_)
                        | SurfaceKind::SurfOfRevolution(_)
                        | SurfaceKind::SurfOfExtrusion(_)
                ) {
                    return Ok(None);
                }
                base
            }
            SurfaceKind::Plane(plane) => return Ok(plane_distance_lower_bound(plane, point)),
            _ => {
                return crate::error::native_failure(surface_distance_lower_bound(
                    k,
                    surface,
                    Some(domain),
                    point,
                    want,
                ))
            }
        };
    }
    Ok(None)
}

/// The distance to the whole affine plane is a lower bound for any of its domains.
/// For its axes x,y and origin o the exact bound is |(p-o).(x cross y)|/|x cross y|.
/// With `S` bounding the largest component of `p-o`, the six triple products of the
/// difference, cross and dot round by at most `gamma_10 * 6 S X Y` in total.
/// The denominator is bounded above by its rounded length plus cross-product error.
/// `None` when the axes are not proved independent or the bound is not finite.
#[must_use]
pub fn plane_distance_lower_bound(plane: &crate::surface::plane::Plane, p: Point3) -> Option<f64> {
    let at = plane.position();
    let (o, x, y) = (at.origin(), at.x_axis(), at.y_axis());
    let (xs, ys) = (x.max_dimension(), y.max_dimension());
    let offset = p - o;
    // Each stored coordinate difference rounds once. Widen its magnitude to bound
    // the exact displacement, even when both world coordinates are large.
    let size = round_up(offset.max_dimension());
    let n = x.cross(y);
    let n_err = gamma(2) * 2.0 * xs * ys * 3.0_f64.sqrt();
    let n_lo = n.length() * (1.0 - gamma(4)) - n_err;
    if n_lo.is_nan() || n_lo <= 0.0 {
        return None;
    }
    let n_hi = round_up(n.length() * (1.0 + gamma(4)) + n_err);
    let dot = offset.dot(n).abs();
    let err = gamma(10) * 6.0 * size * xs * ys;
    let lo = round_down(round_down(dot - err) / n_hi * (1.0 - gamma(1)));
    lo.is_finite().then_some(lo.max(0.0))
}

/// A certified lower bound on positive depth along the plane's normal, or against it
/// when `reverse` is set. Zero when no positive depth on that side is proved.
/// The cross and dot products are enclosed component by component. Exact zero
/// components of the normal contribute zero even for a distant tangent origin.
/// The upper norm bound scales before squaring to enclose subnormal products.
/// `None` when the axes are not proved independent or the bound is not finite.
#[must_use]
pub fn plane_side_distance_lower_bound(
    plane: &crate::surface::plane::Plane,
    p: Point3,
    reverse: bool,
) -> Option<f64> {
    let at = plane.position();
    let [x0, x1, x2] = at.x_axis().to_array().map(Ivl::from);
    let [y0, y1, y2] = at.y_axis().to_array().map(Ivl::from);
    let normal = [
        x1.mul_ulp(y2).sub_ulp(x2.mul_ulp(y1)),
        x2.mul_ulp(y0).sub_ulp(x0.mul_ulp(y2)),
        x0.mul_ulp(y1).sub_ulp(x1.mul_ulp(y0)),
    ];
    if !normal.iter().all(|n| n.is_finite()) || normal.iter().all(|n| n.mig() == 0.0) {
        return None;
    }
    let n_hi = norm3_upper(normal.map(Ivl::mag));
    let dot = p
        .to_array()
        .into_iter()
        .zip(at.origin().to_array())
        .zip(normal)
        .fold(Ivl::from(0.0), |sum, ((p, o), n)| {
            sum.add_ulp(Ivl::from(p).sub_ulp(Ivl::from(o)).mul_ulp(n))
        });
    if !dot.is_finite() {
        return None;
    }
    let projection = if reverse { -dot.hi } else { dot.lo };
    let lo = Ivl::from(projection.max(0.0)).div_ulp(Ivl::from(n_hi)).lo;
    lo.is_finite().then_some(lo.max(0.0))
}

/// A certified lower bound of the distance from `p` to the whole sphere of `radius` about
/// `centre`, so to any face on it: the exact distance is `||p - c| - r|`. The difference's
/// coordinates round once each, the sum of their squares three more times and the square root
/// once: the computed length is within `gamma_4` of exact, relative (Higham §3.1, as the plane's
/// bound counts its products), and the difference with the radius rounds once more; all of it
/// is taken off within `gamma_8 (|p - c| + r)`, and the result rounded down. `None` for a
/// radius not finite and positive, or a bound not finite. (solidcraft#27213: the bound of a
/// sphere's NURBS patches closes in on it only to about a thousandth of its radius at
/// [`MAX_PATCHES`], so a ball of radius 1000 could not prove the centre 999.0001 from it.)
#[must_use]
pub fn sphere_distance_lower_bound(centre: Point3, radius: f64, p: Point3) -> Option<f64> {
    if !(radius.is_finite() && radius > 0.0) {
        return None;
    }
    let len = (p - centre).length();
    let err = gamma(8) * (len + radius);
    let lo = round_down(round_down((len - radius).abs() - err) * (1.0 - gamma(1)));
    lo.is_finite().then_some(lo.max(0.0))
}

/// A certified lower bound of the distance from `p` to `surf` over `uv_box` (its NURB
/// parameters; `None`, or an empty box, for the whole surface): no point of it is nearer to
/// `p`. The NURBS form's Bézier patches over the box are subdivided, nearest bound first,
/// until the nearest is at least `want` (then so is the bound returned), the nearest piece's
/// centre is nearer than `want`, or [`MAX_PATCHES`] pieces have been made; the bound returned
/// is the least over the pieces left, so it is certified whatever stopped the subdivision.
///
/// What the bound carries:
/// - a surface that evaluates on a definition its net is within a certified bound of (a
///   procedural blend, `sm_DefinitionBound`): that bound subtracted, clamped at 0;
/// - the Bézier extraction's knot insertions, when the net has interior knots below full
///   multiplicity: each insertion's `alpha = (u_b - u_a) / (u_k - u_a)` within `gamma_3`,
///   `1 - alpha` one more rounding and `alpha P + (1 - alpha) Q` three, at most `8 u M` with
///   `|P|, |Q| <= M`; a coefficient passes through at most `p - 1` insertions at each end of
///   its span in u and `q - 1` in v: `gamma_{16 (p + q)}` of the net's largest homogeneous
///   coefficient (`decompose_to_bez`, The NURBS Book A5.6);
/// - an analytic surface's form against its definition (the face evaluates on the analytic
///   surface): its constants are the definition's data through at most eight roundings per
///   coordinate (the circle weights' `cos`/`sin` an ulp each, two roundings, as
///   [`crate::geom::certified`] counts them; the products and sums with the frame), on sizes
///   at most the net's plus the distance of the definition's origin, and a generator's own
///   circle within twice the net's size: `gamma_32 (2 M + |O|)`;
/// - the translation to `p`, the restriction to the box (four de Casteljau levels, measured on
///   the coefficients before it) and each subdivision ([`Piece`]).
///
/// # Errors
///
/// `InvalidInput` for a point or `want` not finite, `want` negative, or a UV box not inside
/// the patches' knot range (to its rounding); [`QueryFailure::NoPatchInBox`] for a box inside
/// that rounding but past every patch; `Unsupported` for a surface without a NURBS
/// form, a 2D form, or weights not proved positive; those of making the form and of its
/// Bézier decomposition.
pub fn surface_distance_lower_bound(
    k: &Kernel,
    surf: &Surface,
    uv_box: Option<&Extent2d>,
    p: Point3,
    want: f64,
) -> Result<f64> {
    validate_distance_request(p, want)?;
    BezierPatches::of(k, surf)?.distance_lower_bound(uv_box, p, want)
}

/// A certified lower bound of the distance from `p` to a clamped 3D B-spline curve.
/// The curve is represented as a tensor-product patch constant in its second
/// parameter: duplicating each homogeneous coefficient preserves the point
/// set exactly, including rational weights. This reuses the surface bound's
/// extraction, subdivision and rounding allowances. The same patch budget
/// applies; subdivision in the redundant direction can limit its tightness.
///
/// # Errors
/// Invalid spline dimensions or knot data, unsupported non-clamped curves,
/// and the errors of [`surface_distance_lower_bound`].
pub fn bspline_curve_distance_lower_bound(
    k: &Kernel,
    curve: &crate::nurbs::crv_basic::Curve,
    p: Point3,
    want: f64,
) -> Result<f64> {
    const OP: &str = "query::distance_bound::bspline_curve_distance_lower_bound";
    let degree = curve.degree();
    let points = curve.cpts();
    let knots = curve.knots();
    if degree == 0
        || points.len() <= degree
        || points
            .len()
            .checked_add(degree)
            .and_then(|n| n.checked_add(1))
            != Some(knots.len())
        || knots.iter().any(|x| !x.is_finite())
        || knots.windows(2).any(|pair| matches!(pair, [a, b] if a > b))
    {
        return Err(SolidError::invalid_input(OP, "invalid spline data"));
    }
    let (&lo, &hi) = knots
        .first()
        .zip(knots.last())
        .ok_or_else(|| SolidError::invalid_input(OP, "empty knot vector"))?;
    if lo >= hi
        || !knots.iter().take(degree + 1).all(|x| *x == lo)
        || !knots.iter().rev().take(degree + 1).all(|x| *x == hi)
    {
        return Err(SolidError::Unsupported {
            operation: OP,
            reason: "a curve without a clamped knot domain",
        });
    }
    let net = points.iter().map(|point| vec![*point, *point]).collect();
    let surface = crate::nurbs::srf_basic::Surface::new(
        net,
        degree,
        1,
        knots.to_vec(),
        vec![0.0, 0.0, 1.0, 1.0],
    )?;
    // Preserve the curve's knots, rather than applying a surface constructor's
    // knot fixup to the lifted representation.
    let surface = Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(
        surface, true,
    ));
    surface_distance_lower_bound(k, &surface, None, p, want)
}

/// The pieces of `surf` over `uv_box` (as [`surface_distance_lower_bound`] takes it) about
/// `p`: its NURBS form's Bézier patches restricted to the box, translated by `-p`, each
/// with its coefficients' error (the form's against its definition, the extraction's and
/// the translation's, module docs); and the slack every distance from them is to lose (a
/// net's certified bound from its definition, 0 for a surface that evaluates on its net).
/// The one construction of the face pieces that [`surface_distance_lower_bound`] and the
/// contact test between bodies ([`crate::query::contact`]) bound distances with.
///
/// # Errors
///
/// As [`surface_distance_lower_bound`]'s, but for `want`.
pub fn pieces_about(
    k: &Kernel,
    surf: &Surface,
    uv_box: Option<&Extent2d>,
    p: Point3,
) -> Result<(Vec<Piece>, f64)> {
    if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
        return Err(SolidError::invalid_input(OP, "point not finite"));
    }
    BezierPatches::of(k, surf)?.pieces_about(uv_box, p)
}

/// A surface's NURBS form decomposed into its Bézier patches once, with what every piece made
/// from them carries (the form's error and the slack of the net from its definition), for a
/// caller that takes the pieces of many boxes of one surface ([`BezierPatches::pieces_about`]
/// gives each box's pieces exactly as [`pieces_about`] does, without decomposing the whole
/// surface again for each).
#[derive(Debug, Clone)]
pub struct BezierPatches {
    /// The Bézier decomposition of the form, as [`decompose_to_bez`] gives it.
    patches: Vec<Vec<crate::nurbs::srf_basic::Surface>>,
    /// The error of the form's coefficients against its definition (module docs).
    form_err: f64,
    /// The slack every distance from the pieces is to lose.
    slack: f64,
    /// The patches' knot range: `[ulo, uhi, vlo, vhi]`.
    range: [f64; 4],
}

impl BezierPatches {
    /// The Bézier patches of `surf`'s NURBS form.
    ///
    /// # Errors
    ///
    /// `Unsupported` for a surface without a NURBS form, or one without a finite 3D NURBS form
    /// of positive weights, or an analytic surface without its analytic data; those of making
    /// the form and of its Bézier decomposition.
    pub fn of(k: &Kernel, surf: &Surface) -> Result<Self> {
        Self::of_with_poll(k, surf, || Ok(()))
    }

    pub(crate) fn of_with_poll(
        k: &Kernel,
        surf: &Surface,
        poll: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        if !measurable_with_poll(k, surf, &poll)? {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "a surface without a finite 3D NURBS form of positive weights",
            });
        }
        let unsupported = SolidError::Unsupported {
            operation: OP,
            reason: "a surface without a NURBS form",
        };
        let form = as_b_spline(k, surf)?.ok_or_else(|| unsupported.clone())?;
        let nurb = form.gw_nurb().ok_or(unsupported)?;
        let slack = definition_bound(surf);
        // the net's largest homogeneous coefficient, for the extraction's and the form's rounding
        let mut net_size = 0.0_f64;
        for row in nurb.rows() {
            for (i, q) in row.iter().enumerate() {
                if i & BEZIER_POLL_MASK == 0 {
                    poll()?;
                }
                let w = if q.w == NOW { 1.0 } else { q.w };
                net_size = net_size
                    .max(q.x.abs())
                    .max(q.y.abs())
                    .max(q.z.abs())
                    .max(w.abs());
            }
        }
        let (np, nq) = (nurb.p(), nurb.q());
        // an interior knot below full multiplicity is where the extraction inserts
        let inserts = |knots: &[f64], degree: usize| -> Result<bool> {
            let (Some(&first), Some(&last)) = (knots.first(), knots.last()) else {
                return Ok(false);
            };
            let mut i = 0;
            while let Some(&u) = knots.get(i) {
                poll()?;
                let mut m = 1;
                while knots.get(i + m) == Some(&u) {
                    m += 1;
                    if m & BEZIER_POLL_MASK == 0 {
                        poll()?;
                    }
                }
                if u > first && u < last && m < degree {
                    return Ok(true);
                }
                i += m;
            }
            Ok(false)
        };
        let mut form_err = 0.0;
        if inserts(nurb.u_knots(), np)? || inserts(nurb.v_knots(), nq)? {
            form_err += gamma(16 * (np + nq)) * net_size;
        }
        let kind = surf.kind_with_nurb(k)?;
        let analytic_kind = matches!(
            kind,
            SurfaceKind::Plane(_)
                | SurfaceKind::Cone(_)
                | SurfaceKind::Sphere(_)
                | SurfaceKind::Torus(_)
                | SurfaceKind::SurfOfRevolution(_)
                | SurfaceKind::SurfOfExtrusion(_)
        );
        let origin = analytic_origin(k, surf)?;
        if analytic_kind && origin.is_none() {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "an analytic surface without its analytic data",
            });
        }
        if let Some(o) = origin {
            let far = o.x.abs().max(o.y.abs()).max(o.z.abs());
            form_err += gamma(32) * (2.0 * net_size + far);
        }
        let patches = decompose_to_bez_with_poll(nurb, &poll)?;
        // the patches' knot range
        let (mut ulo, mut uhi, mut vlo, mut vhi) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for patch in patches.iter().flatten() {
            poll()?;
            let (uk, vk) = (patch.u_knots(), patch.v_knots());
            for &u in uk {
                ulo = ulo.min(u);
                uhi = uhi.max(u);
            }
            for &v in vk {
                vlo = vlo.min(v);
                vhi = vhi.max(v);
            }
        }
        Ok(Self {
            patches,
            form_err,
            slack,
            range: [ulo, uhi, vlo, vhi],
        })
    }

    /// [`surface_distance_lower_bound`] on these patches: the same bound, for a caller that
    /// bounds the distance from many points to one surface without decomposing it for each.
    ///
    /// # Errors
    ///
    /// As [`surface_distance_lower_bound`]'s, but for making the patches.
    pub fn distance_lower_bound(
        &self,
        uv_box: Option<&Extent2d>,
        p: Point3,
        want: f64,
    ) -> Result<f64> {
        validate_distance_request(p, want)?;
        let (pieces, slack) = self.pieces_about(uv_box, p)?;
        let want_net = want + slack;
        let mut made = pieces.len();
        let mut heap: BinaryHeap<Piece> = pieces.into_iter().collect();
        let off = |lower: f64| (lower - slack).max(0.0);
        loop {
            // (empty only at the start, for a box within the range's rounding but past every
            // patch, or a decomposition with no patch: each piece popped later is bounded or
            // replaced by its quarters)
            let nearest = heap
                .pop()
                .ok_or_else(|| SolidError::query(OP, QueryFailure::NoPatchInBox))?;
            if nearest.lower >= want_net || made >= MAX_PATCHES {
                return Ok(off(nearest.lower));
            }
            // the piece's centre is a point of the net over the box: nearer than the target,
            // no bound reaches it
            let (centre, _) = nearest.centre();
            if (centre[0] * centre[0] + centre[1] * centre[1] + centre[2] * centre[2]).sqrt()
                < want_net
            {
                return Ok(off(nearest.lower));
            }
            for q in nearest.quarters()? {
                heap.push(q);
            }
            made += 4;
        }
    }

    /// The pieces of the surface over `uv_box` about `p`, and the slack, exactly as
    /// [`pieces_about`] gives them.
    ///
    /// # Errors
    ///
    /// As [`pieces_about`]'s for the box and the point.
    pub fn pieces_about(&self, uv_box: Option<&Extent2d>, p: Point3) -> Result<(Vec<Piece>, f64)> {
        self.pieces_about_with_poll(uv_box, p, || Ok(()))
    }

    /// Also poll the caller's work limit before reading each patch.
    pub(crate) fn pieces_about_with_poll(
        &self,
        uv_box: Option<&Extent2d>,
        p: Point3,
        mut poll: impl FnMut() -> Result<()>,
    ) -> Result<(Vec<Piece>, f64)> {
        if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
            return Err(SolidError::invalid_input(OP, "point not finite"));
        }
        let Self {
            patches,
            slack,
            range: [ulo, uhi, vlo, vhi],
            ..
        } = self;
        let (slack, ulo, uhi, vlo, vhi) = (*slack, *ulo, *uhi, *vlo, *vhi);
        let dom = uv_box.filter(|d| {
            let (lo, hi) = (d.min(), d.max());
            lo.x < hi.x && lo.y < hi.y
        });
        if let Some(d) = dom {
            let (lo, hi) = (d.min(), d.max());
            // the box's ends within the rounding of the knots they were made from
            let du = 8.0 * f64::EPSILON * (ulo.abs() + uhi.abs());
            let dv = 8.0 * f64::EPSILON * (vlo.abs() + vhi.abs());
            if !(lo.x >= ulo - du && hi.x <= uhi + du && lo.y >= vlo - dv && hi.y <= vhi + dv) {
                return Err(SolidError::invalid_input(
                    OP,
                    "a UV box outside its surface's patches",
                ));
            }
        }
        // (the room is only asked for once: a failed reservation leaves the pushes to grow it)
        let mut pieces = Vec::new();
        let _ = pieces.try_reserve_exact(patches.iter().map(Vec::len).sum());
        for patch in patches.iter().flatten() {
            poll()?;
            let [u0, u1, v0, v1] = knots_of(patch)?;
            // the part of the patch inside the UV box, in the patch's [0, 1]^2
            let mut part = WHOLE;
            if let Some(d) = dom {
                let (dlo, dhi) = (d.min(), d.max());
                if dhi.x <= u0 || dlo.x >= u1 || dhi.y <= v0 || dlo.y >= v1 {
                    continue;
                }
                let a0 = ((dlo.x - u0) / (u1 - u0)).max(0.0);
                let a1 = ((dhi.x - u0) / (u1 - u0)).min(1.0);
                let b0 = ((dlo.y - v0) / (v1 - v0)).max(0.0);
                let b1 = ((dhi.y - v0) / (v1 - v0)).min(1.0);
                // each end and the restriction's own split parameters ((u1 - u0) / (1 - u0))
                // round within 3 u of the unit interval: 8 EPSILON (16 u) each way covers them
                part = [
                    (a0 - 8.0 * f64::EPSILON).max(0.0),
                    (a1 + 8.0 * f64::EPSILON).min(1.0),
                    (b0 - 8.0 * f64::EPSILON).max(0.0),
                    (b1 + 8.0 * f64::EPSILON).min(1.0),
                ];
            }
            pieces.push(self.piece(patch, [u0, u1, v0, v1], part, p)?);
        }
        Ok((pieces, slack))
    }

    /// Every patch's rectangle in the surface's parameters, in the order of the patches, as the
    /// piece of the whole patch carries it ([`Self::piece_about`], and [`Self::pieces_about`]
    /// without a box): the patches' knot lines, without translating a patch.
    ///
    /// # Errors
    ///
    /// A defect for a patch without its knots.
    pub(crate) fn rectangles(&self) -> Result<Vec<[f64; 4]>> {
        self.patches
            .iter()
            .flatten()
            .map(|patch| Ok(rectangle(knots_of(patch)?, WHOLE)))
            .collect()
    }

    /// The piece of the whole patch `index` (in the order of [`Self::rectangles`]) about `p`,
    /// exactly as [`Self::pieces_about`] without a box gives it: for a caller that reads a few
    /// patches of a surface of many.
    ///
    /// # Errors
    ///
    /// As [`Self::pieces_about`]'s for the point and the patch; a defect for an index past the
    /// patches (the callers take it from [`Self::rectangles`]).
    pub(crate) fn piece_about(&self, index: usize, p: Point3) -> Result<Piece> {
        if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
            return Err(SolidError::invalid_input(OP, "point not finite"));
        }
        let patch = self
            .patches
            .iter()
            .flatten()
            .nth(index)
            .ok_or_else(|| {
                SolidError::query(OP, QueryFailure::Defect { why: "a patch index past the patches, though the index is a rectangle's of the same patches" })
            })?;
        self.piece(patch, knots_of(patch)?, WHOLE, p)
    }

    /// The slack every distance from the pieces is to lose (as [`Self::pieces_about`] returns
    /// it).
    #[must_use]
    pub(crate) fn slack(&self) -> f64 {
        self.slack
    }

    /// `patch`'s piece about `p`, restricted to `part` of its `[0, 1]^2` (`[a0, a1, b0, b1]`;
    /// [`WHOLE`] for all of it); `knots` its knot ranges ([`knots_of`]).
    fn piece(
        &self,
        patch: &crate::nurbs::srf_basic::Surface,
        knots: [f64; 4],
        part: [f64; 4],
        p: Point3,
    ) -> Result<Piece> {
        let [a0, a1, b0, b1] = part;
        let (pu, pv) = patch.degrees();
        let mut c = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        let count = patch.rows().map(<[_]>::len).sum();
        for v in &mut c {
            let _ = v.try_reserve_exact(count);
        }
        let mut err = 0.0_f64;
        let p_size = p.x.abs().max(p.y.abs()).max(p.z.abs());
        for prow in patch.rows() {
            for q in prow {
                if q.z == NOZ {
                    return Err(SolidError::Unsupported {
                        operation: OP,
                        reason: "a 2D form",
                    });
                }
                let w = if q.w == NOW { 1.0 } else { q.w };
                // H - p W, each rounded within gamma_2 of its terms
                let t = [q.x - p.x * w, q.y - p.y * w, q.z - p.z * w];
                for (h, o) in [q.x, q.y, q.z].into_iter().zip([p.x, p.y, p.z]) {
                    err = err.max(gamma(2) * (h.abs() + (o * w).abs()));
                }
                for (dst, v) in c.iter_mut().zip([t[0], t[1], t[2], w]) {
                    dst.push(v);
                }
            }
        }
        // the form's error in H and in W, carried through the translation
        err += self.form_err * (1.0 + p_size) * (1.0 + gamma(2));
        let [cx, cy, cz, cw] = c;
        let h = [
            Bernstein2::new(pu, pv, cx)?,
            Bernstein2::new(pu, pv, cy)?,
            Bernstein2::new(pu, pv, cz)?,
            Bernstein2::new(pu, pv, cw)?,
        ];
        let h = if part == WHOLE {
            h
        } else {
            // four de Casteljau levels at most, on the coefficients before them
            let largest = h
                .iter()
                .map(Bernstein2::max_abs_coefficient)
                .fold(0.0_f64, f64::max);
            err += gamma(4 * (2 * (pu + pv) + 4)) * (largest + err);
            h.map(|x| x.restrict(a0, a1, b0, b1))
        };
        Piece::new(h, err, 0, rectangle(knots, part))
    }
}

/// The whole of a patch's `[0, 1]^2`, as `[a0, a1, b0, b1]`.
const WHOLE: [f64; 4] = [0.0, 1.0, 0.0, 1.0];

/// `patch`'s knot range, `[u0, u1, v0, v1]`.
fn knots_of(patch: &crate::nurbs::srf_basic::Surface) -> Result<[f64; 4]> {
    let (uk, vk) = (patch.u_knots(), patch.v_knots());
    let (Some(&u0), Some(&u1), Some(&v0), Some(&v1)) =
        (uk.first(), uk.last(), vk.first(), vk.last())
    else {
        return Err(SolidError::query(OP, QueryFailure::Defect { why: "a patch of the surface's Bézier decomposition has no knots, though the decomposition gives each patch the knots of its span" }));
    };
    Ok([u0, u1, v0, v1])
}

/// The rectangle in the surface's parameters of `part` (`[a0, a1, b0, b1]` of `[0, 1]^2`) of the
/// patch over `knots` (`[u0, u1, v0, v1]`).
fn rectangle([u0, u1, v0, v1]: [f64; 4], [a0, a1, b0, b1]: [f64; 4]) -> [f64; 4] {
    [
        u0 + a0 * (u1 - u0),
        u0 + a1 * (u1 - u0),
        v0 + b0 * (v1 - v0),
        v0 + b1 * (v1 - v0),
    ]
}

#[cfg(test)]
#[path = "distance_bound_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
