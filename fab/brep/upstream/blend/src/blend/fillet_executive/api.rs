//! Public fillet entry points: fillet B-rep edges through live fillet sessions.
//!
//! Upstream: `source/SM_API/src/SmApiBrep.cpp` (`SmApiFilletEdges` 2049-2087,
//! `SmApiFilletEdgesPerEdge` 2094-2135, `SmApiVariableRadiusFillet` 2142-2178,
//! `SmApiSurfaceSurfaceFillet` 2189-2267, `SmApiSetBevelCorners` 2305-2338,
//! `SmApiFilletPreview` 2285-2309),
//! `source/SM_API/src/SmApiFillets.cpp` (`SmApiChamferFillet` 40-113,
//! `SmApiCircularFillet` 119-185).
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`fillet_edges`] | `SmApiFilletEdges` |
//! | [`fillet_edges_per_edge`] | `SmApiFilletEdgesPerEdge` |
//! | [`variable_radius_fillet`] | `SmApiVariableRadiusFillet` |
//! | [`circular_fillet`] | `SmApiCircularFillet` |
//! | [`chamfer_fillet`] | `SmApiChamferFillet` |
//! | [`set_bevel_corners`] | `SmApiSetBevelCorners` |
//! | [`fillet_preview`] | `SmApiFilletPreview` |
//! | [`surface_surface_fillet`] | `SmApiSurfaceSurfaceFillet` |
//!
//! Deviations: the kernel argument replaces `SmApiGetOrCreateContext()`. Edges are
//! typed ids of `brep`. The operations that fillet a caller's body (all but
//! [`fillet_preview`] and [`create_face_from_surface`]) fail as a whole: on an error, or a
//! panic, every body they were given is put back as it was before the call, where
//! upstream keeps the edits made before the failure. [`fillet_edges`],
//! [`fillet_edges_per_edge`] and [`variable_radius_fillet`] refuse a stitched result that
//! is not closed and manifold when the body they were given was, where upstream
//! returns success with it (WR-212). Upstream destroys its executive (and the executive's
//! fillet-edge attribute) after `StitchAndOrient`; here the session, which holds the
//! only borrow of `brep`, is dropped first. Attributes carry no geometry, so the
//! stitch and orientation see the same topology and geometry. A body whose corners
//! need an unported corner kind returns `Unported` from the session. The
//! whole-operation wrappers here drop their session and return only the later fillet
//! failure, so the executive's own error info is not in their `Result`: a caller that
//! needs the retained missing-corner note (WR-513)
//! drives [`FilletSession`] directly and reads
//! [`FilletSession::error_info`].
//! [`circular_fillet`] and [`chamfer_fillet`] ignore `LoadFilletSolver`'s status
//! as upstream does, and skip an edge whose solver constructor fails (upstream's
//! constructor only signals the error and leaves a solver without surfaces, which
//! `LoadFilletSolver` then refuses); `Unported` still propagates. The stack-held
//! generator and handler become session-retained values. [`surface_surface_fillet`]
//! takes each surface as a [`FilletSurfaceArg`]: a free surface (upstream
//! `GetFace()` null, a temporary B-rep of its own), a face of a caller's B-rep, or a
//! second face of the first argument's B-rep (two `&mut` borrows of one B-rep are not
//! expressible); the same free surface reference twice is one surface, as upstream
//! the second `GetFace()` sees the first temporary face. The faces' surfaces are
//! copied into the solver (upstream the face's own surface pointer); the first base
//! B-rep is the session's target, a distinct second one its second base B-rep. The
//! fillet B-rep is returned (`None` when the offset surfaces do not intersect,
//! upstream `SM_SUCCESS` with a null result); the temporary B-reps are dropped (upstream
//! `SetOwner(NULL)` and `delete`). The port's cached topology fields (`Edge::vertices`,
//! `Face::shell`, `Face::loops`, `Loop::face`, `Loop::edges`, `Shell::faces`), which the
//! edits rewire only through the use links, are rewritten by
//! [`Brep::refresh_cached_topology`] before each public fillet operation returns: in the
//! returned and borrowed bodies, on success and on an error (upstream reads those fields
//! through the uses and has no equivalent step; nothing else changes). Callers can run
//! [`crate::topology::integrity::check`] immediately, without a manual refresh.
//! Validation-only returns leave untouched bodies alone. The `create_face_from_surface`
//! construction helper adds one face; its callers finalize the body. [`fillet_preview`]
//! returns copies of the preview surfaces (upstream hands out the executive's own, which
//! it never frees); like upstream it does not check the radius
//! ([`is_radius_supported`]). No recursion.

use super::p1::is_radius_supported;
use super::session::FilletSession;
use crate::blend::fillet_executive::p2::SurfaceFilletOptions;
use crate::blend::fillet_geom::p1::FilletSolverId;
use crate::blend::fillet_solver::p1::{
    FilletSurfaceGenerator, FilletSurfaceGeneratorType, MakeSurfaceBlendSih,
};
use crate::blend::fillet_standard_solver::p1::{BoundaryTrimmingType, FilletLaw};
use crate::error::blend::BlendFailure;
use crate::error::{EntityRef, Result, SolidError};
use crate::kernel::Kernel;
use crate::math::PI;
use crate::surface::surface::Surface;
use crate::topology::brep::p1;
use crate::topology::brep::p2::is_closed_manifold;
use crate::topology::brep::p5::{stitch_and_orient, StitchAndOrientOptions};
use crate::topology::{Brep, EdgeId, FaceId, VertexId};

const OP: &str = "blend::fillet_executive::api";

/// Run `fillet` (a session's set-up, the filleting and the stitch) on `brep`, which
/// fails as a whole (not upstream, which keeps the edits made before a failure): on
/// any error, and on a panic, the body is put back as it was before the call
/// ([`Brep::with_rollback`]), so a refused or failed round leaves a body the caller can
/// still use. A kept result is `fillet`'s own: the snapshot shares
/// nothing with `brep`, so `fillet` edits the caller's own objects (curve owners
/// included). The snapshot fails, before anything is changed, only where
/// [`Brep::snapshot`] does: on geometry nested deeper than `MAX_GEOMETRY_NESTING`, or
/// while a face's surface owner is cleared.
///
/// A kernel whose cancel token fired returns `Cancelled` in place of `Ok` (#2136), with
/// the body put back, as on any other failure.
fn failing_as_a_whole(
    k: &mut Kernel,
    brep: &mut Brep,
    fillet: impl FnOnce(&mut Kernel, &mut Brep) -> Result<()>,
) -> Result<()> {
    let result = crate::blend::definition_check::keeping_blend_face_log(k, |k| {
        brep.with_rollback(
            |brep| {
                fillet(k, brep)?;
                // A cancel observed before the commit discards the edit and its log.
                k.check_cancelled(OP)
            },
            Result::is_ok,
        )
    });
    // (not upstream: the port's cached topology fields, true again for the caller,
    // whichever body it gets back)
    brep.refresh_cached_topology();
    result
}

/// [`failing_as_a_whole`] for a fillet that keeps a closed manifold body one (not
/// upstream, WR-212): when `brep` is closed and manifold ([`is_closed_manifold`]: no shell
/// vertices and every edge manifold, whatever the regions say, as the offset and shell
/// gates ask) and `fillet`'s stitched result is not, the call fails and the body is put
/// back. Upstream's `DoFilleting` ignores the `bMaybeNotSolid` that
/// `OrientTrimmedSurfaces` reports and returns success with that body. The refusal names
/// no entity: the result's edges are gone with it. A body that was not closed and
/// manifold (a sheet, or solids touching along an edge) is not checked: nothing it was can
/// be lost. A cancel that fired during `fillet` ends the call as `Cancelled` before the
/// result is checked.
fn keeping_a_solid_closed(
    k: &mut Kernel,
    brep: &mut Brep,
    fillet: impl FnOnce(&mut Kernel, &mut Brep) -> Result<()>,
) -> Result<()> {
    let closed = is_closed_manifold(brep)?;
    failing_as_a_whole(k, brep, |k, brep| {
        fillet(k, brep)?;
        k.check_cancelled(OP)?;
        if closed && !is_closed_manifold(brep)? {
            return Err(SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "the stitched fillet left a closed manifold body open or non-manifold: \
                          the executive built and stitched faces that do not close the body (for \
                          example rails that cross on a face) instead of refusing them",
                },
            ));
        }
        Ok(())
    })
}

/// `SM_ERR_INVALID_INPUT`: the API refuses an empty edge list, as a status.
fn no_edges() -> SolidError {
    SolidError::blend(OP, BlendFailure::NoEdgesGiven)
}

/// `SM_ERR_INVALID_INPUT` unless `size` is a size the fillet builds on `brep`
/// ([`is_radius_supported`]: at least eight times its tolerance).
fn supported_size(size: f64, brep: &Brep) -> Result<()> {
    let tolerance = brep.tolerance();
    if is_radius_supported(size, tolerance) {
        return Ok(());
    }
    Err(SolidError::blend(
        OP,
        BlendFailure::SizeBelowResolution { size, tolerance },
    ))
}

/// `SM_ERR_INVALID_INPUT` unless a list of one entry per edge holds `given` entries for
/// `edges` edges.
fn one_per_edge(edges: usize, given: usize) -> Result<()> {
    if given == edges {
        return Ok(());
    }
    Err(SolidError::blend(
        OP,
        BlendFailure::PerEdgeListLength { edges, given },
    ))
}

/// `SM_ERR_INVALID_INPUT`: a face of the first surface's body is given where the first
/// surface has none.
fn no_first_body() -> SolidError {
    SolidError::blend(OP, BlendFailure::NoFirstBody)
}

/// `SmApiFilletEdges`: fillet `edges` of `brep` with one constant `radius` and
/// cross-section (`xsect_type` 0 linear, 2 blend curve, any other value circular),
/// then `StitchAndOrient` with its defaults. `continuity` (1, 2 or 3 for G1-G3) and
/// `thumbweight` apply to blend-curve cross-sections.
///
/// The executive's own error info is not returned here: this wrapper drops its session
/// and returns only the later fillet failure. A caller that needs the retained
/// missing-corner note (WR-513) drives
/// [`FilletSession`] directly and reads [`FilletSession::error_info`].
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for an empty edge list or a radius below 8 times the
/// B-rep tolerance ([`is_radius_supported`]); the fillet executive's errors, and a
/// failure for a closed and manifold body whose result is not (WR-212),
/// with the body as it was before the call (not upstream, which keeps the edits made before the failure
/// and returns success with a result that is not closed).
pub fn fillet_edges(
    k: &mut Kernel,
    brep: &mut Brep,
    edges: &[EdgeId],
    radius: f64,
    xsect_type: u32,
    continuity: u32,
    thumbweight: f64,
) -> Result<()> {
    fillet_edges_with(
        k,
        brep,
        edges,
        radius,
        xsect_type,
        continuity,
        thumbweight,
        true,
    )
}

/// [`fillet_edges`], with a lone round bigger than a face beside its edge rolling past that
/// face's far edge on the face continued and swallowing it, as fillets were built before
/// tangency-labs/solidcraft#30466 ([`FilletSession::set_keep_edges`] off), where
/// [`fillet_edges`] keeps the edge.
///
/// # Errors
/// As [`fillet_edges`].
pub fn fillet_edges_rolling_past(
    k: &mut Kernel,
    brep: &mut Brep,
    edges: &[EdgeId],
    radius: f64,
    xsect_type: u32,
    continuity: u32,
    thumbweight: f64,
) -> Result<()> {
    fillet_edges_with(
        k,
        brep,
        edges,
        radius,
        xsect_type,
        continuity,
        thumbweight,
        false,
    )
}

/// [`fillet_edges`], its lone rounds keeping the far edges of faces they are bigger than as
/// `keep_edges` says.
#[allow(clippy::too_many_arguments)]
fn fillet_edges_with(
    k: &mut Kernel,
    brep: &mut Brep,
    edges: &[EdgeId],
    radius: f64,
    xsect_type: u32,
    continuity: u32,
    thumbweight: f64,
    keep_edges: bool,
) -> Result<()> {
    if edges.is_empty() {
        return Err(no_edges());
    }
    supported_size(radius, brep)?;
    keeping_a_solid_closed(k, brep, |k, brep| {
        let status = {
            let mut session = FilletSession::new(k, brep)?;
            session.set_keep_edges(keep_edges);
            session
                .prepare_constant_radius_edges(
                    k,
                    edges,
                    radius,
                    xsect_type,
                    continuity,
                    thumbweight,
                )
                .and_then(|()| session.do_fillet(k))
        };
        check_separate_end_limit(status, brep)?;
        stitch_and_orient(k, brep, &StitchAndOrientOptions::default())
    })
}

/// `SmApiFilletEdgesPerEdge`: fillet `edges` of `brep` with a constant radius and
/// cross-section type per edge, then `StitchAndOrient` with its defaults.
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for an empty edge list, when `radii` or `xsect_types`
/// does not hold one entry per edge, or for a radius below 8 times the B-rep
/// tolerance ([`is_radius_supported`]); the fillet executive's errors, and a failure for
/// a closed and manifold body whose result is not (WR-212), with the body
/// as it was before the call (not upstream).
pub fn fillet_edges_per_edge(
    k: &mut Kernel,
    brep: &mut Brep,
    edges: &[EdgeId],
    radii: &[f64],
    xsect_types: &[FilletSurfaceGeneratorType],
    continuity: u32,
    thumbweight: f64,
) -> Result<()> {
    if edges.is_empty() {
        return Err(no_edges());
    }
    one_per_edge(edges.len(), radii.len())?;
    one_per_edge(edges.len(), xsect_types.len())?;
    for &radius in radii {
        supported_size(radius, brep)?;
    }
    keeping_a_solid_closed(k, brep, |k, brep| {
        let status = {
            let mut session = FilletSession::new(k, brep)?;
            session
                .prepare_per_edge_constant_radius(
                    k,
                    edges,
                    radii,
                    xsect_types,
                    continuity,
                    thumbweight,
                )
                .and_then(|()| session.do_fillet(k))
        };
        check_separate_end_limit(status, brep)?;
        stitch_and_orient(k, brep, &StitchAndOrientOptions::default())
    })
}

/// The edge-list APIs require eight body tolerances at entry, even for a round.
/// Do not suggest a geometric limit these callers could not retry.
fn check_separate_end_limit(status: Result<()>, body: &Brep) -> Result<()> {
    if let Err(SolidError::FilletRefused { operation, fit, .. }) = &status {
        if *operation == super::session::finish::SEPARATE_ENDS_OP {
            supported_size(fit.size, body)?;
        }
    }
    status
}

/// `SmApiVariableRadiusFillet`: fillet `edges` of `brep` with a radius running
/// linearly from `start_radius` to `end_radius` along each edge
/// (`SmLinearFilletLaw`) and one cross-section (`xsect_type` 0 linear, 2 blend
/// curve, any other value circular), then `StitchAndOrient` with its defaults.
/// `continuity` (1, 2 or 3 for G1-G3) applies to blend-curve cross-sections, whose
/// thumbweight is the `SetFilletParameters` default with the G^n section, the fork's
/// `SM_GN_DEFAULT_THUMBWEIGHT` (upstream's `1.0`, which the G^n section refuses).
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for an empty edge list or a start or end radius below 8
/// times the B-rep tolerance ([`is_radius_supported`]); the fillet executive's errors,
/// and a failure for a closed and manifold body whose result is not
/// (WR-212), with the body as it was before the call (not upstream).
pub fn variable_radius_fillet(
    k: &mut Kernel,
    brep: &mut Brep,
    edges: &[EdgeId],
    start_radius: f64,
    end_radius: f64,
    xsect_type: u32,
    continuity: u32,
) -> Result<()> {
    if edges.is_empty() {
        return Err(no_edges());
    }
    supported_size(start_radius, brep)?;
    supported_size(end_radius, brep)?;
    let law = FilletLaw::linear(start_radius, end_radius, None);
    keeping_a_solid_closed(k, brep, |k, brep| {
        {
            let mut session = FilletSession::new(k, brep)?;
            session
                .prepare_variable_radius_edges(k, edges, start_radius, law, xsect_type, continuity)
                .and_then(|()| session.do_fillet(k))
        }?;
        stitch_and_orient(k, brep, &StitchAndOrientOptions::default())
    })
}

/// Keep a value of an upstream call whose status is ignored; `Unported` propagates.
fn ignored<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is_unported_or_cancelled() => Err(error),
        Err(_) => Ok(None),
    }
}

/// The edge solver kind the all-edge wrappers construct.
#[derive(Clone, Copy)]
enum AllEdgeSolver {
    /// `SmConstantRadiusFS(.., dRadius, pEU)`.
    ConstantRadius,
    /// `SmConstantDistanceFS(.., dDistance, pEU)`.
    ConstantDistance,
}

/// The shared body of `SmApiCircularFillet` and `SmApiChamferFillet`: an
/// `SmMakeSurfaceBlendSIH(1.0)` handler, global merge, one solver per edge with a
/// blend edge use (in `GetEdges` order) with `generator`, then
/// `CreateFilletCorners`, every corner a bevel when `bevel_corners`, and
/// `DoFilleting`.
fn fillet_all_edges(
    k: &mut Kernel,
    session: &mut FilletSession<'_>,
    solver_kind: AllEdgeSolver,
    value: f64,
    generator: FilletSurfaceGenerator,
    bevel_corners: bool,
) -> Result<()> {
    let tol = session.target().tolerance();
    let generator = session.add_surface_generator(generator)?;

    // Define self-intersection handler for edge fillets
    let step_back_factor = 1.0;
    session.set_self_intersection_handler(Some(MakeSurfaceBlendSih::new(step_back_factor)));
    session.set_do_global_merge(true);

    for edge in p1::edges(session.target(), None)? {
        let Some(edgeuse) = session.blend_edgeuse(k, edge)? else {
            continue;
        };
        let ang_tol = 30.0 * PI / 180.0;
        let tan_tol = 2.0 * PI / 180.0;
        let solver: Option<FilletSolverId> = ignored(match solver_kind {
            AllEdgeSolver::ConstantRadius => {
                session.new_constant_radius_solver(k, edgeuse, value, tol, ang_tol, tan_tol)
            }
            AllEdgeSolver::ConstantDistance => {
                session.new_constant_distance_solver(k, edgeuse, value, tol, ang_tol, tan_tol)
            }
        })?;
        let Some(solver) = solver else {
            continue;
        };
        session.set_solver_generator(solver, generator)?;
        // fork 66b02de passes this on (SER)
        session.load_solver(k, solver)?;
    }

    session.create_corners(k, None)?;
    if bevel_corners {
        for corner in session.fillet_corners()? {
            session.set_corner_bevel(corner, true)?;
        }
    }
    session.do_filleting(k, None)
}

/// `SmApiCircularFillet`: fillet every edge of `brep` that bounds a blendable
/// sector with a circular cross-section of `radius` (exact arcs,
/// `SmCircularCrossSectionFSG(FALSE, 1.0e-3)`), then `StitchAndOrient` with its
/// defaults.
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for a radius below 8 times the B-rep tolerance
/// ([`is_radius_supported`]); the fillet executive's errors, with the body as it was
/// before the call (not upstream).
pub fn circular_fillet(k: &mut Kernel, brep: &mut Brep, radius: f64) -> Result<()> {
    supported_size(radius, brep)?;
    failing_as_a_whole(k, brep, |k, brep| {
        {
            let mut session = FilletSession::new(k, brep)?;
            fillet_all_edges(
                k,
                &mut session,
                AllEdgeSolver::ConstantRadius,
                radius,
                FilletSurfaceGenerator::circular(false, 1.0e-3, false, false),
                false,
            )
        }?;
        // This operation requires stitching for some reason
        stitch_and_orient(k, brep, &StitchAndOrientOptions::default())
    })
}

/// `SmApiChamferFillet`: chamfer every edge of `brep` that bounds a blendable
/// sector with a linear cross-section of chord length `distance`
/// (`SmConstantDistanceFS`), every corner a bevel. Unlike the other entry points
/// there is no `StitchAndOrient`.
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for a distance below 8 times the B-rep tolerance
/// ([`is_radius_supported`]); the fillet executive's errors, with the body as it was
/// before the call (not upstream).
pub fn chamfer_fillet(k: &mut Kernel, brep: &mut Brep, distance: f64) -> Result<()> {
    supported_size(distance, brep)?;
    failing_as_a_whole(k, brep, |k, brep| {
        let mut session = FilletSession::new(k, brep)?;
        fillet_all_edges(
            k,
            &mut session,
            AllEdgeSolver::ConstantDistance,
            distance,
            FilletSurfaceGenerator::Linear,
            true,
        )
    })
}

/// `SmApiSetBevelCorners`: fillet `edges` of `brep` with a constant circular
/// `radius` (`SetFilletParameters` with its default continuity 1 and thumbweight
/// 1.0), make the corners at `bevel_vertices` bevels, then `DoFilleting` and
/// `StitchAndOrient` with its defaults.
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for an empty edge list or a radius below 8 times the B-rep
/// tolerance ([`is_radius_supported`]); `SM_ERR_NULL_POINTER` for a bevel vertex
/// without a corner entry; the fillet executive's errors. On an error the body is as it
/// was before the call (not upstream).
pub fn set_bevel_corners(
    k: &mut Kernel,
    brep: &mut Brep,
    edges: &[EdgeId],
    radius: f64,
    bevel_vertices: &[VertexId],
) -> Result<()> {
    if edges.is_empty() {
        return Err(no_edges());
    }
    supported_size(radius, brep)?;
    failing_as_a_whole(k, brep, |k, brep| {
        {
            let mut session = FilletSession::new(k, brep)?;
            // SetFilletParameters(.., SM_FSG_CIRCULAR, SM_FS_CONST_RADIUS, dRadius, NULL,
            // -1, -1, -1, -1) with lContinuity = 1, dThumbweight = 1.0 defaulted
            session
                .prepare_constant_radius_edges(k, edges, radius, 1, 1, 1.0)
                .and_then(|()| session.create_corners(k, None))
                .and_then(|()| {
                    for vertex in bevel_vertices {
                        session.set_bevel_corner(*vertex)?;
                    }
                    Ok(())
                })
                .and_then(|()| session.do_filleting(k, None))
        }?;
        stitch_and_orient(k, brep, &StitchAndOrientOptions::default())
    })
}

/// `SmApiFilletPreview`: the untrimmed fillet surfaces a constant circular `radius`
/// fillet of `edges` of `brep` would use (`SetFilletParameters` with its default
/// continuity 1 and thumbweight 1.0, then `GetPreviewFilletSurfaces`), without filleting:
/// each solver's surfaces in order, `None` for a fillet geometry without one. The corners
/// are built in the session's pseudo-B-rep; `brep` keeps its faces.
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for an empty edge list; the fillet executive's errors (`SM_ERR`
/// when no edge gets a solver).
pub fn fillet_preview(
    k: &mut Kernel,
    brep: &mut Brep,
    edges: &[EdgeId],
    radius: f64,
) -> Result<Vec<Option<Surface>>> {
    if edges.is_empty() {
        return Err(no_edges());
    }
    let preview = {
        let mut session = FilletSession::new(k, brep)?;
        // SetFilletParameters(.., SM_FSG_CIRCULAR, SM_FS_CONST_RADIUS, dRadius, NULL,
        // -1, -1, -1, -1) with lContinuity = 1, dThumbweight = 1.0 defaulted
        session
            .prepare_constant_radius_edges(k, edges, radius, 1, 1, 1.0)
            .and_then(|()| session.preview_fillet_surfaces(k))
    };
    // (not upstream: the port's cached topology fields, true again for the caller)
    brep.refresh_cached_topology();
    preview
}

/// `SmBrep::CreateFaceFromSurface(pSurface, pSurface->GetNaturalUVDomain(), pFace)`:
/// a face of `brep` on a copy of `surface` over its natural domain (the temporary
/// B-reps of [`surface_surface_fillet`]).
///
/// # Errors
/// Those of the face construction.
pub fn create_face_from_surface(
    k: &mut Kernel,
    brep: &mut Brep,
    surface: &Surface,
) -> Result<FaceId> {
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    crate::topology::brep::sheet::face_on(k, brep, surface.clone(), &domain)
}

/// One surface argument of [`surface_surface_fillet`] (upstream an `SmSurface*` that
/// may or may not belong to a face).
#[derive(Debug)]
pub enum FilletSurfaceArg<'a> {
    /// A surface without a face (`GetFace()` null): it gets a face over its natural
    /// domain in a temporary B-rep of its own. The same reference passed for both
    /// surfaces is one surface (one temporary face).
    Free(&'a Surface),
    /// The surface of `face` of `body`; the fillet's rail on it is merged into `body`.
    Face {
        /// The face's B-rep.
        body: &'a mut Brep,
        /// The face.
        face: FaceId,
    },
    /// Second argument only, with a [`FilletSurfaceArg::Face`] first: the surface of
    /// `face` of the first argument's body (the first face itself for the same
    /// surface twice).
    FirstBodyFace(FaceId),
}

/// A base surface's B-rep: the caller's, or a temporary one.
enum BaseBrep<'a> {
    Caller(&'a mut Brep),
    Temporary(Box<Brep>),
}
impl BaseBrep<'_> {
    fn brep(&mut self) -> &mut Brep {
        match self {
            Self::Caller(body) => body,
            Self::Temporary(body) => body,
        }
    }

    /// Rewrite a caller's cached topology fields from its use links; a temporary B-rep
    /// is dropped with them, so it is skipped.
    fn refresh_cached_topology(&mut self) {
        if let Self::Caller(body) = self {
            body.refresh_cached_topology();
        }
    }
}

/// `new(*pContext) SmBrep()` and `CreateFaceFromSurface(pSurface,
/// pSurface->GetNaturalUVDomain(), pFace)`: a temporary B-rep for a free surface.
fn temporary_face(k: &mut Kernel, surface: &Surface) -> Result<(Brep, FaceId)> {
    let mut temp = crate::topology::brep::p3::new_brep(
        k,
        crate::geom::tol::USE_DEFAULT,
        crate::geom::tol::USE_DEFAULT,
    )?;
    let face = create_face_from_surface(k, &mut temp, surface)?;
    Ok((temp, face))
}

/// A face argument's face, which must carry a surface (upstream a surface pointer).
fn owned_face(body: &Brep, face: FaceId) -> Result<FaceId> {
    if body.face(face)?.surface.is_none() {
        return Err(SolidError::blend_at(
            OP,
            BlendFailure::FaceHasNoSurface,
            EntityRef::Face(face),
        ));
    }
    Ok(face)
}

/// `SmApiSurfaceSurfaceFillet`: a fillet between two arbitrary surfaces with signed
/// radii from each (`SmFilletExecutive::SurfaceSurfaceFillet` with cross-section
/// accuracy 0.1, `SM_BT_MAXIMAL` fillet trimming and no base-surface trimming).
/// A surface that already belongs to a face is filleted on that face, whose B-rep the
/// rail is merged into (the two faces may belong to one B-rep or to two); a free
/// surface gets a face over its natural domain in a temporary B-rep, discarded
/// afterwards. `tolerance` is the largest distance of the rails from the base
/// surfaces; `xsect_type` is 0 linear, 1 approximated circular, 2 exact circular;
/// `mirror` makes an inside-out fillet and `complement` the complementary circular
/// cross section. The B-rep of the fillet surfaces, `None` when the offset surfaces do
/// not intersect.
///
/// # Errors
/// `SM_ERR_INVALID_INPUT` for a [`FilletSurfaceArg::FirstBodyFace`] first argument or
/// after a free first one, or a face without surface; those of the temporary faces
/// and of `SurfaceSurfaceFillet`, with the caller's bodies as they were before the call
/// (not upstream).
#[allow(clippy::too_many_arguments)] // the upstream entry point's parameters
pub fn surface_surface_fillet(
    k: &mut Kernel,
    surface1: FilletSurfaceArg<'_>,
    surface2: FilletSurfaceArg<'_>,
    radius1: f64,
    radius2: f64,
    tolerance: f64,
    xsect_type: u32,
    mirror: bool,
    complement: bool,
) -> Result<Option<Brep>> {
    // if( !pSurface1->GetFace() ): a temporary B-rep with a face on the surface
    let free1 = match &surface1 {
        FilletSurfaceArg::Free(surface) => Some(*surface),
        _ => None,
    };
    let (mut base1, face1) = match surface1 {
        FilletSurfaceArg::Free(surface) => {
            let (temp, face) = temporary_face(k, surface)?;
            (BaseBrep::Temporary(Box::new(temp)), face)
        }
        FilletSurfaceArg::Face { body, face } => {
            let face = owned_face(body, face)?;
            (BaseBrep::Caller(body), face)
        }
        FilletSurfaceArg::FirstBodyFace(_) => return Err(no_first_body()),
    };
    // if( !pSurface2->GetFace() ): the same surface as the first now has a face
    let (mut base2, face2) = match surface2 {
        FilletSurfaceArg::Free(surface) if free1.is_some_and(|s| std::ptr::eq(s, surface)) => {
            (None, face1)
        }
        FilletSurfaceArg::Free(surface) => {
            let (temp, face) = temporary_face(k, surface)?;
            (Some(BaseBrep::Temporary(Box::new(temp))), face)
        }
        FilletSurfaceArg::Face { body, face } => {
            let face = owned_face(body, face)?;
            (Some(BaseBrep::Caller(body)), face)
        }
        FilletSurfaceArg::FirstBodyFace(face) => {
            if free1.is_some() {
                return Err(no_first_body());
            }
            (None, owned_face(base1.brep(), face)?)
        }
    };
    let options = SurfaceFilletOptions {
        xsect_type,
        xsect_accuracy: 0.1,
        trim_type: BoundaryTrimmingType::Maximal,
        base_trim_type: 0,
        mirror,
        complement,
    };
    let fillet_on = |k: &mut Kernel, body1: &mut Brep, body2: Option<&mut Brep>| {
        let mut session = FilletSession::with_second_base(k, body1, body2)?;
        let made = session.surface_surface_fillet(
            k,
            [face1, face2],
            radius1,
            radius2,
            tolerance,
            &options,
        )?;
        Ok(if made {
            session.take_fillet_brep()
        } else {
            None
        })
    };
    // (not upstream, which keeps the edits a rail merge made before a failure: the
    // operation fails as a whole, as `failing_as_a_whole`, every base B-rep put back as
    // it was before the call)
    let result = base1.brep().with_rollback(
        |body1| match base2.as_mut() {
            Some(base2) => base2
                .brep()
                .with_rollback(|body2| fillet_on(k, body1, Some(body2)), Result::is_ok),
            None => fillet_on(k, body1, None),
        },
        Result::is_ok,
    );
    // (not upstream: the port's cached topology fields, true again for the caller in the
    // bodies whose faces a rail merged into, whichever body the caller gets back, and in
    // the returned fillet B-rep. A rail merge rewires only the use links. The temporary
    // B-reps are dropped with their faces; the surfaces stay the caller's.)
    base1.refresh_cached_topology();
    if let Some(base2) = base2.as_mut() {
        base2.refresh_cached_topology();
    }
    let mut fillet = result?;
    if let Some(fillet) = fillet.as_mut() {
        fillet.refresh_cached_topology();
    }
    Ok(fillet)
}

#[cfg(test)]
#[path = "api_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
