//! Planar sections: the curves where an infinite plane cuts a surface
//! ([`surface_planar_section_curves`]) or the faces of a B-rep
//! ([`create_planar_section_curves`]), with the bounded plane they intersect
//! ([`create_plane_from_bbox`]).
//!
//! Upstream: `source/SMLib/src/SmBrep.cpp`, `source/SMLib/src/SmSurface.cpp`,
//! `source/SMLib/inc/SmBrep.h`, `source/SMLib/inc/SmSurface.h`.
//!
//! | Rust                                  | Upstream                                     |
//! |---------------------------------------|----------------------------------------------|
//! | [`create_planar_section_curves`], [`PlanarSectionOptions`], [`SectionOutputs`], [`PlanarSection`] | `SmBrep::CreatePlanarSectionCurves` |
//! | [`surface_planar_section_curves`], [`face_planar_section_curves`], [`SurfaceSection`] | `SmSurface::CreatePlanarSectionCurves` (no override) |
//! | [`create_plane_from_bbox`]            | `SmSurface::CreatePlaneFromBBox` (static)    |
//!
//! Deviations:
//! - **Outputs.** The optional output arrays are the [`SectionOutputs`] flags of
//!   [`PlanarSectionOptions`] and `Option` fields of the result; the curves are owned
//!   values, so upstream's delete lists and cleanup objects have no counterpart. The
//!   faces are [`FaceId`]s.
//! - **Face context.** A face's surface is intersected and dropped onto as an
//!   evaluation copy (keeping its owner and cache slot) through the B-rep's
//!   [`BrepFaceServices`], so its trimmed cache reaches the face as upstream's does
//!   through `GetFace()`; its lift reads the surface's own continuities and makes no
//!   cache. `smsurf_GetSurfaceCache(this)` before the intersection is that
//!   context's [`SurfaceSolveContext::surface_cache_without_get_tree`] (upstream only reads the
//!   cache's continuity there, and ignores it).
//! - **Statuses.** A face whose surface section fails is skipped, as upstream's
//!   `continue`; so is a face whose trimming fails. [`SolidError::Unported`] always
//!   propagates. `GlobalCoincidenceChecker`'s status is ignored, as upstream: its
//!   solutions are read as a failed check left them
//!   ([`Curve::global_coincidence_checker_with_partial`]). `IsNurbSurfacePlane` failing inside (upstream's `SER` there reads as a
//!   `TRUE` result with no plane) leaves no plane, so the surface has no section.
//! - **Getters.** Upstream's getters that report no status (`IsPlanar`, `IsDegenerate`,
//!   `IsEmbedded`, `GetEdges`, `GetCurve`, `GetInterval`) propagate only
//!   [`SolidError::Unported`] and [`SolidError::NotFound`] here; any other failure reads
//!   as `false` or an empty list or interval. A face edge without curve (upstream
//!   dereferences it) is `SM_ERR_NULL_POINTER`.
//! - **Forced UV curves.** As upstream, the replacement of a 3D section curve by the
//!   lift of its first drop is tied to the first drop curve (`kk == 0`), even when that
//!   one is rejected and a later one is kept (that one is then added).
//! - **Face tolerance.** A face's section with no `cpdOpt3DApproximationTol` is traced
//!   to the face's tolerance ([`face_planar_section_curves`], WR-723); upstream passes
//!   the null on, and the intersector traces to 1/1000 of the surface's size.
//! - **Covers of one piece.** Trimmed in 3D, a face's pieces that lie wholly on another of
//!   its pieces are dropped ([`distinct_pieces`]): on a surface that covers itself (a spline
//!   winding round one circle several times) upstream returns each cover of the face's
//!   piece, and one of them stops inside the face where the surface ends.
//! - **Touch points.** A plane that touches a face at a point gives a degenerate section
//!   curve, which upstream's trimming (`CreateCurvesByTrimming`) skips, so the section lost
//!   the point. Here it is kept where the point classifies on the face (`Point3DClassify`,
//!   as `FaceIntersect` keeps a touch point) and lies on no other section curve. A
//!   classification that fails fails the section
//!   ([`TopologyFailure::TouchPointNotClassified`], with its cause).
//! - **Not ported here.** The `SM_DEBUG_CODE` drawing blocks and
//!   `SM_VALIDATE_INTERSECTORS`.

use crate::curve::curve::Curve;
use crate::error::topology::TopologyFailure;
use crate::error::{Failure, Result, SolidError};
use crate::geom::extent1d::{Extent1d, ExtentPointType};
use crate::geom::extent2d::Extent2d;
use crate::geom::extent3d::Extent3d;
use crate::geom::global_solver::SolverOperation;
use crate::geom::solution_array::{Solution, SolutionType};
use crate::geom::vector2d::Point2;
use crate::geom::vector3d::{Point3, Vec3};
use crate::intersect::point_class::PointClassType;
use crate::intersect::surface_drop_lib::p3::DropSolveContext;
use crate::kernel::Kernel;
use crate::math::{max2, max4, EFF_ZERO, EFF_ZERO_SQRT};
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::query::brep::BrepFaceServices;
use crate::query::face::p3::{surface_bounding_box, surface_is_planar};
use crate::surface::plane::Plane;
use crate::surface::surface::p1::SurfaceSolveContext;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::Surface;
use crate::topology::brep::p1 as brep1;
use crate::topology::brep_cache::CacheObject;
use crate::topology::edge;
use crate::topology::face::{p2 as face2, p3 as face3, p4 as face4};
use crate::topology::{Brep, FaceId};

const OP_PLANE: &str = "topology::brep::planar_section::create_plane_from_bbox";
const OP_SECTION: &str = "topology::brep::planar_section::create_planar_section_curves";

/// `SmSurface::CreatePlaneFromBBox`: the plane through `plane_point` with normal
/// `plane_normal`, bounded to a square twice the size of the bounding sphere of `bbox`
/// around the sphere centre's projection, as the analytic plane `IsNurbSurfacePlane`
/// makes of the bilinear surface through its corners. `None` when the plane misses the
/// box (by more than `opt_tol`, `0` scaling the tolerance to the box and the plane
/// point) or the bounding sphere.
///
/// # Errors
///
/// Those of `Unitize` (a zero normal), `MakeUnitOrthoVectors` and
/// `CreateBilinearSurface`; `SM_ERR` when the bilinear surface is not a plane;
/// [`SolidError::Unported`] from the plane recognition.
pub fn create_plane_from_bbox(
    k: &Kernel,
    bbox: &Extent3d,
    plane_point: Point3,
    plane_normal: Vec3,
    opt_tol: f64,
) -> Result<Option<Surface>> {
    // locals
    let sphere = bbox.sphere_bound();
    let (sph_center, sph_radius) = (sphere.center, sphere.radius);
    let unit_normal = plane_normal.unitize()?;

    // Check the closest approach of the plane and the box.

    // Figure up a tol first.
    let size1 = bbox.size().length_squared();
    let size2 = bbox.min().length_squared();
    let size3 = bbox.max().length_squared();
    let size4 = plane_point.length_squared();
    let size = max4(size1, size2, size3, size4);
    let scaled_zero = EFF_ZERO * (1.0 + size.sqrt());
    let tol = max2(opt_tol, scaled_zero);

    // (upstream measures with the normal as given, not the unitized one)
    if bbox.distance_to_plane(plane_point, plane_normal).abs() > tol {
        return Ok(None);
    }

    // Drop the point on the sphere onto the plane.
    let proj_point = sph_center.project_point_to_plane(plane_point, unit_normal);

    // If the distance to the plane is greater than the the sphere radius, no
    // intersection exists - just exit.
    if sph_radius < proj_point.distance(sph_center) {
        return Ok(None);
    }

    // Use the difference vector to create a coordinate system for the plane.
    let diff = proj_point - plane_point;
    let dist_to_cent = diff.length();
    let [_z_ax, x_ax, y_ax] = plane_normal.make_unit_ortho_vectors(Some(diff))?;

    // Now that we have the plane coordinate system create four points on the plane which
    // surround the projection of the sphere onto the plane.
    let proj_radius = sph_radius * 2.0; // Make the plane twice the size of the sphere
    let p00 = plane_point + (dist_to_cent - proj_radius) * x_ax - proj_radius * y_ax;
    let p10 = plane_point + (dist_to_cent + proj_radius) * x_ax - proj_radius * y_ax;
    let p11 = plane_point + (dist_to_cent + proj_radius) * x_ax + proj_radius * y_ax;
    let p01 = plane_point + (dist_to_cent - proj_radius) * x_ax + proj_radius * y_ax;

    // Now create the plane
    let bilinear = BSplineSurface::create_bilinear_surface(p00, p10, p01, p11)?;
    match Plane::is_nurb_surface_plane(k, &bilinear, 1.0) {
        Ok(Some(plane)) => Ok(Some(Surface::from(plane))),
        Ok(None) => Err(SolidError::topology(
            OP_PLANE,
            TopologyFailure::SectionPlaneNotMade,
        )),
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        // (an `SER` inside reads as `TRUE` and leaves no plane)
        Err(_) => Ok(None),
    }
}

/// The result of [`surface_planar_section_curves`].
#[derive(Debug, Clone, Default)]
pub struct SurfaceSection {
    /// `pOpt3DSectionCurves`: the 3D intersection curves.
    pub curves_3d: Vec<Curve>,
    /// `pOptUVSectionCurves`: their UV curves on the surface (`None` for an
    /// intersector that makes none).
    pub uv_curves: Vec<Option<Curve>>,
}

/// `SmSurface::CreatePlanarSectionCurves`: the curves where the infinite plane through
/// `plane_point` with normal `plane_normal` cuts `surface` over `uv_domain`. `bbox` is
/// the surface's `CalculateBoundingBox(uv_domain)`; the plane is bounded to it
/// ([`create_plane_from_bbox`], with `approx_tol_3d` or `0`) and intersected with the
/// surface (`GlobalSurfaceIntersect`, the surface's boundary edges used). `context`
/// (the face solve context and the surface's handle in it) serves a face-owned
/// surface's cache.
///
/// # Errors
///
/// Those of [`create_plane_from_bbox`], the surface cache and `GlobalSurfaceIntersect`.
pub fn surface_planar_section_curves(
    k: &Kernel,
    surface: &Surface,
    uv_domain: &Extent2d,
    bbox: &Extent3d,
    plane_point: Point3,
    plane_normal: Vec3,
    approx_tol_3d: Option<f64>,
    ang_tol_rad: Option<f64>,
    context: Option<(
        &mut dyn SurfaceSolveContext<CacheObject>,
        Option<CacheObject>,
    )>,
) -> Result<SurfaceSection> {
    // make temporary nurb plane which is larger than the surface BBox.
    let tol = approx_tol_3d.unwrap_or(0.0);
    let Some(plane) = create_plane_from_bbox(k, bbox, plane_point, plane_normal, tol)? else {
        // No intersection with box just return.
        return Ok(SurfaceSection::default());
    };
    let plane_domain = plane.natural_uv_domain_with_nurb(k)?;

    // intersect the surface with the plane
    // (the surface's bounding edges do intersect the plane, the plane's do not)
    let use_surface_edges = [true, false];
    let found = if let Some((context, handle)) = context {
        // get surface cache (upstream then reads its continuity and ignores it)
        context.surface_cache_without_get_tree(k, surface, handle)?;
        surface.global_surface_intersect_with_context(
            k,
            [handle, None],
            context,
            uv_domain,
            &plane,
            &plane_domain,
            use_surface_edges,
            approx_tol_3d,
            ang_tol_rad,
        )?
    } else {
        surface.global_surface_intersect(
            k,
            uv_domain,
            &plane,
            &plane_domain,
            use_surface_edges,
            approx_tol_3d,
            ang_tol_rad,
        )?
    };
    Ok(SurfaceSection {
        curves_3d: found.curves_3d,
        uv_curves: found.surface1_uv_curves,
    })
}

/// The section of face `f` by `plane` (its origin and z axis), as the plane cutter takes it:
/// none when the face's box `face_box` lies farther from the plane than `tol`, otherwise
/// [`face_planar_section_curves`] on the plane's point and normal.
///
/// # Errors
///
/// Those of [`face_planar_section_curves`].
#[allow(clippy::too_many_arguments)] // face_planar_section_curves' arguments, with the plane's
pub fn face_plane_section_curves(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    surface: &Surface,
    uv_domain: &Extent2d,
    plane: &Plane,
    face_box: &Extent3d,
    tol: f64,
    approx_tol_3d: Option<f64>,
    ang_tol_rad: Option<f64>,
) -> Result<Option<SurfaceSection>> {
    let at = plane.position().origin();
    let normal = plane.position().z_axis();
    if face_box.distance_to_plane(at, normal).abs() > tol {
        return Ok(None);
    }
    face_planar_section_curves(
        k,
        b,
        f,
        surface,
        uv_domain,
        at,
        normal,
        approx_tol_3d,
        ang_tol_rad,
    )
    .map(Some)
}

/// `pFace->GetSurface()->CreatePlanarSectionCurves(crContext, pFace->GetUVDomain(), ..)`
/// as [`create_planar_section_curves`] calls it on face `f` of `b`: `surface` is an
/// evaluation copy of the face's surface (same owner and cache slot) and `uv_domain`
/// the face's UV domain; the box is the surface's `CalculateBoundingBox(uv_domain)` and
/// the solves run through the B-rep's [`BrepFaceServices`].
///
/// The section curves are traced to `approx_tol_3d`, or to the face's tolerance when it
/// is `None` (WR-723). Upstream passes `None` on, and the
/// intersector then traces to 1/1000 of the surface's size, which on a round left the
/// curve up to 32 times the face's tolerance off it.
///
/// # Errors
///
/// As [`surface_planar_section_curves`], and those of the bounding box;
/// [`SolidError::NotFound`] for a dangling face.
pub fn face_planar_section_curves(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    surface: &Surface,
    uv_domain: &Extent2d,
    plane_point: Point3,
    plane_normal: Vec3,
    approx_tol_3d: Option<f64>,
    ang_tol_rad: Option<f64>,
) -> Result<SurfaceSection> {
    let approx_tol_3d = match approx_tol_3d {
        None => Some(face2::tolerance(b, f)?),
        tol => tol,
    };
    let bbox = surface_bounding_box(k, b, f, surface, uv_domain)?;
    let mut services = BrepFaceServices::new(&mut *b);
    surface_planar_section_curves(
        k,
        surface,
        uv_domain,
        &bbox,
        plane_point,
        plane_normal,
        approx_tol_3d,
        ang_tol_rad,
        Some((&mut services, Some(CacheObject::Surface(f)))),
    )
}

/// The outputs [`create_planar_section_curves`] is asked for (upstream's optional
/// output arrays).
#[derive(Debug, Clone, Copy, Default)]
pub struct SectionOutputs {
    /// `pOpt3DSectionCurves`.
    pub curves_3d: bool,
    /// `pOptUVSectionCurves`.
    pub uv_curves: bool,
    /// `pOptFacesOfUVCurves`.
    pub faces: bool,
}

/// The optional arguments of [`create_planar_section_curves`].
#[derive(Debug, Clone, Default)]
pub struct PlanarSectionOptions {
    /// Only section these faces when supplied, in the body's face order.
    pub subset_faces: Option<Vec<FaceId>>,
    /// Not upstream: keep a curve on an edge two faces share once for each of them, so a
    /// section of either face has it. Upstream keeps it for the first face alone.
    pub shared_for_each_face: bool,
    /// `cpdOpt3DApproximationTol`: the largest distance between a section curve and the
    /// surface. `None` takes each face's tolerance, for the coincidence checks and for
    /// the section itself (WR-723; upstream's intersector default is 1/1000 of the
    /// surface's size).
    pub approx_tol_3d: Option<f64>,
    /// `cpdOptAngleTolRadians`.
    pub ang_tol_rad: Option<f64>,
    /// The outputs asked for.
    pub outputs: SectionOutputs,
    /// `bForceUVClassify`: give a section curve without UV curve one by dropping it on
    /// the surface (replacing the 3D curve by the drop's lift); only with
    /// [`SectionOutputs::uv_curves`]. Defaults to `false`, as upstream's
    /// `bForceUVClassify` does (`SmBrep.h:542-552`). Without it, UV section curves
    /// requested for faces whose intersector makes no UV curve (planes, cylinders,
    /// cones, spheres) are silently dropped by the trim step, matching upstream
    /// (`SmBrep.cpp:5387`/`5480`, `SmFace.cpp:6990-7010`). Callers that need UV curves
    /// should set it `true`; callers that do not should request no UV output, as
    /// `SM_API`'s section function does.
    pub force_uv_classify: bool,
}

/// The result of [`create_planar_section_curves`].
#[derive(Debug, Clone, Default)]
pub struct PlanarSection {
    /// `pOpt3DSectionCurves`: the planar 3D curves (when asked for).
    pub curves_3d: Option<Vec<Curve>>,
    /// `pOptUVSectionCurves`: the UV trim curve of each section curve (when asked for).
    pub uv_curves: Option<Vec<Option<Curve>>>,
    /// `pOptFacesOfUVCurves`: the face of each UV curve, or of each 3D curve when a
    /// face gave no UV curves (when asked for).
    pub faces: Option<Vec<FaceId>>,
}

/// `SmBrep::CreatePlanarSectionCurves`: the section of `b` by the infinite plane
/// through `plane_point` with normal `plane_normal`. Every face's surface is
/// sectioned over the face's UV domain ([`surface_planar_section_curves`]); section
/// curves that are degenerate stay, those coincident with a section curve of an earlier
/// face or (on a planar face) with an embedded edge of the face are removed; with
/// `force_uv_classify` and the UV output, a curve without UV curve gets one; the curves are
/// then trimmed to the face (`CreateCurvesByTrimming`). Trimmed in 3D (without the UV
/// output), a piece that lies wholly on another piece of the same face is dropped
/// ([`distinct_pieces`]).
///
/// Note: without [`PlanarSectionOptions::force_uv_classify`], requested UV curves of
/// analytic faces (plane, cylinder, cone, sphere) are dropped; see that field.
///
/// Warning (upstream): if the plane crosses a surface seam you may get 2 sets of curves.
///
/// # Errors
///
/// [`SolidError::NotFound`] for a dangling id; `SM_ERR_NULL_POINTER` for a face without
/// surface; those of the planarity test, the embedded edge test and, with
/// `force_uv_classify`, of `DropAndTrimCurve`, the drop curve evaluations, `DropPoint`
/// and `LiftCurve` (upstream's `SER`); those of [`distinct_pieces`] on a face's 3D-trimmed
/// pieces; [`SolidError::Unported`].
pub fn create_planar_section_curves(
    k: &Kernel,
    b: &mut Brep,
    plane_point: Point3,
    plane_normal: Vec3,
    opts: &PlanarSectionOptions,
) -> Result<PlanarSection> {
    // init outputs
    let mut out_uv: Vec<Option<Curve>> = Vec::new();
    let mut out_faces: Vec<FaceId> = Vec::new();

    // the 3D section curves of the faces so far, which later section curves are checked
    // against (upstream's local array stands in when the caller asks for none, but only
    // the caller's array is appended to: without the 3D output it stays empty)
    let mut section_3d: Vec<Curve> = Vec::new();
    // Not upstream: every face's trimmed section curves, and the touch points on the faces
    // (each with its UV curve, face and tolerance), kept apart until all are found
    let mut found_3d: Vec<Curve> = Vec::new();
    let mut touches: Vec<(Curve, Option<Curve>, FaceId, f64)> = Vec::new();

    // get all faces
    let faces = brep1::faces(b, None)?;

    // the faces asked for, sorted once so each face's check is a binary search, keeping a
    // whole-body section linear in the number of faces
    let subset: Option<Vec<FaceId>> = opts.subset_faces.as_ref().map(|selected| {
        let mut sorted = selected.clone();
        sorted.sort_unstable();
        sorted.dedup();
        sorted
    });

    // for every face
    for f in faces {
        if subset
            .as_ref()
            .is_some_and(|selected| selected.binary_search(&f).is_err())
        {
            continue;
        }
        let uv_domain = face2::uv_domain(b, f)?;
        // the face's surface, as an evaluation copy (same owner and cache slot)
        let surface = face2::surface(b, f)?
            .ok_or_else(|| SolidError::topology(OP_SECTION, TopologyFailure::FaceWithoutSurface))?
            .clone_for_evaluation()?;
        let face_tol = face2::tolerance(b, f)?;

        let tol = opts.approx_tol_3d.unwrap_or(face_tol);

        let is_planar = status_free(surface_is_planar(k, b, f, &surface, tol), false)?;

        // create surface planar sections - put output curves into s3DCurves and sUVCurves
        let section = face_planar_section_curves(
            k,
            b,
            f,
            &surface,
            &uv_domain,
            plane_point,
            plane_normal,
            opts.approx_tol_3d,
            opts.ang_tol_rad,
        );
        let (mut curves_3d, mut uv_curves) = match section {
            Ok(s) => (s.curves_3d, s.uv_curves),
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => continue,
        };
        // (one UV entry per 3D curve, as upstream indexes them)
        uv_curves.resize_with(curves_3d.len(), || None);

        // for every surface/plane intersection (the list grows with forced UV curves)
        let mut index = 0;
        while index < curves_3d.len() {
            let Some(curve) = curves_3d.get(index) else {
                break;
            };
            let orig_3d = curve.clone();
            let ivl = orig_3d.natural_interval();
            let param_tol = 1.0 / 100.0 * (EFF_ZERO_SQRT + ivl.length());

            // skip degenerate curves - currently they stay in the output
            if status_free(orig_3d.is_degenerate(k, EFF_ZERO, None), false)? {
                index += 1;
                continue;
            }

            // remove curves coincident with existing solutions and embedded edges on planar
            // faces
            let is_full_coincidence = |other: &Curve, other_ivl: &Extent1d| -> Result<bool> {
                // (status ignored upstream: the solutions are read as the check
                // left them)
                let (found, status) = orig_3d.global_coincidence_checker_with_partial::<NoObject>(
                    k,
                    &ivl,
                    other,
                    other_ivl,
                    tol,
                    true,
                    [None, None],
                );
                if let Err(e) = status {
                    if e.is_unported_or_cancelled() {
                        return Err(e);
                    }
                }
                let found = found.solutions;
                Ok(match found.as_slice() {
                    [s] => {
                        s.solution_type == SolutionType::RangeOfValues
                            && ivl.classify_point(s.start.param(0)?, param_tol)
                                == ExtentPointType::Start
                            && ivl.classify_point(s.end.param(0)?, param_tol)
                                == ExtentPointType::End
                    }
                    _ => false,
                })
            };

            // for all accumulated 3dSection curves - check for coincidence
            let mut coin_with_section = false;
            for other in section_3d.iter().filter(|_| !opts.shared_for_each_face) {
                if is_full_coincidence(other, &other.natural_interval())? {
                    coin_with_section = true;
                    break;
                }
            }

            // skip section curves from embedded edges on planar faces
            let mut coin_with_embedded = false;
            if !coin_with_section && is_planar {
                // for every face->Embedded edge
                for e in status_free(face4::edges(b, f, None, false, None), Vec::new())? {
                    // skip nonEmbedded edges
                    if !status_free(edge::is_embedded(k, b, e, Some(f), true), false)? {
                        continue;
                    }

                    // check for coincidence
                    let face_curve =
                        status_free(edge::curve(b, e).map(Option::<&Curve>::cloned), None)?
                            .ok_or_else(|| {
                                SolidError::topology(OP_SECTION, TopologyFailure::EdgeWithoutCurve)
                            })?;
                    let edge_ivl = status_free(edge::interval(b, e), Extent1d::new())?;
                    if is_full_coincidence(&face_curve, &edge_ivl)? {
                        coin_with_embedded = true;
                        break;
                    }
                }
            }

            if coin_with_section || coin_with_embedded {
                // remove the curve from the solution array, and move on to the next
                // solution (at the same index)
                curves_3d.remove(index);
                uv_curves.remove(index);
                continue;
            }

            // arrive here after culling duplicate and embedded solutions and skipping
            // degenerate solutions; next make sure 3DCurves have UVCurves
            if opts.force_uv_classify
                && opts.outputs.uv_curves
                && uv_curves.get(index).is_some_and(Option::is_none)
            {
                force_uv_curves(
                    k,
                    b,
                    f,
                    &surface,
                    &uv_domain,
                    face_tol,
                    index,
                    &orig_3d,
                    &mut curves_3d,
                    &mut uv_curves,
                )?;
            }
            index += 1;
        }

        // Trim curves to face (Calls SmFace::CurveOnClassify())
        // Not upstream: the touch points (degenerate section curves, a plane touching the
        // surface at a point), which the trimming skips, are kept where the point lies on
        // the face, as `FaceIntersect` keeps a touch point (docs/ssi.md, invariant 8)
        let mut touch_points: Vec<(Curve, Option<Curve>)> = Vec::new();
        for (curve, uv) in curves_3d.iter().zip(&uv_curves) {
            if !status_free(curve.is_degenerate(k, EFF_ZERO, None), false)? {
                continue;
            }
            let point = curve.evaluate_point(k, curve.natural_interval().min())?;
            // a classification that fails decides nothing: the touch point is neither kept
            // nor silently dropped, the section fails with the cause
            let class = match face3::point_3d_classify(k, b, f, point, max2(face_tol, tol)) {
                Ok(c) => c,
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                Err(e) => {
                    return Err(
                        Failure::new(OP_SECTION, TopologyFailure::TouchPointNotClassified)
                            .caused_by(e)
                            .into_error(),
                    )
                }
            };
            if matches!(
                class,
                PointClassType::Face | PointClassType::Edge | PointClassType::Vertex
            ) {
                touch_points.push((curve.clone(), uv.clone()));
            }
        }

        let to_trim_3d: Vec<Option<Curve>> = curves_3d.into_iter().map(Some).collect();
        let trimmed = match face2::create_curves_by_trimming(
            k,
            b,
            f,
            opts.approx_tol_3d,
            Some(&to_trim_3d),
            opts.outputs.uv_curves.then_some(uv_curves.as_slice()),
            true,
            true,
        ) {
            Ok(t) => t,
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => continue,
        };
        let trim_3d = trimmed.curves_3d.unwrap_or_default();
        let trim_uv = trimmed.uv_curves.unwrap_or_default();
        // Trimmed in 3D, a section curve that covers itself gives each of its covers of the
        // face's pieces (see [`distinct_pieces`]): keep one of each.
        let trim_3d = if opts.outputs.uv_curves {
            trim_3d
        } else {
            distinct_pieces(k, trim_3d, tol)?
        };
        // the touch points are judged against every face's curves, once all are found
        found_3d.extend(trim_3d.iter().cloned());
        touches.extend(touch_points.into_iter().map(|(p, uv)| (p, uv, f, tol)));

        // add results to output
        if opts.outputs.faces {
            if trim_uv.is_empty() {
                // [B179] If pOptFaces but no UV curves, save faces associated with 3d
                // curves.
                out_faces.extend(std::iter::repeat_n(f, trim_3d.len()));
            } else {
                // save the face associated with each section UVcurve
                out_faces.extend(std::iter::repeat_n(f, trim_uv.len()));
            }
        }
        if opts.outputs.curves_3d {
            section_3d.extend(trim_3d);
        }
        if opts.outputs.uv_curves {
            out_uv.extend(trim_uv);
        }
    }

    // a touch point is a section of its own unless it lies on a section curve of any face
    // (a crossing curve ending on a face's boundary can leave a touch point at its end on
    // the face beside it) or on a touch point kept before it (one on an edge is found
    // from both faces)
    let mut kept: Vec<Point3> = Vec::new();
    for (curve, uv, f, tol) in touches {
        let point = curve.evaluate_point(k, curve.natural_interval().min())?;
        if kept.iter().any(|q| q.distance(point) <= tol) {
            continue;
        }
        let mut on_curve = false;
        for other in &found_3d {
            let dropped = other.drop_point(
                k,
                &other.natural_interval(),
                point,
                None,
                tol,
                None,
                SolverOperation::Intersect,
            );
            match dropped {
                Ok(d) if d.success && d.distance <= tol => {
                    on_curve = true;
                    break;
                }
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                // a drop farther than the tolerance, or a failed one (which proves
                // nothing), does not put the point on the curve
                Ok(_) | Err(_) => {}
            }
        }
        if on_curve {
            continue;
        }
        kept.push(point);
        if opts.outputs.faces {
            out_faces.push(f);
        }
        if opts.outputs.curves_3d {
            section_3d.push(curve);
        }
        if opts.outputs.uv_curves {
            out_uv.push(uv);
        }
    }

    Ok(PlanarSection {
        curves_3d: opts.outputs.curves_3d.then_some(section_3d),
        uv_curves: opts.outputs.uv_curves.then_some(out_uv),
        faces: opts.outputs.faces.then_some(out_faces),
    })
}

/// Whether all of `curve` lies on `other` within `tol`: the coincidence check of `curve`
/// against `other`, read by [`covers`].
///
/// # Errors
///
/// Those of [`covers`].
fn lies_on(k: &Kernel, curve: &Curve, other: &Curve, tol: f64) -> Result<bool> {
    let (found, status) = curve.global_coincidence_checker_with_partial::<NoObject>(
        k,
        &curve.natural_interval(),
        other,
        &other.natural_interval(),
        tol,
        true,
        [None, None],
    );
    covers(k, curve, &found.solutions, status, tol)
}

/// Whether the solutions of a coincidence check of `curve` (`status` its result) cover it
/// within `tol`: one of their ranges of values runs from `curve`'s start to its end. A
/// range's end counts as the curve's end only where the curve's point at it is within `tol`
/// of the curve's own end point, so a range that stops short by more than `tol` does not
/// cover the curve. Other solutions, such as the touch a closed curve reports at its closing
/// point, do not count against it. The check keeps the solutions it found before an error,
/// so a failed check covers the curve when one of them does.
///
/// # Errors
///
/// [`SolidError::Unported`] and cancellation from the check, whatever it found; any other
/// error of the check when none of its ranges covers the curve; those of the curve's
/// evaluations and of the solutions' parameters.
fn covers(
    k: &Kernel,
    curve: &Curve,
    solutions: &[Solution<NoObject>],
    status: Result<()>,
    tol: f64,
) -> Result<bool> {
    let status = match status {
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        status => status,
    };
    let ivl = curve.natural_interval();
    let param_tol = 1.0 / 100.0 * (EFF_ZERO_SQRT + ivl.length());
    let (start, end) = (
        curve.evaluate_point(k, ivl.min())?,
        curve.evaluate_point(k, ivl.max())?,
    );
    for s in solutions {
        if s.solution_type != SolutionType::RangeOfValues {
            continue;
        }
        let (t0, t1) = (s.start.param(0)?, s.end.param(0)?);
        if ivl.classify_point(t0, param_tol) == ExtentPointType::Start
            && ivl.classify_point(t1, param_tol) == ExtentPointType::End
            && curve.evaluate_point(k, t0)?.distance(start) <= tol
            && curve.evaluate_point(k, t1)?.distance(end) <= tol
        {
            return Ok(true);
        }
    }
    status.map(|()| false)
}

/// The pieces of one face's section, trimmed in 3D, with every piece that lies wholly on
/// another dropped. The pieces are taken longest first (of equal lengths, in their order),
/// and each is tested only against the pieces already kept, so every piece dropped lies
/// within `tol` of a piece that is kept; the kept pieces keep their order.
///
/// The surface section is traced over the face's whole UV domain, and a surface can cover
/// itself there: a spline that winds round a circle several times (as a coil's or a
/// thread's NURBS does) is cut by the plane in a curve that runs round the same circle as
/// often. Trimming in 3D classifies points, not parameters, so each cover of the face's
/// piece is kept; and the cover the curve ends in, at the surface's boundary, is kept up
/// to that end, which lies inside the face. Every piece the trimming keeps is a part of
/// the face's section, so the pieces that lie on another are those covers.
///
/// # Errors
///
/// Those of the pieces' lengths and of [`lies_on`].
fn distinct_pieces(k: &Kernel, pieces: Vec<Curve>, tol: f64) -> Result<Vec<Curve>> {
    if pieces.len() < 2 {
        return Ok(pieces);
    }
    let mut longest_first = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        longest_first.push((piece.length(k, &piece.natural_interval(), tol)?, i));
    }
    longest_first.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut kept: Vec<usize> = Vec::new();
    for (_, i) in longest_first {
        let Some(piece) = pieces.get(i) else {
            continue;
        };
        let mut on_kept = false;
        for &j in &kept {
            if let Some(other) = pieces.get(j) {
                if lies_on(k, piece, other, tol)? {
                    on_kept = true;
                    break;
                }
            }
        }
        if !on_kept {
            kept.push(i);
        }
    }
    Ok(pieces
        .into_iter()
        .enumerate()
        .filter_map(|(i, piece)| kept.contains(&i).then_some(piece))
        .collect())
}

/// The forced UV curves of section curve `index` (`bForceUVClassify`): the curve is
/// dropped onto the face's surface (`DropAndTrimCurve`); each drop curve whose surface
/// point near its middle drops back onto the original 3D curve and whose lift stays
/// within ten face tolerances of the surface gives a UV curve and the lift as its 3D
/// curve: the first drop curve's replaces the entry at `index`, later ones are added.
fn force_uv_curves(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    surface: &Surface,
    uv_domain: &Extent2d,
    face_tol: f64,
    index: usize,
    orig_3d: &Curve,
    curves_3d: &mut Vec<Curve>,
    uv_curves: &mut Vec<Option<Curve>>,
) -> Result<()> {
    let handle = Some(CacheObject::Surface(f));
    let mut services = BrepFaceServices::new(&mut *b);

    // create a 2d Parameter Curve from the 3D Intersection Curve (the trace runs on the
    // face's cache, `smsurf_GetSurfaceCache` inside `DoTrace`, held from the context)
    let mut cache = services.build_surface_cache(k, surface, handle)?;
    let drops = surface
        .drop_and_trim_curve_in_context::<NoObject, CacheObject>(
            k,
            Some(&mut cache),
            uv_domain,
            orig_3d,
            &orig_3d.natural_interval(),
            face_tol / 3.0,
            true,
            true,
            None,
            Some(DropSolveContext {
                solver: &mut services,
                handle,
            }),
        )?
        .uv_curves;

    // for every 2d Parameter Curve generated
    for (kk, drop) in drops.into_iter().enumerate() {
        // Test near mid point to see if it looks good before lifting.
        let drop_ivl = drop.natural_interval();
        let p = drop.evaluate_point(k, drop_ivl.evaluate(0.824))?;
        let uv = Point2::new(p.x, p.y);

        // let sPnt = Surface(pDrop(nearMidParam))
        let pnt = surface.evaluate_point(k, uv)?;

        // drop sPnt to 3D Intersection curve to prove the DropCurve is good
        let dropped = orig_3d.drop_point(
            k,
            &orig_3d.natural_interval(),
            pnt,
            None,
            face_tol * 100.0,
            None,
            SolverOperation::Minimize,
        )?;
        if !dropped.success {
            continue;
        }

        // skip UVCurves whose 3D Approximations exceed tolerance
        let lifted = surface.lift_curve(k, uv_domain, &drop, &drop_ivl, face_tol / 3.0, true)?;
        if lifted.max_approx_dev > face_tol * 10.0 {
            continue;
        }

        // for the 1st DropAndTrim Curve result replace current curve with 3D
        // Approximation and UVCurve in outputs; for subsequent DropAndTrim results add
        // the 3D Approximation curve and UVCurve to outputs
        if kk == 0 {
            if let Some(slot) = uv_curves.get_mut(index) {
                *slot = Some(drop);
            }
            if let Some(slot) = curves_3d.get_mut(index) {
                *slot = lifted.curve;
            }
        } else {
            curves_3d.push(lifted.curve);
            uv_curves.push(Some(drop));
        }
    }
    Ok(())
}

/// The value of an upstream getter that reports no status (`IsPlanar`, `IsDegenerate`,
/// `IsEmbedded`, `GetEdges`, `GetCurve`, `GetInterval`): [`SolidError::Unported`] and
/// [`SolidError::NotFound`] (a dangling id) propagate, any other failure reads as
/// `fallback`.
fn status_free<T>(r: Result<T>, fallback: T) -> Result<T> {
    match r {
        Ok(v) => Ok(v),
        Err(
            e @ (SolidError::Unported { .. }
            | SolidError::Cancelled { .. }
            | SolidError::OutOfFuel { .. }
            | SolidError::NotFound { .. }),
        ) => Err(e),
        Err(_) => Ok(fallback),
    }
}

#[cfg(test)]
#[path = "planar_section_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
