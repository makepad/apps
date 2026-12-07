//! The analytic surface a revolved profile curve sweeps: a cylinder, cone, sphere or
//! torus bounded to the curve and the turn (SolidCraft change).
//!
//! Upstream: none. SolidCraft fix tangency-labs/smlib 0b143f7 (branch
//! `port-revolve-analytic`, tangency-labs/solidcore#545). At `c9c5979`
//! `SmPrimitiveCreation::CreateRotationalSweep` makes analytic faces only for a
//! one-curve profile (`sm_CreateAnalyticRotationalSweep`). Each curve of a longer
//! profile gets an `SmSurfOfRevolution` (a whole turn) or the B-spline surface of
//! revolution of `SmRotationalSweepGeometry::EdgeSweepHigher` (a partial turn), whose
//! `SmBSplineSurface::CopyAndAddAnalytics` recognises no cylinder, cone, sphere or torus
//! the face's trims can stay on.
//!
//! | Rust                    | Upstream      |
//! |-------------------------|---------------|
//! | [`analytic_revolution`] | (SolidCraft)  |
//!
//! Deviations: not in upstream. The surface is laid out as `sm_CreateRotSrf`'s B-spline
//! surface of revolution: `u` the turn (`0` at the curve, rising with the rotation about
//! the axis), `v` the curve from its start to its end; for a line falling along the axis,
//! the reversed line's (`v` from its end), its cylinder or cone built from the low end
//! and never inside out, as 9853e54's `AnalyticSurface` (#1463); likewise an arc
//! falling round its circle, its sphere or torus never inside out (#1490). It is only returned when its
//! corners, the curve's start tangent and the turn's sense agree with that layout, so a
//! caller can swap it in for the B-spline and keep the trims and loop the B-spline
//! layout gives. Any other curve, or a construction that fails, gives `None` and the
//! caller keeps the upstream surface. A cone lower than `Cone::MIN_HEIGHT` along the axis
//! gives `None` too (tangency-labs/solidcraft#17085): `Cone::is_nurb_surface_cone` refuses a
//! cone that low as a disk, so a body that kept it would not read back. A whole turn then
//! keeps its surface of revolution; a partial turn keeps its B-spline surface, run through
//! `copy_and_add_analytics` when analytics are asked for. No recursion.

use crate::curve::curve::{Curve, CurveKind};
use crate::error::{ignored, Result};
use crate::geom::extent2d::Extent2d;
use crate::geom::geom_utility::p1::{line_closest_point, line_point_distance};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{EFF_ZERO, PI};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::SurfParamType;
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
use crate::surface::cone::Cone;
use crate::surface::sphere::{Sphere, SphereOptions};
use crate::surface::surface::Surface;
use crate::surface::torus::{Torus, TorusOptions};
use crate::sweep::rotational_sweep_geometry::create_rot_srf;

/// Curve samples tested for lying in the half-plane through the axis.
const PLANE_SAMPLES: u32 = 8;

/// The largest distance, relative to the size of the geometry, by which the analytic
/// surface may miss the B-spline one. The surface replaces the B-spline, so the curve
/// must be a line or arc to rounding, not only within the caller's (B-rep) tolerance:
/// a short wavy curve lies within a B-rep tolerance of 1e-6 of some arc.
pub const FIT_REL: f64 = 1.0e-9;

/// The analytic surface swept by revolving `curve` (over its natural interval) by
/// `angle_deg` degrees about the axis through `base_pt` along `axis`: a cylinder for a
/// line parallel to the axis, a cone for another line that is not perpendicular to
/// it and rises at least `Cone::MIN_HEIGHT` along it, a sphere for a circular arc
/// centred on the axis and a torus for one off it, the arc in a plane through the
/// axis. Bounded to the curve and the turn, and laid out as the B-spline surface of
/// revolution `reference` (`sm_CreateRotSrf`'s, made here when
/// `None`; see the module header): the result must reproduce its corners, its tangent
/// along the curve at the start and its sense of turn, and its natural boundary must
/// have the B-spline's: the same degenerate sides and the other sides' lengths.
/// `tol` is the distance tolerance of those tests and of the shape recognition, capped
/// at `FIT_REL` times the size of the curve and axis point (`1 +` their largest
/// coordinate), so that only a curve that is a line or arc to rounding qualifies.
///
/// `None` for any other curve (a line perpendicular to the axis sweeps a plane; for a
/// lower cone see the module header), a curve not in
/// one half-plane through the axis, or a surface that does not pass.
///
/// # Errors
///
/// [`crate::SolidError::Unported`] from the curve queries or surface construction;
/// other failures give `None`.
pub fn analytic_revolution(
    k: &Kernel,
    curve: &Curve,
    base_pt: Point3,
    axis: Vec3,
    angle_deg: f64,
    tol: f64,
    reference: Option<&Surface>,
) -> Result<Option<Surface>> {
    let Some(axis) = ignored(axis.unitize())? else {
        return Ok(None);
    };
    // (written so that a NaN turn or tolerance is refused)
    let usable = angle_deg > 0.0 && angle_deg <= 360.0 + EFF_ZERO && tol > 0.0;
    if !usable {
        return Ok(None);
    }
    let Some(ends) = ignored(curve.ends(k))? else {
        return Ok(None);
    };
    let size = ends
        .start
        .max_dimension()
        .max(ends.end.max_dimension())
        .max(base_pt.max_dimension());
    // WR-471: the caller's own tolerance, which decides if an arc is centred on the axis
    let axis_tol = tol;
    // WR-552: the caller's own tolerance, within which a circle reaching the axis is
    // the horn torus's
    let horn_tol = tol;
    let tol = tol.min(FIT_REL * (1.0 + size));
    let Some(Some((candidate, reversed))) = ignored(candidate(
        k, curve, base_pt, axis, angle_deg, tol, axis_tol, horn_tol,
    ))?
    else {
        return Ok(None);
    };
    let made;
    let reference = match reference {
        Some(surface) if !reversed => surface,
        _ => {
            // a curve falling along the axis or round its circle: laid out as the
            // reversed curve's B-spline
            let made_srf = if reversed {
                let Some(back) = ignored(reversed_curve(k, curve, ends.start, ends.end))? else {
                    return Ok(None);
                };
                create_rot_srf(k, &back, base_pt, axis, angle_deg)
            } else {
                create_rot_srf(k, curve, base_pt, axis, angle_deg)
            };
            let Some(surface) = ignored(made_srf)? else {
                return Ok(None);
            };
            made = Surface::from(surface);
            &made
        }
    };
    // Not in the fork's hunk (WR-471): our own layout test, bypassed for the
    // sphere so the fork's result holds; orientation signs kept. The fork uses
    // `AnalyticSurface`'s sphere as it is; our corner and boundary tests below (#545)
    // refuse the sphere whose poles it puts on the axis for an arc ending within
    // `axis_tol` of it
    let fork_sphere = matches!(
        candidate.kind(),
        crate::surface::surface::SurfaceKind::Sphere(_)
    );
    let expected = ignored(Layout::of(k, reference, base_pt, axis))?;
    let actual = ignored(Layout::of(k, &candidate, base_pt, axis))?;
    let same_layout = match (expected, actual) {
        (Some(expected), Some(actual)) if fork_sphere => actual.same_orientation(&expected),
        (Some(expected), Some(actual)) => actual.matches(&expected, tol),
        _ => false,
    };
    if !same_layout {
        return Ok(None);
    }
    if fork_sphere {
        return Ok(Some(candidate));
    }
    // the face is trimmed by the natural boundary: a side the analytic surface makes
    // wrong (before #899, a torus's full minor circle off angle 0, whose iso circle
    // collapsed) keeps the B-spline
    let expected = ignored(boundary(k, reference, tol))?;
    let actual = ignored(boundary(k, &candidate, tol))?;
    Ok(match (expected, actual) {
        (Some(expected), Some(actual)) if same_boundary(&expected, &actual) => Some(candidate),
        _ => None,
    })
}

/// Relative difference allowed between the lengths of matching boundary sides: the
/// lengths are polyline estimates, which depend on the parameterisation.
const LENGTH_REL: f64 = 1.0e-3;

/// Samples of each boundary side's length estimate.
const LENGTH_SAMPLES: usize = 16;

/// The natural boundary sides of `surface` (from the umin side, as `EdgeSweepHigher`
/// asks for them): each one's estimated length and whether it is degenerate within
/// `tol`.
fn boundary(k: &Kernel, surface: &Surface, tol: f64) -> Result<Vec<(f64, bool)>> {
    let sides = surface.create_natural_uv_trim_curves(
        k,
        &surface.natural_uv_domain_with_nurb(k)?,
        SurfParamType::U,
        false,
    )?;
    sides
        .curves_3d
        .iter()
        .map(|c| {
            let ivl = c.natural_interval();
            Ok((
                c.approximate_length(k, &ivl, LENGTH_SAMPLES, false)?.0,
                c.is_degenerate(k, tol, None)?,
            ))
        })
        .collect()
}

/// Whether two boundaries have the same sides: the same count, the same degenerate
/// ones and the others' lengths within [`LENGTH_REL`].
fn same_boundary(expected: &[(f64, bool)], actual: &[(f64, bool)]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .zip(actual)
            .all(|(&(le, de), &(la, da))| de == da && (de || (la - le).abs() <= LENGTH_REL * le))
}

/// The unit direction from the axis to `point`, `None` within `tol` of the axis.
fn radial(base_pt: Point3, axis: Vec3, point: Point3, tol: f64) -> Option<Vec3> {
    let foot = base_pt + axis * line_closest_point(base_pt, axis, point);
    let offset = point - foot;
    let length = offset.length();
    (length > tol).then(|| offset / length)
}

/// An angle in degrees taken into `[0, 360)`; within `360 * SM_EFF_ZERO` below a
/// whole turn it is `0`.
fn turn_into_range(angle_deg: f64) -> f64 {
    let a = angle_deg % 360.0;
    let a = if a < 0.0 { a + 360.0 } else { a };
    if 360.0 - a <= 360.0 * EFF_ZERO {
        0.0
    } else {
        a
    }
}

/// The tube angle range of an arc starting at `start_deg` and sweeping `sweep_deg`,
/// inside `[-360, 360]`: `SmEllipse::AdjustSTEPInterval` (through the torus's iso
/// circles) documents `-360 <= Min <= Max <= 360` and collapses an arc past it to one
/// parameter (`WR-211`). It starts in `[0, 360)` when the arc ends by `360`, else a
/// turn lower (the horn torus of `CreateTorus` also starts below 0).
fn tube_range(start_deg: f64, sweep_deg: f64) -> (f64, f64) {
    let low = turn_into_range(start_deg);
    let high = low + sweep_deg;
    if high <= 360.0 * (1.0 + EFF_ZERO) {
        (low, high.min(360.0))
    } else {
        (low - 360.0, high - 360.0)
    }
}

/// Whether the curve lies in the half-plane bounded by the axis and holding `x`
/// (`y = axis x x`), within `tol`, at its ends and `PLANE_SAMPLES - 1` inner points.
fn in_half_plane(
    k: &Kernel,
    curve: &Curve,
    base_pt: Point3,
    x: Vec3,
    y: Vec3,
    tol: f64,
) -> Result<bool> {
    let interval = curve.natural_interval();
    for i in 0..=PLANE_SAMPLES {
        let t = interval.evaluate(f64::from(i) / f64::from(PLANE_SAMPLES));
        let p = curve.evaluate_point(k, t)? - base_pt;
        if p.dot(y).abs() > tol || p.dot(x) < -tol {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `curve` run the other way (from `end` to `start`): a line its segment, another
/// curve a copy with its parameterisation reversed.
fn reversed_curve(k: &Kernel, curve: &Curve, start: Point3, end: Point3) -> Result<Curve> {
    if matches!(curve.kind(), CurveKind::Line(_)) {
        return Ok(Curve::from(BSplineCurve::create_line_segment(
            3, end, start,
        )?));
    }
    let mut back = curve.clone();
    let _ = back.reverse_parameterization(k, &curve.natural_interval())?;
    Ok(back)
}

/// The analytic surface for the curve's shape, before the layout test, and whether it
/// is laid out as the reversed curve's B-spline (a line falling along the axis, an arc
/// falling round its circle).
fn candidate(
    k: &Kernel,
    curve: &Curve,
    base_pt: Point3,
    axis: Vec3,
    angle_deg: f64,
    tol: f64,
    axis_tol: f64,
    horn_tol: f64,
) -> Result<Option<(Surface, bool)>> {
    let ends = curve.ends(k)?;
    let (start_dist, _) = line_point_distance(base_pt, axis, ends.start);
    let (end_dist, _) = line_point_distance(base_pt, axis, ends.end);

    if curve.is_linear(k, EFF_ZERO, false)?.linear {
        let start_h = line_closest_point(base_pt, axis, ends.start);
        let end_h = line_closest_point(base_pt, axis, ends.end);
        let height = end_h - start_h;
        // perpendicular to the axis: a plane, which the callers make
        if height.abs() <= tol {
            return Ok(None);
        }
        // from the end farther from the axis (the other may be the apex)
        let far = if start_dist >= end_dist {
            ends.start
        } else {
            ends.end
        };
        let Some(x) = radial(base_pt, axis, far, tol) else {
            return Ok(None);
        };
        let y = axis.cross(x);
        if !in_half_plane(k, curve, base_pt, x, y, tol)? {
            return Ok(None);
        }
        // the generator line rises along the axis from the origin at the curve's low
        // end, never inside out (#1463: tangency-labs/smlib 9853e54's AnalyticSurface;
        // an inside-out cylinder's NURB is recognised with its axis reversed by
        // IsNurbSurfaceCylinder). A curve falling along the axis is laid out as the
        // reversed curve's B-spline (v from its end).
        let reversed = height < 0.0;
        let (low_h, bot, top) = if reversed {
            (end_h, end_dist, start_dist)
        } else {
            (start_h, start_dist, end_dist)
        };
        let inside_out = false;
        let origin = base_pt + axis * low_h;
        let cylinder = (start_dist - end_dist).abs() <= tol;
        // a cone lower than `Cone::is_nurb_surface_cone` recognises would not read back: the
        // caller keeps its own surface (tangency-labs/solidcraft#17085)
        if !cylinder && height.abs() < Cone::MIN_HEIGHT {
            return Ok(None);
        }
        let mut cone = if cylinder {
            Cone::new_cylinder_bounded(
                origin,
                x,
                y,
                bot,
                0.0,
                angle_deg,
                height.abs(),
                false,
                inside_out,
                false,
            )
        } else {
            Cone::new_bounded(
                origin,
                x,
                y,
                bot,
                top,
                0.0,
                angle_deg,
                height.abs(),
                false,
                inside_out,
                false,
            )
        };
        cone.make_nurb(k)?;
        return Ok(Some((Surface::from(cone), reversed)));
    }

    let Some((frame, radius, arc_start, arc_end)) = curve.is_arc(k, 8, tol)? else {
        return Ok(None);
    };
    let sweep = arc_end - arc_start;
    let is_arc = sweep > 0.0 && sweep <= 360.0 * (1.0 + EFF_ZERO);
    if !is_arc {
        return Ok(None);
    }
    let centre = frame.origin();
    let (centre_dist, _) = line_point_distance(base_pt, axis, centre);
    let interval = curve.natural_interval();
    let mid = curve.evaluate_point(k, interval.evaluate(0.5))?;
    let to_deg = 180.0 / PI;

    if centre_dist <= tol.max(axis_tol) {
        // a sphere: its meridian is the arc, in the plane of x and the axis
        let Some(x) = radial(base_pt, axis, mid, tol) else {
            return Ok(None);
        };
        let y = axis.cross(x);
        if !in_half_plane(k, curve, base_pt, x, y, tol)? {
            return Ok(None);
        }
        // the meridian rises from x towards the axis (x cross axis is -y)
        // #1490: never inside out (fork 9853e54 builds the sphere over its latitude
        // range); a falling meridian is laid out as the reversed arc's B-spline
        let rising = frame.z_axis().dot(-y) > 0.0;
        let mut centre = centre;
        let radius;
        let (low, high) = {
            // WR-471 (the fork's c4209ab, as its `AnalyticSurface`): the sphere centred on
            // the axis through the arc's two ends (the corners the neighbouring profile
            // edges share), not the arc's own circle, which misses both ends by up to
            // `axis_tol` and leaves a pole parallel of radius about sqrt(2 axis_tol R)
            // where the arc ends on the axis. Its centre's height h, from the arc
            // centre's, makes (a - h)^2 + r^2 the same at both ends; an end within
            // `axis_tol` of the axis (as the sweep takes its vertex) is the pole.
            let axial = |p: Point3| (p - base_pt).dot(axis);
            let radial = |p: Point3| {
                let d = p - base_pt;
                (d - d.dot(axis) * axis).length()
            };
            let (mut a0, mut a1) = (
                axial(ends.start) - axial(centre),
                axial(ends.end) - axial(centre),
            );
            let (r0, r1) = (radial(ends.start), radial(ends.end));
            let h = if (a1 - a0).abs() > axis_tol {
                0.5 * (a0 + a1) + 0.5 * (r1 - r0) * (r1 + r0) / (a1 - a0)
            } else {
                0.0
            };
            centre = base_pt + (axial(centre) + h) * axis;
            a0 -= h;
            a1 -= h;
            radius = 0.5 * ((a0 * a0 + r0 * r0).sqrt() + (a1 * a1 + r1 * r1).sqrt());
            let latitude = |a: f64, r: f64| {
                if r < axis_tol {
                    if a < 0.0 {
                        -90.0
                    } else {
                        90.0
                    }
                } else {
                    det::atan2(a, r) * to_deg
                }
            };
            let (lat0, lat1) = (latitude(a0, r0), latitude(a1, r1));
            // (smos_Min, smos_Max)
            (
                if lat0 < lat1 { lat0 } else { lat1 },
                if lat0 > lat1 { lat0 } else { lat1 },
            )
        };
        let inside_out = false;
        if high - low <= EFF_ZERO {
            return Ok(None);
        }
        let mut sphere = Sphere::new(
            k,
            centre,
            x,
            y,
            Extent2d::from_bounds(0.0, low, angle_deg, high),
            radius,
            SphereOptions {
                swap_uv: false,
                inside_out,
                circle_nurb: None,
            },
        )?;
        sphere.make_nurb(k)?;
        return Ok(Some((Surface::from(sphere), !rising)));
    }

    // a torus: its minor circle is the arc's, centred off the axis
    let Some(x) = radial(base_pt, axis, centre, tol) else {
        return Ok(None);
    };
    let y = axis.cross(x);
    if !in_half_plane(k, curve, base_pt, x, y, tol)? {
        return Ok(None);
    }
    let origin = base_pt + axis * line_closest_point(base_pt, axis, centre);
    let minor_angle = |p: Point3| {
        let d = p - centre;
        det::atan2(d.dot(axis), d.dot(x)) * to_deg
    };
    // #1490: never inside out (fork 9853e54's `CreateCanonical(.., FALSE, FALSE, ..)`
    // over the tube angle range from its low end); an arc falling round its minor
    // circle is laid out as the reversed arc's B-spline
    let rising = frame.z_axis().dot(-y) > 0.0;
    let start = if rising {
        minor_angle(ends.start)
    } else {
        minor_angle(ends.end)
    };
    let inside_out = false;
    let (low, high) = tube_range(start, sweep);
    // WR-552 (tangency-labs/smlib@c4e378d): a circle that reaches the axis to within the
    // caller's tolerance, as the sweep takes a vertex there to be on it, sweeps a horn
    // torus, its tube through the axis there. Swept as it lay (a hair inside, a spindle
    // torus; outside, a ring one), the minor circles crossed or missed the axis where the
    // topology collapses, and the face's loop there came out turned over. The snap moves
    // the surface by at most that difference, so the layout test below keeps it only when
    // the difference is within the fit tolerance (else the B-spline stays).
    let major = if (centre_dist - radius).abs() <= horn_tol {
        radius
    } else {
        centre_dist
    };
    let mut torus = Torus::new(
        k,
        origin,
        x,
        y,
        Extent2d::from_bounds(0.0, low, angle_deg, high),
        major,
        radius,
        TorusOptions {
            swap_uv: false,
            inside_out,
            circle_nurb: None,
        },
    )?;
    torus.make_nurb(k)?;
    Ok(Some((Surface::from(torus), !rising)))
}

/// What a surface of revolution's natural domain shows of its layout.
#[derive(Debug, Clone, Copy)]
struct Layout {
    /// The points at the corners `(umin, vmin)`, `(umin, vmax)`, `(umax, vmin)`,
    /// `(umax, vmax)`.
    corners: [Point3; 4],
    /// The tangent along `v` at `(umin, vmin)`.
    start_tangent: Vec3,
    /// The sign of the `u` tangent against the rotation about the axis, at the
    /// domain's centre.
    turn: f64,
}

impl Layout {
    /// The layout of `surface` about the axis through `base_pt` along unit `axis`.
    fn of(k: &Kernel, surface: &Surface, base_pt: Point3, axis: Vec3) -> Result<Self> {
        let d = surface.natural_uv_domain_with_nurb(k)?;
        let mut corners = [Point3::ZERO; 4];
        for (corner, (u, v)) in
            corners
                .iter_mut()
                .zip([(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)])
        {
            *corner = surface.evaluate_point(k, d.evaluate(u, v))?;
        }
        let flags = EvaluateFlags::default();
        let start = surface.evaluate(k, d.evaluate(0.0, 0.0), 0, 1, flags)?;
        let start_tangent = start
            .first()
            .and_then(|row| row.get(1))
            .copied()
            .unwrap_or(Vec3::ZERO);
        let centre = surface.evaluate(k, d.evaluate(0.5, 0.5), 1, 0, flags)?;
        let point = centre.first().and_then(|row| row.first()).copied();
        let du = centre.get(1).and_then(|row| row.first()).copied();
        let turn = match (point, du) {
            (Some(p), Some(du)) => du.dot(axis.cross(p - base_pt)).signum(),
            _ => 0.0,
        };
        Ok(Self {
            corners,
            start_tangent,
            turn,
        })
    }

    /// Whether this layout is `other`'s: the corners within `tol`, the start
    /// tangents the same way and the same, defined, sense of turn.
    fn matches(&self, other: &Self, tol: f64) -> bool {
        self.corners
            .iter()
            .zip(&other.corners)
            .all(|(a, b)| (*a - *b).length() <= tol)
            && self.same_orientation(other)
    }

    /// Whether this layout is oriented as `other`: the start tangents the same way and
    /// the same, defined, sense of turn.
    fn same_orientation(&self, other: &Self) -> bool {
        self.start_tangent.dot(other.start_tangent) > 0.0
            && self.turn != 0.0
            && self.turn == other.turn
    }
}

#[cfg(test)]
#[path = "analytic_revolution_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
