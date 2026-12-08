//! The station of a chamfer whose sizes are setbacks held at every station of its edge (not
//! upstream): the feet on the two supports, as pure functions of the edge's jet and the
//! supports' partials. Nothing builds such a chamfer yet: the record kind that holds one
//! (`ChamferKindRecord::Setbacks`, `RadiusRecord::Edge` in
//! [`crate::surface::procedural_blend::record`]) is refused when read, and these functions are
//! the station its tracer and certificate will solve.
//!
//! **The station.** At a parameter s of the edge C, foot i is the point S of support i with
//!
//! `|S − C(s)| = d_i` and `(S − C(s)) · C′(s) = 0`:
//!
//! a straight line of length `d_i` from the edge, in the plane square to the edge (a setback).
//! The chamfer's section there is the chord between the two feet. Two distances give two
//! independent 2 × 2 systems in each support's (u, v) ([`setback_foot`]). A chord `c` couples
//! them through one setback `d`, with `|F_1 − F_2| = c` ([`chord_setback`]). Newton starts at
//! `C + d t`, `t` the unit tangent into the face square to the edge ([`setback_tangent`],
//! [`setback_start`]), not on the edge itself, where `|S − C|` has no derivative. Between
//! planes the feet are those of today's offsets chamfer, so the two kinds agree there.
//!
//! **What the definition keeps.** The leader is the edge, extended past its ends and stored
//! as written (a spline edge's extension is then the stored curve, not a rule applied again
//! on reading). The radius is no ball (`RadiusRecord::Edge`): no offsets, no law. The seeds
//! are each foot's (u, v) over s, the stations' Newton starts. Each support's side is the side
//! of it, along its normal at the edge station, on which the wedge's interior lies: the side
//! today's chamfer's ball sits on.
//!
//! **The three definitions a setback chamfer is to be built under** (its tracer and
//! certificate, which apply them, are not built yet).
//! - **Crossing.** Neighbouring stations' planes meet on the line `(X − C) · C″ = |C′|²` of
//!   each plane (the derivative in s of `(X − C) · C′ = 0`): the polar line, `1/κ` from the
//!   edge along its principal normal n (a rim's axis). A foot past it lies on stations that
//!   cross. The chamfer will be refused only where it is not proved, by enclosure over the span,
//!   that `(S − C) · C″ < |C′|²`, that is `κ (S − C) · n < 1` (equal since
//!   `(S − C) · C′ = 0`, and so the same under any reparametrisation of the edge). A straight
//!   edge (`C″ = 0` in arc length) is no special case. The condition is linear in the point,
//!   so where both feet meet it the whole chord does, and there the section's map is regular
//!   (the foot moves along the edge at `S_s · C′ = |C′|² − (S − C) · C″ > 0`). Feet on the
//!   convex side of the edge never cross: a chamfer of 6 around a hole of radius 5 is not
//!   refused by it.
//! - **The foot.** Foot i is the first transversal crossing of support i's section with the
//!   circle of radius `d_i` about the edge point, counted from the edge, with a proof that no
//!   nearer root exists. A tangency, a double root, a section that never reaches `d_i`
//!   (`|d k| ≥ 2` on a circle of curvature k), or a foot past the polar line does not fit:
//!   the asked chamfer is too large there.
//! - **Ends and corners.** Stations past an edge's ends will stand on the stored extended
//!   leader. Corners will keep today's patches between the rails' ends. Rails are per edge, so a tangent
//!   chain's one wedge (`chain_wedge`) has no part in a setback chamfer.
//!
//! **The net's bound (an affine lemma).** Where, at each s, the net B and the definition S are
//! both affine across the section on the same map t ∈ [0, 1], with B's ends on the rails' nets
//! `B_1(s)`, `B_2(s)` and S's at the feet `F_1(s)`, `F_2(s)`, then
//! `B − S = (1 − t)(B_1 − F_1) + t (B_2 − F_2)`, a convex function of t in norm, so
//! `max_t |B − S| = max_i |B_i − F_i|`:
//! the net's bound is the rails' larger bound. The lemma has two hypotheses the certificate
//! checks rather than assumes: the net is of degree 1 across with equal weights in each
//! cross-section (a rational net with unequal weights there is projective in t, not affine),
//! and the net's s along the rails is the definition's s through the stored map.
//!
//! The certified enclosures of these systems over an s-span (Krawczyk's operator on the foot
//! system with s as an interval, the first-crossing exclusion, the crossing condition by
//! enclosure) are not here yet; the functions below are the point solves they start from.
//! The tests check them against the closed form on a circle section of curvature k,
//! `F = C + d (cos β t + sin β w)`, `β = asin(d k / 2)`.
//!
//! Deviations: not the fork's (no counterpart). Every loop has a fixed count
//! ([`NEWTON_STEPS`] Newton steps for a foot, as many for the chord's setback), no recursion.

use super::station::{surface_partials, vec3, STATION_STEP};
use crate::error::Result;
use crate::geom::krawczyk::{inverse_of_columns2, NEWTON_STEPS};
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{Point2, Point3, Vec3};
use crate::surface::surface::Surface;

/// The edge at one station: its point `C(s)` and its first and second derivatives in its own
/// parameter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeJet {
    /// `C(s)`.
    pub point: Point3,
    /// `C′(s)`.
    pub d1: Vec3,
    /// `C″(s)`.
    pub d2: Vec3,
}

/// A foot of a setback chamfer on its support: its parameters, its point, and how it moves
/// as the setback grows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetbackFoot {
    /// The foot's (u, v) on the support.
    pub uv: Point2,
    /// The foot `S(u, v)`.
    pub point: Point3,
    /// `∂S/∂d`: the foot's motion per unit of setback at this station (the implicit function
    /// theorem on the foot's system).
    pub along: Vec3,
}

/// The feet of a chord at one station, and the equal setback that puts them `chord` apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChordFeet {
    /// The equal setback.
    pub d: f64,
    /// The feet on supports 1 and 2.
    pub feet: [SetbackFoot; 2],
}

/// The support's point and first partials at `uv`.
fn support_jet(k: &Kernel, support: &Surface, uv: Point2) -> Result<(Point3, Vec3, Vec3)> {
    let p = surface_partials(k, support, uv, 1)?;
    Ok((vec3(p.at(0, 0)), vec3(p.at(1, 0)), vec3(p.at(0, 1))))
}

/// `m x` for a 2 × 2 matrix by rows.
fn times(m: &[[f64; 2]; 2], x: [f64; 2]) -> [f64; 2] {
    [
        m[0][0] * x[0] + m[0][1] * x[1],
        m[1][0] * x[0] + m[1][1] * x[1],
    ]
}

/// The unit tangent `t` into the face at the edge point: square to `C′` in the support's
/// tangent plane at `edge_uv` (the edge point's parameters on the support), on the side of
/// `into` (any vector pointing from the edge into the face). `None` where the support is
/// singular there, `C′` is normal to it, or `into` lies in the plane of `C′` and the normal.
///
/// # Errors
///
/// Those of the support's evaluation.
pub fn setback_tangent(
    k: &Kernel,
    support: &Surface,
    edge_uv: Point2,
    edge: &EdgeJet,
    into: Vec3,
) -> Result<Option<Vec3>> {
    let (_, su, sv) = support_jet(k, support, edge_uv)?;
    let b = su.cross(sv).cross(edge.d1);
    let length = b.length();
    if !(length.is_finite() && length > 0.0) {
        return Ok(None);
    }
    let t = b * (1.0 / length);
    let side = t.dot(into);
    Ok(if !side.is_finite() || side == 0.0 {
        None
    } else if side > 0.0 {
        Some(t)
    } else {
        Some(-t)
    })
}

/// The (u, v) of `C + d t` on the support to first order, Newton's start for the foot at
/// setback `d`: `edge_uv + d (JᵀJ)⁻¹ Jᵀ t`, `J = [S_u S_v]` at `edge_uv`. `None` where the
/// support is singular there or `d` is not finite and positive.
///
/// # Errors
///
/// Those of the support's evaluation.
pub fn setback_start(
    k: &Kernel,
    support: &Surface,
    edge_uv: Point2,
    t: Vec3,
    d: f64,
) -> Result<Option<Point2>> {
    if !(d.is_finite() && d > 0.0) {
        return Ok(None);
    }
    let (_, su, sv) = support_jet(k, support, edge_uv)?;
    let gram = [[su.dot(su), su.dot(sv)], [su.dot(sv), sv.dot(sv)]];
    let Some(inverse) = inverse_of_columns2(&gram) else {
        return Ok(None);
    };
    let [du, dv] = times(&inverse, [d * su.dot(t), d * sv.dot(t)]);
    let start = Point2::new(edge_uv.x + du, edge_uv.y + dv);
    Ok((start.x.is_finite() && start.y.is_finite()).then_some(start))
}

/// The foot at setback `d` on the support: Newton from `start` on
///
/// `F(u, v) = [(|S − C|² − d²) / 2, (S − C) · C′]`,
///
/// whose Jacobian has the columns `[(S − C) · S_u, S_u · C′]` and `[(S − C) · S_v, S_v · C′]`,
/// for at most [`NEWTON_STEPS`] steps, stopping once a step in each parameter x is at most
/// [`STATION_STEP`] `(1 + |x|)`: the step only, where the offsets' station solve also asks for
/// its residual within the tolerance. `None` where a step is not defined (a singular
/// Jacobian: a tangency of the section with the circle of radius `d`) or the steps do not
/// settle. The root is the one Newton reaches from `start`; that it is the
/// first crossing from the edge is the enclosure's to prove (module docs).
///
/// # Errors
///
/// Those of the support's evaluation.
pub fn setback_foot(
    k: &Kernel,
    support: &Surface,
    edge: &EdgeJet,
    d: f64,
    start: Point2,
) -> Result<Option<SetbackFoot>> {
    if !(d.is_finite() && d > 0.0) {
        return Ok(None);
    }
    let mut uv = start;
    for _ in 0..NEWTON_STEPS {
        let (s, su, sv) = support_jet(k, support, uv)?;
        let g = s - edge.point;
        let f = [0.5 * (g.dot(g) - d * d), g.dot(edge.d1)];
        let columns = [[g.dot(su), su.dot(edge.d1)], [g.dot(sv), sv.dot(edge.d1)]];
        let Some(inverse) = inverse_of_columns2(&columns) else {
            return Ok(None);
        };
        let [du, dv] = times(&inverse, f);
        if !(du.is_finite() && dv.is_finite()) {
            return Ok(None);
        }
        uv = Point2::new(uv.x - du, uv.y - dv);
        if du.abs() <= STATION_STEP * (1.0 + uv.x.abs())
            && dv.abs() <= STATION_STEP * (1.0 + uv.y.abs())
        {
            return foot_at(k, support, edge, d, uv);
        }
    }
    Ok(None)
}

/// The foot at `uv`, the root of the foot's system for setback `d`, with its motion in d:
/// `∂(u, v)/∂d = J⁻¹ (d, 0)` (the system's partial in d is `(−d, 0)`), so
/// `∂S/∂d = S_u ∂u/∂d + S_v ∂v/∂d`.
fn foot_at(
    k: &Kernel,
    support: &Surface,
    edge: &EdgeJet,
    d: f64,
    uv: Point2,
) -> Result<Option<SetbackFoot>> {
    let (s, su, sv) = support_jet(k, support, uv)?;
    let g = s - edge.point;
    let columns = [[g.dot(su), su.dot(edge.d1)], [g.dot(sv), sv.dot(edge.d1)]];
    let Some(inverse) = inverse_of_columns2(&columns) else {
        return Ok(None);
    };
    let [du, dv] = times(&inverse, [d, 0.0]);
    let along = su * du + sv * dv;
    let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    Ok((finite(s) && finite(along)).then_some(SetbackFoot {
        uv,
        point: s,
        along,
    }))
}

/// The equal setback whose feet on `supports` are `chord` apart, and the feet: Newton in d on
/// `g(d) = |F_1(d) − F_2(d)|² − chord²`, `g′(d) = 2 (F_1 − F_2) · (∂F_1/∂d − ∂F_2/∂d)`, each
/// foot solved by [`setback_foot`] from the last one's parameters. It starts at the straight
/// sections' setback `chord / (2 sin(α / 2))`, α the angle between the faces' tangents `t`
/// (each from [`setback_tangent`]), from the edge points' parameters `edge_uvs` through
/// [`setback_start`]. At most [`NEWTON_STEPS`] steps, stopping once a step is at most
/// [`STATION_STEP`] `(1 + d)`. `None` where a foot is not found, the setback leaves the
/// positive numbers, the steps do not settle, or the feet's distance is not growing with d at
/// the root (`g′ ≤ 0`: past the branch on which a chord has one setback). This is a point
/// solve: a `Some` proves nothing and a `None` refuses nothing; that the root is on the
/// growing branch, and the only one there, is the enclosure's to prove.
///
/// # Errors
///
/// Those of the supports' evaluation.
pub fn chord_setback(
    k: &Kernel,
    supports: [&Surface; 2],
    edge: &EdgeJet,
    edge_uvs: [Point2; 2],
    tangents: [Vec3; 2],
    chord: f64,
) -> Result<Option<ChordFeet>> {
    if !(chord.is_finite() && chord > 0.0) {
        return Ok(None);
    }
    let [t1, t2] = tangents;
    let half = 0.5 * det::acos(t1.dot(t2).clamp(-1.0, 1.0));
    let mut d = chord / (2.0 * det::sin(half));
    let mut starts = [Point2::ZERO; 2];
    for ((start, (support, uv)), t) in starts
        .iter_mut()
        .zip(supports.iter().zip(edge_uvs))
        .zip(tangents)
    {
        let Some(s) = setback_start(k, support, uv, t, d)? else {
            return Ok(None);
        };
        *start = s;
    }
    for _ in 0..NEWTON_STEPS {
        let Some(feet) = chord_feet(k, supports, edge, d, starts)? else {
            return Ok(None);
        };
        let [f1, f2] = feet;
        let gap = f1.point - f2.point;
        let g = gap.dot(gap) - chord * chord;
        let slope = 2.0 * gap.dot(f1.along - f2.along);
        if !(slope.is_finite() && slope > 0.0) {
            return Ok(None);
        }
        let step = g / slope;
        let next = d - step;
        if !(next.is_finite() && next > 0.0) {
            return Ok(None);
        }
        d = next;
        starts = [f1.uv, f2.uv];
        if step.abs() <= STATION_STEP * (1.0 + d) {
            let Some(feet) = chord_feet(k, supports, edge, d, starts)? else {
                return Ok(None);
            };
            let [f1, f2] = feet;
            let gap = f1.point - f2.point;
            return Ok((gap.dot(f1.along - f2.along) > 0.0).then_some(ChordFeet { d, feet }));
        }
    }
    Ok(None)
}

/// Both feet at setback `d`, each from its start.
fn chord_feet(
    k: &Kernel,
    supports: [&Surface; 2],
    edge: &EdgeJet,
    d: f64,
    starts: [Point2; 2],
) -> Result<Option<[SetbackFoot; 2]>> {
    let [s1, s2] = supports;
    let Some(f1) = setback_foot(k, s1, edge, d, starts[0])? else {
        return Ok(None);
    };
    let Some(f2) = setback_foot(k, s2, edge, d, starts[1])? else {
        return Ok(None);
    };
    Ok(Some([f1, f2]))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "setback_station_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
