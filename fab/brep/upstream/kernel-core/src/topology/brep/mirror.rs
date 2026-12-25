//! `SmBrep::Mirror`: mirrors a B-rep about the XY plane of an axis placement.
//!
//! Upstream: `source/SMLib/src/SmBrep.cpp` (`SmBrep::Mirror`, `sm_ReverseReflectionEdgeuses`,
//! `sm_SwapReflectionShells`), `source/SMLib/inc/SmBrep.h`.
//!
//! | Rust                                            | Upstream                                   |
//! |-------------------------------------------------|--------------------------------------------|
//! | [`mirror`], [`mirror_with_notifications`]       | `SmBrep::Mirror`                           |
//! | [`transform_matrix`], [`transform_matrix_with_notifications`] | `SmBrep::Transform(const double[4][4], SmBoolean)` |
//! | `fold_status` (private)                         | `eStat = std::max(..., eStat)`             |
//! | `Axis2Placement::mirror_point`                  | `SmAxis2Placement::MirrorPoint`            |
//! | `Axis2Placement::mirror_vector`                 | `SmAxis2Placement::MirrorVector`           |
//! | `Curve::create_mirror_curve`                    | `SmCurve::CreateMirrorCurve` (virtual)     |
//! | `Surface::create_mirror_surface`                | `SmSurface::CreateMirrorSurface` (virtual) |
//! | `BSplineSurface::create_mirror_surface`         | `SmBSplineSurface::CreateMirrorSurface`    |
//! | `OffsetSurface::create_mirror_surface`          | `SmOffsetSurface::CreateMirrorSurface`     |
//! | `CrvOnSurf::create_mirror_curve`                | `SmCrvOnSurf::CreateMirrorCurve`           |
//! | `CrvInVolume::create_mirror_curve`              | `SmCrvInVolume::CreateMirrorCurve`         |
//!
//! (`BSplineCurve::create_mirror_curve`, `SrfInVolume::create_mirror_surface`,
//! `topology::brep::p1::reverse_reflection_edgeuses` and `swap_reflection_shells` were
//! ported before this unit.)
//!
//! Deviations: the steps run in upstream's order with its statuses: the editing
//! notifications of the vertices, edges and faces (`Notify` statuses ignored), then
//! `SER` on every curve and surface creation, `CopyAndAddAnalytics`, `ReplaceSurface`,
//! `RemoveUVTrimCurves` and `CreateUVTrimCurves`. An edge's old curve and a face's
//! temporary mirror surface are dropped where upstream deletes them. A curve or surface
//! wrapping a volume (`SmCrvInVolume`, `SmSrfInVolume`) mirrors its own copy of the
//! volume (parts are held by value), where upstream also edits a volume the object does
//! not own. Composite edges do not exist in the arena model (`sEdges` is the edge
//! alone). The NURBs of analytic surfaces without one are made before the infinite region
//! search (`make_missing_nurbs`), where upstream's bounding box makes them lazily. Each
//! face keeps its UV domain across
//! `ReplaceSurface` (upstream's `SetSurface` gives it the new surface's whole natural
//! domain), as `Transform` keeps it when it moves a surface in place: the mirrored surface
//! keeps the face's parameters. The debug drawing code is omitted. No recursion is
//! introduced here.
//!
//! A torus stays a torus (not upstream, #26246). `CopyAndAddAnalytics` has no torus, so
//! upstream's reflected torus face comes back as a surface of revolution or a bare B-spline,
//! where a reflected plane, cylinder, cone or sphere keeps its kind. For a face whose surface
//! is a torus the mirrored torus is built from the source's numbers (the mirror images of the
//! origin and of the x and y axes, the same radii) on the reflected NURB
//! ([`AnalyticSupport::build_unless_found_stands`], which proves the two agree, turning the
//! frame's x axis onto the NURB's first meridian where it must); where it does not prove, the
//! face takes upstream's copy. Recognition is not changed: no other surface becomes a torus.
//!
//! [`transform_matrix`] runs upstream's steps and branches in order: the low-work
//! test (where its `AngleBetween` fails, `degenerate_low_work_transform` applies
//! upstream's reading of the matrix only when the result passes the Level 2 check),
//! `SVDecompose` (status ignored upstream; a failure here is `SM_ERR` without
//! touching the B-rep, where upstream reads the arrays the failed call left), then
//! the `Transform` / `Mirror` sequence, every status folded with `std::max` (the error
//! with the largest code is returned; one without an exact status counts as `SM_ERR`).
//! After the decomposition, a failed `SetCanonical` or `AngleBetween` is returned, as
//! the fork does (WR-658), where upstream reads the angle as `0`.

use crate::error::topology::TopologyFailure;
use crate::error::{ignore_status, Failure, Result, SolidError};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::matrix::Matrix;
use crate::kernel::Kernel;
use crate::math::{Vec3, EFF_ZERO, EFF_ZERO_RAD, HALF_PI};
use crate::query::brep::BrepQuery;
use crate::surface::implicit::AnalyticSupport;
use crate::surface::surface::p2::{Surface, SurfaceKind};
use crate::topology::brep::p1::{
    curve_owners, reverse_reflection_edgeuses, surface_owners, swap_reflection_shells,
    SetRegionVoidType,
};
use crate::topology::brep::p5::{
    brep_faces, brep_regions, brep_vertices, find_and_set_infinite_region, notify_edge_pre_edit,
    notify_face_pre_edit, notify_pre_edit, notify_vertex_pre_edit, plain_edit, replace_surface,
    set_edge_curve_owner, set_joined_edge_curve, set_vertex_point, transform_ahead_of_mirror,
    transform_owner_key, transform_with_notifications, with_notifications, EditNotifyEnv,
};
use crate::topology::brep::validation::{check_brep_with_keys, CheckLevel};
use crate::topology::Brep;
use crate::EntityRef;

const OP: &str = "topology::brep::mirror::mirror";

/// `SmBrep::Mirror(crMirrorPlane)`: mirrors every vertex point, edge curve and face
/// surface about the XY plane of `mirror_plane`, reverses the radial order of the edge
/// uses and swaps the shells of the face uses (a reflection turns the B-rep inside out),
/// rebuilds the UV trim curves and, with more than one region, finds the infinite
/// region again.
///
/// # Errors
///
/// `SM_ERR` for an edge curve or face surface of a kind without `CreateMirrorCurve` /
/// `CreateMirrorSurface` (see [`crate::curve::curve::Curve::create_mirror_curve`],
/// [`crate::surface::surface::Surface::create_mirror_surface`]); `InvalidInput` where
/// upstream dereferences null (an edge without curve, a face without surface or
/// face uses); those of the callees.
pub fn mirror(k: &mut Kernel, b: &mut Brep, mirror_plane: &Axis2Placement) -> Result<()> {
    mirror_with_notifications(k, b, mirror_plane, None)
}

/// [`mirror`] notifying through the caller's environment `notifications` (a plain edit
/// under the kernel's identities when `None`).
///
/// # Errors
///
/// Those of [`mirror`].
pub fn mirror_with_notifications(
    k: &mut Kernel,
    b: &mut Brep,
    mirror_plane: &Axis2Placement,
    notifications: Option<&mut EditNotifyEnv<'_>>,
) -> Result<()> {
    if let Some(env) = notifications {
        mirror_in(k, b, mirror_plane, env)
    } else {
        plain_edit(k, b, |k, b, env| mirror_in(k, b, mirror_plane, env))
    }
}

fn mirror_in(
    k: &mut Kernel,
    b: &mut Brep,
    mirror_plane: &Axis2Placement,
    env: &mut EditNotifyEnv<'_>,
) -> Result<()> {
    let owner_keys = env.key_of;
    let mut notifications = Some(env);

    // notify Brep of editing operation
    ignore_status(notify_pre_edit(k, b, notifications.as_deref_mut()))?;

    // mirror every vertex->Point
    for vertex in brep_vertices(b)? {
        let point = b.vertex(vertex)?.point;
        ignore_status(notify_vertex_pre_edit(
            k,
            b,
            vertex,
            notifications.as_deref_mut(),
        ))?;
        set_vertex_point(
            k,
            b,
            vertex,
            mirror_plane.mirror_point(point),
            notifications.as_deref_mut(),
        )?;
    }

    // mirror every edge - reverse radial orderings: for every Brep->Curve
    for edge in curve_owners(b, None, &|e| {
        transform_owner_key(b, EntityRef::Edge(e), owner_keys(EntityRef::Edge(e)))
    })? {
        ignore_status(notify_edge_pre_edit(
            k,
            b,
            edge,
            notifications.as_deref_mut(),
        ))?;
        let new_curve = b
            .edge(edge)?
            .curve
            .as_ref()
            .ok_or_else(|| SolidError::topology(OP, TopologyFailure::EdgeWithoutCurve))?
            .create_mirror_curve(k, mirror_plane)?;
        // SetCurve(pNewCurve, FALSE, FALSE) (status ignored), then SetOwner(pEdge); the
        // old curve is dropped here (upstream deletes it after the edge use reversal)
        set_joined_edge_curve(
            k,
            b,
            edge,
            Some(new_curve),
            false,
            notifications.as_deref_mut(),
        )?;
        set_edge_curve_owner(b, edge, notifications.as_deref_mut())?;
        reverse_reflection_edgeuses(b, edge)?;
    }

    // mirror every face: for every Brep->Surface
    for face in surface_owners(b, None, &|f| {
        transform_owner_key(b, EntityRef::Face(f), owner_keys(EntityRef::Face(f)))
    })? {
        ignore_status(notify_face_pre_edit(
            k,
            b,
            face,
            notifications.as_deref_mut(),
        ))?;
        // Not upstream: the face's UV domain, which `SetSurface` resets to its new surface's
        // natural domain. The mirrored surface is the NURB with its control points reflected,
        // in the same parameters, and its analytic copy keeps them too (it proves the same
        // points at the same parameters, or stays an exact copy, WR-450). So the face keeps
        // the rectangle it had, as `Transform` keeps it when it moves a surface in place.
        let domain = b.face(face)?.uv_domain;
        let source = b
            .face(face)?
            .surface
            .as_ref()
            .ok_or_else(|| SolidError::topology(OP, TopologyFailure::FaceWithoutSurface))?;
        let tmp_surface = source.create_mirror_surface(k, mirror_plane)?;

        // Copy pTmpSurface for new face, when possible as an analytic surface
        // (not upstream, #26246: a torus from the source's own numbers)
        // A proof that cannot be run keeps upstream's copy; only a stop ends the mirror.
        let new_surface = match mirrored_torus(k, source, &tmp_surface, mirror_plane) {
            Ok(Some(torus)) => torus,
            Err(e) if e.is_cancelled() => return Err(e),
            Ok(None) | Err(_) => tmp_surface.copy_and_add_analytics(k)?,
        };
        drop(tmp_surface);
        let mut modified = Vec::new();
        replace_surface(
            k,
            b,
            face,
            new_surface,
            false,
            Some(&mut modified),
            true,
            notifications.as_deref_mut(),
        )?;
        // (the face's own domain back, before its UV trims are made again)
        b.face_mut(face)?.uv_domain = domain;

        // for every Face using pSurface - remove UVTrimCurves, swap Faceuse shells
        for f in modified {
            with_notifications(b, notifications.as_deref_mut(), None, |b, env, _| {
                crate::topology::face::p1::remove_uv_trim_curves_with_notifications(b, f, env)
            })?;
            swap_reflection_shells(b, f)?;
        }
    }

    // Brep->Faces - rebuild UVTrimCurves
    for f in brep_faces(b)? {
        with_notifications(b, notifications.as_deref_mut(), None, |b, env, _| {
            crate::topology::face::p3::create_uv_trim_curves_notified(
                k,
                b,
                f,
                true,
                None,
                Some(env),
            )
            .map(|_| ())
        })?;
    }

    // Brep->Regions - FindAndSetInfiniteRegion
    if brep_regions(b)?.len() > 1 {
        make_missing_nurbs(k, b)?;
        // SmTemporaryChangeValue<SmBoolean> sChange(m_bEditingEnabled, FALSE)
        let previous = b.editing_enabled();
        b.set_editing_enabled(false);
        let query = BrepQuery::of_brep(b);
        let result = find_and_set_infinite_region(
            k,
            b,
            &query,
            None,
            SetRegionVoidType::InfiniteRegionSwap,
            None,
        );
        b.set_editing_enabled(previous);
        result?;
    }
    Ok(())
}

/// Not upstream (#26246): the mirror image of the torus `source` on `mirrored`, its NURB
/// reflected: the torus at the mirrored origin, in the frame of the mirrored x and y axes (its
/// axis is then against the image of the old one, so the sweep still runs positively about
/// it), with the source's radii. `None` where `source` is no torus, or the torus does not prove on the
/// reflected NURB ([`AnalyticSupport::build_unless_found_stands`]).
///
/// # Errors
///
/// An unported or cancelled error of [`AnalyticSupport::build_unless_found_stands`].
fn mirrored_torus(
    k: &Kernel,
    source: &Surface,
    mirrored: &Surface,
    mirror_plane: &Axis2Placement,
) -> Result<Option<Surface>> {
    let (
        Some(AnalyticSupport::Torus {
            placement,
            major_radius,
            minor_radius,
        }),
        SurfaceKind::BSpline(form),
    ) = (AnalyticSupport::of(source), mirrored.kind())
    else {
        return Ok(None);
    };
    // the z axis is x cross y of the images: the reflection turns the sweep round, and the
    // frame's axis with it
    let support = AnalyticSupport::Torus {
        placement: Axis2Placement::new(
            mirror_plane.mirror_point(placement.origin()),
            mirror_plane.mirror_vector(placement.x_axis()),
            mirror_plane.mirror_vector(placement.y_axis()),
        ),
        major_radius,
        minor_radius,
    };
    // (with no surface found beforehand: `None` unless the torus proves)
    support.build_unless_found_stands(k, form, None)
}

/// Replace mapped vertices, edge curves, and face surfaces on `b`, rebuild UV trim curves
/// for `rebuild_faces`, and refresh infinite regions when present.
///
/// # Errors
///
/// Those of the underlying B-rep editing notifications, curve/surface replacements, trim
/// curve rebuild, and region classification.
pub fn apply_deformed_geometry(
    k: &mut Kernel,
    b: &mut Brep,
    mapped_vertices: &std::collections::BTreeMap<crate::topology::VertexId, crate::math::Point3>,
    mapped_curves: std::collections::BTreeMap<
        crate::topology::EdgeId,
        crate::curve::curve::p2::Curve,
    >,
    mapped_surfaces: std::collections::BTreeMap<crate::topology::FaceId, Surface>,
    rebuild_faces: &std::collections::BTreeSet<crate::topology::FaceId>,
) -> Result<()> {
    plain_edit(k, b, |k, b, env| {
        let mut notifications = Some(env);
        ignore_status(notify_pre_edit(k, b, notifications.as_deref_mut()))?;

        for (&v, &pt) in mapped_vertices {
            ignore_status(notify_vertex_pre_edit(
                k,
                b,
                v,
                notifications.as_deref_mut(),
            ))?;
            set_vertex_point(k, b, v, pt, notifications.as_deref_mut())?;
        }

        for (e, new_curve) in mapped_curves {
            ignore_status(notify_edge_pre_edit(k, b, e, notifications.as_deref_mut()))?;
            set_joined_edge_curve(
                k,
                b,
                e,
                Some(new_curve),
                false,
                notifications.as_deref_mut(),
            )?;
            set_edge_curve_owner(b, e, notifications.as_deref_mut())?;
        }

        for (f, new_surface) in mapped_surfaces {
            ignore_status(notify_face_pre_edit(k, b, f, notifications.as_deref_mut()))?;
            let mut modified = Vec::new();
            replace_surface(
                k,
                b,
                f,
                new_surface,
                false,
                Some(&mut modified),
                true,
                notifications.as_deref_mut(),
            )?;
            for mf in modified {
                with_notifications(b, notifications.as_deref_mut(), None, |b, env, _| {
                    crate::topology::face::p1::remove_uv_trim_curves_with_notifications(b, mf, env)
                })?;
            }
        }

        for &f in rebuild_faces {
            with_notifications(b, notifications.as_deref_mut(), None, |b, env, _| {
                crate::topology::face::p3::create_uv_trim_curves_notified(
                    k,
                    b,
                    f,
                    false,
                    None,
                    Some(env),
                )
                .map(|_| ())
            })?;
        }

        if brep_regions(b)?.len() > 1 {
            make_missing_nurbs(k, b)?;
            let previous = b.editing_enabled();
            b.set_editing_enabled(false);
            let query = BrepQuery::of_brep(b);
            let result = find_and_set_infinite_region(
                k,
                b,
                &query,
                None,
                SetRegionVoidType::InfiniteRegionSwap,
                None,
            );
            b.set_editing_enabled(previous);
            result?;
        }

        Ok(())
    })
}

/// Makes the NURB of every analytic face surface that has none. Upstream's first
/// `SmBSplineSurface::CalculateBoundingBox` makes it through the virtual
/// `GetOrCreateGwNurbPointer` (`FindAndSetInfiniteRegion` calls it); the port's bounding
/// box is a `const` method that returns `SM_ERR` instead (finding
/// `query.brep--boolean-results-need-their-analytic-nurbs`), so the NURBs are made here,
/// where upstream makes them, just before that call.
fn make_missing_nurbs(k: &Kernel, b: &mut Brep) -> Result<()> {
    for f in brep_faces(b)? {
        let Some(surface) = b.face_mut(f)?.surface.as_mut() else {
            continue;
        };
        match surface.kind_mut() {
            SurfaceKind::Plane(s) if s.base().gw_nurb().is_none() => s.make_nurb()?,
            SurfaceKind::Cone(s) if s.rev().base().gw_nurb().is_none() => s.make_nurb(k)?,
            SurfaceKind::Sphere(s) if s.base().base().gw_nurb().is_none() => s.make_nurb(k)?,
            SurfaceKind::Torus(s) if s.base().base().gw_nurb().is_none() => s.make_nurb(k)?,
            SurfaceKind::SurfOfRevolution(s) if s.base().gw_nurb().is_none() => s.make_nurb(k)?,
            SurfaceKind::SurfOfExtrusion(s) if s.base().gw_nurb().is_none() => s.make_nurb(k)?,
            _ => {}
        }
    }
    Ok(())
}

/// Keeps the status of a step whose `SmStatus` upstream folds in with `std::max`:
/// `worst` holds the error with the largest status code so far (the first one on a
/// tie). Unported dependencies and preparation requests still propagate.
fn fold_status(worst: &mut Option<SolidError>, r: Result<()>) -> Result<()> {
    let Err(e) = r else { return Ok(()) };
    if e.is_unported_or_cancelled() || matches!(e, SolidError::PreparationRequired { .. }) {
        return Err(e);
    }
    let code = |e: &SolidError| e.sm_status().unwrap_or(crate::error::SM_ERR);
    if worst.as_ref().is_none_or(|w| code(&e) > code(w)) {
        *worst = Some(e);
    }
    Ok(())
}

/// Not upstream (WR-658, #16956): the low-work branch of [`transform_matrix`] when
/// `AngleBetween` of row 0 × row 1 and row 2 fails, that is when either is within the
/// zero length (`SM_IS_ZERO_SQUARED`): the matrix is singular, or scales some
/// direction by about `1e-6` or less. Upstream reads the failed angle as `0` and
/// transforms by the unit rows scaled by their lengths. That is the matrix itself when
/// the unit rows 0 and 1 are perpendicular within `SM_EFF_ZERO` (the branch's own test
/// is absolute, so short rows pass it at any angle) and row 2 is zero to working
/// precision or lies along their cross product within `SM_EFF_ZERO_RAD`. Only then is
/// the transform made, first on a [standing copy](Brep::clone_standing_for_self) in a
/// trial kernel with the same tolerances and fixes and no callbacks (so nobody is
/// notified of it), and it is applied to `b` only when the copy passes the Level 2
/// check (its geometry owners named by the body's naming scheme, as
/// [`standing`](crate::topology::brep::validation::standing) names them): a planar
/// sheet under a rank-2 map can stay a valid sheet, while a solid
/// collapses or shrinks below its tolerances. Otherwise, and for rows of zero or
/// non-finite length, a non-finite translation, sheared unit rows or a row 2 off their
/// cross product (matrices upstream's branch would not reproduce), `angle_error` is
/// returned and `b` is untouched. The fork passes `angle_error` on in every case.
///
/// # Errors
///
/// `angle_error` as above; those of [`Brep::clone_standing_for_self`], of the copy's
/// [`transform`](crate::topology::brep::p5::transform) and of the final transform;
/// an unported or cancelled error of the check.
#[allow(clippy::too_many_arguments)]
fn degenerate_low_work_transform(
    k: &mut Kernel,
    b: &mut Brep,
    disp: Vec3,
    [row0, row1, row2]: [Vec3; 3],
    scale_tolerances: bool,
    notifications: Option<&mut EditNotifyEnv<'_>>,
    angle_error: SolidError,
) -> Result<()> {
    let row0_len = row0.length();
    let row1_len = row1.length();
    let row2_len = row2.length();
    let positive = |l: f64| l.is_finite() && l > 0.0;
    let finite = disp.x.is_finite() && disp.y.is_finite() && disp.z.is_finite();
    if !(positive(row0_len) && positive(row1_len) && row2_len.is_finite() && finite) {
        return Err(angle_error);
    }
    let x = row0 / row0_len;
    let y = row1 / row1_len;
    let along = x.dot(y).abs() <= EFF_ZERO
        && (crate::geom::tol::is_zero_squared(row2.length_squared())
            || x.cross(y)
                .angle_between(row2 / row2_len)
                .is_ok_and(|angle| angle <= EFF_ZERO_RAD));
    if !along {
        return Err(angle_error);
    }
    let input_scale = Vec3::new(row0_len, row1_len, row2_len);
    let input_transform = Axis2Placement::new(disp, x, y);
    let valid = matrix_trial_valid(k, b, |trial, copy| {
        transform_with_notifications(
            trial,
            copy,
            &input_transform,
            Some(input_scale),
            scale_tolerances,
            None,
        )
    })?;
    if !valid {
        return Err(angle_error);
    }
    transform_with_notifications(
        k,
        b,
        &input_transform,
        Some(input_scale),
        scale_tolerances,
        notifications,
    )
}

/// Trial a potentially collapsing transform without notifying the caller or
/// modifying the source body. Use the same Level 2 check for both matrix paths.
fn matrix_trial_valid(
    k: &Kernel,
    b: &Brep,
    edit: impl FnOnce(&mut Kernel, &mut Brep) -> Result<()>,
) -> Result<bool> {
    let mut trial = Kernel {
        tolerances: k.tolerances,
        fixes: k.fixes,
        memoize_curve_caches: k.memoize_curve_caches,
        cancel: k.cancel.clone(),
        ..Kernel::default()
    };
    let mut copy = b.clone_standing_for_self()?;
    edit(&mut trial, &mut copy)?;
    // the geometry owners are the identities the body's naming scheme names its
    // entities by (as `check_brep` and `standing` read them): a read body's recorded
    // keys, not the arena references, or every edge fails its owner test
    let naming = copy.naming();
    let recorded = copy.geometry_owner_keys().clone();
    let keys =
        |e: EntityRef| crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e);
    match check_brep_with_keys(&mut trial, &mut copy, CheckLevel::Level2, &keys) {
        Ok(check) => Ok(check.is_valid()),
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        Err(_) => Ok(false),
    }
}

/// `SmBrep::Transform(const double[4][4], bScaleTol)`: applies the affine map
/// `p' = p·A + t` to a B-rep, where `A` is the upper-left 3x3 block of `matrix`
/// (rows `matrix[0..3]`, columns `0..3`) and `t` its fourth row (row-vector
/// convention). The fourth column is ignored.
///
/// Without shear or reflection (rows 0 and 1 perpendicular within `SM_EFF_ZERO` and
/// row 0 × row 1 along row 2 within `SM_EFF_ZERO_RAD`) this is one
/// [`transform`](crate::topology::brep::p5::transform) by the unit rows scaled by
/// their lengths. Otherwise `A = V D Uᵀ` by [`Matrix::sv_decompose`] and the B-rep is
/// transformed by `V` (scaled by its row lengths), mirrored when `V` is left-handed,
/// then transformed by `Uᵀ` scaled by `D`, mirrored and translated when `Uᵀ` is
/// left-handed. A non-uniform scale turns every geometry into NURBS. `scale_tolerances`
/// is passed to every scaling transform.
///
/// # Errors
///
/// A poorly conditioned matrix in the SVD path is first tried on a standing
/// copy. An invalid image is refused without changing the source body.
/// Otherwise, as upstream, every step runs even when an earlier one fails, and the error with
/// the largest upstream status is returned; those of
/// [`transform`](crate::topology::brep::p5::transform), [`mirror`] and
/// [`Matrix::sv_decompose`] (whose status upstream ignores).
pub fn transform_matrix(
    k: &mut Kernel,
    b: &mut Brep,
    matrix: &[[f64; 4]; 4],
    scale_tolerances: bool,
) -> Result<()> {
    transform_matrix_with_notifications(k, b, matrix, scale_tolerances, None)
}

/// [`transform_matrix`] notifying every step through the caller's environment
/// `notifications` (each step is its own plain edit under the kernel's identities when
/// `None`, as upstream's separate `Transform` and `Mirror` calls).
///
/// # Errors
///
/// Those of [`transform_matrix`].
pub fn transform_matrix_with_notifications(
    k: &mut Kernel,
    b: &mut Brep,
    matrix: &[[f64; 4]; 4],
    scale_tolerances: bool,
    notifications: Option<&mut EditNotifyEnv<'_>>,
) -> Result<()> {
    let [m0, m1, m2, m3] = matrix;
    // Setup 3x3 for SVD decomposition
    let row0 = Vec3::new(m0[0], m0[1], m0[2]);
    let row1 = Vec3::new(m1[0], m1[1], m1[2]);
    let row2 = Vec3::new(m2[0], m2[1], m2[2]);

    // Set up displacement
    let disp = Vec3::new(m3[0], m3[1], m3[2]);

    // Low work case: No sheer or reflection?
    if row0.dot(row1).abs() < EFF_ZERO {
        // a failed AngleBetween reports 0 upstream; the fork (60a8a51) passes the status
        // on. Here the degenerate matrix is applied only where the result is valid.
        let angle_check = match row0.cross(row1).angle_between(row2) {
            Ok(angle) => angle,
            Err(e) => {
                return degenerate_low_work_transform(
                    k,
                    b,
                    disp,
                    [row0, row1, row2],
                    scale_tolerances,
                    notifications,
                    e,
                );
            }
        };

        if angle_check <= EFF_ZERO_RAD {
            let row0_len = row0.length();
            let row1_len = row1.length();
            let row2_len = row2.length();

            let input_scale = Vec3::new(row0_len, row1_len, row2_len);
            let input_transform = Axis2Placement::new(disp, row0 / row0_len, row1 / row1_len);

            // Use SmBrep::Transform with no shear/reflection
            return transform_with_notifications(
                k,
                b,
                &input_transform,
                Some(input_scale),
                scale_tolerances,
                notifications,
            );
        }
    }

    // Use the same relative regularity threshold as the public body-transform
    // operation. An unproved map can still have a valid image (e.g. a sheet),
    // so trial the full decomposition rather than reject it on conditioning alone.
    // The fourth column is deliberately ignored by this API.
    let map = crate::math::Transform {
        m: [
            [row0.x, row0.y, row0.z, 0.0],
            [row1.x, row1.y, row1.z, 0.0],
            [row2.x, row2.y, row2.z, 0.0],
            [disp.x, disp.y, disp.z, 1.0],
        ],
    };
    let rows = [row0, row1, row2];
    if !map.is_regular(1e-9).is_yes()
        && !matrix_trial_valid(k, b, |trial, copy| {
            transform_matrix_svd(trial, copy, rows, disp, scale_tolerances, None)
        })?
    {
        return Err(SolidError::topology(
            "topology::brep::mirror::transform_matrix",
            TopologyFailure::NearSingularTrialInvalid,
        ));
    }
    transform_matrix_svd(k, b, rows, disp, scale_tolerances, notifications)
}

fn transform_matrix_svd(
    k: &mut Kernel,
    b: &mut Brep,
    [row0, row1, row2]: [Vec3; 3],
    disp: Vec3,
    scale_tolerances: bool,
    mut notifications: Option<&mut EditNotifyEnv<'_>>,
) -> Result<()> {
    const OP: &str = "topology::brep::mirror::transform_matrix";
    let mut sv = Matrix::from_row_major(
        3,
        3,
        vec![
            row0.x, row0.y, row0.z, row1.x, row1.y, row1.z, row2.x, row2.y, row2.z,
        ],
    )?;

    // Decompose matrix (upstream ignores the status; `sU` and `sDDiag` then hold
    // whatever the failed call left)
    let (d_diag, mut ut) = match sv.sv_decompose() {
        Ok(r) => r,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(e) => {
            return Err(
                Failure::new(OP, TopologyFailure::MatrixNotDecomposed { class: e.kind() })
                    .caused_by(e)
                    .into_error(),
            )
        }
    };
    ut.transpose()?;
    let row = |m: &Matrix, r: usize| -> Result<Vec3> {
        let v = m
            .row(r)
            .ok_or_else(|| SolidError::port_invariant(OP, "3x3 matrix row"))?;
        match v {
            [x, y, z] => Ok(Vec3::new(*x, *y, *z)),
            _ => Err(SolidError::port_invariant(OP, "3x3 matrix row")),
        }
    };
    let d = |i: usize| -> Result<f64> {
        d_diag
            .get(i)
            .copied()
            .ok_or_else(|| SolidError::port_invariant(OP, "3 singular values"))
    };

    // Build Axis2Placement and scaling vectors for transforms
    let vx = row(&sv, 0)?;
    let vy = row(&sv, 1)?;
    let vz = row(&sv, 2)?;

    let vx_len = vx.length();
    let vy_len = vy.length();
    let vz_len = vz.length();

    let mut transform_v = Axis2Placement::IDENTITY;
    let scale_v = Vec3::new(vx_len, vy_len, vz_len);
    let origin = Vec3::new(0.0, 0.0, 0.0);
    // upstream ignores SetCanonical's status
    transform_v.set_canonical(origin, vx / vx_len, vy / vy_len)?;

    let utx = row(&ut, 0)?;
    let uty = row(&ut, 1)?;
    let utz = row(&ut, 2)?;

    let utx_len = utx.length();
    let uty_len = uty.length();
    let utz_len = utz.length();

    let mut transform_ut = Axis2Placement::IDENTITY;
    let scale_ut = Vec3::new(utx_len * d(0)?, uty_len * d(1)?, utz_len * d(2)?);

    // Transforms below are rigid, need to check if we require a mirror to fix the
    // handedness of the orthonormal decomposition.
    // (fork 60a8a51 passes both statuses on: `SER`)
    let angle_v = vx.cross(vy).angle_between(vz)?;
    let mirror_v = angle_v > HALF_PI;

    let angle_ut = utx.cross(uty).angle_between(utz)?;
    let mirror_ut = angle_ut > HALF_PI;

    let mut worst = None;

    // Transform the brep, applying the mirrors as necessary. Note that the translation
    // comes at the very end.
    // (#34228: a step a mirror follows does not prove its trims, which the mirror makes again:
    // [`transform_ahead_of_mirror`])
    let first = if mirror_v || mirror_ut {
        transform_ahead_of_mirror(
            k,
            b,
            &transform_v,
            Some(scale_v),
            scale_tolerances,
            notifications.as_deref_mut(),
        )
    } else {
        transform_with_notifications(
            k,
            b,
            &transform_v,
            Some(scale_v),
            scale_tolerances,
            notifications.as_deref_mut(),
        )
    };
    fold_status(&mut worst, first)?;
    if mirror_v {
        fold_status(
            &mut worst,
            mirror_with_notifications(k, b, &transform_v, notifications.as_deref_mut()),
        )?;
    }

    if mirror_ut {
        transform_ut.set_canonical(origin, utx / utx_len, uty / uty_len)?;
        fold_status(
            &mut worst,
            transform_ahead_of_mirror(
                k,
                b,
                &transform_ut,
                Some(scale_ut),
                scale_tolerances,
                notifications.as_deref_mut(),
            ),
        )?;
        fold_status(
            &mut worst,
            mirror_with_notifications(k, b, &transform_ut, notifications.as_deref_mut()),
        )?;

        let v_x = Vec3::new(1.0, 0.0, 0.0);
        let v_y = Vec3::new(0.0, 1.0, 0.0);

        transform_ut.set_canonical(disp, v_x, v_y)?;
        // the defaults: no scale, bScaleTol = TRUE
        fold_status(
            &mut worst,
            transform_with_notifications(k, b, &transform_ut, None, true, notifications),
        )?;
    } else {
        // transform without mirror
        transform_ut.set_canonical(disp, utx / utx_len, uty / uty_len)?;
        fold_status(
            &mut worst,
            transform_with_notifications(
                k,
                b,
                &transform_ut,
                Some(scale_ut),
                scale_tolerances,
                notifications,
            ),
        )?;
    }

    // all done
    worst.map_or(Ok(()), Err)
}

#[cfg(test)]
#[path = "mirror_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, T1.
