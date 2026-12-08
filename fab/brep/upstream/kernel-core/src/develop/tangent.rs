//! The surface tangent to a developed piece along a ruling, laid in the flat edge to edge with it:
//! the plane tangent along the ruling, and the cylinder of a given radius touching the piece along
//! it. Both are closed forms on the piece's chart.
//!
//! A developable surface's normal is constant along each ruling (do Carmo §5-8, Pottmann and
//! Wallner §6.1), so the plane through a ruling with that normal, and a cylinder whose axis runs
//! parallel to the ruling at its radius along that normal, touch the piece along the whole ruling.
//! Their offsets at the piece's depth touch its neutral surface along the offset ruling, so the
//! development of the piece and the new surface together is one isometry: the new chart is placed
//! so that the ruling's flat image is shared and the flat continues across it without a turn.
//!
//! The flat of a development is `P(M^m(chart))`: the chart, mirrored by `M (x, y) = (x, -y)` when
//! the surface's natural normal runs against the flat's `+z` (the side its positive depth runs to),
//! then placed by the rigid motion `P`. A tangent plane keeps the piece's normal, so its mirror; a
//! cylinder's natural normal points out from its axis, so it is mirrored exactly when its axis lies
//! on the flat's `+z` side, and its depth along that normal is the sheet depth with its sign.
//!
//! Upstream: none (not in SMLib). The bend's axis lies at its radius from the tangent line, on
//! the side it turns to.
//!
//! References: M. P. do Carmo, *Differential Geometry of Curves and Surfaces* (1976), §4-2
//! (isometries), §5-8 (the normal is constant along a ruling of a developable); H. Pottmann,
//! J. Wallner, *Computational Line Geometry* (2001), §6.1; N. J. Higham, *Accuracy and Stability
//! of Numerical Algorithms* (2002), §3.1 (`γ_n`).
//!
//! | Rust                  | Upstream |
//! |-----------------------|----------|
//! | [`Laid`]              | (none)   |
//! | [`AxisSide`]          | (none)   |
//! | [`tangent_plane`]     | (none)   |
//! | [`tangent_cylinder`]  | (none)   |
//!
//! Deviations: no upstream counterpart. No recursion.
#![allow(clippy::neg_cmp_op_on_partial_ord)] // NaN-refusing comparisons, kept as written

use crate::develop::chart::Chart;
use crate::develop::rigid::Rigid2;
use crate::develop::DevelopFailure;
use crate::eval::{Frame, Surface};
use crate::math::{det, Point2, Point3, Vec2, Vec3};
use crate::nurbs::math::gamma;
use crate::{Result, SolidError};

const OP: &str = "develop::tangent";

fn fail(failure: DevelopFailure) -> SolidError {
    SolidError::develop(OP, failure)
}

/// A surface laid in the flat: the surface, its depth along its natural normal, the motion that
/// places its (mirrored) chart, and whether the chart is mirrored (`flat = placement(M^m(chart))`).
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// The surface.
    pub surface: Surface,
    /// The depth along its natural normal of the neutral surface.
    pub depth: f64,
    /// Where its chart lies in the flat.
    pub placement: Rigid2,
    /// Whether the flat is the chart's mirror image.
    pub mirrored: bool,
}

/// The side of the flat a cylinder's axis lies on: `Plus` the flat's `+z` side, the side the
/// sheet's positive depth runs to; `Minus` the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisSide {
    /// The flat's `+z` side.
    Plus,
    /// The flat's `-z` side.
    Minus,
}

/// `M`: the mirror `(x, y) -> (x, -y)` when `mirrored`.
fn mirror(p: Point2, mirrored: bool) -> Point2 {
    if mirrored {
        Vec2::new(p.x, -p.y)
    } else {
        p
    }
}

/// The ruling of the piece through the flat line's near end, and the piece's normal there.
struct Ruling {
    /// The near end on the source surface.
    at: Point3,
    /// The unit direction of the ruling in space, toward the far end.
    along: Vec3,
    /// The source's unit natural normal along the ruling.
    normal: Vec3,
    /// The unit direction of the ruling in the flat, toward the far end.
    flat: Vec2,
}

/// The ruling through `line[0]` of the piece `chart` laid by `placement` (mirrored or not), once
/// `line[1]` is proved on it within `slack` and the rounding of the test.
fn ruling(
    chart: &Chart,
    placement: &Rigid2,
    mirrored: bool,
    line: [Point2; 2],
    slack: f64,
) -> Result<Ruling> {
    let [a, b] = line;
    if !([a.x, a.y, b.x, b.y].iter().all(|c| c.is_finite()) && slack.is_finite() && slack >= 0.0) {
        return Err(fail(DevelopFailure::NotFinite));
    }
    // Every line of a plane is a ruling. A cylinder's rulings are the chart's lines of one x, so
    // their flat direction is the placed (mirrored) `(0, 1)`, which the motion carries exactly; a
    // cone's run through its apex, the chart's origin, which the motion carries to its shift.
    let off = match chart.surface() {
        Surface::Cylinder { .. } => {
            let j = placement.vector(mirror(Vec2::new(0.0, 1.0), mirrored));
            let lj = det::hypot(j.x, j.y);
            let d = b - a;
            // `d` rounds each coordinate once and the cross product `γ_2` more (`γ_3` of its
            // terms); the stored turn is a few units off unit length, so the quotient by its
            // length (`γ_3` with the root) bounds both: `γ_6` of the terms over the length.
            let size = (d.x * j.y).abs() + (d.y * j.x).abs();
            Some(((d.x * j.y - d.y * j.x).abs() / lj, gamma(6) * size / lj))
        }
        Surface::Cone { .. } => {
            let apex = placement.shift();
            let (p, q) = (a - apex, b - apex);
            let lp = det::hypot(p.x, p.y);
            if !(lp > 0.0) {
                return Err(fail(DevelopFailure::AtApex));
            }
            // The differences round once, the cross product `γ_2` more (`γ_4` of its terms), and
            // the quotient by the length `γ_3`: `γ_7` of the terms over the length bounds both.
            let size = (p.x * q.y).abs() + (p.y * q.x).abs();
            Some(((p.x * q.y - p.y * q.x).abs() / lp, gamma(7) * size / lp))
        }
        _ => None,
    };
    if let Some((off, rounding)) = off {
        let allowed = slack + rounding;
        if !(off <= allowed) {
            return Err(fail(DevelopFailure::NotRuling { off, allowed }));
        }
    }
    // A cone's ruling is a ray from the apex: a line on its line but through the apex is none.
    if let Surface::Cone { .. } = chart.surface() {
        if !((a - placement.shift()).dot(b - placement.shift()) > 0.0) {
            return Err(fail(DevelopFailure::AtApex));
        }
    }

    let back = placement.inverse();
    let ca = mirror(back.point(a), mirrored);
    let cb = mirror(back.point(b), mirrored);
    let uv_a = chart.param(ca, 0.0)?;
    let uv_b = chart.param(cb, uv_a[0])?;
    // The far end taken on the ruling through the near one: one u on a cylinder or a cone.
    let uv_e = match chart.surface() {
        Surface::Cylinder { .. } | Surface::Cone { .. } => [uv_a[0], uv_b[1]],
        _ => uv_b,
    };
    let at = chart.lift(uv_a, 0.0)?;
    let along = (chart.lift(uv_e, 0.0)? - at)
        .length_and_unit()
        .map(|(_, u)| u)
        .ok_or_else(|| fail(DevelopFailure::EdgeNoLength))?;
    let normal = chart.normal(uv_a)?;
    let far = placement.point(mirror(chart.point(uv_e)?, mirrored));
    let (_, flat) = Vec3::new(far.x - a.x, far.y - a.y, 0.0)
        .length_and_unit()
        .ok_or_else(|| fail(DevelopFailure::EdgeNoLength))?;
    Ok(Ruling {
        at,
        along,
        normal,
        flat: Vec2::new(flat.x, flat.y),
    })
}

/// The motion that places a chart whose ruling leaves its origin along the unit `dir` (mirrored or
/// not) so that the origin lands on `a` and the ruling runs along the flat's unit `flat`. Its turn
/// is read off the two directions, so a quarter or half turn between axes is exact.
fn place(dir: Vec2, mirrored: bool, a: Point2, flat: Vec2) -> Result<Rigid2> {
    Rigid2::onto([Vec2::ZERO, mirror(dir, mirrored)], [a, a + flat], 0.0)
}

/// The plane tangent to the piece (`chart` laid by `placement`, `mirrored` or not) along the
/// ruling the flat line `line` folds to, laid edge to edge with the piece: its chart's origin at
/// `line[0]`, its first axis along the ruling. `slack` is the most `line[1]` may lie off the ruling
/// through `line[0]` (the bounds of the line's ends; 0 for exact ends).
///
/// # Errors
/// `NotFinite` for a number not finite or a slack below 0; `NotRuling` for a line that is no ruling of a cylinder or a cone; `EdgeNoLength`
/// for a line with no length; `AtApex` for a cone line from or through the apex; the chart's
/// refusals.
pub fn tangent_plane(
    chart: &Chart,
    placement: &Rigid2,
    mirrored: bool,
    line: [Point2; 2],
    slack: f64,
) -> Result<Laid> {
    let r = ruling(chart, placement, mirrored, line, slack)?;
    let surface = Surface::Plane {
        origin: r.at.to_array(),
        u_axis: r.along.to_array(),
        v_axis: r.normal.cross(r.along).to_array(),
    };
    Chart::of(&surface, chart.depth())?;
    let [a, _] = line;
    Ok(Laid {
        surface,
        depth: chart.depth(),
        placement: place(Vec2::new(1.0, 0.0), mirrored, a, r.flat)?,
        mirrored,
    })
}

/// The cylinder of `radius` touching the piece (`chart` laid by `placement`, `mirrored` or not)
/// along the ruling the flat line `line` folds to, its axis on `side` of the flat, laid edge to edge
/// with the piece: its chart's origin at `line[0]`, its rulings along the line. Its depth is the
/// piece's neutral surface's, along the cylinder's own (outward) normal. `slack` as
/// [`tangent_plane`].
///
/// # Errors
/// As [`tangent_plane`]; `Radius` for a radius not above 0; `NeutralRadius` where the depth takes
/// the neutral cylinder onto or past its axis.
pub fn tangent_cylinder(
    chart: &Chart,
    placement: &Rigid2,
    mirrored: bool,
    line: [Point2; 2],
    slack: f64,
    radius: f64,
    side: AxisSide,
) -> Result<Laid> {
    if !radius.is_finite() {
        return Err(fail(DevelopFailure::NotFinite));
    }
    if !(radius > 0.0) {
        return Err(fail(DevelopFailure::Radius { radius }));
    }
    let r = ruling(chart, placement, mirrored, line, slack)?;
    // The flat's `+z` side in space, and the sheet's depth along it.
    let (up, sheet_depth) = if mirrored {
        (-r.normal, -chart.depth())
    } else {
        (r.normal, chart.depth())
    };
    let (sign, cylinder_mirrored) = match side {
        AxisSide::Plus => (1.0, true),
        AxisSide::Minus => (-1.0, false),
    };
    // From the axis to the touching ruling: the cylinder's outward normal there, `-sign up`.
    let x = up * -sign;
    let surface = Surface::Cylinder {
        frame: Frame {
            origin: (r.at + up * (sign * radius)).to_array(),
            x_axis: x.to_array(),
            y_axis: r.along.cross(x).to_array(),
        },
        radius,
    };
    let depth = -sign * sheet_depth;
    Chart::of(&surface, depth)?;
    let [a, _] = line;
    Ok(Laid {
        surface,
        depth,
        placement: place(Vec2::new(0.0, 1.0), cylinder_mirrored, a, r.flat)?,
        mirrored: cylinder_mirrored,
    })
}

#[cfg(test)]
#[path = "tangent_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
