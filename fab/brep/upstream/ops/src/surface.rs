//! Patches bounded by curves: the Coons patch of four curves meeting end to end round one loop
//! (three: its degenerate case, one side collapsed to a corner) and the ruled surface between
//! two curves, each a new one-face sheet record whose sides are the curves themselves. The
//! curves are the record's ([`Curve`]), each over its natural range; the geometry is the
//! kernel's (`make_curves_compatible`, `BSplineSurface::create_coons_patch`,
//! `create_ruled_surface`), and so is every distance compared. Ops checks the inputs, turns the
//! curves to run end to end, sequences the kernel's calls and converts.

use solidcore::curve::curve::CurveKind;
use solidcore::curve::from_parameters::from_parameters;
use solidcore::geom::certified::Bounded;
use solidcore::geom::tol::{context_zone_tol_3d, SmallTopoType, USE_DEFAULT};
use solidcore::geom::vector3d::{Point3, Vec3};
use solidcore::kernel::Kernel;
use solidcore::nurbs::b_spline_curve::{BSplineCurve, Ends};
use solidcore::nurbs::b_spline_surface::{BSplineSurface, SurfParamType};
use solidcore::nurbs::n_sided::{n_sided as kernel_n_sided, NSidedRefusal, MAX_SIDES, MIN_SIDES};
use solidcore::primitive::api_curve_ops::make_curves_compatible;
use solidcore::query::api_queries::point_distance;
use solidcore::surface::surface::Surface;
use solidcore::topology::brep::p3::new_brep;
use solidcore::topology::brep::p4::stitch_faces;
use solidcore::topology::brep::sheet::{coons_patch_of_loop, face_on};
use solidcore::topology::Brep;
use solidcore::SolidError;
use solidcore_record::brep::{Brep as Record, Curve, Natural};

use crate::body::{finish, Body, Expect};
use crate::error::status;
use crate::session::run;
use crate::sweep::{coord_ok, CURVE_MAX_POINTS};
use crate::{Error, Result};

/// A call's own refusal, else the value: as the kernel's calls answer inside [`run`].
pub(crate) type Out<T> = std::result::Result<T, Error>;

/// A call's own refusal inside a kernel call.
macro_rules! refused {
    ($e:expr) => {
        match $e {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        }
    };
}

fn point(p: [f64; 3]) -> Point3 {
    Vec3::new(p[0], p[1], p[2])
}

/// A kernel refusal of the arguments as [`Error::Argument`], any other error as its status.
fn argument_or_status(e: SolidError) -> Error {
    match e {
        SolidError::InvalidInput { .. } => Error::Argument,
        e => status(e),
    }
}

/// `curve` over its natural range as the kernel's B-spline: a line from its start to its end,
/// a polyline over all its segments, a spline over its knots' domain. A circle, an ellipse
/// (no ends of their own) and a traced intersection curve are refused.
fn spline(k: &Kernel, curve: &Curve) -> solidcore::Result<Out<BSplineCurve>> {
    let count = match curve {
        Curve::Line { start, end } => {
            if !coord_ok(start) || !coord_ok(end) {
                return Ok(Err(Error::Argument));
            }
            return Ok(
                BSplineCurve::create_line_segment(3, point(*start), point(*end))
                    .map_err(argument_or_status),
            );
        }
        Curve::Polyline { points } | Curve::Spline { points, .. } => points.len(),
        Curve::RationalSpline { homogeneous, .. } => homogeneous.len(),
        Curve::Circle { .. } | Curve::Ellipse { .. } | Curve::SurfaceIntersection { .. } => {
            return Ok(Err(Error::Argument));
        }
    };
    if count > CURVE_MAX_POINTS {
        return Ok(Err(Error::Argument));
    }
    let Natural::Range(lo, hi) = curve.natural() else {
        return Ok(Err(Error::Argument));
    };
    let Ok(record) = solidcore_convert::curve(curve) else {
        return Ok(Err(Error::Argument));
    };
    let made = match from_parameters(k, &record, [lo, hi]) {
        Ok(made) => made,
        Err(SolidError::InvalidInput { .. }) => return Ok(Err(Error::Argument)),
        Err(e) => return Err(e),
    };
    Ok(match made.curve.kind() {
        CurveKind::BSpline(b) => Ok(b.clone()),
        _ => Err(Error::Argument),
    })
}

/// Each record curve as the kernel's B-spline ([`spline`]).
pub(crate) fn splines(k: &Kernel, curves: &[Curve]) -> solidcore::Result<Out<Vec<BSplineCurve>>> {
    let mut out = Vec::new();
    for c in curves {
        out.push(refused!(spline(k, c)?));
    }
    Ok(Ok(out))
}

/// The kernel's distance between `a` and `b`, with the bound on its rounding.
fn apart(a: Point3, b: Point3) -> solidcore::Result<Bounded> {
    let d = point_distance(a, b)?;
    Ok(Bounded {
        value: d.value,
        bound: d.bound,
    })
}

/// Which end of a curve with `ends` is proved within `tol` of `p` (`false` its start, `true`
/// its end; the start where both are), else how far the nearer end is.
fn end_at(p: Point3, ends: &Ends, tol: f64) -> solidcore::Result<std::result::Result<bool, f64>> {
    let (start, end) = (apart(p, ends.start)?, apart(p, ends.end)?);
    Ok(if start.at_most(tol).is_yes() {
        Ok(false)
    } else if end.at_most(tol).is_yes() {
        Ok(true)
    } else if end.value < start.value {
        Err(end.value)
    } else {
        Err(start.value)
    })
}

/// `c` running the other way over the same interval (the kernel's reversal).
fn reverse(c: &mut BSplineCurve) -> solidcore::Result<()> {
    let interval = c.natural_interval();
    c.reverse_parameterization(&interval).map(|_| ())
}

/// `curves`, in their order, each turned to run from where the one before it ends, round one
/// loop: the first runs towards an end of the second, and every end meets the next curve's
/// start (the last's the first's) within `tol`, as the kernel's distance proves. A join not
/// proved is [`Error::BoundaryGap`].
fn looped(curves: &mut [BSplineCurve], tol: f64) -> solidcore::Result<Out<()>> {
    let (Some(first), Some(second)) = (curves.first(), curves.get(1)) else {
        return Ok(Err(Error::Argument));
    };
    let (a, b) = (first.ends()?, second.ends()?);
    match (end_at(a.end, &b, tol)?, end_at(a.start, &b, tol)?) {
        (Ok(_), _) => {}
        (Err(_), Ok(_)) => {
            if let Some(first) = curves.first_mut() {
                reverse(first)?;
            }
        }
        (Err(g), Err(h)) => {
            let gap = if h < g { h } else { g };
            return Ok(Err(Error::BoundaryGap { join: 0, gap }));
        }
    }
    let (mut end, start) = match curves.first() {
        Some(c) => {
            let e = c.ends()?;
            (e.end, e.start)
        }
        None => return Ok(Err(Error::Argument)),
    };
    for (i, c) in curves.iter_mut().enumerate().skip(1) {
        match end_at(end, &c.ends()?, tol)? {
            Ok(false) => {}
            Ok(true) => reverse(c)?,
            Err(gap) => {
                return Ok(Err(Error::BoundaryGap {
                    join: i.saturating_sub(1),
                    gap,
                }));
            }
        }
        end = c.ends()?.end;
    }
    let closing = apart(end, start)?;
    if !closing.at_most(tol).is_yes() {
        return Ok(Err(Error::BoundaryGap {
            join: curves.len().saturating_sub(1),
            gap: closing.value,
        }));
    }
    Ok(Ok(()))
}

/// A sheet of one face on `surface`, over its whole natural box.
pub(crate) fn sheet(k: &mut Kernel, surface: BSplineSurface) -> solidcore::Result<Out<Brep>> {
    sheet_starting(k, surface, None)
}

/// [`sheet`], its loop starting at the edge on side `first` of the box when given (the kernel's
/// `start_at_side`): a sheet made again on an edited surface lists its edges as the one it
/// replaces did.
pub(crate) fn sheet_starting(
    k: &mut Kernel,
    surface: BSplineSurface,
    first: Option<solidcore::surface::side::BoxSide>,
) -> solidcore::Result<Out<Brep>> {
    sheet_surface(k, Surface::from(surface), first)
}

fn sheet_surface(
    k: &mut Kernel,
    surface: Surface,
    first: Option<solidcore::surface::side::BoxSide>,
) -> solidcore::Result<Out<Brep>> {
    let mut b = new_brep(k, USE_DEFAULT, USE_DEFAULT)?;
    let bx = surface.natural_uv_domain_with_nurb(k)?;
    let f = face_on(k, &mut b, surface, &bx)?;
    b.refresh_cached_topology();
    if let Some(first) = first {
        solidcore::topology::brep::sheet::start_at_side(k, &mut b, f, first)?;
    }
    finish(k, b, Expect::FACES)
}

/// A new body's record.
pub(crate) fn record(made: Result<Out<Brep>>) -> Result<Record> {
    Body::new(made??).to_record().map(|(r, _)| r)
}

/// `a` and `b` made compatible, exactly: one degree (the higher, by degree elevation), one
/// parameter range (`[0, 1]` when theirs differ, by a linear change of parameter) and one knot
/// vector (by knot insertion), each curve's shape unchanged (the kernel's
/// `make_curves_compatible`).
fn compatible(a: BSplineCurve, b: BSplineCurve) -> solidcore::Result<[BSplineCurve; 2]> {
    let mut pair = [a, b];
    make_curves_compatible(&mut pair)?;
    Ok(pair)
}

/// The patch bounded by `curves`, which meet end to end round one loop in the order given
/// (each may run either way: it is turned to run on from the one before).
///
/// Four curves bound the bilinear Coons patch of its four sides, one face. Opposite sides are
/// first made compatible (one degree, parameter range and knot vector each pair, exactly), so
/// the patch's sides are the four curves themselves: the patch at the side of one curve is that
/// curve, point for point at the same fraction of its range (a rational curve, an arc, stays the
/// same curve but not the same parameter: the kernel gives the four common end weights). Three curves bound the same patch
/// with its fourth side collapsed to the point where the third curve meets the first (a
/// degenerate Coons patch: one side of its box is that corner). Five or more bound the
/// certified n-sided fill ([`n_sided`]), whose certificate this drops. Each curve is taken over its
/// natural range (a line from its start to its end, a spline over its knots' domain).
///
/// The ends must meet within the model's zone tolerance: the kernel's tolerance within which
/// two points are one point of the model (`context_zone_tol_3d`), compared with the kernel's
/// distance between the ends and the bound on its rounding, so a join is taken only where it is
/// proved. The patch's corners are the middles of the ends that meet there, within that
/// tolerance of each curve's end.
///
/// # Errors
/// [`Error::Argument`] for fewer than three curves, or a curve refused (a circle, an ellipse, a
/// traced intersection curve, numbers the kernel refuses); [`Error::BoundaryGap`] for curves
/// that do not meet; for five or more, those of [`n_sided`]; the kernel's status.
pub fn boundary(curves: &[Curve]) -> Result<Record> {
    if curves.len() < 3 {
        return Err(Error::Argument);
    }
    if curves.len() > 4 {
        return n_sided(curves).map(|(sheet, _)| sheet);
    }
    record(run("surface::boundary", |k| {
        let mut sides = refused!(splines(k, curves)?);
        let tol = context_zone_tol_3d(k, None, SmallTopoType::NormalSize);
        refused!(looped(&mut sides, tol)?);
        // c0 runs P0 to P1, c1 P1 to P2, c2 P2 to P3 and c3 P3 to P0 (three curves: c2 runs P2
        // to P0, and the fourth side stays at P0). The kernel's sides, in its order: P0 to P1 and
        // P3 to P2 (running in u, at v min and max), P0 to P3 and P1 to P2 (running in v, at u
        // min and max).
        match coons_patch_of_loop(sides, tol) {
            Ok(s) => sheet(k, s),
            Err(e) => Ok(Err(status(e))),
        }
    }))
}

/// The n-sided patch bounded by `curves` (three or more, meeting end to end round one loop in
/// the order given, each turned to run on from the one before, as [`boundary`] takes them): the
/// kernel's fill, N four-sided faces round a centre, each bounded by halves of two of the curves
/// and two inner curves from their middles to the centre, stitched into one sheet; and the
/// certified bound within which every curve is the sheet's boundary (`solidcore::nurbs::n_sided`).
/// The faces meet along the inner curves within the model's zone tolerance (G0, certified);
/// tangency across them is the fill's aim, within its angle tolerance, not certified.
///
/// # Errors
/// As [`boundary`] for the curves and their joins; [`Error::Unsupported`] for a rational curve
/// (an arc: the fill takes polynomial curves) or more than 64 curves; [`Error::PastTolerance`]
/// for a boundary or an inner join not proved within the zone tolerance; the kernel's status.
pub fn n_sided(curves: &[Curve]) -> Result<(Record, f64)> {
    if curves.len() < MIN_SIDES {
        return Err(Error::Argument);
    }
    if curves.len() > MAX_SIDES {
        return Err(Error::Unsupported(
            "an n-sided patch of more than 64 curves",
        ));
    }
    let mut bound = None;
    let made = run("surface::n_sided", |k| {
        let mut sides = refused!(splines(k, curves)?);
        let tol = context_zone_tol_3d(k, None, SmallTopoType::NormalSize);
        refused!(looped(&mut sides, tol)?);
        match kernel_n_sided(&sides, tol)? {
            Ok(fill) => {
                bound = Some(fill.bound);
                sheet_of(k, fill.patches)
            }
            Err(NSidedRefusal::Rational) => Ok(Err(Error::Unsupported(
                "a rational curve bounding an n-sided patch",
            ))),
            Err(NSidedRefusal::PastTolerance { bound }) => Ok(Err(Error::PastTolerance { bound })),
            Err(NSidedRefusal::Joins { gap }) => Ok(Err(Error::PastTolerance { bound: gap })),
        }
    });
    let sheet = record(made)?;
    Ok((sheet, bound.ok_or(Error::Exception)?))
}

/// A sheet of one face on each of `patches`, over its whole natural box, stitched along the
/// sides they share.
fn sheet_of(k: &mut Kernel, patches: Vec<BSplineSurface>) -> solidcore::Result<Out<Brep>> {
    let mut b = new_brep(k, USE_DEFAULT, USE_DEFAULT)?;
    for s in patches {
        let s = Surface::from(s);
        let bx = s.natural_uv_domain_with_nurb(k)?;
        face_on(k, &mut b, s, &bx)?;
    }
    b.refresh_cached_topology();
    let tol = b.tolerance();
    if let Err(e) = stitch_faces(k, &mut b, tol, None, false) {
        return Ok(Err(status(e)));
    }
    b.refresh_cached_topology();
    finish(k, b, Expect::FACES)
}

/// The ruled surface between `a` and `b`, one face: `S(s, t) = (1 - t) a(s) + t b(s)`, `s` the
/// same fraction of each curve's natural range (the two first made compatible, exactly, as in
/// [`boundary`]), `t` from 0 on `a` to 1 on `b`. So the surface's sides are the two curves
/// themselves. With `reversed`, `b` runs the other way first (its end is joined to `a`'s start).
///
/// # Errors
/// [`Error::Argument`] for a curve refused (as [`boundary`]); [`Error::Refused`] when the
/// resulting ruled surface has a flat corner that the body check would reject; the kernel's
/// status.
pub fn ruled(a: &Curve, b: &Curve, reversed: bool) -> Result<Record> {
    record(run("surface::ruled", |k| {
        let a = refused!(spline(k, a)?);
        let mut b = refused!(spline(k, b)?);
        if reversed {
            reverse(&mut b)?;
        }
        let [a, b] = compatible(a, b)?;
        match BSplineSurface::create_ruled_surface(&a, &b, SurfParamType::V) {
            Ok(s) => {
                let surf = Surface::from(s);
                if surf
                    .flat_corners(k, solidcore::geom::tol::ANG_TOL_DEG, false)?
                    .flags
                    != 0
                {
                    return Ok(Err(Error::Refused {
                        operation: "surface::ruled",
                        reason: "ruled surface has a flat corner",
                    }));
                }
                sheet_surface(k, surf, None)
            }
            Err(e) => Ok(Err(status(e))),
        }
    }))
}

/// `sheet` turned over ([`Body::turn_over`], `SmFace::SwapUV` on each face): each face's normal
/// is the other way, its surface's u and v swapped (a spline's net transposed, its box and
/// pcurves swapped to match), each face used in its shell as it was, the edges the same edges.
/// Returns the turned record and, for each record edge of `sheet`, its index in it: the record
/// numbers edges by its canonical walk, which a turned face's loops take the other way round, so
/// picks and history held by edge index go through this map. Turning a sheet over twice gives it
/// back.
///
/// # Errors
/// [`Error::Unsupported`] for a body with a closed shell (turned over, it would be inside out);
/// those of [`Body::from_record`] and [`Body::turn_over`].
pub fn reverse_sheet(sheet: &Record) -> Result<(Record, Vec<u32>)> {
    let (body, order) = Body::from_record(sheet, true)?;
    let turned = body.turn_over(&order)?;
    Ok((turned.record, turned.edges))
}

#[cfg(test)]
// The tests check against a sphere's radius; ops itself computes none.
#[allow(clippy::disallowed_methods)]
#[path = "surface_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
