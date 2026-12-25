//! Circular arcs by their definition: a centre, an axis, a reference direction, a radius
//! and start and end angles (radians, counter-clockwise about the axis from the
//! reference), as a profile or path of a sweep gives them. [`Ellipse::arc`] makes the
//! circle of a definition; [`arcs_on_one_circle`] and [`curves_meet`] are the certified
//! queries a profile's arcs are compared with; [`join_arcs`] makes the one arc of a run
//! of arcs on one circle.
//!
//! The circle of a definition is the one its placement names
//! ([`ArcDefinition::placement`]): the centre, the unit axis, and the reference's unit
//! component square to the axis ([`Axis2Placement::set_step_canonical`]), so the circle
//! lies in the plane square to the axis by construction. The arc is an exact class: the
//! circle keeps its analytic kind (an [`Ellipse`] of the circle class, its frame, radius
//! and angular domain beside its rational quadratic net).
//! TODO(d0b44726f): its bound 0 is claimed from that label alone until the net is proved
//! on the circle's plane and sphere by `surface::implicit::curve_on_quadrics` (PR 1,
//! layer-ops-convert d0b44726f); after the rebase onto it, [`Ellipse::arc`] proves it.
//!
//! Not upstream: SolidCraft's sweep profiles (`arc`, `FlatArc`, `one_circle`,
//! `angle_on` and the arc join of its one-wall-per-circle rule). Deviations: none (no
//! upstream counterpart). No recursion.

use crate::math::det;
use std::f64::consts::{PI, TAU};

use crate::curve::curve::Curve;
use crate::curve::ellipse::Ellipse;
use crate::curve::path::PathPiece;
use crate::error::{Result, SolidError};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::certified::{
    difference, distance, dot, gamma, scaled, unit, unit_error, Bounded, Verdict,
};
use crate::geom::extent1d::Extent1d;
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::nurbs::crv_common::DEFAULT_ANGLE_TOL;

const OP_ARC: &str = "curve::arc::Ellipse::arc";
const OP_DEFINITION: &str = "curve::arc::ArcDefinition::placement";
const OP_JOIN: &str = "curve::arc::join_arcs";

/// The smallest radius, and the smallest sweep, of an arc.
pub const MIN_ARC: f64 = 1e-9;

/// How far from square to its axis a reference direction may be, as the cosine.
pub const SQUARE_TOL: f64 = 1e-9;

/// The error of each axis of an arc's placement against the exact frame of its
/// definition, as a vector length: the axis made unit (`2 e`, `e` the
/// [`unit_error`] of a component), the cross with the reference (`2 e + 4 gamma_2` of
/// the reference's length, about the cross's), made unit (`2 x` that, plus `2 e`): `Y`
/// within `6 e + 8 gamma_2`; the cross of `Y` with the axis (their errors and
/// `4 gamma_2`) made unit again: `X` within `18 e + 24 gamma_2`. Counted as `32 e`.
#[must_use]
pub fn frame_error() -> f64 {
    32.0 * unit_error()
}

/// A circular arc by its definition: the circle about `centre` of `radius` in the plane
/// square to `axis`, from angle `start` to `end` (radians, counter-clockwise about the
/// axis from `reference`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcDefinition {
    /// The centre.
    pub centre: Point3,
    /// The axis (any length; made unit where used).
    pub axis: Vec3,
    /// The direction of angle 0, square to the axis (any length; its component square
    /// to the axis made unit where used).
    pub reference: Vec3,
    /// The radius.
    pub radius: f64,
    /// The start angle, radians.
    pub start: f64,
    /// The end angle, radians.
    pub end: f64,
}

impl ArcDefinition {
    /// `end - start`.
    #[must_use]
    pub fn sweep(&self) -> f64 {
        self.end - self.start
    }

    /// The circle's placement: origin the centre, Z the unit axis, X the unit component
    /// of the reference square to the axis ([`Axis2Placement::set_step_canonical`]),
    /// each axis within [`frame_error`] of the definition's exact frame.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a centre, axis or reference not finite, an axis or reference
    /// without a length, or a reference not proved square to the axis to
    /// [`SQUARE_TOL`].
    pub fn placement(&self) -> Result<Axis2Placement> {
        let c = self.centre;
        if ![c.x, c.y, c.z].iter().all(|x| x.is_finite()) {
            return Err(SolidError::invalid_input(OP_DEFINITION, "not finite"));
        }
        let (Some(k), Some(r)) = (unit(self.axis), unit(self.reference)) else {
            return Err(SolidError::invalid_input(
                OP_DEFINITION,
                "axis or reference without a length",
            ));
        };
        // |k . r| of two made unit vectors.
        let square = dot(k, r, unit_error(), unit_error());
        let square = Bounded {
            value: square.value.abs(),
            ..square
        };
        if !square.at_most(SQUARE_TOL).is_yes() {
            return Err(SolidError::invalid_input(
                OP_DEFINITION,
                "reference not square to the axis",
            ));
        }
        let mut placement = Axis2Placement::IDENTITY;
        placement.set_step_canonical(c, self.axis, self.reference)?;
        Ok(placement)
    }

    /// The point at angle `t` of the circle (radians from the reference).
    ///
    /// # Errors
    ///
    /// Those of [`ArcDefinition::placement`].
    pub fn point_at(&self, t: f64) -> Result<Point3> {
        Ok(self.point_at_bounded(t, 0.0)?.0)
    }

    /// The point at angle `t` (given within `t_bound` of the exact angle), with a bound
    /// on its distance from the exact circle's point at the exact angle: the placement's
    /// axes ([`frame_error`] each, times the radius), `r cos t` and `r sin t` (the libm's
    /// two roundings and the product's, `gamma_3 r` each), the point's three products
    /// and sums (`gamma_4` of each coordinate's terms, at most `|centre| + 2 r`), the
    /// angle's own error (`r t_bound`); `sqrt 3 < 2` from a coordinate to the vector.
    ///
    /// # Errors
    ///
    /// Those of [`ArcDefinition::placement`].
    pub fn point_at_bounded(&self, t: f64, t_bound: f64) -> Result<(Point3, f64)> {
        let placement = self.placement()?;
        let r = self.radius;
        let p = placement.transform_point(Point3::new(r * det::cos(t), r * det::sin(t), 0.0));
        let c = self.centre;
        let size = c.x.abs().max(c.y.abs()).max(c.z.abs()) + 2.0 * r.abs();
        let bound = (2.0 * gamma(4) * size
            + 2.0 * gamma(3) * r.abs()
            + 2.0 * r.abs() * frame_error()
            + r.abs() * t_bound)
            * (1.0 + gamma(2));
        Ok((p, bound))
    }

    /// The arc about `centre` and `axis` from `start` to the direction of `end`: the reference
    /// is `start - centre` taken square to the axis, the radius its length, the start angle 0,
    /// and the end angle the anticlockwise angle about the axis ([`ArcDefinition::angle_of`]) of
    /// `end - centre` taken square to it, in `(0, 2 pi]`: an end in the start's direction makes a
    /// full turn. The arc lies in the plane through `centre` square to the axis (`start` and
    /// `end` are taken into it); `end`'s distance from the axis does not count.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a number not finite, an axis of no length, or a start or an end within
    /// [`MIN_ARC`] of the axis.
    pub fn from_points(
        centre: Point3,
        axis: Vec3,
        start: Point3,
        end: Point3,
    ) -> Result<ArcDefinition> {
        const OP: &str = "curve::arc::ArcDefinition::from_points";
        let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
        if ![centre, axis, start, end].into_iter().all(finite) {
            return Err(SolidError::invalid_input(OP, "not finite"));
        }
        let n = axis
            .unitize()
            .map_err(|_| SolidError::invalid_input(OP, "an axis of no length"))?;
        let across = |p: Point3| {
            let d = p - centre;
            d - n * d.dot(n)
        };
        let reference = across(start);
        let radius = reference.length();
        // Past the smallest arc, and a number (a NaN from an overflow is no length).
        let off_axis = |d: f64| d.partial_cmp(&MIN_ARC) == Some(std::cmp::Ordering::Greater);
        if !off_axis(radius) {
            return Err(SolidError::invalid_input(OP, "the start is on the axis"));
        }
        let towards = across(end);
        if !off_axis(towards.length()) {
            return Err(SolidError::invalid_input(OP, "the end is on the axis"));
        }
        let mut arc = ArcDefinition {
            centre,
            axis: n,
            reference,
            radius,
            start: 0.0,
            end: TAU,
        };
        let angle = arc.angle_of(centre + towards)?;
        if angle > MIN_ARC {
            arc.end = angle;
        }
        Ok(arc)
    }

    /// The angle of `p` about the circle's axis, from its reference (radians, in
    /// `[0, 2 pi)`).
    ///
    /// # Errors
    ///
    /// Those of [`ArcDefinition::placement`].
    pub fn angle_of(&self, p: Point3) -> Result<f64> {
        let placement = self.placement()?;
        let d = p - self.centre;
        let t = det::atan2(d.dot(placement.y_axis()), d.dot(placement.x_axis()));
        if t >= 0.0 {
            return Ok(t);
        }
        // A tiny negative angle rounds up to 2 pi: it is 0 to within its own size.
        let up = t + TAU;
        Ok(if up < TAU { up } else { 0.0 })
    }
}

impl Ellipse {
    /// The circle of an arc's definition ([`ArcDefinition::placement`]), its parameter
    /// starting at the arc's start: the placement's axes turned by `start` in their
    /// plane, its angular domain `[0, sweep]` in degrees. A sweep within the kernel's
    /// angular tolerance at the radius of a full turn (the zone tolerance over the
    /// radius, so the end is within the zone tolerance of the start) is the closed
    /// circle, `[0, 360]`; any shorter sweep is an open arc ending at `end`.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a radius or angles not finite, a radius not above
    /// [`MIN_ARC`], or a sweep not in `(MIN_ARC, 2 pi]` (to a relative `1e-12`); those
    /// of [`ArcDefinition::placement`] and [`Ellipse::create_canonical_circle`].
    pub fn arc(k: &Kernel, arc: &ArcDefinition) -> Result<Self> {
        if ![arc.radius, arc.start, arc.end]
            .iter()
            .all(|x| x.is_finite())
        {
            return Err(SolidError::invalid_input(OP_ARC, "not finite"));
        }
        let placement = arc.placement()?;
        let sweep = arc.end - arc.start;
        let radius_ok = arc.radius > MIN_ARC;
        let sweep_ok = sweep > MIN_ARC && sweep <= TAU * (1.0 + 1e-12);
        if !(radius_ok && sweep_ok) {
            return Err(SolidError::invalid_input(
                OP_ARC,
                "radius or sweep out of range",
            ));
        }
        // The circle's own parameter starts at the arc's start: the kernel takes
        // intervals in degrees within [-360, 360]. Both axes stay in the placement's
        // plane.
        let (x, y) = (placement.x_axis(), placement.y_axis());
        let (cos, sin) = (det::cos(arc.start), det::sin(arc.start));
        let frame = Axis2Placement::new(arc.centre, x * cos + y * sin, y * cos - x * sin);
        // A full turn to within the kernel's angular tolerance at this radius (its zone
        // tolerance over the radius: the end then lies within the zone tolerance of the
        // start) is the closed circle; anything shorter is an open arc.
        let angular_tol = k.tolerances.zone_tol_3d / arc.radius;
        let full_turn = TAU - sweep <= angular_tol;
        let degrees = if full_turn {
            360.0
        } else {
            (sweep * 180.0 / PI).min(360.0)
        };
        let interval = Extent1d::from_min_max(0.0, degrees);
        let mut circle =
            Self::create_canonical_circle(k, &frame, arc.radius, Some(&interval), None)?;
        // The circle's NURB closes any sweep past 360 - DEFAULT_ANGLE_TOL degrees, moving
        // its end onto its start (and its domain then ends at 360): an open arc that near
        // a full turn is made again over its own domain, closing only within the angular
        // tolerance.
        if !full_turn && degrees > 360.0 - DEFAULT_ANGLE_TOL {
            circle.make_open_arc_nurb(k, interval, angular_tol * 180.0 / PI)?;
        }
        Ok(circle)
    }
}

/// Whether two arcs lie on one circle, and whether they share a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OnOneCircle {
    /// The centres and radii within the tolerance, the axes the same way round and
    /// within it at the rim.
    pub circle: Verdict,
    /// The references within the tolerance at the rim (of the first arc's radius):
    /// the arcs measure their angles from one direction.
    pub frame: Verdict,
}

/// Whether arcs `a` and `b` lie on one circle to `tol`: their centres and radii within
/// it, and their axes the same way round and within it at the rim (`2 R sin(theta / 2)`,
/// `theta` the angle between them, `R` the larger radius); and whether their
/// placements' references are within it at the rim. Each comparison is certified
/// ([`Verdict`]): a quantity within its rounding bound of `tol` is
/// [`Verdict::Undecided`].
///
/// # Errors
///
/// Those of [`ArcDefinition::placement`].
pub fn arcs_on_one_circle(a: &ArcDefinition, b: &ArcDefinition, tol: f64) -> Result<OnOneCircle> {
    let (pa, pb) = (a.placement()?, b.placement()?);
    // The placements' Z axes, each the cross of its X and Y: within twice the frame error
    // and the cross's own rounding (4 gamma_2) of the exact unit axis.
    let (ka, kb) = (pa.z_axis(), pb.z_axis());
    let ez = 2.0 * frame_error() + 4.0 * gamma(2);
    let centres = distance(a.centre, b.centre).at_most(tol);
    let radii = difference(a.radius, b.radius).at_most(tol);
    let same_way = dot(ka, kb, ez, ez).above(0.0);
    // The rim's move between the two planes: 2 R sin(theta / 2) = R |kb - ka|, each axis
    // within ez, the difference rounding once per component (2 gamma_1 over the vector),
    // then the length's rounding.
    let turn = (kb - ka).length();
    let rim = Bounded {
        value: turn,
        bound: (2.0 * ez + 2.0 * gamma(1)) * (1.0 + gamma(5)) + gamma(5) * turn,
    };
    let tilt = scaled(rim, a.radius.max(b.radius)).at_most(tol);
    // |X_b - X_a| of the placements' references: each within the frame error, the
    // difference rounding once per component (2 gamma_1 over the vector), then the
    // length's rounding.
    let gap = (pb.x_axis() - pa.x_axis()).length();
    let references = Bounded {
        value: gap,
        bound: (2.0 * frame_error() + 2.0 * gamma(1)) * (1.0 + gamma(5)) + gamma(5) * gap,
    };
    Ok(OnOneCircle {
        circle: centres.and(radii).and(same_way).and(tilt),
        frame: scaled(references, a.radius).at_most(tol),
    })
}

/// Whether the end of curve `a` meets the start of curve `b` to `tol`: the distance
/// between their stored end points, certified.
///
/// # Errors
///
/// Those of [`Curve::ends`].
pub fn curves_meet(k: &Kernel, a: &Curve, b: &Curve, tol: f64) -> Result<Verdict> {
    let (ea, eb) = (a.ends(k)?, b.ends(k)?);
    Ok(distance(ea.end, eb.start).at_most(tol))
}

/// Whether `p` lies within `tol` of the point of `circle` at angle `t` (given within
/// `t_bound`), certified: the distance's rounding plus
/// [`ArcDefinition::point_at_bounded`]'s.
///
/// # Errors
///
/// Those of [`ArcDefinition::placement`].
pub fn at_angle(
    circle: &ArcDefinition,
    t: f64,
    t_bound: f64,
    p: Point3,
    tol: f64,
) -> Result<Verdict> {
    let (q, bound) = circle.point_at_bounded(t, t_bound)?;
    let d = distance(p, q);
    Ok(Bounded {
        value: d.value,
        bound: d.bound + bound,
    }
    .at_most(tol))
}

/// The running angles of a run of arcs on the frame of the first: the first's start
/// plus the sweeps so far, each with the bound on its rounding (`gamma_{i + 2}` of the
/// sizes summed: each sweep's subtraction and the sums').
fn running(run: &[&ArcDefinition], start: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let (mut t, mut size) = (start, start.abs());
    for (i, a) in run.iter().enumerate() {
        let s = a.sweep();
        t += s;
        size += s.abs();
        let n = i.saturating_add(2);
        out.push((t, gamma(n) * size));
    }
    out
}

/// How a run of arcs is joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    /// An open run: the one arc from the first piece's start through every piece's
    /// sweep.
    Open,
    /// A run round the whole circle: the full circle, its seam at angle 0 of the first
    /// piece's frame.
    ClosedAtFrameStart,
    /// A run round the whole circle: the full circle, its seam at the middle of the
    /// longest piece (the first of those longer than the others by no more than the
    /// tolerance at the rim).
    ClosedAtMiddleOfLongest,
}

/// The one arc of a run of arcs on one circle, end to end, on the first piece's circle
/// (its definition, turned to the run's start): open from the first piece's start
/// through the sum of their sweeps, or the full circle with its seam as `join` says.
/// The circle of [`Ellipse::arc`]. Returns the definition and its curve.
///
/// Every piece is compared with the first, so nothing drifts along the run: each on
/// the first's circle ([`arcs_on_one_circle`]) and each piece's end at the first's
/// circle's point at the running angle ([`at_angle`]), both to `tol`; consecutive
/// pieces (round the run for a closed join) end to end ([`curves_meet`]). A closed run
/// turns once: the sum of its sweeps is proved within half a turn of a whole turn.
/// TODO(d0b44726f): the joined arc's bound 0 rests on [`Ellipse::arc`]'s label until
/// the rebase onto d0b44726f.
///
/// # Errors
///
/// `InvalidInput` for an empty run, a piece without an arc's definition, or a run not
/// proved as above; those of [`Ellipse::arc`].
pub fn join_arcs(
    k: &Kernel,
    run: &[PathPiece],
    join: Join,
    tol: f64,
) -> Result<(ArcDefinition, Ellipse)> {
    let refuse = |why| Err(SolidError::invalid_input(OP_JOIN, why));
    let mut arcs = Vec::new();
    for p in run {
        let Some(a) = p.arc() else {
            return refuse("a piece without an arc's definition");
        };
        arcs.push(a);
    }
    let Some(&first) = arcs.first() else {
        return refuse("an empty run");
    };
    let angles = running(&arcs, first.start);
    for (i, (p, a)) in run.iter().zip(&arcs).enumerate() {
        let Some(&(t, t_bound)) = angles.get(i) else {
            return refuse("a run out of range");
        };
        let end = p.curve().ends(k)?.end;
        let on = arcs_on_one_circle(first, a, tol)?.circle;
        if !(on.is_yes() && at_angle(first, t, t_bound, end, tol)?.is_yes()) {
            return refuse("a piece not proved on the first's circle where the run reaches");
        }
        // The next piece round the run (the first after the last, for a closed join).
        let next = if i + 1 < run.len() {
            run.get(i + 1)
        } else if join != Join::Open {
            run.first()
        } else {
            None
        };
        if let Some(q) = next {
            if !curves_meet(k, p.curve(), q.curve(), tol)?.is_yes() {
                return refuse("pieces not proved end to end");
            }
        }
    }
    let Some(&(total, total_bound)) = angles.last() else {
        return refuse("an empty run");
    };
    let sweep = total - first.start;
    if join != Join::Open {
        let turn = Bounded {
            value: (sweep - TAU).abs(),
            bound: total_bound + gamma(2) * (total.abs() + first.start.abs() + TAU),
        };
        if !turn.at_most(PI).is_yes() {
            return refuse("a closed run that does not turn once");
        }
    }
    let (start, end) = match join {
        Join::Open => (first.start, total),
        Join::ClosedAtFrameStart => (0.0, TAU),
        Join::ClosedAtMiddleOfLongest => {
            // The first piece unless another is proved longer at the rim than the
            // tolerance: pieces equal to within it keep the earliest.
            let mut longest = 0;
            for (i, a) in arcs.iter().enumerate() {
                let Some(l) = arcs.get(longest) else {
                    return refuse("a run out of range");
                };
                let longer = Bounded {
                    value: a.sweep() - l.sweep(),
                    bound: gamma(2) * (a.sweep().abs() + l.sweep().abs()),
                };
                if scaled(longer, first.radius).above(tol).is_yes() {
                    longest = i;
                }
            }
            let (Some(l), before) = (arcs.get(longest), longest.checked_sub(1)) else {
                return refuse("a run out of range");
            };
            let from = match before.and_then(|j| angles.get(j)) {
                Some(&(t, _)) => t,
                None => first.start,
            };
            let seam = from + 0.5 * l.sweep();
            (seam, seam + TAU)
        }
    };
    let joined = ArcDefinition {
        start,
        end,
        ..*first
    };
    let joined = match (join, run.first(), run.last()) {
        (Join::Open, Some(a), Some(z)) => {
            let (s, e) = (a.curve().ends(k)?.start, z.curve().ends(k)?.end);
            // Proved apart from one of the run's ends, beyond the running angle's error and
            // the point's rounding ([`at_angle`] at no tolerance): moved to meet both.
            let apart = at_angle(&joined, start, 0.0, s, 0.0)? == Verdict::No
                || at_angle(&joined, end, total_bound, e, 0.0)? == Verdict::No;
            if apart {
                through_ends(&joined, s, e, &arcs, tol)?.unwrap_or(joined)
            } else {
                joined
            }
        }
        _ => joined,
    };
    let curve = Ellipse::arc(k, &joined)?;
    Ok((joined, curve))
}

/// The open arc `joined` moved to run from `s` to `e`, the ends of the run it joins, where
/// every piece of the run is proved on its circle to `tol` ([`arcs_on_one_circle`]); `None`
/// otherwise (the run then joins as before, on the first piece's circle), and for ends within
/// `tol` of each other. [`join_arcs`] asks only for a joined arc proved apart from one of the
/// run's ends: a join of pieces of one circle stays exactly as it was. On the first piece's circle, the
/// joined arc ends where the running angle reaches: each piece is held to `tol` there, so two
/// arcs of nearly one circle join into one that ends up to `tol` from the curve after them, a
/// gap the profile never had and that a body swept from it fails its check over (#29629).
/// Its centre moves along the chord's direction to the chord's bisector, its radius to the
/// centre's distance from `s`, its axis and reference kept; its sweep is the one between the
/// ends nearest `joined`'s.
///
/// # Errors
///
/// Those of [`ArcDefinition::placement`] and [`arcs_on_one_circle`].
fn through_ends(
    joined: &ArcDefinition,
    s: Point3,
    e: Point3,
    pieces: &[&ArcDefinition],
    tol: f64,
) -> Result<Option<ArcDefinition>> {
    let chord = e - s;
    let length = chord.length();
    if length.is_nan() || length <= tol {
        return Ok(None);
    }
    let along = chord * (1.0 / length);
    let middle = s + chord * 0.5;
    let centre = joined.centre + along * (middle - joined.centre).dot(along);
    let radius = (s - centre).length();
    let frame = joined.placement()?;
    let (x, y) = (frame.x_axis(), frame.y_axis());
    let angle = |p: Point3| det::atan2((p - centre).dot(y), (p - centre).dot(x));
    let start = angle(s);
    let mut sweep = angle(e) - start;
    let want = joined.sweep();
    while sweep - want > PI {
        sweep -= TAU;
    }
    while want - sweep > PI {
        sweep += TAU;
    }
    if !(radius.is_finite() && sweep > 0.0 && sweep <= TAU) {
        return Ok(None);
    }
    let moved = ArcDefinition {
        centre,
        radius,
        start,
        end: start + sweep,
        ..*joined
    };
    for piece in pieces {
        if !arcs_on_one_circle(&moved, piece, tol)?.circle.is_yes() {
            return Ok(None);
        }
    }
    Ok(Some(moved))
}

#[cfg(test)]
#[path = "arc_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
