//! Record curves as sweep curves ([`Curve::from_record`]): each kind of the record's curves over
//! an interval of its parameter as the sweep curves that are it, exactly. The geometry is the
//! kernel's: a line's ends and a polyline's corners are its points
//! (`solidcore::curve::from_parameters`), a circle's arc its definition
//! (`solidcore::curve::arc_of`), a spline's or an ellipse's net its B-spline cut to the interval
//! (`BSplineCurve::trim`). Ops checks, sequences and converts.

use solidcore::curve::arc_of::arc_of_circle;
use solidcore::curve::curve::{Curve as KCurve, CurveKind};
use solidcore::curve::from_parameters::{from_parameters, EdgeCurve};
use solidcore::eval::Curve as Eval;
use solidcore::geom::vector3d::Point3;
use solidcore::kernel::Kernel;
use solidcore::nurbs::b_spline_curve::BSplineCurve;
use solidcore::nurbs::b_spline_curve_n_lib::TrimMode;
use solidcore::SolidError;
use solidcore_record::brep;

use super::{argument_or_status, Curve, Out};
use crate::session::run;
use crate::{Error, Result};

fn coords(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

/// The kernel's curve of `record` over `interval`; a refusal of its numbers is
/// [`Error::Argument`].
fn made(k: &Kernel, record: &Eval, interval: [f64; 2]) -> solidcore::Result<Out<EdgeCurve>> {
    match from_parameters(k, record, interval) {
        Ok(made) => Ok(Ok(made)),
        Err(SolidError::InvalidInput { .. }) => Ok(Err(Error::Argument)),
        Err(e) => Err(e),
    }
}

/// The point of `curve` at `t`.
fn point(k: &Kernel, curve: &KCurve, t: f64) -> solidcore::Result<[f64; 3]> {
    curve.evaluate_point(k, t).map(coords)
}

/// `b` cut to `interval` (its own parameter) as a [`Curve::Nurbs`]: its degree, its Euclidean
/// control points with their weights (1 for a polynomial curve) and its whole knot vector.
fn nurbs(k: &Kernel, b: &BSplineCurve, made: &EdgeCurve) -> solidcore::Result<Out<Curve>> {
    let mut b = b.clone();
    let mut interval = made.interval;
    if let Err(e) = b.trim(k, &mut interval, TrimMode::Silent) {
        return Ok(Err(argument_or_status(e)));
    }
    let net = b.canonical()?;
    let points: Vec<[f64; 4]> = if net.weights.is_empty() {
        net.control_points
            .iter()
            .map(|p| [p.x, p.y, p.z, 1.0])
            .collect()
    } else {
        net.control_points
            .iter()
            .zip(&net.weights)
            .map(|(p, w)| [p.x, p.y, p.z, *w])
            .collect()
    };
    let knots: Vec<f64> = net
        .knots
        .iter()
        .zip(&net.knot_multiplicities)
        .flat_map(|(u, m)| std::iter::repeat_n(*u, *m))
        .collect();
    Ok(Ok(Curve::Nurbs {
        degree: net.degree,
        points,
        knots,
    }))
}

impl Curve {
    /// The record's `curve` over `interval` of its parameter as the sweep curves that are it,
    /// exactly, in order from the interval's start: a line as one [`Curve::Line`] between its
    /// points at the interval's ends; a polyline as a line for each of its segments the
    /// interval reaches (cut where the interval ends inside one; the interval within its range); a circle as one
    /// [`Curve::Arc`] over the same angles (at most a full turn); an ellipse, a spline or a
    /// rational spline as one [`Curve::Nurbs`], its B-spline cut to the interval.
    ///
    /// # Errors
    /// [`Error::Argument`] for an interval that is not finite and increasing (or, on a polyline,
    /// past its range), a traced
    /// intersection curve (no exact sweep curve), a circle's interval past a full turn, or
    /// numbers the kernel refuses; the kernel's status.
    pub fn from_record(curve: &brep::Curve, interval: [f64; 2]) -> Result<Vec<Curve>> {
        let [lo, hi] = interval;
        if !(lo.is_finite() && hi.is_finite() && lo < hi) {
            return Err(Error::Argument);
        }
        if matches!(curve, brep::Curve::SurfaceIntersection { .. }) {
            return Err(Error::Argument);
        }
        let Ok(record) = solidcore_convert::curve(curve) else {
            return Err(Error::Argument);
        };
        run("sweep::Curve::from_record", |k| {
            if let Eval::Circle { frame, radius } = &record {
                return Ok(match arc_of_circle(frame, *radius, interval) {
                    Ok(arc) => Ok(vec![Curve::Arc {
                        center: coords(arc.centre),
                        axis: coords(arc.axis),
                        reference: coords(arc.reference),
                        radius: arc.radius,
                        start: arc.start,
                        end: arc.end,
                    }]),
                    Err(e) => Err(argument_or_status(e)),
                });
            }
            let made = match made(k, &record, interval)? {
                Ok(made) => made,
                Err(e) => return Ok(Err(e)),
            };
            match (&record, made.curve.kind()) {
                (Eval::Line { .. }, _) => Ok(Ok(vec![Curve::Line {
                    start: point(k, &made.curve, lo)?,
                    end: point(k, &made.curve, hi)?,
                }])),
                (Eval::Polyline { points }, _) => {
                    // the interval within the polyline's range [0, n - 1]: a curve shorter than
                    // asked is no answer
                    let last = points.len().saturating_sub(1) as f64;
                    if lo < 0.0 || hi > last {
                        return Ok(Err(Error::Argument));
                    }
                    // segment i spans [i, i + 1]: those the interval reaches, cut to it
                    let mut lines = Vec::new();
                    for i in 0..points.len().saturating_sub(1) {
                        let (a, b) = (i as f64, (i + 1) as f64);
                        let (a, b) = (a.max(lo), b.min(hi));
                        if a < b {
                            lines.push(Curve::Line {
                                start: point(k, &made.curve, a)?,
                                end: point(k, &made.curve, b)?,
                            });
                        }
                    }
                    Ok(if lines.is_empty() {
                        Err(Error::Argument)
                    } else {
                        Ok(lines)
                    })
                }
                (_, CurveKind::BSpline(b)) => Ok(nurbs(k, b, &made)?.map(|c| vec![c])),
                (_, CurveKind::Ellipse(e)) => Ok(nurbs(k, e.base(), &made)?.map(|c| vec![c])),
                _ => Ok(Err(Error::Argument)),
            }
        })?
    }
}

#[cfg(test)]
// The tests check against closed forms of the record curves (cos, sin, squares); ops itself computes none.
#[allow(clippy::disallowed_methods)]
#[path = "record_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
