//! A face on a curved surface extended past one of its edges by growing its trim within the
//! surface ([`extend_trim_on_surface`]), the surface continued past its parameter box where the
//! grown trim needs it.
//!
//! Not upstream. [`super::extend_trim`]'s construction carried onto a curved surface, its
//! straight lines the surface's geodesics:
//! - The picked edge moves `distance` outward across the surface: to its geodesic offset
//!   ([`geodesic_offset`]), each point the end of the geodesic of length `distance` that leaves
//!   the edge square to it, away from the face (the side the face's outer loop does not wind
//!   round, its winding the kernel's [`compute_loop_orientation_3d`]). An edge is offset piece
//!   by piece between its knots (a rational circle's quarters, a cubic's simple knots: the
//!   offset's interpolant converges slowly across any of them); one whose pieces' offsets do
//!   not meet (a corner within the edge) is refused.
//! - Each neighbouring edge is carried on along the geodesic leaving its end along its end
//!   tangent ([`geodesic_from`]: on a plane a straight line, as [`super::extend_trim`] carries
//!   it; on a cylinder a ruling, a circle or a helix) to where it meets the moved edge carried
//!   on past its ends, each end along the geodesic leaving it along its own direction there:
//!   the moved edge's end where the line touches it, else where the line crosses the moved
//!   edge, else where it crosses its continuation (the moved edge then carried on to the corner
//!   by a new edge). The geodesics are [`REACH`] times the distance long, or as far as the
//!   surface they run on reaches: a corner farther away is not found. A straight neighbour
//!   whose carried piece is straight too (a ruling) is lengthened; any other is kept and its
//!   carried piece added as an edge of its own. Every other edge and every inner loop is kept.
//!   A grown trim that crosses the face's own outline is refused.
//! - The surface is continued past each side of its parameter box the grown trim's new curves
//!   cross, as `how` says, by the kernel's one entry for that ([`Surface::extended_sides`]: a
//!   side the surface closes across or that is a point is left, a cone, sphere or torus is
//!   continued as itself whatever the continuity asked, a side refused naming a shorter distance
//!   is continued that far). Which sides is found on the surface continued as itself [`GROWTH`]
//!   times the distance past every side: the trim is grown there first and its new curves
//!   sampled against the box. The sides crossed are continued as far as that. A Tangent or
//!   Curvature trim is then grown again on the surface continued as asked (and on past that as
//!   itself, where only the geodesics that find its corners run). A side the trim is then
//!   found to pass as well is continued too: every trim is refused only if it runs past a side
//!   already continued.
//! - The face is built again on that surface from its loops' 3D curves (its pcurves the face
//!   constructor's drops of them), facing the way the old face did (turned over,
//!   [`face_p1::turn_over`], where the surface's normal turned), and the result is checked
//!   valid.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use crate::curve::curve::p2::CurveKind;
use crate::curve::curve::Curve;
use crate::curve::geodesic_offset::{
    geodesic_end, geodesic_from, geodesic_offset, geodesic_offset_between, GeodesicError, Overrun,
    Side,
};
use crate::error::{Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::global_solver::SolverOperation;
use crate::geom::tol::USE_DEFAULT;
use crate::intersect::api_intersectors::intersect_curves;
use crate::kernel::Kernel;
use crate::math::{Point2, Point3, Vec3};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_curve_n_lib::TrimMode;
use crate::nurbs::b_spline_surface_n_lib::p2::{EvaluateFlags, OrientType};
use crate::query::curve_surface_gap::curve_surface_gap_bound_within;
use crate::surface::extend::{Continuity, ExtendRefusal, SideExtension};
use crate::surface::side::BoxSide;
use crate::surface::surface::p2::SurfaceKind;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::Surface;
use crate::topology::brep::p3::new_brep;
use crate::topology::brep::validation::{check_brep_with_keys, CheckLevel};
use crate::topology::face::p1 as face_p1;
use crate::topology::face::p2 as fp2;
use crate::topology::face::p3::compute_loop_orientation_3d;
use crate::topology::loopuse::{self, notify_ref};
use crate::topology::{Brep, EdgeId, FaceId};

use super::{
    build_into, first_crossing, is_straight, loops_of, segment, Built, Grown, NewCurve,
    TrimExtension, Use,
};

const OP: &str = "topology::brep::trim_extend::extend_trim_on_surface";

/// How long, as a multiple of the distance, the geodesics are that a neighbour and the moved
/// edge's ends are carried along to find a corner. A neighbour meeting the moved edge at an
/// angle `a` meets it `distance / sin a` from where it leaves the face, so 2 finds every corner
/// whose neighbour meets the moved edge at 30 degrees or more; the moved edge's end carried on
/// to a neighbour that leans out the same way runs the same length.
pub const REACH: f64 = 2.0;

/// How far past every side of its box, as a multiple of the distance, the surface is continued
/// to grow the trim on: the moved edge lies within the distance of the face across the surface,
/// and each geodesic finding a corner within [`REACH`] times it from there, so `1 + REACH`.
pub const GROWTH: f64 = 1.0 + REACH;

/// Points sampled along each new curve of the grown trim, its ends included (33), to find the
/// sides of the box it crosses: a curve bulging past a side between two samples by less than
/// its sag there, `(L / 32)^2 / (8 r)` for a curve `L` long curving at radius `r`, is missed.
const SAMPLES: u32 = 32;

/// A proved bound on how far `piece` (a moved edge's piece, [`offset_by_pieces`]) strays from `s`
/// over `dom` ([`curve_surface_gap_bound_within`], held to `tol`: past it, infinite), or `None`
/// where it is not enclosed: a kernel that skips its proofs ("Certify geometry" off), a
/// procedural blend (its net, which the bound reads, only approximates the definition it
/// evaluates by), a surface with no net the bound takes, or a piece the bisection cannot
/// close. Each `None` is counted ([`Kernel::moved_edges_unproved`]).
fn moved_edge_gap(
    k: &Kernel,
    s: &Surface,
    dom: &Extent2d,
    piece: &BSplineCurve,
    tol: f64,
) -> Result<Option<f64>> {
    let mut own = s;
    while let SurfaceKind::OffsetSurface(o) = own.kind() {
        own = o.base_surface();
    }
    let gap = if k.uncertified() || matches!(own.kind(), SurfaceKind::ProceduralBlend(_)) {
        None
    } else {
        let span = piece.natural_interval();
        curve_surface_gap_bound_within(
            k,
            s,
            dom,
            piece,
            [span.min(), span.max()],
            GAP_BOUND_FLOOR * tol,
            [tol, tol],
            true,
        )?
    };
    if gap.is_none() {
        k.work_counters.add_moved_edge_unproved();
    }
    Ok(gap)
}

/// The fraction of the tolerance below which the proved bound on a moved edge's distance from
/// its surface stops tightening ([`offset_by_pieces`]: the bound is held to the tolerance, so a
/// hundredth of it is the scale asked).
const GAP_BOUND_FLOOR: f64 = 1.0e-2;

fn unsupported(reason: &'static str) -> SolidError {
    SolidError::Unsupported {
        operation: OP,
        reason,
    }
}

/// The grown outer loop: its curves in order, and which of them are new.
struct Trim {
    /// The outer loop's curves, in the loop's order.
    outer: Vec<NewCurve>,
    /// The places in `outer` of the curves made for it (the moved edge, the lengthened
    /// neighbours, the carried and added pieces): where the trim has grown.
    fresh: Vec<usize>,
}

impl Trim {
    /// The new curves.
    fn fresh(&self) -> impl Iterator<Item = &Curve> {
        self.fresh
            .iter()
            .filter_map(|&i| self.outer.get(i).map(|c| &c.curve))
    }
}

/// An extension of the trim refused as too long for the face, `refusal` saying why: no
/// distance is named (the route measures none that works; a shorter one may).
fn too_long(refusal: ExtendRefusal) -> SolidError {
    SolidError::ExtendRefused {
        operation: OP,
        refusal,
        distance: None,
    }
}

/// A refusal of the offsets and geodesics as this extension's: an overrun, by its variant, is
/// the distance too long ([`too_long`]: it folds, or leaves the surface); any other is the
/// kernel's as it is.
fn overran(e: GeodesicError) -> SolidError {
    match e {
        GeodesicError::Overrun(Overrun::Folds) => too_long(ExtendRefusal::Folds),
        GeodesicError::Overrun(Overrun::Leaves) => too_long(ExtendRefusal::LeavesSurface),
        GeodesicError::Kernel(e) => e,
    }
}

/// Face `f` of `b`, on a curved surface (not a plane: [`super::extend_trim`] grows a plane's
/// trim), with its edge `e` (on its outer loop) moved `distance` outward across the surface
/// and its neighbouring edges carried along their geodesics to meet it, the surface continued
/// past its box as `how` says where the new trim needs it (module docs), as a new one-face body.
/// `b` is unchanged.
///
/// # Errors
///
/// - `ExtendRefused`, naming no distance, for a distance too long for the face: the picked
///   edge's geodesic offset folds over itself (the distance past the edge's radius of curvature
///   on the surface, [`ExtendRefusal::Folds`]); it or a carrying geodesic leaves the surface past
///   a side that cannot be continued ([`ExtendRefusal::LeavesSurface`], both told by
///   their [`Overrun`] variant); the grown trim runs past the surface's continuation
///   ([`ExtendRefusal::PastContinuation`]) or crosses the face's own outline
///   ([`ExtendRefusal::CrossesOutline`]);
/// - `InvalidInput`: a distance not finite and positive; `e` not an edge of `f`'s outer loop;
///   the picked edge's geodesic offset refused otherwise ([`geodesic_offset`]: the surface is
///   singular on its way);
/// - `Unsupported`: a plane, a vertex loop, an outer loop of fewer than three edges, an edge the
///   outer loop runs along twice (a seam), a face whose outer loop does not run round it
///   counter-clockwise about its normal, a picked edge with a corner within it, a neighbour
///   that never meets the moved edge within [`REACH`] times the distance (parallel to it, or at
///   a shallow angle), neighbours that meet the moved edge the wrong way round, a grown trim
///   that the kernel's check refuses; a moved edge proved farther than the body's tolerance
///   from the surface;
/// - `NotConverged`: the offset or a geodesic not within a tenth of the body's tolerance;
/// - those of the extension ([`Surface::extended_sides`], refused past a pole, an apex or a
///   full turn, or a weight that vanishes), of the lifts, the intersections and the face
///   constructor.
pub fn extend_trim_on_surface(
    k: &mut Kernel,
    b: &Brep,
    f: FaceId,
    e: EdgeId,
    distance: f64,
    how: Continuity,
) -> Result<TrimExtension> {
    trim_on_surface(k, b, f, e, distance, how, true)
}

/// [`extend_trim_on_surface`], but refused as past the surface's continuation where the grown
/// trim passes a side the first look did not tell: for a caller with another route for the face,
/// whose result there stays what it was.
///
/// # Errors
/// Those of [`extend_trim_on_surface`].
pub fn extend_trim_past_the_sides_told(
    k: &mut Kernel,
    b: &Brep,
    f: FaceId,
    e: EdgeId,
    distance: f64,
    how: Continuity,
) -> Result<TrimExtension> {
    trim_on_surface(k, b, f, e, distance, how, false)
}

/// [`extend_trim_on_surface`]; `further`: a side the first look did not tell is continued too.
fn trim_on_surface(
    k: &mut Kernel,
    b: &Brep,
    f: FaceId,
    e: EdgeId,
    distance: f64,
    how: Continuity,
    further: bool,
) -> Result<TrimExtension> {
    if !(distance.is_finite() && distance > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a distance not finite and positive",
        ));
    }
    let own = b
        .face(f)?
        .surface
        .as_ref()
        .ok_or_else(|| SolidError::invalid_input(OP, "a face without a surface"))?
        .clone();
    if own.reaches_past_trims() {
        return Err(unsupported(
            "a plane, whose trim grows within the plane (`extend_trim`)",
        ));
    }
    let tol = b.tolerance();
    let whole = own.natural_uv_domain_with_nurb(k)?;
    let loops = loops_of(k, b, f)?;
    let outer = loops
        .first()
        .ok_or_else(|| SolidError::invalid_input(OP, "a face without loops"))?;
    let Some(at) = outer.iter().position(|u| u.edge == e) else {
        return Err(SolidError::invalid_input(
            OP,
            "an edge not on the face's outer loop",
        ));
    };
    if outer.iter().filter(|u| u.edge == e).count() > 1 {
        return Err(unsupported(
            "an edge the outer loop runs along twice (a seam): the face lies on both its sides",
        ));
    }
    if outer.len() < 3 {
        return Err(unsupported("an outer loop of fewer than three edges"));
    }
    // the face's side: its upward use's sense against the surface's normal
    let old_same = match fp2::upward_faceuse(b, f)? {
        Some(fu) => b.faceuse(fu)?.orientation == OrientType::Same,
        None => true,
    };
    // the face lies to its outer loop's left about the surface's normal where the loop winds
    // counter-clockwise about it
    let left = winds_left(k, b, f, old_same)?;

    // the sides the grown trim crosses, found on the surface continued as itself
    let probe = grown(
        k,
        &own,
        &BoxSide::ALL,
        Continuity::Natural,
        GROWTH * distance,
    )?;
    let trial = trimmed(k, &probe, &own, &whole, outer, at, distance, left, tol)?;
    let crossed = sides_crossed(k, &own, &whole, trial.fresh(), tol)?;
    let (on, trim) = if crossed.is_empty() {
        // within the box the continued surface is the face's own, bit for bit
        (own.clone(), trial)
    } else {
        // each side crossed continued as asked as far as the probe's
        let mut sides = crossed;
        loop {
            let on = grown(k, &own, &sides, how, GROWTH * distance)?;
            // continued as itself, the surface past the sides crossed is the probe's
            let again = if how == Continuity::Natural {
                None
            } else {
                // the geodesics the corners are found on run on past it: there the surface
                // continued on as itself (the face does not reach it)
                let work = grown(
                    k,
                    &on,
                    &BoxSide::ALL,
                    Continuity::Natural,
                    GROWTH * distance,
                )?;
                Some(trimmed(
                    k, &work, &own, &whole, outer, at, distance, left, tol,
                )?)
            };
            let on_whole = on.natural_uv_domain_with_nurb(k)?;
            let fresh = again.as_ref().unwrap_or(&trial).fresh();
            let past = sides_crossed(k, &on, &on_whole, fresh, tol)?;
            if past.is_empty() {
                break (on, again.unwrap_or(trial));
            }
            // past a side already continued: the continuation is too short. Another side is
            // one the first look could not tell ([`sides_crossed`]), continued too
            if !further || past.iter().any(|side| sides.contains(side)) {
                return Err(too_long(ExtendRefusal::PastContinuation));
            }
            sides.extend(past);
        }
    };
    if crosses_itself(k, &trim, tol)? {
        return Err(too_long(ExtendRefusal::CrossesOutline));
    }

    // the face facing the way the old one did: its upward use's sense against the surface's
    // normal, as the old face's was against the old surface's
    let middle = middle_of(k, outer.get(at))?;
    let flip = normal_at(k, &on, &on.natural_uv_domain_with_nurb(k)?, middle)?
        .dot(normal_at(k, &own, &whole, middle)?)
        < 0.0;

    let mut curves = trim.outer;
    let mut counts = vec![curves.len()];
    for l in loops.into_iter().skip(1) {
        counts.push(l.len());
        for u in l {
            curves.push(NewCurve {
                from: Some(u.edge),
                orientation: u.orientation(),
                curve: u.curve,
            });
        }
    }
    let domain = on.natural_uv_domain_with_nurb(k)?;
    let g = Grown {
        surface: on,
        domain,
        counts,
        curves,
        tol,
    };
    let mut nb = new_brep(k, USE_DEFAULT, USE_DEFAULT)?;
    nb.set_tolerance(tol);
    let Built { face, edges, added } = build_into(k, &mut nb, g)?;
    // built facing the surface's normal (`build_into`): turned over (its surface's u and v
    // swapped) where that is not the way the old face faced
    if old_same == flip {
        face_p1::turn_over(k, &mut nb, face)?;
        nb.refresh_cached_topology();
    }
    let check = check_brep_with_keys(k, &mut nb, CheckLevel::Level2, &notify_ref)?;
    if !check.is_valid() {
        return Err(unsupported(
            "the extended trim crosses the face's other edges or is not valid",
        ));
    }
    Ok(TrimExtension {
        brep: nb,
        face,
        edges,
        added,
    })
}

/// The point halfway along use `u`'s interval.
fn middle_of(k: &Kernel, u: Option<&Use>) -> Result<Point3> {
    let u = u.ok_or_else(|| SolidError::invalid_input(OP, "the picked edge"))?;
    u.curve.evaluate_point(k, u.interval.evaluate(0.5))
}

/// The foot of `p` on `s` over `dom`.
fn foot(k: &Kernel, s: &Surface, dom: &Extent2d, p: Point3) -> Result<(Point2, f64)> {
    let d = s.drop_point::<NoObject>(k, p, dom, &DropPointOptions::default())?;
    if !d.success {
        return Err(unsupported(
            "a point of the trim with no foot on its surface",
        ));
    }
    Ok((d.result_uv, d.gap))
}

/// `S_u` and `S_v` at `uv`.
fn tangents(k: &Kernel, s: &Surface, uv: Point2) -> Result<(Vec3, Vec3)> {
    let d = s.evaluate(k, uv, 1, 1, EvaluateFlags::default())?;
    let at = |i: usize, j: usize| -> Result<Vec3> {
        d.get(i)
            .and_then(|r| r.get(j))
            .copied()
            .ok_or_else(|| SolidError::invalid_input(OP, "a surface's derivatives"))
    };
    Ok((at(1, 0)?, at(0, 1)?))
}

/// The unit normal `S_u x S_v` of `s` (over `dom`) at the foot of `p`.
fn normal_at(k: &Kernel, s: &Surface, dom: &Extent2d, p: Point3) -> Result<Vec3> {
    let (uv, _) = foot(k, s, dom, p)?;
    let (su, sv) = tangents(k, s, uv)?;
    su.cross(sv)
        .unitize()
        .map_err(|_| unsupported("a surface singular at the picked edge"))
}

/// Whether face `f`'s outer loop, as its upward use runs it, winds counter-clockwise about its
/// surface's normal `S_u x S_v` (the kernel's [`compute_loop_orientation_3d`] of the loop's
/// primary use, read for the upward use's): the face then lies to the loop's left about it.
/// `old_same`: the upward use runs with the surface's normal. A face is valid only with its
/// outer loop counter-clockwise about its own normal (the upward use's); any other is refused.
fn winds_left(k: &Kernel, b: &Brep, f: FaceId, old_same: bool) -> Result<bool> {
    let l = *fp2::outer_loops(b, f)?
        .first()
        .ok_or_else(|| SolidError::invalid_input(OP, "a face without an outer loop"))?;
    let (primary, _) = loopuse::loop_loopuses(b, l)?;
    let upward = fp2::upward_faceuse(b, f)?;
    let on_upward = upward.is_some() && loopuse::faceuse(b, primary)? == upward;
    let ccw = match compute_loop_orientation_3d(k, b, f, l, None)? {
        OrientType::Same => on_upward,
        OrientType::Opposite => !on_upward,
        OrientType::Unknown => {
            return Err(unsupported(
                "a face whose outer loop's winding round it cannot be decided",
            ))
        }
    };
    if ccw != old_same {
        return Err(unsupported(
            "a face whose outer loop does not run round it counter-clockwise about its normal",
        ));
    }
    Ok(ccw)
}

/// `s` continued past each side of `sides` by `distance` as `how` says, by the kernel's one
/// entry for it ([`Surface::extended_sides`]: a side that closes or is a point left, a cone,
/// sphere or torus continued by its own net); where it refuses naming a shorter distance every
/// side reaches, continued that far (the grown trim is checked against it). An analytic source
/// (a plane, cone, sphere, torus, surface of revolution or extrusion, a ball patch, or an
/// offset of one) is given back its analytic kind where it has one
/// ([`Surface::copy_and_add_analytics`], as the extension past a whole side is). Any other (a
/// B-spline) is given back as extended: the recogniser only samples it
/// ([`crate::surface::plane::Plane::is_nurb_surface_plane`]'s ten points, a 7 by 7 grid of
/// parameters), so a spline with a bump between the samples would come back a plane without it.
fn grown(
    k: &Kernel,
    s: &Surface,
    sides: &[BoxSide],
    how: Continuity,
    distance: f64,
) -> Result<Surface> {
    let e = match s.extended_sides(k, sides, how, distance) {
        Ok(e) => e,
        Err(SolidError::ExtendRefused {
            distance: Some(reach),
            ..
        }) if reach > 0.0 && reach < distance => s.extended_sides(k, sides, how, reach)?,
        Err(e) => return Err(e),
    };
    if analytic_source(s)
        && e.sides
            .iter()
            .any(|x| matches!(x, SideExtension::Extended(_) | SideExtension::UpToLimit(_)))
    {
        e.surface.copy_and_add_analytics(k)
    } else {
        Ok(e.surface)
    }
}

/// Whether `s` is of an analytic kind ([`grown`]): a plane, cone, sphere, torus, surface of
/// revolution or extrusion, a ball patch (a sphere's), or an offset of one.
fn analytic_source(s: &Surface) -> bool {
    match s.kind() {
        SurfaceKind::Plane(_)
        | SurfaceKind::Cone(_)
        | SurfaceKind::Sphere(_)
        | SurfaceKind::Torus(_)
        | SurfaceKind::SurfOfRevolution(_)
        | SurfaceKind::SurfOfExtrusion(_)
        | SurfaceKind::BallPatch(_) => true,
        SurfaceKind::OffsetSurface(o) => analytic_source(o.base_surface()),
        SurfaceKind::BSpline(_)
        | SurfaceKind::ProceduralBlend(_)
        | SurfaceKind::CurveBounded(_)
        | SurfaceKind::Step(_)
        | SurfaceKind::SrfInVolume(_) => false,
    }
}

/// The sides of `s`'s box `whole` that the points of `curves` pass: a point's foot on `s` over
/// the box past a side by more than the tolerance (in that side's parameter), or on the side
/// with the point more than the tolerance out across it (along the surface's derivative across
/// the side, outward). Distances across a side are measured square to the side: along the part
/// of the derivative across it square to the derivative along it (on a skewed parameterisation
/// the whole derivative runs partly along the side, and would read a point out across it as
/// nearer).
///
/// A point past a corner of a skewed box can have its foot on one of the two sides only, the
/// other then not told: it shows once that side is continued.
fn sides_crossed<'a>(
    k: &Kernel,
    s: &Surface,
    whole: &Extent2d,
    curves: impl Iterator<Item = &'a Curve>,
    tol: f64,
) -> Result<Vec<BoxSide>> {
    let mut crossed: Vec<BoxSide> = Vec::new();
    for c in curves {
        let ivl = c.natural_interval();
        for i in 0..=SAMPLES {
            let p = c.evaluate_point(k, ivl.evaluate(f64::from(i) / f64::from(SAMPLES)))?;
            let (uv, _) = foot(k, s, whole, p)?;
            let (su, sv) = tangents(k, s, uv)?;
            let off = p - s.evaluate_point(k, uv)?;
            for side in BoxSide::ALL {
                let (x, d, along) = if side.is_u() {
                    (uv.x, su, sv)
                } else {
                    (uv.y, sv, su)
                };
                let a2 = along.dot(along);
                let d = if a2 > 0.0 {
                    d - along * (d.dot(along) / a2)
                } else {
                    d
                };
                let speed = d.length();
                let bound = side.at(whole);
                let (past, out) = if side.is_high() {
                    (x - bound, off.dot(d))
                } else {
                    (bound - x, -off.dot(d))
                };
                let eps = if speed > 0.0 { tol / speed } else { 0.0 };
                let across = speed > 0.0 && out > tol * speed;
                if (past > eps || (past > -eps && across)) && !crossed.contains(&side) {
                    crossed.push(side);
                }
            }
        }
    }
    Ok(crossed)
}

/// Whether a new curve of the grown outer loop crosses another of its curves anywhere but at an
/// end the two share (the loop's own corners), the two uses of one edge (a seam) apart.
fn crosses_itself(k: &Kernel, trim: &Trim, tol: f64) -> Result<bool> {
    let ends = |c: &Curve| -> Result<[Point3; 2]> {
        let ivl = c.natural_interval();
        Ok([
            c.evaluate_point(k, ivl.min())?,
            c.evaluate_point(k, ivl.max())?,
        ])
    };
    // within ten of the tolerance, as the face constructor merges the loop's vertices
    let near = |p: Point3, q: Point3| (p - q).length() <= 10.0 * tol;
    for &i in &trim.fresh {
        let Some(a) = trim.outer.get(i) else { continue };
        let ea = ends(&a.curve)?;
        for (j, c) in trim.outer.iter().enumerate() {
            // each pair of new curves once; a seam's two uses are one edge
            if j == i
                || (j < i && trim.fresh.contains(&j))
                || (a.from.is_some() && a.from == c.from)
            {
                continue;
            }
            let ec = ends(&c.curve)?;
            let shared: Vec<Point3> = ea
                .iter()
                .filter(|p| ec.iter().any(|q| near(**p, *q)))
                .copied()
                .collect();
            let found = match intersect_curves(k, &a.curve, &c.curve, true) {
                Ok(found) => found,
                Err(e)
                    if matches!(
                        e.intersect_failure(),
                        Some(crate::error::intersect::IntersectFailure::NoIntersection)
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e),
            };
            let points = found.points.unwrap_or_default();
            if points.iter().any(|p| !shared.iter().any(|q| near(*p, *q))) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The geodesic from `from` along `d` on `s` (over `dom`), `reach` long, within a tenth of `tol`
/// ([`geodesic_from`]): on its own arc length from 0.
fn geodesic(
    k: &Kernel,
    s: &Surface,
    dom: &Extent2d,
    from: Point3,
    d: Vec3,
    reach: f64,
    tol: f64,
) -> Result<Curve> {
    let g = geodesic_from(k, s, dom, from, d, reach, 0.1 * tol).map_err(overran)?;
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
    if !(g.worst <= 0.1 * tol) {
        // the geodesic is not within a tenth of the tolerance
        return Err(SolidError::NotConverged {
            operation: OP,
            iterations: u32::try_from(g.stations).unwrap_or(u32::MAX),
        });
    }
    Ok(g.curve)
}

/// `c` over `[0, to]`.
fn piece(k: &Kernel, c: &Curve, to: f64) -> Result<Curve> {
    let mut c = c.copy(k)?;
    let mut ivl = Extent1d::from_raw(c.natural_interval().min(), to);
    c.trim(k, &mut ivl, TrimMode::Silent)?;
    Ok(c)
}

/// One end of the grown trim: where the carried neighbour meets the moved edge (its parameter
/// on the moved edge there, `None` where it meets the moved edge's own carried end), the
/// neighbour's carried piece (run from the neighbour's end) and the piece the moved edge is
/// carried on by (run from its end), if any.
struct Corner {
    point: Point3,
    t: Option<f64>,
    carried: Curve,
    added: Option<Curve>,
}

/// The corner where the neighbour ending at `from`, carried along its geodesic in direction `d`
/// (`reach` long), first meets the moved edge `moved` carried on past its end `end` (at its
/// parameter `end_t`) along its geodesic in direction `away` (its direction there, pointing away
/// from it). One corner, found where the geometry puts it: the moved edge's end itself where it
/// lies on the neighbour's line (within the tolerance: the line touches the moved edge's end,
/// which the intersector need not report as a crossing); else where the line crosses the moved
/// edge; else where it crosses the moved edge's continuation, which leaves its end away from it,
/// the moved edge then carried on to the corner by a new edge. On a plane the geodesics are the
/// straight lines [`super::extend_trim`] carries along; on a cylinder or cone its rulings and
/// helices.
#[allow(clippy::too_many_arguments)]
fn corner(
    k: &Kernel,
    s: &Surface,
    dom: &Extent2d,
    from: Point3,
    d: Vec3,
    moved: &Curve,
    (end, end_t): (Point3, f64),
    away: Vec3,
    reach: f64,
    tol: f64,
) -> Result<Corner> {
    let line = geodesic(k, s, dom, from, d, reach, tol)?;
    let dropped = line.drop_point(
        k,
        &line.natural_interval(),
        end,
        None,
        tol,
        None,
        SolverOperation::Minimize,
    )?;
    if dropped.success && dropped.distance <= tol && dropped.parameter > tol {
        return Ok(Corner {
            point: end,
            t: Some(end_t),
            carried: piece(k, &line, dropped.parameter)?,
            added: None,
        });
    }
    if let Some((p, t, along)) = first_crossing(k, &line, moved, from, tol)? {
        return Ok(Corner {
            point: p,
            t: Some(t),
            carried: piece(k, &line, along)?,
            added: None,
        });
    }
    let on = geodesic(k, s, dom, end, away, reach, tol)?;
    let Some((p, t_on, along)) = first_crossing(k, &line, &on, from, tol)? else {
        return Err(unsupported(
            "a neighbouring edge carried along its tangent never meets the moved edge",
        ));
    };
    // the neighbour meets the moved edge at its end (within the tolerance): the corner is the end
    if (p - end).length() <= tol || t_on <= tol {
        return Ok(Corner {
            point: end,
            t: Some(end_t),
            carried: piece(k, &line, along)?,
            added: None,
        });
    }
    Ok(Corner {
        point: p,
        t: None,
        carried: piece(k, &line, along)?,
        added: Some(piece(k, &on, t_on)?),
    })
}

/// `curve` over `ivl` offset `distance` along `s` (over `dom`) to `side` ([`geodesic_offset`]),
/// within a tenth of `tol` (measured at each span's middle and quarter points against the
/// geodesics shot there, [`geodesic_offset_between`]: not proved), and each piece whose distance
/// from `s` is enclosed ([`moved_edge_gap`]) proved within `tol` of it over its whole length: the
/// face is built again from it, so a piece proved off the surface between the points measured
/// is refused (one not enclosed is taken on the measured gaps, and counted): piece by piece between
/// the curve's interior knots, each piece interpolated on its own, joined end to end on the
/// curve's own parameters. At every knot, not only where the curve is at most once
/// differentiable (a rational circle's quarters, a cubic fit's Hermite joints): an interpolating
/// cubic does not converge across a jump in the curve's second derivative, and across a jump in
/// its third (a cubic's simple knot, the surface's knot line the edge lies on) it converges too
/// slowly to reach a tenth of the tolerance (#32916: a fit-point loft's edge, its six simple knots
/// in one piece, still 1.1e-5 off at 1025 stations against a stop of 1e-6; split at them, each
/// piece within 1.4e-7 at 257). A knot within the tolerance of an end of `ivl` (along the curve)
/// makes no piece.
/// Where two pieces' offsets do not meet within the tolerance the curve turns at the knot (a
/// corner, the offsets `2 d sin(a / 2)` apart for a turn `a`): refused.
#[allow(clippy::too_many_arguments)]
fn offset_by_pieces(
    k: &Kernel,
    s: &Surface,
    dom: &Extent2d,
    curve: &Curve,
    ivl: &Extent1d,
    distance: f64,
    side: Side,
    tol: f64,
) -> Result<Curve> {
    let mut breaks = vec![ivl.min()];
    // the knots of the curve's own form (a conic's are its rational quarters'); one that cannot
    // be read is a failure, not a curve without joints
    let (knots, _) = curve.knots(k, Some(ivl))?;
    for kn in knots {
        // every interior knot: an interpolating cubic converges to the offset only on either
        // side of a jump in any of its first three derivatives
        if !(kn > ivl.min() && kn < ivl.max()) {
            continue;
        }
        // farther than the tolerance from either end along the curve (its speed there times
        // the parameter between): nearer, the piece would be no longer than a point
        let speed = curve
            .evaluate(k, kn, 1, false, true)?
            .get(1)
            .map_or(0.0, |d| d.length());
        if (kn - ivl.min()) * speed > tol && (ivl.max() - kn) * speed > tol {
            breaks.push(kn);
        }
    }
    breaks.push(ivl.max());
    let mut pieces: Vec<BSplineCurve> = Vec::new();
    for w in breaks.windows(2) {
        let [a, z] = w else { continue };
        // the piece on its own (its ends the curve's ends: at a knot where the curve turns,
        // each piece's tangent there is its own side's)
        let mut part = curve.copy(k)?;
        let mut span = Extent1d::from_raw(*a, *z);
        part.trim(k, &mut span, TrimMode::Silent)?;
        let off =
            geodesic_offset(k, s, dom, &part, &span, distance, side, 0.1 * tol).map_err(overran)?;
        // read at the spans' quarter points too, not only their middles
        let between =
            geodesic_offset_between(k, s, dom, &part, &span, &off, distance, side, 0.1 * tol)
                .map_err(overran)?;
        #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
        if !(off.worst.max(between) <= 0.1 * tol) {
            // the offset is not within a tenth of the tolerance
            return Err(SolidError::NotConverged {
                operation: OP,
                iterations: u32::try_from(off.stations).unwrap_or(u32::MAX),
            });
        }
        let CurveKind::BSpline(piece) = off.curve.kind() else {
            return Err(unsupported("a geodesic offset that is not a B-spline"));
        };
        // the face is built again from this curve: proved within the tolerance of the surface
        // all along, not only where it was measured (a bump of the surface between the
        // stations and the points read leaves an interpolant through them off it there);
        // where the gap cannot be enclosed, taken on the measured gaps as before
        if moved_edge_gap(k, s, dom, piece, tol)?.is_some_and(|g| g > tol) {
            return Err(unsupported(
                "a moved edge proved farther than the body's tolerance from the surface",
            ));
        }
        pieces.push(piece.clone());
    }
    // consecutive pieces meet: each is within a tenth of the tolerance of the geodesics' ends,
    // which meet where the curve is smooth
    for w in pieces.windows(2) {
        let [a, z] = w else { continue };
        let (p, q) = (
            a.evaluate_point(a.natural_interval().max())?,
            z.evaluate_point(z.natural_interval().min())?,
        );
        #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
        if !((p - q).length() <= tol) {
            return Err(unsupported(
                "the picked edge turns at a corner within it: its offsets either side do not meet",
            ));
        }
    }
    match pieces.len() {
        1 => pieces
            .pop()
            .map(Curve::from)
            .ok_or_else(|| unsupported("an offset of no piece")),
        _ => Ok(Curve::from(BSplineCurve::create_by_joining(
            &mut pieces,
            None,
        )?)),
    }
}

/// The outer loop `outer` grown on surface `on` past its use `at`, moved `distance` (module
/// docs): its curves in loop order and the new ones among them. `left`: the face lies to the
/// loop's left about `own`'s normal (`own` the face's surface, `whole` its box).
#[allow(clippy::too_many_arguments)]
fn trimmed(
    k: &Kernel,
    on: &Surface,
    own: &Surface,
    whole: &Extent2d,
    outer: &[Use],
    at: usize,
    distance: f64,
    left: bool,
    tol: f64,
) -> Result<Trim> {
    let dom = on.natural_uv_domain_with_nurb(k)?;
    let n = outer.len();
    let picked = outer
        .get(at)
        .cloned()
        .ok_or_else(|| SolidError::invalid_input(OP, "the picked edge"))?;
    let round: Vec<Use> = outer
        .iter()
        .cycle()
        .skip(at + 1)
        .take(n - 1)
        .cloned()
        .collect();
    let after = round
        .first()
        .cloned()
        .ok_or_else(|| SolidError::invalid_input(OP, "the edge after"))?;
    let before = round
        .last()
        .cloned()
        .ok_or_else(|| SolidError::invalid_input(OP, "the edge before"))?;

    // outward: away from the face, across the loop's run; about `on`'s normal, which may face
    // the other way from `own`'s
    let middle = middle_of(k, Some(&picked))?;
    let flip = normal_at(k, on, &dom, middle)?.dot(normal_at(k, own, whole, middle)?) < 0.0;
    // to the right of the run where the face lies to its left; the run is the curve's own
    // direction where the use runs along it
    let right_of_curve = left == picked.same;
    let side = if right_of_curve == flip {
        Side::Left
    } else {
        Side::Right
    };
    let ivl = picked.interval;
    let moved = offset_by_pieces(k, on, &dom, &picked.curve, &ivl, distance, side, tol)?;
    // the moved edge's parameters at the loop's start and end of it, and the loop's sense on it
    let (t_start, t_end, sense) = if picked.same {
        (ivl.min(), ivl.max(), 1.0)
    } else {
        (ivl.max(), ivl.min(), -1.0)
    };
    // the moved edge's ends and its directions there, as the geodesics reach them (not through
    // the offset's fit)
    let end = |t: f64| {
        geodesic_end(k, on, &dom, &picked.curve, t, distance, side, 0.1 * tol).map_err(overran)
    };
    let ((m0, d0), (m1, d1)) = (end(t_start)?, end(t_end)?);
    let (v0, v1) = (picked.start(k)?, picked.end(k)?);
    let c0 = corner(
        k,
        on,
        &dom,
        v0,
        before.direction(k, true)?,
        &moved,
        (m0, t_start),
        d0 * -sense,
        REACH * distance,
        tol,
    )?;
    let c1 = corner(
        k,
        on,
        &dom,
        v1,
        -after.direction(k, false)?,
        &moved,
        (m1, t_end),
        d1 * sense,
        REACH * distance,
        tol,
    )?;
    let (a, z) = (c0.t.unwrap_or(t_start), c1.t.unwrap_or(t_end));
    // the corners in the loop's order along the moved edge
    if (z - a) * sense <= 0.0 {
        return Err(unsupported(
            "the neighbours meet the moved edge the other way round",
        ));
    }
    let mut piece = moved;
    let mut span = Extent1d::from_raw(a.min(z), a.max(z));
    piece.trim(k, &mut span, TrimMode::Silent)?;

    let mut fresh: Vec<usize> = Vec::new();
    let mut new_outer: Vec<NewCurve> = Vec::new();
    // the edges from the one after the picked one round to the one before it, kept
    let last = round.len().saturating_sub(1);
    for u in round.iter().take(last).skip(1) {
        new_outer.push(NewCurve {
            from: Some(u.edge),
            curve: u.curve.copy(k)?,
            orientation: u.orientation(),
        });
    }
    let mut push = |c: NewCurve, new: bool| {
        if new {
            fresh.push(new_outer.len());
        }
        new_outer.push(c);
    };
    // the edge before, carried to the first corner
    if is_straight(&before.curve, tol)? && is_straight(&c0.carried, tol)? {
        let mut c = segment(before.start(k)?, c0.point)?;
        c.from = Some(before.edge);
        push(c, true);
    } else {
        push(
            NewCurve {
                from: Some(before.edge),
                curve: before.curve.copy(k)?,
                orientation: before.orientation(),
            },
            false,
        );
        push(
            NewCurve {
                from: None,
                curve: c0.carried,
                orientation: OrientType::Same,
            },
            true,
        );
    }
    // the moved edge carried back from its start to the first corner, run toward it
    if let Some(added) = c0.added {
        push(
            NewCurve {
                from: None,
                curve: added,
                orientation: OrientType::Opposite,
            },
            true,
        );
    }
    push(
        NewCurve {
            from: Some(picked.edge),
            curve: piece,
            orientation: picked.orientation(),
        },
        true,
    );
    if let Some(added) = c1.added {
        push(
            NewCurve {
                from: None,
                curve: added,
                orientation: OrientType::Same,
            },
            true,
        );
    }
    // the edge after, carried back from the last corner
    if is_straight(&after.curve, tol)? && is_straight(&c1.carried, tol)? {
        let mut c = segment(c1.point, after.end(k)?)?;
        c.from = Some(after.edge);
        push(c, true);
    } else {
        push(
            NewCurve {
                from: None,
                curve: c1.carried,
                orientation: OrientType::Opposite,
            },
            true,
        );
        push(
            NewCurve {
                from: Some(after.edge),
                curve: after.curve.copy(k)?,
                orientation: after.orientation(),
            },
            false,
        );
    }
    Ok(Trim {
        outer: new_outer,
        fresh,
    })
}

#[cfg(test)]
#[path = "curved_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
