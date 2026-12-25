//! Not upstream: a pcurve of a record curve on a record surface whose every point is proved
//! within a tolerance of the curve ([`proved_pcurve`]), from the span certificate's
//! [`proved_polyline`].

use crate::curve::curve::CurveKind;
use crate::error::Result;
use crate::eval::{Curve as RecordCurve, Surface as Record};
use crate::kernel::Kernel;
use crate::nurbs::certificate::{node_on, proved_polyline, Node, RailSpans};
use crate::query::distance_bound::BezierPatches;

/// A pcurve [`proved_pcurve`] makes: its knots and its control points, degree 1.
pub type ProvedPcurve = (Vec<f64>, Vec<[f64; 2]>);

/// [`proved_polyline`] for a record surface and curve. `surface` is a spline over `domain`,
/// taken in its own parameters (not recognised as an analytic surface); `curve` a spline or a
/// line, its parameter the record's, over `interval`. The ends' surface parameters are the
/// curve's ends found on the surface ([`node_on`], not trusted: the bound holds for any; an end
/// on a seam is tried at both sides of it). Returns the pcurve's knots and control points
/// (degree 1, clamped, from the interval's start to its end), every point of it proved within
/// `tol` of the curve at the same parameter. `None` where that is not proved, for a surface
/// that is no spline, or for a curve that is neither a spline nor a line.
///
/// # Errors
///
/// Those of the conversions, the projection and [`proved_polyline`].
pub fn proved_pcurve(
    k: &Kernel,
    surface: &Record,
    domain: [[f64; 2]; 2],
    curve: &RecordCurve,
    interval: [f64; 2],
    tol: f64,
) -> Result<Option<ProvedPcurve>> {
    let [t0, t1] = interval;
    if !(t0 < t1 && tol > 0.0 && tol.is_finite()) {
        return Ok(None);
    }
    if !matches!(
        surface,
        Record::Spline { .. } | Record::RationalSpline { .. }
    ) {
        return Ok(None);
    }
    // a line is the degree-1 spline through its points at the interval's ends, on the same
    // parameter (both affine in it)
    let line;
    let curve = match curve {
        RecordCurve::Spline { .. } | RecordCurve::RationalSpline { .. } => curve,
        RecordCurve::Line { start, end } => {
            let at = |t: f64| -> [f64; 3] {
                let [s0, s1, s2] = *start;
                let [e0, e1, e2] = *end;
                [s0 + t * (e0 - s0), s1 + t * (e1 - s1), s2 + t * (e2 - s2)]
            };
            line = RecordCurve::Spline {
                knots: vec![t0, t0, t1, t1],
                points: vec![at(t0), at(t1)],
            };
            &line
        }
        _ => return Ok(None),
    };
    let (surf, _) = crate::surface::from_parameters::from_parameters(k, surface, domain)?;
    let edge = crate::curve::from_parameters::from_parameters(k, curve, interval)?;
    let CurveKind::BSpline(rb) = edge.curve.kind() else {
        return Ok(None);
    };
    let Some(nurb) = rb.gw_nurb() else {
        return Ok(None);
    };
    let (q0, q1) = (
        edge.curve.evaluate_point(k, t0)?,
        edge.curve.evaluate_point(k, t1)?,
    );
    let (a, b) = (
        Node {
            t: t0,
            uv: node_on(k, &surf, q0)?.0,
        },
        Node {
            t: t1,
            uv: node_on(k, &surf, q1)?.0,
        },
    );
    let spans = RailSpans::about(nurb, q0)?;
    let patches = BezierPatches::of(k, &surf)?;
    let rail_at = |t| edge.curve.evaluate_point(k, t);
    let Some(nodes) = proved_polyline(k, &surf, &patches, &rail_at, &spans, q0, a, b, tol)? else {
        return Ok(None);
    };
    let knots = std::iter::once(t0)
        .chain(nodes.iter().map(|n| n.t))
        .chain(std::iter::once(t1))
        .collect();
    let points = nodes.iter().map(|n| [n.uv.x, n.uv.y]).collect();
    Ok(Some((knots, points)))
}

#[cfg(test)]
#[path = "proved_pcurve_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
