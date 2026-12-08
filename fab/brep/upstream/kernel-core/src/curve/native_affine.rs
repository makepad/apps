//! Native affine definition enclosures shared by certified projected queries.
//!
//! Upstream: the stored Line parameter map; interval certificates are solidcore's.
//! Deviations: no query solver, tolerance, or cache continuity is used. Exact
//! product sums are error-free expansions ([`crate::geom::expansion`]): a product out of
//! their range is not shown zero. No input-driven recursion.

use crate::blend::fillet_section::interval::Ivl;
use crate::curve::curve::{Curve, CurveKind};
use crate::geom::expansion;
use crate::geom::extent1d::Extent1d;
use crate::geom::tol::is_zero;
use crate::math::Vec3;

/// Enclosed endpoints and the native parameter interval of an affine definition.
#[derive(Clone)]
pub(crate) struct LineDefinition {
    start: [Ivl; 3],
    end: [Ivl; 3],
    interval: Extent1d,
}
impl LineDefinition {
    /// Enclose a point and derivative in the native parameter map.
    pub(crate) fn jet_over(&self, t: Ivl) -> ([Ivl; 3], [Ivl; 3]) {
        if self.interval.min() == self.interval.max() {
            return (self.start, [Ivl::from(0.0); 3]);
        }
        let span = Ivl::from(self.interval.max()) - Ivl::from(self.interval.min());
        let fraction = (t - Ivl::from(self.interval.min())) / span;
        let derivative = iv_sub(self.end, self.start).map(|x| x / span);
        (iv_lerp(self.start, self.end, fraction), derivative)
    }
    fn point(&self, t: f64) -> [Ivl; 3] {
        self.jet_over(Ivl::from(t)).0
    }
}
/// Enclose an actual analytic Line using its stored factors and native map.
pub(crate) fn of_line(curve: &Curve, interval: Extent1d) -> Option<LineDefinition> {
    let CurveKind::Line(line) = curve.kind() else {
        return None;
    };
    let point = iv_point(line.line_point());
    let vector = iv_point(line.line_vector());
    let natural = line.natural_interval();
    let analytic = line.step_interval();
    let bounded_map = line.is_bounded() && !is_zero(natural.length());
    let endpoint = |t: f64| {
        let mut step = Ivl::from(t);
        if bounded_map {
            let fraction = if line.inside_out() {
                (step - Ivl::from(natural.max()))
                    / (Ivl::from(natural.min()) - Ivl::from(natural.max()))
            } else {
                (step - Ivl::from(natural.min()))
                    / (Ivl::from(natural.max()) - Ivl::from(natural.min()))
            };
            step = Ivl::from(analytic.min())
                + fraction * (Ivl::from(analytic.max()) - Ivl::from(analytic.min()));
        } else if !line.is_bounded() && line.inside_out() {
            step = Ivl::from(0.0) - step;
        }
        let [x, y, z] = point;
        let [dx, dy, dz] = vector;
        let scale = step * Ivl::from(line.line_scale());
        [x + scale * dx, y + scale * dy, z + scale * dz]
    };
    Some(LineDefinition {
        start: endpoint(interval.min()),
        end: endpoint(interval.max()),
        interval,
    })
}
/// Enclose an equal-weight native degree-one span without a rounded fit.
fn affine_definition(curve: &Curve, interval: Extent1d) -> Option<LineDefinition> {
    if matches!(curve.kind(), CurveKind::Line(_)) {
        return of_line(curve, interval);
    }
    let CurveKind::BSpline(spline) = curve.kind() else {
        return None;
    };
    let nurb = spline.gw_nurb()?;
    if nurb.degree() != 1 {
        return None;
    }
    // A right-sided lookup at the lower boundary avoids rounding a tiny span's
    // midpoint onto a knot. A leaf crossing a knot is not certified affine here.
    let index = nurb
        .knots()
        .partition_point(|t| *t <= interval.min())
        .saturating_sub(1);
    let (&lo, &hi) = nurb.knots().get(index).zip(nurb.knots().get(index + 1))?;
    if hi <= lo || interval.min() < lo || interval.max() > hi || index == 0 {
        return None;
    }
    let (a, b) = nurb.cpts().get(index - 1).zip(nurb.cpts().get(index))?;
    let nonrational = a.w == crate::nurbs::math::NOW && b.w == crate::nurbs::math::NOW;
    if !(nonrational || a.w == b.w && a.w > 0.0 && a.w.is_finite()) {
        return None;
    }
    let coords = |p: &crate::nurbs::math::CPoint| {
        let z = if p.z == crate::nurbs::math::NOZ {
            0.0
        } else {
            p.z
        };
        [p.x, p.y, z]
    };
    let ac = coords(a);
    let bc = coords(b);
    let w = Ivl::from(if nonrational { 1.0 } else { a.w });
    Some(LineDefinition {
        start: ac.map(|x| Ivl::from(x) / w),
        end: bc.map(|x| Ivl::from(x) / w),
        interval: Extent1d::from_min_max(lo, hi),
    })
}

/// Enclose the actual native Line or degree-one spline point projected metric.
pub(crate) fn affine_projected_point_enclosure(
    curve: &Curve,
    t: f64,
    point: Vec3,
    normal: Vec3,
) -> Option<Ivl> {
    let natural = curve.natural_interval();
    if !t.is_finite() || t < natural.min() || t > natural.max() {
        return None;
    }
    let position = match curve.kind() {
        CurveKind::Line(_) => affine_definition(curve, Extent1d::from_min_max(t, t))?.start,
        CurveKind::BSpline(spline) => {
            let nurb = spline.gw_nurb()?;
            if nurb.degree() != 1 {
                return None;
            }
            let control = if t == natural.min() {
                nurb.cpts().first()
            } else if t == natural.max() {
                nurb.cpts().last()
            } else {
                let index = nurb
                    .knots()
                    .partition_point(|knot| *knot <= t)
                    .checked_sub(1)?;
                if nurb.knots().get(index) == Some(&t) {
                    index
                        .checked_sub(1)
                        .and_then(|index| nurb.cpts().get(index))
                } else {
                    None
                }
            };
            if let Some(control) = control {
                let weight = if control.w == crate::nurbs::math::NOW {
                    1.0
                } else {
                    control.w
                };
                if !weight.is_finite() || weight <= 0.0 {
                    return None;
                }
                [
                    control.x,
                    control.y,
                    if control.z == crate::nurbs::math::NOZ {
                        0.0
                    } else {
                        control.z
                    },
                ]
                .map(|x| Ivl::from(x) / Ivl::from(weight))
            } else {
                affine_definition(curve, Extent1d::from_min_max(t, t))?.point(t)
            }
        }
        _ => return None,
    };
    let bound = iv_length(iv_cross(
        iv_cross(iv_point(normal), iv_sub(position, iv_point(point))),
        iv_point(normal),
    ));
    (bound.lo.is_finite() && bound.hi.is_finite()).then_some(bound)
}

fn iv_point(p: Vec3) -> [Ivl; 3] {
    [p.x, p.y, p.z].map(Ivl::from)
}

fn iv_sub(a: [Ivl; 3], b: [Ivl; 3]) -> [Ivl; 3] {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ax - bx, ay - by, az - bz]
}

fn iv_cross(a: [Ivl; 3], b: [Ivl; 3]) -> [Ivl; 3] {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn iv_length(a: [Ivl; 3]) -> Ivl {
    a.into_iter()
        .fold(Ivl::from(0.0), |s, v| {
            s + Ivl::checked(v.mig() * v.mig(), v.mag() * v.mag())
        })
        .sqrt()
}

fn iv_lerp(a: [Ivl; 3], b: [Ivl; 3], t: Ivl) -> [Ivl; 3] {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ax + (bx - ax) * t, ay + (by - ay) * t, az + (bz - az) * t]
}

/// Whether `sum ±a b` over the four `(a, b, negative)` terms is exactly zero, each
/// product negated when its flag is set. The sum is an error-free expansion
/// ([`expansion`]); a product out of its exact range (a subnormal or non-finite factor,
/// one that overflows or could underflow) is not shown zero: false.
pub(crate) fn exact_four_products_zero(terms: [(f64, f64, bool); 4]) -> bool {
    let sum = terms
        .into_iter()
        .try_fold(Vec::new(), |sum, (a, b, negative)| {
            let p = expansion::product(a, b)?;
            Some(if negative {
                expansion::sub(&sum, &p)
            } else {
                expansion::add(&sum, &p)
            })
        });
    sum.is_some_and(|sum| expansion::is_zero(&sum))
}

#[cfg(test)]
#[path = "native_affine_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
