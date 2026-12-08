//! `SmBrep::LocalOperation`: replaces the surfaces of some faces of a B-rep by given
//! ones, extending or trimming the faces around them to meet the new surfaces.
//!
//! Upstream: `source/SMLib/src/SmBrep.cpp` (`SmBrep::LocalOperation`),
//! `source/SMLib/inc/SmBrep.h`.
//!
//! | Rust                | Upstream                  |
//! |---------------------|---------------------------|
//! | [`local_operation`] | `SmBrep::LocalOperation`  |
//! | [`local_operation_simple`] | (not upstream) `SmBrep::LocalOperation` with its own notification identities |
//! | [`transformed_face_surface`] | (not upstream) one face's support under a rigid motion |
//!
//! Deviations: the offset executive's local-operation geometry creator
//! (`SmLocalOperationGeometryCreation`) is the face and surface lists the executive
//! holds ([`OffsetExecutive::set_local_surfaces`]). The executive's notifications are
//! the caller's ([`OffsetNotifications`]). Upstream removes every face of the B-rep and
//! copies the faces of the offset B-rep in with a merge (`RemoveFaces`, `CopyFaces`), as
//! here; the copy notifies through an arena-only store. (not upstream) The B-rep's own
//! attributes ([`Brep::add_attribute`]) are lent to the offset under the caller's
//! original identities, the offset B-rep takes what the offset leaves on its objects,
//! and the copy back gives them to the B-rep (SMLib's Copy handler), so each face keeps
//! its attributes as upstream's do. `SmTemporaryChangeValue` of
//! `m_bEditingEnabled` is a set and restore of the flag. The debug drawing code is omitted. No
//! recursion is introduced here. (not upstream) The B-rep's cached topology fields are
//! refreshed before the operation returns ([`Brep::refresh_cached_topology`]), as every
//! public operation leaves them. (not upstream) A plane given to a lone lamina face
//! that is exactly parallel and the same way round as the face's own plane takes the
//! face's own surface moved along its normal onto it
//! ([`moved_surface_on_own_frame`]): such a face's boundary is its own UV trims lifted
//! onto the surface, so keeping the face's own parameterisation keeps that lift the
//! pointwise normal translation the move is, instead of turning the boundary by the
//! given plane's frame. This holds for bare surfaces only (neither carries a procedural
//! definition): a definition's net alone does not prove its plane, and moving the net
//! would leave the definition behind. (not upstream, WR-777) A given surface is turned by
//! its normal where it passes nearest the old face's middle, not at its own domain's
//! middle, which for a full cylinder given to a round lies across the axis.
//! (not upstream) The static API contracts a complete cylindrical or conical draft by
//! subtracting its closed radial sweep (`contract_complete_cone`), intersecting intervening
//! walls through their interiors. Exact trim predicates, and the two supports' one axis and
//! slab to the body's tolerance (`coaxial_slab`), select that event before execution; the
//! supplied draft definition and source attributes are preserved, the face's on the drafted
//! wall and each capped end's rim's on the wall's new rim there (`rims_by_end`), as the local
//! operation carries an edge's attributes to the edge that replaces it.
//! (not upstream) A face given an implicit offset surface (`S + d n` of a B-spline or an
//! extrusion, as a face move gives it) is mitred on it and then gets the offset's certified
//! net ([`OffsetExecutive::replace_implicit_offsets`]), as a shell's offset faces do, before
//! the final gate: the gate proves the volume's sign on the faces' NURBS forms.
//! (not upstream, #22804) Before the extended offset runs, a kept torus face beside a moved
//! face whose tube direction is closed (`360°`) yet whose boundary leaves a gap around the
//! tube gets its torus re-parameterised with its tube seam in the middle of that gap
//! (`clear_torus_tube_seams`), so extending the torus past its trimmed rims never crosses
//! the tube's periodic seam. (not upstream, tangency-labs/solidcore#3478) A kept sphere
//! face whose pole is a vertex it shares with a moved face gets its sphere placed again
//! about the axis through the face's middle (`clear_sphere_poles`), so the moved face's
//! rim, which leaves the pole, does not change the kept face's loops round it.

use crate::math::det;
use std::collections::{BTreeMap, BTreeSet};

use crate::blend::fillet_section::interval::Ivl;
use crate::error::offset::OffsetFailure;
use crate::error::topology::TopologyFailure;
use crate::error::{EntityRef, Failure, Result, SolidError, SM_ERR_NULL_POINTER};
use crate::geom::attribute::ObjectKey;
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::expansion as exact;
use crate::geom::extent3d::Extent3d;
use crate::geom::global_solver::SolverOperation;
use crate::kernel::Kernel;
use crate::mass::enclosure::VolumeSign;
use crate::math::{Point3, Vec3, EFF_ZERO};
use crate::nurbs::b_spline_surface::p1::{BSplineSurface, SurfParamType};
use crate::nurbs::knots::Side;
use crate::nurbs::math::{CPoint, NOW};
use crate::offset::offset_executive::p1::{EliminatedBand, OffsetExecutive, OffsetOperation};
use crate::offset::offset_executive::p2::OffsetNotifications;
use crate::query::brep::{calculate_bounding_box, BoundingBoxOptions};
use crate::surface::implicit::{self, AnalyticSupport};
use crate::surface::plane::Plane;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::Surface;
use crate::surface::surface::SurfaceKind;
use crate::topology::brep::p1 as bp1;
use crate::topology::brep::p2;
use crate::topology::brep::p5;
use crate::topology::brep::p9;
use crate::topology::brep::validation::{self, FailureClass};
use crate::topology::edge::NotificationStores;
use crate::topology::face::p2 as face_ops;
use crate::topology::face::p4 as face4;
use crate::topology::{Brep, EdgeId, FaceId};

pub use crate::offset::offset_executive::p2::local_operation_simple;

const OP: &str = "topology::brep::local_operation::local_operation";

/// A complete cylindrical or conical wall contracts by removing the closed radial sweep
/// between its old and new supports, `{ r_new(z) <= rho <= r_old(z) }` over the wall's
/// axial slab (both radii affine in height). The two end planes stay fixed. Unlike boundary-only
/// stitching, Boolean subtraction imprints the sweep on intervening cavity walls.
/// This is selected from the supports and exact UV boundary before construction;
/// an error never switches to another construction.
///
/// The static API owns its notification stores, so the Boolean carries the body's own
/// attributes, including the selected face's attributes on the sweep's inner wall.
/// The general caller-notified API continues to use its executive.
pub(crate) fn contract_complete_cone(
    k: &mut Kernel,
    b: &mut Brep,
    faces: &[FaceId],
    surfaces: &[Surface],
) -> Result<Option<()>> {
    use crate::surface::procedural_blend::BlendRef;
    let ([f], [new]) = (faces, surfaces) else {
        return Ok(None);
    };
    let old = face_ops::surface(b, *f)?
        .ok_or_else(|| SolidError::topology(OP, TopologyFailure::RadialFaceWithoutSurface))?;
    let (SurfaceKind::Cone(c), SurfaceKind::Cone(d)) = (old.kind(), new.kind()) else {
        return Ok(None);
    };
    let Some(BlendRef::Draft { draft, .. }) = new.procedural_blend() else {
        return Ok(None);
    };
    let Some(fu) = face_ops::outer_faceuse(b, *f)? else {
        return Ok(None);
    };
    let same =
        b.faceuse(fu)?.orientation == crate::nurbs::b_spline_surface_n_lib::p2::OrientType::Same;
    if draft.outward() != same || AnalyticSupport::of(draft.source()) != AnalyticSupport::of(old) {
        return Ok(None);
    }
    // A use's orientation is relative to the net, whose normal may point inward.
    // The draft's exact polynomial sign proof establishes the physical radial side.
    let sense = crate::offset::draft::net_sense(
        c.rev.base(),
        c.rev.position.origin(),
        c.rev.position.x_axis(),
        c.rev.position.y_axis(),
    )?;
    if sense.is_none_or(|sign| (sign > 0.0) != same) {
        return Ok(None);
    }
    let sweep = exact::sub(
        &[c.rev.anal_uv_domain.max().x],
        &[c.rev.anal_uv_domain.min().x],
    );
    // A bare cylinder's analytic support is its definition. A drafted support keeps
    // its exact definition on the copied inner wall; neither surface is fitted here.
    if old.procedural_definition().is_some()
        || draft.source().procedural_definition().is_some()
        || c.inside_out()
        || c.rev.swap_uv()
        || d.inside_out()
        || d.rev.swap_uv()
        || !exact::is_zero(&exact::sub(&sweep, &[360.0]))
    {
        return Ok(None);
    }
    let domain = old.natural_uv_domain_if_built();
    if new.natural_uv_domain_if_built() != domain {
        return Ok(None);
    }
    let regions = bp1::regions(b, None)?;
    let material_regions = regions.iter().try_fold(0_usize, |n, &r| {
        Ok::<_, SolidError>(n.saturating_add(usize::from(b.region(r)?.is_void() == 0)))
    })?;
    // A cone (not a cylinder, which this has always taken) in a body with a closed cavity
    // (a shelled cone) is left to the local operation, whose result for it the Boolean here
    // does not yet reproduce (its enclosure check refuses a face between the cavity and the
    // material).
    let tol = b.tolerance();
    let Some(side) = complete_cylinder_boundary(k, b, *f, domain)? else {
        return Ok(None);
    };
    if !p2::is_manifold_solid(b)?
        || material_regions != 1
        || (regions.len() != 2 && c.semi_angle_deg() != 0.0)
    {
        return Ok(None);
    }
    let Some(slab) = coaxial_slab(c, d, tol)? else {
        return Ok(None);
    };
    if !slab.caps.iter().any(|&cap| cap) {
        return Ok(None);
    }
    // (#18252) a wall cut across by recesses (a notch through a rim) contracts the same way
    // only where every face of the recesses is proved inside the old support: the sweep then
    // takes from the body exactly what the drafted wall leaves out of it
    if !side.cuts.is_empty() && !recesses_inside(k, b, *f, c, &side, tol)? {
        return Ok(None);
    }
    draft.recertify(k, new)?;
    let axis = (c.rev.position, 0.5 * (c.bot_height() + c.top_height()));
    let old_rims = rims_by_end(b, *f, axis, &side.cuts)?;
    let old = old.copy(k)?;
    let new = new.copy(k)?;
    b.with_rollback_untouched(
        |b| {
            let input = validation::standing(k, &mut b.clone_standing_for_self()?)?;
            let mut tool = radial_sweep(k, &old, &new, &slab, b.tolerance())?;
            // The inner wall is the only drafted face, and must inherit its source's marks;
            // so is the wall's rim on a capped end the rim it replaces: the edge where the
            // wall meets that end plane, which the cap moves in to the drafted support.
            let mut pairs = vec![(EntityRef::Face(*f), EntityRef::Face(tool.1))];
            let new_rims = rims_by_end(&tool.0, tool.1, axis, &[])?;
            for ((cap, from), onto) in slab.caps.iter().zip(&old_rims).zip(&new_rims) {
                if !cap {
                    continue;
                }
                for &e in from {
                    for &to in onto {
                        pairs.push((EntityRef::Edge(e), EntityRef::Edge(to)));
                    }
                }
            }
            crate::offset::offset_executive::p2::copy_local_sweep_attributes(
                k,
                b,
                &pairs,
                &mut tool.0,
            )?;
            let mut result = crate::boolean::api_brep::boolean_difference(
                k,
                b.clone_standing_for_self()?,
                tool.0,
            )?;
            let editing = b.editing_enabled();
            b.set_editing_enabled(true);
            let moved = move_faces(k, b, &mut result);
            b.set_editing_enabled(editing);
            moved?;
            b.refresh_cached_topology();
            refuse_unsound(k, b, &input)
        },
        Result::is_ok,
    )?;
    Ok(Some(()))
}

/// The rims of `face`, a complete wall on a cone's slab (its boundary the two end circles and
/// its seam, [`complete_cylinder_boundary`]), at its bottom and its top: the edges of the face
/// that meet another face, each on the end its start vertex lies on, below or above the
/// slab's middle height on the cone's axis (`axis`: the cone's frame and that height; the
/// ends are the slab's, far apart beside the body's tolerance).
fn rims_by_end(
    b: &Brep,
    face: FaceId,
    (frame, middle): (Axis2Placement, f64),
    cuts: &[EdgeId],
) -> Result<[Vec<EdgeId>; 2]> {
    let mut rims: [Vec<EdgeId>; 2] = [Vec::new(), Vec::new()];
    for e in face4::edges(b, face, None, false, None)? {
        // (#18252) a cut across the wall is no rim
        if cuts.contains(&e) {
            continue;
        }
        let beside = crate::topology::edge::faces(b, e, None)?;
        if !beside.iter().any(|&g| g != face) {
            continue;
        }
        let (Some(v), _) = crate::topology::edge::start_end_vertices(b, e)? else {
            continue;
        };
        let at = (crate::topology::vertex::point(b, v)? - frame.origin()).dot(frame.z_axis());
        let end = usize::from(at > middle);
        if let Some(rim) = rims.get_mut(end) {
            if !rim.contains(&e) {
                rim.push(e);
            }
        }
    }
    Ok(rims)
}

/// The slab a drafted support `new` sweeps over with the face's support `old`: the old
/// face's end planes (its stored heights on its own axis), each plane's height on the new
/// support's axis, and whether the two supports' circles there differ (an annular cap) or
/// meet (the hinge).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CoaxialSlab {
    /// The heights, on the new support's axis, of the old support's end planes at its
    /// bottom and top heights.
    pub(crate) heights: [f64; 2],
    /// Whether the end is closed by an annular cap (the new radius below the old by more
    /// than the tolerance) rather than at the hinge.
    pub(crate) caps: [bool; 2],
}

/// [`CoaxialSlab`] of the face's support `old` and the drafted support `new`, or `None`
/// where `new` is not the same axis and slab within the body's tolerance `tol`, or does
/// not lie inside `old` across the slab.
///
/// A draft keeps its source's axis and moves each control point of its net radially at its
/// own height ([`crate::offset::draft`]), and puts its frame's origin on the hinge circle's
/// centre; a support recognised again after an earlier operation can carry its frame on
/// the other end of its axis, its origin and axes off by rounding, and its stored axial
/// interval recovered from its evaluated corners. So the frames are compared as an axis, to
/// the body's tolerance over the slab's extent, not bit for bit: the new axis's offset from
/// the old one plus its tilt times the extent, and the twist of the x axes (the seams)
/// times the largest radius, are each at most `tol`; the new net's first and last rows of
/// control points lie within `tol` of the old ones' planes, as heights on the old axis.
/// The radii are affine in height, so their signs and the sign of the contraction at both
/// ends hold across the slab: both radii above `tol` at both ends, the new one nowhere
/// past the old by more than `tol`, and an end closed by a cap where it is below by more.
fn coaxial_slab(
    old: &crate::surface::cone::Cone,
    new: &crate::surface::cone::Cone,
    tol: f64,
) -> Result<Option<CoaxialSlab>> {
    use crate::nurbs::b_spline_curve::ControlPointForm;
    let (po, pn) = (old.rev.position, new.rev.position);
    let (zo, zn) = (po.z_axis(), pn.z_axis());
    let (xo, xn) = (po.x_axis(), pn.x_axis());
    if tol.partial_cmp(&0.0) != Some(core::cmp::Ordering::Greater)
        || zo.dot(zn) <= 0.0
        || xo.dot(xn) <= 0.0
    {
        return Ok(None);
    }
    let shift = (po.origin() - pn.origin()).dot(zn);
    let old_heights = [old.bot_height(), old.top_height()];
    let heights = old_heights.map(|h| h + shift);
    let was = old_heights.map(|h| old.radius(h));
    let now = [new.radius(heights[0]), new.radius(heights[1])];
    let extent = old_heights
        .iter()
        .chain(&heights)
        .fold(0.0_f64, |m, h| m.max(h.abs()));
    let reach = was.iter().chain(&now).fold(0.0_f64, |m, r| m.max(r.abs()));
    let away = pn.origin() - po.origin();
    let off = (away - zo * away.dot(zo)).length();
    let tilt = zo.cross(zn).length();
    let twist = xo.cross(xn).length();
    if !(off + tilt * extent <= tol && twist * reach <= tol) {
        return Ok(None);
    }
    let mut caps = [false; 2];
    for ((cap, w), n) in caps.iter_mut().zip(was).zip(now) {
        let gap = n - w;
        if !(w > tol && n > tol && gap <= tol) {
            return Ok(None);
        }
        *cap = gap < -tol;
    }
    // the drafted net's end rows on the old end planes
    let (a, z) = (old.rev.base(), new.rev.base());
    let nu = a.number_control_points(SurfParamType::U);
    let nv = a.number_control_points(SurfParamType::V);
    let Some(last) = nv.checked_sub(1) else {
        return Ok(None);
    };
    if z.number_control_points(SurfParamType::U) != nu
        || z.number_control_points(SurfParamType::V) != nv
    {
        return Ok(None);
    }
    for j in [0, last] {
        for i in 0..nu {
            let (p, _) = a.control_point(ControlPointForm::EuclideanRational, i, j)?;
            let (q, _) = z.control_point(ControlPointForm::EuclideanRational, i, j)?;
            let along = (q - p).dot(zo).abs();
            if along.partial_cmp(&tol) == Some(core::cmp::Ordering::Greater) || along.is_nan() {
                return Ok(None);
            }
        }
    }
    Ok(Some(CoaxialSlab { heights, caps }))
}

/// The four exact box sides, and bare planar faces across both circular rims.
///
/// The exact UV box proves each rim is the cylinder's own iso circle at its stored
/// end height, which is where the tool's caps lie. A rim may come in pieces end to end
/// (other faces meeting it at vertices along it); each piece lies on the rim's iso line,
/// so the face across it shares an arc of that circle and a bare plane there holds the
/// circle: an end plane of the slab within the body's own validity, whichever side it
/// faces. It stays the result's support, trimmed by the cone. Its fitted frame is
/// not compared with the cylinder: the body's construction rounds it, and the
/// removal volume is defined by the cylinder alone.
fn complete_cylinder_boundary(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    domain: crate::geom::extent2d::Extent2d,
) -> Result<Option<SideBoundary>> {
    use crate::topology::edgeuse::p1 as eu;
    let Some(fu) = face_ops::outer_faceuse(b, f)? else {
        return Ok(None);
    };
    if eu::faceuse_loopuses(b, fu, false, None)?.len() != 1 {
        return Ok(None);
    }
    let uses = eu::faceuse_edgeuses(b, fu, false, None)?;
    if uses.len() < 4 {
        return Ok(None);
    }
    let mut found = SideBoundary::default();
    let mut sides = BTreeSet::new();
    // (#19699) a rim may be split into pieces where other faces meet it (a pad on the end
    // face whose corner pokes past the rim): each piece's span along its rim
    let mut pieces: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
    for u in uses {
        let edge = eu::edge(b, u)?
            .ok_or_else(|| SolidError::topology(OP, TopologyFailure::RadialRimWithoutEdge))?;
        let Some(curve) = eu::uv_trim_curve(b, u)?.0 else {
            return Ok(None);
        };
        // Positive-weight control hulls prove the entire trim lies on a box side; a trim
        // that is not a straight UV line is a cut across the wall (#18252)
        let Some(line) = uv_line(k, curve)? else {
            found.cuts.push(edge);
            continue;
        };
        let mut side: Option<(usize, (f64, f64))> = None;
        for (i, in_u, value, low, high) in [
            (0, true, domain.min().x, domain.min().y, domain.max().y),
            (1, true, domain.max().x, domain.min().y, domain.max().y),
            (2, false, domain.min().y, domain.min().x, domain.max().x),
            (3, false, domain.max().y, domain.min().x, domain.max().x),
        ] {
            let [a, z] = line.ends;
            let span = (
                coordinate(a, !in_u).min(coordinate(z, !in_u)),
                coordinate(a, !in_u).max(coordinate(z, !in_u)),
            );
            // a seam use runs the whole side; a rim use some of it
            if line.points.iter().all(|&p| {
                coordinate(p, in_u) == value
                    && coordinate(p, !in_u) >= low
                    && coordinate(p, !in_u) <= high
            }) && (i >= 2 || span == (low, high))
            {
                side = Some((i, span));
            }
        }
        // (#18252) a straight trim off the box's sides (or along only part of a seam) is a
        // cut across the wall too
        let Some((side, span)) = side else {
            found.cuts.push(edge);
            continue;
        };
        if let Some(rim) = side.checked_sub(2).and_then(|r| pieces.get_mut(r)) {
            rim.push(span);
        } else if !sides.insert(side) {
            return Ok(None);
        }
        if side >= 2 {
            for neighbor in crate::topology::edge::faces(b, edge, None)? {
                if neighbor == f {
                    continue;
                }
                let Some(s) = face_ops::surface(b, neighbor)? else {
                    return Ok(None);
                };
                if s.procedural_definition().is_some()
                    || !matches!(AnalyticSupport::of(s), Some(AnalyticSupport::Plane { .. }))
                {
                    return Ok(None);
                }
                if !found.ends.contains(&neighbor) {
                    found.ends.push(neighbor);
                }
            }
        }
    }
    // Both seams once each, and each rim's pieces end to end over its whole side: sorted,
    // the first from the side's start, each from where the one before it ends, the last to
    // the side's end, exactly where it ends at a seam, as a whole rim always has. Two pieces
    // meet at a vertex of the loop, whose parameters both uses' UV trims end at, each found
    // from the vertex on the one surface: they agree to `uv_rounding`, and a piece starting
    // farther from where the last ended (a hole in the rim, or two pieces over one arc)
    // leaves the wall to the local operation.
    let (low, high) = (domain.min().x, domain.max().x);
    let r = uv_rounding(low.abs().max(high.abs()).max((high - low).abs()));
    // (#18252) With cuts across the wall, a rim's pieces may leave gaps where the cuts
    // meet it, but still come one after another, none over another, inside the side.
    let cut = !found.cuts.is_empty();
    let covers = |rim: &mut Vec<(f64, f64)>| {
        rim.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut at: Option<f64> = None;
        for &(from, to) in rim.iter() {
            let joined = if cut {
                from >= at.map_or(low, |at| at - r)
            } else {
                at.map_or(from == low, |at| (from - at).abs() <= r)
            };
            if !joined || to <= from {
                return false;
            }
            at = Some(to);
        }
        if cut {
            at.is_some_and(|at| at <= high)
        } else {
            at == Some(high)
        }
    };
    let [bottom, top] = &mut pieces;
    Ok((sides.len() == 2 && covers(bottom) && covers(top)).then_some(found))
}

/// What [`complete_cylinder_boundary`] found of a wall's boundary.
#[derive(Debug, Default)]
struct SideBoundary {
    /// (#18252) The edges of the wall's loop that run across it, off its box's sides: where
    /// recesses (a notch through a rim) cut into it.
    cuts: Vec<EdgeId>,
    /// The planar faces across its rims.
    ends: Vec<FaceId>,
}

/// The most faces a wall's recesses may have for [`recesses_inside`] to prove them.
const RECESS_FACES: usize = 64;

/// (not upstream, #18252) Whether the recesses cut into the wall `f` (on the cone `old`)
/// lie inside its old support, so that removing the radial sweep from the body takes
/// exactly what the drafted wall leaves out of it, as for a whole wall. The recesses are the
/// faces across the wall's cuts ([`SideBoundary::cuts`]) and the faces joined to them through
/// edges, short of the wall and its end planes (at most [`RECESS_FACES`]). Each is proved
/// inside the old support grown by the body's tolerance `tol` (`rho <= r(h) + tol` within
/// the slab's heights, [`OldWall`]), by interval bounds ([`OldWall::holds_face`]).
///
/// The drafted wall lies inside the old one across the slab ([`coaxial_slab`]: a draft that
/// leans out never comes here). Any face not proved, a surface of another kind, or an edge
/// not proved, gives `false`, and the wall is left to the local operation.
///
/// # Errors
///
/// Those of the topology walk and the boxes.
fn recesses_inside(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    old: &crate::surface::cone::Cone,
    side: &SideBoundary,
    tol: f64,
) -> Result<bool> {
    let mut recess: Vec<FaceId> = Vec::new();
    let join = |g: FaceId, recess: &mut Vec<FaceId>| {
        if g != f && !side.ends.contains(&g) && !recess.contains(&g) {
            recess.push(g);
        }
    };
    for &e in &side.cuts {
        for g in crate::topology::edge::faces(b, e, None)? {
            join(g, &mut recess);
        }
    }
    let mut next = 0;
    while let Some(&g) = recess.get(next) {
        next += 1;
        if recess.len() > RECESS_FACES {
            return Ok(false);
        }
        for e in face4::edges(b, g, None, false, None)? {
            for h in crate::topology::edge::faces(b, e, None)? {
                join(h, &mut recess);
            }
        }
    }
    if recess.is_empty() {
        return Ok(false);
    }
    let wall_edges = face4::edges(b, f, None, false, None)?;
    let wall_vertices = crate::query::face::p2::face_vertices(b, f, false, None)?;
    let wall = OldWall::of(old, tol);
    for &g in &recess {
        if !wall.holds_face(k, b, g, &wall_edges, &wall_vertices)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// (not upstream, #18252) A box that holds every point of face `g` of `b`, by construction,
/// for a face on a stored plane or cylinder (no procedural definition): `None` for any
/// other surface (a cone, sphere or torus, a spline, a procedural surface), a face without
/// edges, or an edge without a certified box. It is built from the certified boxes of the
/// face's edges, never from the kernel's tight face box (that one comes from solves for the
/// surface's extremes, not an enclosure):
/// - a plane: a planar face lies in the convex hull of its boundary, so in the union of its
///   edges' boxes;
/// - a cylinder (radius `R`, unit axis `a` through `o`): the height `t = (P - o).a` is affine
///   in the face's parameters, so its extremes over the face are on the face's edges and
///   inside `t` over their boxes; each point is `o + t a + d` with `|d| = R` and `d.a = 0`, so
///   its coordinate `i` is within `R sqrt(1 - a_i^2)` of the axis point's.
///
/// # Errors
///
/// Those of the topology walk and of an edge's certified box that is unported or cancelled.
fn enclosure(k: &Kernel, b: &Brep, g: FaceId, surface: &Surface) -> Result<Option<Extent3d>> {
    let support = AnalyticSupport::of(surface);
    if surface.procedural_definition().is_some()
        || !matches!(
            support,
            Some(AnalyticSupport::Plane { .. } | AnalyticSupport::Cylinder { .. })
        )
    {
        return Ok(None);
    }
    let mut edges = Extent3d::new();
    for e in face4::edges(b, g, None, false, None)? {
        let Some(curve) = crate::topology::edge::curve(b, e)? else {
            return Ok(None);
        };
        let interval = crate::topology::edge::interval(b, e)?;
        if !interval.is_defined() || !interval.is_contained_by(&curve.natural_interval(), 0.0) {
            return Ok(None);
        }
        match curve.certified_bounding_box(k, &interval) {
            Ok(Some(extent)) if extent.is_defined() => edges = edges.union(&extent),
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            _ => return Ok(None),
        }
    }
    if !edges.is_defined() {
        return Ok(None);
    }
    let Some(AnalyticSupport::Cylinder { placement, radius }) = support else {
        return Ok(Some(edges));
    };
    let (o, a) = (point(placement.origin()), vector(placement.z_axis()));
    let aa = dot(a, a);
    let t = dot(sub(boxed(&edges), o), a) / aa;
    let on_axis = add(o, scale(a, t));
    let r = Ivl::from(radius.abs());
    let one = Ivl::from(1.0);
    let mut lo = [0.0; 3];
    let mut hi = [0.0; 3];
    for ((c, ai), (lo, hi)) in on_axis.iter().zip(a).zip(lo.iter_mut().zip(hi.iter_mut())) {
        // `1 - a_i^2 / |a|^2` is at least 0: its rounding below 0 is dropped.
        let q = one - ai * ai / aa;
        let w = r * Ivl::new(q.lo.max(0.0), q.hi).sqrt();
        let x = *c + Ivl::new(-w.hi, w.hi);
        if !(x.is_finite() && w.is_finite()) {
            return Ok(None);
        }
        (*lo, *hi) = (x.lo, x.hi);
    }
    Ok(Some(Extent3d::from_points(
        Point3::new(lo[0], lo[1], lo[2]),
        Point3::new(hi[0], hi[1], hi[2]),
    )))
}

/// (not upstream, #18252) The old support of a drafted wall, as [`recesses_inside`] proves
/// points inside it: its frame, its radius `r(h) = base + slope h` at the height `h` on its
/// axis (the cone's own [`crate::surface::cone::Cone::radius`]), its slab's heights, and the
/// body's tolerance.
struct OldWall {
    frame: Axis2Placement,
    base: f64,
    slope: f64,
    heights: (f64, f64),
    tol: f64,
}

impl OldWall {
    fn of(old: &crate::surface::cone::Cone, tol: f64) -> Self {
        Self {
            frame: old.rev.position,
            base: old.base_radius(),
            slope: old.tan_semi_angle(),
            heights: (old.bot_height(), old.top_height()),
            tol,
        }
    }

    /// `g = rho^2 - r(h)^2` at `p` and the radius `r(h)` there, in rounded interval
    /// arithmetic; `None` where `h` is outside the slab grown by the tolerance or `r` is not
    /// above it.
    fn equation_at(&self, p: Point3) -> Option<(Ivl, Ivl)> {
        let mut at = Extent3d::new();
        at.add_point(p);
        self.equation_over(&at)
    }

    /// [`Self::equation_at`] over every point of `extent`.
    fn equation_over(&self, extent: &Extent3d) -> Option<(Ivl, Ivl)> {
        if !extent.is_defined() {
            return None;
        }
        let x = sub(boxed(extent), point(self.frame.origin()));
        let (u, v, h) = (
            dot(x, vector(self.frame.x_axis())),
            dot(x, vector(self.frame.y_axis())),
            dot(x, vector(self.frame.z_axis())),
        );
        let t = Ivl::from(self.tol);
        let (bottom, top) = (Ivl::from(self.heights.0) - t, Ivl::from(self.heights.1) + t);
        if !(h.is_finite() && h.lo >= bottom.hi && h.hi <= top.lo) {
            return None;
        }
        let r = Ivl::from(self.base) + Ivl::from(self.slope) * h;
        if !(r.is_finite() && r.lo > self.tol) {
            return None;
        }
        let g = u * u + v * v - r * r;
        g.is_finite().then_some((g, r))
    }

    /// `2 r tol + tol^2`, the most `g` may be at a radius of at least `r` for `rho <= r + tol`.
    fn band(&self, r: Ivl) -> f64 {
        let t = Ivl::from(self.tol);
        (Ivl::from(2.0) * Ivl::from(r.lo) * t + t * t).lo
    }

    /// Whether every point of `extent` is inside the support grown by the tolerance, within
    /// the slab's heights grown by it: in rounded interval arithmetic over the box, its
    /// height on the axis within the slab, the radius there above the tolerance, and
    /// `rho^2 - r^2 <= 2 r tol + tol^2` (so `rho <= r + tol`).
    fn holds(&self, extent: &Extent3d) -> bool {
        self.equation_over(extent)
            .is_some_and(|(g, r)| g.hi <= self.band(r))
    }

    /// Whether every point of face `g` (a recess of the wall, whose edges are `wall_edges` and
    /// vertices `wall_vertices`) is inside, on a stored plane or cylinder only
    /// ([`enclosure`]; any other surface is not proved):
    /// - its enclosure [holds](Self::holds); or, where that box reaches past (a face beside the
    ///   wall touches the old support along their edge, and its box can stand out past the
    ///   support where the support narrows),
    /// - the cone's equation `g = rho^2 - r(h)^2` peaks on the face's boundary
    ///   ([`Self::peaks_on_boundary`]), so the face is inside wherever its edges are. Its edges
    ///   with the wall are the wall's own (the topology says so) and lie on the old support;
    ///   each other edge is proved by [`Self::holds_edge`].
    ///
    /// # Errors
    ///
    /// Those of the topology walk and of the edges' certified boxes.
    fn holds_face(
        &self,
        k: &Kernel,
        b: &Brep,
        g: FaceId,
        wall_edges: &[EdgeId],
        wall_vertices: &[crate::topology::VertexId],
    ) -> Result<bool> {
        let Some(surface) = face_ops::surface(b, g)? else {
            return Ok(false);
        };
        let Some(extent) = enclosure(k, b, g, surface)? else {
            return Ok(false);
        };
        if self.holds(&extent) {
            return Ok(true);
        }
        if !self.peaks_on_boundary(surface, &extent) {
            return Ok(false);
        }
        for e in face4::edges(b, g, None, false, None)? {
            if !wall_edges.contains(&e) && !self.holds_edge(k, b, e, wall_vertices)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the cone's equation `g = rho^2 - r(h)^2`, `r(h) = r0 + s h`, peaks on the
    /// boundary of the face of `surface` whose [`enclosure`] is `extent`, proved in rounded
    /// interval arithmetic from the stored axes (a rounding's tilt included):
    /// - a plane, normal `n`: along a unit `u` in it `g`'s second derivative is
    ///   `2 (1 - (1 + s^2)(u.z)^2)` and `|u.z| <= |n x z|`, so `g` is convex on it, with no
    ///   interior maximum, where `|n x z|^2 (1 + s^2) < 1`;
    /// - a cylinder, axis `a`: along each ruling `dg/da = 2 (P - o).a_perp - 2 s r(h) (a.z)`,
    ///   `a_perp = a - (a.z) z`; of one sign over the box, `g` is monotone along every ruling
    ///   and peaks where the ruling leaves the face. An axis exactly parallel to the cone's
    ///   (their cross product zero) gives `rho` constant along it and `r` affine, monotone too.
    fn peaks_on_boundary(&self, surface: &Surface, extent: &Extent3d) -> bool {
        let z = vector(self.frame.z_axis());
        let s = Ivl::from(self.slope);
        let one = Ivl::from(1.0);
        match AnalyticSupport::of(surface) {
            Some(AnalyticSupport::Plane { placement, .. }) => {
                let n = vector(placement.z_axis());
                let c = cross(n, z);
                let sin2 = dot(c, c) / dot(n, n);
                sin2.is_finite() && (sin2 * (one + s * s)).hi < 1.0
            }
            Some(AnalyticSupport::Cylinder { placement, .. }) => {
                let axis = placement.z_axis();
                let a = vector(axis);
                let az = dot(a, z);
                let a_perp = sub(a, scale(z, az));
                let x = sub(boxed(extent), point(self.frame.origin()));
                let h = dot(x, z);
                let two = Ivl::from(2.0);
                let d = two * dot(x, a_perp) - two * s * (Ivl::from(self.base) + s * h) * az;
                (extent.is_defined() && d.is_finite() && (d.lo > 0.0 || d.hi < 0.0))
                    || exact::cross(axis, self.frame.z_axis())
                        .is_some_and(|cross| cross.iter().all(|c| exact::is_zero(c)))
            }
            _ => false,
        }
    }

    /// Whether every point of edge `e` (of a recess face, not of the wall) is inside: its
    /// curve's certified box over its interval [holds](Self::holds); or, where that box
    /// reaches past (an edge that ends on the wall), the cone's equation peaks at its ends
    /// ([`Self::arc_peaks_at_its_ends`]) and they are inside. An end on the wall is a vertex
    /// of the wall (`wall_vertices`, the topology's, not a distance test), where `g` is 0; any
    /// other end's `g` is enclosed at its point. Any other curve than a circular arc, or a
    /// closed edge, is not proved: `false`.
    fn holds_edge(
        &self,
        k: &Kernel,
        b: &Brep,
        e: EdgeId,
        wall_vertices: &[crate::topology::VertexId],
    ) -> Result<bool> {
        use crate::curve::curve::CurveKind;
        let Some(curve) = crate::topology::edge::curve(b, e)? else {
            return Ok(false);
        };
        let interval = crate::topology::edge::interval(b, e)?;
        if !interval.is_defined() || !interval.is_contained_by(&curve.natural_interval(), 0.0) {
            return Ok(false);
        }
        match curve.certified_bounding_box(k, &interval) {
            Ok(Some(extent)) if self.holds(&extent) => return Ok(true),
            Ok(_) => {}
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => return Ok(false),
        }
        let (Some(start), Some(end)) = crate::topology::edge::start_end_vertices(b, e)? else {
            return Ok(false);
        };
        if start == end {
            return Ok(false);
        }
        let CurveKind::Ellipse(arc) = curve.kind() else {
            return Ok(false);
        };
        let mut highest = 0.0_f64;
        for v in [start, end] {
            if wall_vertices.contains(&v) {
                continue;
            }
            let Some((g, _)) = self.equation_at(crate::topology::vertex::point(b, v)?) else {
                return Ok(false);
            };
            highest = highest.max(g.hi);
        }
        let ends = [
            crate::topology::vertex::point(b, start)?,
            crate::topology::vertex::point(b, end)?,
        ];
        let middle = curve.evaluate_point(k, interval.mid())?;
        Ok(self.arc_peaks_at_its_ends(arc, ends, middle, highest))
    }

    /// Whether `g` stays within the band over the arc of the circle `arc` from `ends[0]` to
    /// `ends[1]` through `middle` (a point of it), where `g` is at most `highest` at the ends.
    ///
    /// On the circle `P(t) = c + R (cos t X + sin t Y)`, with `w(t) = cos t (X.z) + sin t
    /// (Y.z)` (`|w| <= sigma`, `sigma^2 = (X.z)^2 + (Y.z)^2`, the plane's tilt off square),
    /// `rho^2 = |c_perp|^2 + R^2 + 2 R (p cos t + q sin t) - R^2 w^2` (`p = c_perp.X`,
    /// `q = c_perp.Y`) and `h = h_c + R w`, so `g` is the model `A + B cos(t - t*)` (`B >= 0`,
    /// `(cos t*, sin t*)` along `(p, q)`) less `R^2 w^2 + 2 s r(h_c) R w + s^2 R^2 w^2`, which is
    /// at most `dev = R^2 sigma^2 (1 + s^2) + 2 |s| r(h_c) R sigma` either way. The model peaks
    /// at an end unless the arc holds `t*`, the point `F = c + R (p X + q Y) / |(p, q)|`: proved
    /// missed by `F` and `middle` on opposite sides of the chord (`det(e1 - e0, P - e0, n)`, `n`
    /// the circle's normal). Then `g <= highest + 2 dev` over the arc, which must be within the
    /// band at `r(h_c)`. A centre on the axis (`p = q = 0`) makes the model constant. The radii
    /// must be equal, and every sign proved in rounded interval arithmetic: else `false`.
    fn arc_peaks_at_its_ends(
        &self,
        arc: &crate::curve::ellipse::Ellipse,
        ends: [Point3; 2],
        middle: Point3,
        highest: f64,
    ) -> bool {
        if arc.x_radius() != arc.y_radius() {
            return false;
        }
        let frame = arc.position();
        let z = vector(self.frame.z_axis());
        let (xa, ya, n) = (
            vector(frame.x_axis()),
            vector(frame.y_axis()),
            vector(frame.z_axis()),
        );
        let c = point(frame.origin());
        let Some((_, r)) = self.equation_at(frame.origin()) else {
            return false;
        };
        let off = sub(c, point(self.frame.origin()));
        let c_perp = sub(off, scale(z, dot(off, z)));
        let (p, q) = (dot(c_perp, xa), dot(c_perp, ya));
        let (xz, yz) = (dot(xa, z), dot(ya, z));
        let radius = Ivl::from(arc.x_radius());
        let s = Ivl::from(self.slope);
        let sigma = (xz * xz + yz * yz).sqrt();
        let dev = radius * radius * sigma * sigma * (Ivl::from(1.0) + s * s)
            + Ivl::from(2.0) * Ivl::from(self.slope.abs()) * r * radius * sigma;
        let peak = Ivl::from(highest) + Ivl::from(2.0) * dev;
        if !(peak.is_finite() && peak.hi <= self.band(r)) {
            return false;
        }
        let length = (p * p + q * q).sqrt();
        if length.hi <= 0.0 {
            return true;
        }
        if length.lo.partial_cmp(&0.0) != Some(core::cmp::Ordering::Greater) {
            return false;
        }
        let far = add(c, scale(add(scale(xa, p), scale(ya, q)), radius / length));
        let [e0, e1] = ends.map(point);
        let chord = sub(e1, e0);
        let side = |at: [Ivl; 3]| dot(cross(chord, sub(at, e0)), n);
        let (f, m) = (side(far), side(point(middle)));
        (f.lo > 0.0 && m.hi < 0.0) || (f.hi < 0.0 && m.lo > 0.0)
    }
}

/// A point as three point intervals.
fn point(p: Point3) -> [Ivl; 3] {
    [Ivl::from(p.x), Ivl::from(p.y), Ivl::from(p.z)]
}

/// A vector as three point intervals.
fn vector(v: Vec3) -> [Ivl; 3] {
    point(v)
}

/// A box as three intervals.
fn boxed(extent: &Extent3d) -> [Ivl; 3] {
    let (lo, hi) = (extent.min(), extent.max());
    [
        Ivl::new(lo.x, hi.x),
        Ivl::new(lo.y, hi.y),
        Ivl::new(lo.z, hi.z),
    ]
}

fn add([a, b, c]: [Ivl; 3], [x, y, w]: [Ivl; 3]) -> [Ivl; 3] {
    [a + x, b + y, c + w]
}

fn sub([a, b, c]: [Ivl; 3], [x, y, w]: [Ivl; 3]) -> [Ivl; 3] {
    [a - x, b - y, c - w]
}

fn scale([a, b, c]: [Ivl; 3], k: Ivl) -> [Ivl; 3] {
    [a * k, b * k, c * k]
}

fn dot([a, b, c]: [Ivl; 3], [x, y, w]: [Ivl; 3]) -> Ivl {
    a * x + b * y + c * w
}

fn cross([a, b, c]: [Ivl; 3], [x, y, w]: [Ivl; 3]) -> [Ivl; 3] {
    [b * w - c * y, c * x - a * w, a * y - b * x]
}

/// A rim plane square to the cylinder's axis through the rims' own centre `centre`, proved
/// on the stored numbers before rounding a point or a cross product: the tool's cap support,
/// built from the defining circles, must be exactly the plane they were drawn on.
///
/// `centre` is the end point `origin + h z` of the cylinder's axis as the rims were built,
/// rounded once. The exact sum is in general not a double (an origin at z = 0.3 and an end
/// height 0.7 give 0.3 + 0.7, which rounds), so no stored centre or plane lies exactly on it;
/// the check proves the cap is on the plane of the very point both rims are drawn about, one
/// value for both, not on an exact end plane no stored plane can be on.
fn fixed_rim_plane(
    p: &Axis2Placement,
    cylinder: &crate::surface::cone::Cone,
    centre: Point3,
) -> bool {
    let (x, y) = (p.x_axis(), p.y_axis());
    let frame = cylinder.rev.position;
    let prove = || {
        if !exact::is_zero(&exact::det3(frame.x_axis(), frame.y_axis(), x)?)
            || !exact::is_zero(&exact::det3(frame.x_axis(), frame.y_axis(), y)?)
        {
            return Some(false);
        }
        Some(exact::is_zero(&exact::sub(
            &exact::det3(x, y, centre)?,
            &exact::det3(x, y, p.origin())?,
        )))
    };
    prove() == Some(true)
}

/// The closed analytic sweep between two coaxial supports over their common box.
fn radial_sweep(
    k: &mut Kernel,
    old: &Surface,
    new: &Surface,
    slab: &CoaxialSlab,
    tolerance: f64,
) -> Result<(Brep, FaceId)> {
    use crate::curve::curve::CurveKind;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    let (SurfaceKind::Cone(cylinder), SurfaceKind::Cone(target)) = (old.kind(), new.kind()) else {
        return Err(SolidError::topology(
            OP,
            TopologyFailure::RadialSweepNeedsCones,
        ));
    };
    let domain = old.natural_uv_domain_with_nurb(k)?;
    let mut tool = crate::topology::brep::p3::new_brep(
        k,
        crate::geom::tol::USE_DEFAULT,
        crate::geom::tol::USE_DEFAULT,
    )?;
    tool.set_tolerance(tolerance);
    tool.set_editing_enabled(true);
    let outer_surface = old.copy(k)?;
    let inner_surface = new.copy(k)?;
    crate::topology::brep::sheet::face_on(k, &mut tool, outer_surface, &domain)?;
    let inner = crate::topology::brep::sheet::face_on(k, &mut tool, inner_surface, &domain)?;
    // The slab is the old support's: each cap lies on its end plane, and both its circles
    // are drawn in the old support's frame there, the outer one of the old radius and the
    // inner one of the target's radius at that plane's height on the target's axis
    // (`slab.heights`). The target's own stored interval is not used: it is recovered from
    // its net and may differ by rounding from the plane its end row lies in, and its frame
    // may stand off the old one by rounding (`coaxial_slab`).
    for ((height, target_height), cap) in [cylinder.bot_height(), cylinder.top_height()]
        .into_iter()
        .zip(slab.heights)
        .zip(slab.caps)
    {
        if !cap {
            continue;
        }
        // Define the rims from the supports themselves. An iso curve's sampled
        // radius is not a defining radius and must not become the cap's support.
        // Both rims are drawn about one centre, the end point rounded once, and the cap is
        // proved to lie on the plane through that same point (`fixed_rim_plane`).
        let frame = cylinder.rev.position;
        let centre = frame.origin() + height * frame.z_axis();
        let rim = |radius: f64| -> Result<_> {
            let mut circle = crate::curve::ellipse::Ellipse::empty_circle();
            circle.position = Axis2Placement::from_stored(centre, frame.x_axis(), frame.y_axis());
            circle.anal_domain = cylinder.rev.anal_uv_domain.u_interval();
            circle.radius_x = radius;
            circle.radius_y = circle.radius_x;
            circle.make_nurb(k)?;
            circle.base.form = crate::nurbs::b_spline_curve::BSplineCurveForm::CircularArc;
            Ok(crate::curve::curve::Curve::from(circle))
        };
        let curves = [
            rim(cylinder.radius(height))?,
            rim(target.radius(target_height))?,
        ];
        let [outer, inner] = &curves;
        let (CurveKind::Ellipse(a), CurveKind::Ellipse(z)) = (outer.kind(), inner.kind()) else {
            return Err(SolidError::topology(
                OP,
                TopologyFailure::RadialRimsNotEllipses,
            ));
        };
        if a.position() != z.position()
            || a.inside_out()
            || z.inside_out()
            || a.x_radius() != a.y_radius()
            || z.x_radius() != z.y_radius()
            || !(z.x_radius() > 0.0 && a.x_radius() > z.x_radius())
        {
            return Err(SolidError::topology(
                OP,
                TopologyFailure::RadialRimsNotAnnulus,
            ));
        }
        let plane = crate::surface::surface::p2::plane_on_ellipses(k, &curves)?;
        let SurfaceKind::Plane(support) = plane.kind() else {
            return Err(SolidError::topology(
                OP,
                TopologyFailure::RadialCapWithoutPlane,
            ));
        };
        if !fixed_rim_plane(support.position(), cylinder, centre) {
            return Err(SolidError::topology(
                OP,
                TopologyFailure::RadialRimsOffEndPlane,
            ));
        }
        let cap_domain = plane.natural_uv_domain_with_nurb(k)?;
        let mut state = p2::ArenaNotifyState::new(&tool);
        let mut env = state.env(None);
        let key_of = env.key_of;
        let this_face = |f| key_of(EntityRef::Face(f));
        // The strict affine-radius proof establishes one outer loop and one
        // inner loop. Pass that order directly, without sampled containment.
        crate::topology::brep::p7::make_face_with_curves(
            k,
            &mut tool,
            None,
            crate::topology::brep::p7::FaceCurvesInput {
                loops: vec![1, 1],
                curves_3d: Some(curves.into_iter().map(Some).collect()),
                orientations: vec![OrientType::Same, OrientType::Opposite],
                ..Default::default()
            },
            plane,
            &cap_domain,
            OrientType::Same,
            None,
            &this_face,
            &mut env,
        )?;
    }
    // One stitch at the input's bound: never search for a tolerance that closes it.
    let mut callback = crate::heal::stitch::p1::DefaultStitchCallback::new();
    let mut stitch = crate::heal::stitch::p1::Stitch::new(&mut callback, tolerance, true, false);
    stitch.split_edges_with_vertices = false;
    stitch.do_stitching(
        k,
        &mut tool,
        None,
        None,
        crate::heal::stitch::p2::MinGapRequest::default(),
    )?;
    tool.set_editing_enabled(false);
    crate::heal::stitch::p2::find_and_set_infinite_region(
        k,
        &mut tool,
        None,
        crate::topology::brep::p1::SetRegionVoidType::NestedSolid,
        None,
    )?;
    tool.refresh_cached_topology();
    if !crate::topology::brep::is_outward_solid(k, &mut tool)? {
        return Err(SolidError::topology(
            OP,
            TopologyFailure::RadialSweepNotOutward,
        ));
    }
    Ok((tool, inner))
}

/// A defect ([`TopologyFailure::Defect`]) with the status `SM_ERR_NULL_POINTER` of the
/// `NER` it replaces.
fn broken(why: &'static str) -> SolidError {
    Failure::new(OP, TopologyFailure::Defect { why })
        .with_status(SM_ERR_NULL_POINTER)
        .into_error()
}

/// `SmBrep::LocalOperation(rFaces, rNewSurfaces)`: `surfaces[i]` becomes the surface of
/// `faces[i]` (turned about if its normal opposes the old one's), every other face
/// keeping a copy of its surface (as an analytic one when possible), and the faces are
/// rebuilt by an extended offset that extends the surfaces to intersect. (Not upstream) a
/// face whose B-spline surface has a pole at a vertex of a moved face, and lies on a plane,
/// continues as that plane (`continued_planes`).
///
/// To find where `surfaces[i]` went, mark `faces[i]` before the call
/// ([`Brep::add_attribute`], [`Behavior::Copy`](crate::geom::attribute::Behavior::Copy))
/// and look for the mark on the result's faces: upstream callers mark the `SmSurface`
/// itself, but the port names a surface by its owning face, and `faces[i]`'s offset face
/// takes `surfaces[i]`, so the mark travels with it as upstream's does with the surface
/// (tangency-labs/solidcore#1875; the one difference, a merge keeping an unpicked
/// survivor, is finding `topology.brep_local_operation--1875-face-mark-for-surface-mark`).
///
/// # Errors
///
/// The extended offset's own error, its status and reason, when it fails (not upstream,
/// which returns `SM_ERR`); `InvalidInput` where upstream dereferences
/// null (a surface list shorter than the face list, a face without surface);
/// [`OffsetFailure::SeamOpened`] (not upstream) when a face that meets itself across
/// edges (seams) is given a surface its seams' two UV lines do not lift to one curve on
/// (not closed in the seam's direction, or the lines not on its seam: `keeps_seams`),
/// before anything changes; [`OffsetFailure::Unsound`] (not upstream) when the body built
/// fails what `b` did not (`refuse_unsound`: a check failure class `b`'s check has fewer
/// lines of, a geometry the check could not reach, a manifold solid lost, a volume not
/// positive); those of the callees ([`crate::offset::offset_executive::p2`], the surfaces'
/// normals, reversal and analytic copy, the bounding box). On every error `b` is as it
/// came in, the caches its surfaces had included (the operation edits a copy of it), and
/// so are `notifications.records` and `notifications.attributes`; a panic puts them all
/// back before it goes on.
pub fn local_operation(
    k: &mut Kernel,
    b: &mut Brep,
    faces: &[FaceId],
    surfaces: Vec<Surface>,
    notifications: &mut OffsetNotifications<'_>,
) -> Result<()> {
    use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
    if surfaces.len() < faces.len() {
        return Err(SolidError::topology(
            OP,
            TopologyFailure::TooFewSurfaces {
                faces: faces.len(),
                surfaces: surfaces.len(),
            },
        ));
    }
    // (not upstream) a refusal or a failure leaves `b` as it came in, the caches its
    // surfaces had included (the operation runs on its copy), and the caller's
    // notification stores as they were; a panic puts them back too before it goes on, as
    // `with_rollback_untouched` puts the body back.
    //
    // Try the input's own cone/cylinder seam parameterisations first, as `shell_brep_simple_reporting`
    // tries `Clearance::Features` only after the unturned attempt is refused: a seam turned clear
    // of a feature can meet another of the offset's limits where the input's seam did not, so
    // every operation that already builds keeps its parameterisation and result unchanged.
    let retry_surfaces = b
        .face_list()
        .iter()
        .any(|&f| {
            b.face(f)
                .ok()
                .and_then(|face| face.surface.as_ref())
                .is_some_and(|s| matches!(s.kind(), SurfaceKind::Cone(_)))
        })
        .then(|| surfaces.clone());
    let records = notifications.records.clone();
    let attributes = notifications.attributes.clone();
    let done = catch_unwind(AssertUnwindSafe(|| {
        b.with_rollback_untouched(
            |b| local_operation_on(k, b, faces, surfaces, &mut *notifications, false),
            |r| matches!(r, Ok(Some(()))),
        )
    }));
    let refused = match done {
        Ok(Ok(Some(()))) => return Ok(()),
        Ok(Ok(None)) => {
            *notifications.records = records;
            *notifications.attributes = attributes;
            return Err(broken(
                "unturned local_operation_on returned None without cone-seam clearing",
            ));
        }
        Ok(Err(e)) if e.is_unported_or_cancelled() => {
            *notifications.records = records;
            *notifications.attributes = attributes;
            return Err(e);
        }
        Ok(Err(e)) => {
            *notifications.records = records.clone();
            *notifications.attributes = attributes.clone();
            e
        }
        Err(panic) => {
            *notifications.records = records;
            *notifications.attributes = attributes;
            resume_unwind(panic)
        }
    };
    let Some(retry_surfaces) = retry_surfaces else {
        return Err(refused);
    };
    let retry = catch_unwind(AssertUnwindSafe(|| {
        b.with_rollback_untouched(
            |b| local_operation_on(k, b, faces, retry_surfaces, &mut *notifications, true),
            |r| matches!(r, Ok(Some(()))),
        )
    }));
    match retry {
        Ok(Ok(Some(()))) => Ok(()),
        Ok(Ok(None)) => {
            *notifications.records = records;
            *notifications.attributes = attributes;
            Err(refused)
        }
        Ok(Err(e)) => {
            *notifications.records = records;
            *notifications.attributes = attributes;
            if e.is_unported_or_cancelled() {
                Err(e)
            } else {
                Err(refused)
            }
        }
        Err(panic) => {
            *notifications.records = records;
            *notifications.attributes = attributes;
            resume_unwind(panic)
        }
    }
}

/// [`local_operation`] on the copy of `b` it edits. When `clear_cones` is `true`, turns
/// periodic cone/cylinder seams clear first and returns `Ok(None)` without running the
/// executive if no seam was turned.
fn local_operation_on(
    k: &mut Kernel,
    b: &mut Brep,
    faces: &[FaceId],
    surfaces: Vec<Surface>,
    notifications: &mut OffsetNotifications<'_>,
    clear_cones: bool,
) -> Result<Option<()>> {
    // (not upstream) the input's standing, measured once before anything changes: the
    // final gate (`refuse_unsound`) holds the operation to what it adds
    let input = validation::standing(k, &mut b.clone_standing_for_self()?)?;
    // Make a new list of all surfaces in this Brep: for every face, the new surface if it
    // is in the list to be replaced (turned to the original's side), else a copy of its own.
    let all_faces = bp1::faces(b, None)?;
    let mut given: Vec<Option<Surface>> = surfaces.into_iter().map(Some).collect();
    let mut new_list = Vec::new();
    // (not upstream) the faces whose surfaces move: a face given its own surface again keeps
    // a copy of its own surface, as the faces not given one do, and so keeps its edges
    let mut moved = Vec::new();
    // (not upstream) the faces given another surface, and the planes faces that keep
    // theirs continue as beside them (`continued_planes`)
    let mut moving = Vec::new();
    for &face in &all_faces {
        let index = faces.iter().position(|&f| f == face);
        let own = face_ops::surface(b, face)?
            .ok_or_else(|| SolidError::topology(OP, TopologyFailure::FaceWithoutSurface))?;
        if let Some(new) = index.and_then(|i| given.get(i)).and_then(Option::as_ref) {
            if !is_own_surface(own, new) {
                moving.push(face);
            }
        }
    }
    clear_torus_tube_seams(k, b, &all_faces, &moving)?;
    if clear_cones && !clear_cone_seams(k, b, &all_faces, &moving, faces, &mut given)? {
        return Ok(None);
    }
    clear_sphere_poles(k, b, &all_faces, &moving, (faces, &given))?;
    // (not upstream) a sphere placed again can have a face split at its new seam: the list
    // is read again, so every face of the body has a surface below
    let all_faces = bp1::faces(b, None)?;
    let mut continued = continued_planes(k, b, &all_faces, &moving)?;
    for &face in &all_faces {
        let index = faces.iter().position(|&f| f == face);
        let own = face_ops::surface(b, face)?
            .ok_or_else(|| SolidError::topology(OP, TopologyFailure::FaceWithoutSurface))?;
        let replacement = match index {
            Some(index) if moving.contains(&face) => {
                Some(given.get_mut(index).and_then(Option::take).ok_or_else(|| {
                    broken(
                        "a moving face's given surface is gone, though only faces given a \
                             surface move and each takes its own once",
                    )
                })?)
            }
            _ => continued.remove(&face),
        };
        let surface = if let Some(mut new) = replacement {
            moved.push(face);
            // (not upstream) a lone lamina face's boundary is its own UV trims lifted onto
            // its surface (`build_contained_offset_faces`): a replacement plane exactly
            // parallel and the same way round as its own plane takes the face's own
            // surface moved along its normal onto that plane, so the lift is the pointwise
            // normal translation; the given plane's unrelated frame would turn the
            // boundary about its normal. Any other surface is used as it came.
            if a_lone_lamina_face(b, face)? {
                // not this construction (the given surface is no exactly parallel plane
                // of the face's own): it is used as it came
                if let Some(on_the_own_frame) = moved_surface_on_own_frame(k, own, &new)? {
                    new = on_the_own_frame;
                }
            }
            let domain = new.natural_uv_domain_if_built();
            let old = own;
            let old_uv = b.face(face)?.uv_domain.evaluate(0.5, 0.5);
            // (not upstream, which takes the middle of the new surface's domain) the new
            // normal where the new surface passes nearest the old face's middle: a full
            // cylinder's domain middle is across the axis from a round's middle, so the
            // two normals there oppose though the surfaces face the same way. Where there
            // is no nearest point, or no normal at it (a cone's apex), upstream's point is
            // kept: the new rule only replaces it where it applies.
            // (`EvaluateNormal(uv, TRUE, TRUE, ..)`: from the left)
            let nearest = match new.drop_point::<NoObject>(
                k,
                old.evaluate_point(k, old_uv)?,
                &domain,
                &DropPointOptions::default(),
            ) {
                Ok(dropped) if dropped.success => {
                    Some(new.evaluate_normal(k, dropped.result_uv, Side::Left, Side::Left))
                }
                Ok(_) => None,
                Err(e) => Some(Err(e)),
            };
            let new_normal = match nearest {
                Some(Ok(n)) => n,
                Some(Err(e)) if e.is_unported_or_cancelled() => return Err(e),
                _ => new.evaluate_normal(k, domain.evaluate(0.5, 0.5), Side::Left, Side::Left)?,
            };
            let old_normal = old.evaluate_normal(k, old_uv, Side::Left, Side::Left)?;
            // when surface normals oppose - reverse the input surface's orientation
            if old_normal.dot(new_normal) < 0.0 {
                new.reverse(k, SurfParamType::U)?;
            }
            // (not upstream, #21188) a cone moved toward its axis keeps the face's
            // parameters at S + d n, and its apex can pass the image of an edge: that edge
            // then lifts onto no surface and is lost. The same cone is the face's own moved
            // along its axis and run on to its apex, on which the face's loops lift whole
            if let Some(reanchored) =
                moved_cone_past_its_apex(k, old, &new, &b.face(face)?.uv_domain, b.tolerance())?
            {
                new = reanchored;
            }
            // (not upstream) a face that meets itself across seams keeps its UV loops on
            // the surface it takes (turned as it will be): each seam's two lines must lift
            // to one curve there, or it has no edge: refused before anything is changed
            if !keeps_seams(k, b, face, &new)? {
                return Err(Failure::new(OP, OffsetFailure::SeamOpened { face }).into_error());
            }
            new
        } else {
            // copy the face's current surface, when possible as an analytic one
            own.copy_and_add_analytics(k)?
        };
        new_list.push(surface);
    }

    // (not upstream, #19904) a band between two faces that the move closes is refused
    // by name before anything is built: its edges would pass over each other and turn it
    // inside out, which only the final check would find, without saying which face or how far
    // (not upstream, #19904) a band that does not move itself, of one edge on each of its
    // two neighbours, is closed by the move before it ends: past that its neighbours meet
    // directly (the edge event of the meridian's wavefront), so it gets no offset face and
    // they are mated across it. Any other band that closes, or a second event once one band
    // is gone, is refused as before
    let mut gone: Vec<(FaceId, [FaceId; 2])> = Vec::new();
    let mut bands: Vec<EliminatedBand> = Vec::new();
    while let Some((face, beside, largest)) = closing_band(b, &all_faces, &new_list, &gone)? {
        let rails = if gone.is_empty() && !moving.contains(&face) {
            band_pairs(k, b, face, beside, notifications)?
        } else {
            None
        };
        let Some(rails) = rails else {
            return Err(Failure::new(
                OP,
                OffsetFailure::FaceCloses {
                    face,
                    beside,
                    largest,
                },
            )
            .into_error());
        };
        gone.push((face, beside));
        bands.push(EliminatedBand {
            face,
            beside,
            pairs: rails,
        });
    }

    // the Brep's bounding sphere gives the executive an offset distance it does not use
    let bbox = calculate_bounding_box(k, &mut *b, BoundingBoxOptions::default())?;
    let radius = bbox.sphere_bound().radius;
    let tolerance = b.tolerance();
    let mut executive = OffsetExecutive::new(
        OffsetOperation::LocalOperation,
        radius / 2.0,
        tolerance / 2.0,
    );
    // (the geometry creator's constructor tolerance, half a degree under WR-666's opt-in)
    executive.use_creator_tangency_tol(k);
    // A face's surface is extended as far as its neighbours' new surfaces meet it, and as
    // far again as they moved beside it (not upstream, whose margin is five half-radii of
    // the sphere bounding the box: `local_extension_reach`). The edges whose faces and
    // vertices' faces all keep their surfaces are kept as they are, not intersected again
    // (`OffsetExecutive::keeps_edge`).
    executive.set_local_surfaces(&all_faces, new_list, &moved);
    executive.set_eliminated_bands(&bands);
    // the shell faces get copied without being offset: none
    executive.set_shell_faces(&[]);
    // extend/intersect to fill new convex edge gaps rather than adding a fillet
    executive.set_extend_convex_edges(true);

    // (not upstream) `b`'s own attributes go to the offset under the original
    // identities, as upstream's live on the faces it copies (`SM_NO_COPY` of each
    // source face); the caller's store does not keep them afterwards
    let seeded: BTreeSet<ObjectKey> = b
        .attributed_entities()
        .into_iter()
        .map(|e| (notifications.original_key_of)(e).key)
        .collect();
    p2::seed_brep_attributes(
        notifications.attributes,
        b.attribute_store().clone(),
        notifications.original_key_of,
    )?;

    // Build a new Brep by merging in all the faces with their new surfaces; (not upstream,
    // whose status is then `SM_ERR`) the offset's error is the operation's, with its own
    // status and reason, as the reach's and the final gate's refusals are
    let offset = executive.do_extended_offset(k, Some(&mut *b), notifications);
    drop(executive);
    let new_brep = offset.and_then(|mut new_brep| {
        // the offset B-rep's objects carry what the offset gave them
        p2::restore_keyed_attributes(
            &mut new_brep,
            notifications.attributes,
            notifications.result_key_of,
        )?;
        Ok(new_brep)
    });
    if !seeded.is_empty() {
        notifications
            .attributes
            .retain_rekeyed(&|key| (!seeded.contains(&key)).then_some(key))?;
    }
    let mut new_brep = new_brep?;

    // (not upstream) a face given a surface whose offset has no closed form (a face moved
    // onto `S + d n` of a B-spline or an extrusion) was mitred on that implicit offset
    // surface; it gets the offset's certified net within the input's tolerance, which keeps
    // the offset as its definition, as a shell's offset faces do before its boolean. The
    // final gate proves the volume's sign on the faces' NURBS forms, and an implicit offset
    // has none. A body with no such face is left as the offset built it: the replacement
    // first shrinks every surface and curve to what its faces and edges use, which the net
    // needs (it is certified over the face's own part of a base extended far past it) and a
    // body without one does not.
    let mut implicit = false;
    for f in bp1::faces(&new_brep, None)? {
        implicit = implicit
            || matches!(
                new_brep.face(f)?.surface.as_ref().map(Surface::kind),
                Some(SurfaceKind::OffsetSurface(_))
            );
    }
    if implicit {
        OffsetExecutive::replace_implicit_offsets(
            k,
            &mut new_brep,
            b.tolerance(),
            &mut NotificationStores {
                records: &mut *notifications.records,
                attributes: &mut *notifications.attributes,
                key_of: notifications.result_key_of,
            },
        )?;
    }

    // remove all faces from this Brep, then move all faces of the new Brep into it
    // (`CopyFaces` with a merge, which also grows this Brep's tolerance to the new one's);
    // (not upstream) a body that is not sound, or a failed move, is refused
    // (`local_operation` puts `b` back)
    let editing = b.editing_enabled();
    b.set_editing_enabled(true);
    let moved = move_faces(k, b, &mut new_brep);
    b.set_editing_enabled(editing);
    // (not upstream: the port's cached topology fields, true again for the caller)
    b.refresh_cached_topology();
    moved?;
    // (not upstream, #18570) copying the faces in can split a cavity that touched the
    // outside along a line (a notch's wall tangent to it) into a region of its own, made
    // material: its void flag is read from the faces again (`p5::set_alternating_void_flags`)
    p5::set_alternating_void_flags(b)?;
    refuse_unsound(k, b, &input)?;
    Ok(Some(()))
}

/// (not upstream) The local operation's final gate: the body it built is refused when it
/// fails what its input did not ([`validation::soundness`] of both, `input` measured
/// before the edit, the body on a private copy):
///
/// - the check at `SM_LEVEL_2` has more failure lines of some class (the failed test and
///   the type of the object it is about, [`FailureClass`]) than the input's check had
///   ([`BrepCheck::failures_beyond`](validation::BrepCheck::failures_beyond));
/// - the body's pointer check failed, so its geometry was not checked (`AssertValid` is
///   skipped then), even where the input's pointer check failed alike;
/// - the input was a manifold solid and the body is not;
/// - the body is a manifold solid whose volume is not proved positive: its certified
///   enclosure lies below 0, or still holds 0 after its budget
///   ([`validation::volume_sign`]; the input's volume is not measured). A face whose net
///   is certified within ε > 0 of its definition (a Gⁿ or law round, a sweep, a Mixed
///   corner) is read on its net, so the gate decides on the body as stored; widening the
///   enclosure by ε needs bounds on the definition's `S_u` and `S_v` (#3170).
///
/// The owners the check tests the geometry against are the identities the body's naming
/// scheme names its entities by ([`validation::standing`]), as `move_faces` sets them.
///
/// Failures are compared by class, not by entity: the operation rebuilds every face (the
/// extended offset builds them all, unmoved ones on copies of their surfaces, and they
/// are copied into `b`), so no identity persists to compare by. A failure the input had
/// and the body still has is the input's; one the input had on a face the operation
/// rebuilt and the body no longer has is gone; a class the body has more of is the
/// operation's. (A failure gone from one entity while one of its class appears on
/// another is counted as the input's.)
///
/// Each moved edge is found again where extended surfaces meet; where that cannot close
/// the body (a surface that meets its neighbours nowhere near the old edges, a vertex
/// whose faces no longer meet in one point), the merge closes what is left by growing
/// tolerances, and the body it leaves is no solid: refused, not returned.
///
/// # Errors
///
/// [`OffsetFailure::Unsound`] naming what the body fails; those of the copy and the
/// measurement.
fn refuse_unsound(k: &mut Kernel, b: &Brep, input: &validation::Standing) -> Result<()> {
    use crate::error::offset::Unsoundness;
    let mut copy = b.clone_standing_for_self()?;
    let found = validation::standing(k, &mut copy)?;
    let added = found.check.failures_beyond(&input.check);
    let what = if let Some(&(class, _)) = added.first() {
        Unsoundness::Check {
            failures: added.iter().fold(0, |n, &(_, more)| n.saturating_add(more)),
            first: match class {
                FailureClass::Report {
                    reporting_type,
                    test_index,
                    ..
                } => Some((reporting_type, test_index)),
                _ => None,
            },
        }
    } else if found.check.assert_valid.is_none() {
        // the pointer check failed, so `AssertValid` did not run: the body's geometry is
        // not checked at all, whatever the input's pointer failures were
        Unsoundness::GeometryUnchecked
    } else if let Some(lost) = validation::lost_manifold(found.manifold, || Ok(input.manifold))? {
        lost
    } else if found.manifold {
        match validation::volume_sign(k, &mut copy)? {
            VolumeSign::Positive(_) => return Ok(()),
            VolumeSign::Negative(_) => Unsoundness::VolumeNotPositive,
            VolumeSign::Undecided(_) => Unsoundness::VolumeUndecided,
        }
    } else {
        return Ok(());
    };
    Err(Failure::new(OP, OffsetFailure::Unsound { what }).into_error())
}

/// A plane, cylinder or cone about one axis cut by a half-plane through the axis: the line
/// `n . (r, z) = c` of its meridian, `n` a unit vector, `r` the distance from the axis
/// (signed: a cone's line runs on through the apex onto its other nappe, at negative `r`)
/// and `z` the height along it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Meridian {
    n: (f64, f64),
    c: f64,
}

impl Meridian {
    /// The meridian of `s` about the axis through `origin` along the unit `axis`: a plane
    /// square to the axis is `z = h`; a cylinder or cone about it (its placement's z axis
    /// along the axis either way, its origin on the axis) is `r - σ tanθ z = R0 - σ tanθ z0`,
    /// from the cone's law `R(v) = R0 + tanθ v` with `v = σ (z - z0)` the height along its
    /// own axis. `None` for any other surface, or one off the axis by more than `tolerance`
    /// in position or by an angle whose sine is past `EFF_ZERO`.
    fn of(s: &Surface, origin: Vec3, axis: Vec3, tolerance: f64) -> Option<Self> {
        let height = |p: Vec3| (p - origin).dot(axis);
        let along = |z: Vec3| {
            let sine = z.cross(axis).length();
            (sine <= EFF_ZERO).then(|| z.dot(axis).signum())
        };
        let on_axis = |p: Vec3| {
            let d = p - origin;
            (d - axis * d.dot(axis)).length() <= tolerance
        };
        let line = |a: f64, b: f64, c: f64| {
            let length = det::hypot(a, b);
            (length > 0.0 && length.is_finite() && c.is_finite()).then(|| Self {
                n: (a / length, b / length),
                c: c / length,
            })
        };
        match AnalyticSupport::of(s)? {
            AnalyticSupport::Plane { placement, .. } => {
                along(placement.z_axis())?;
                line(0.0, 1.0, height(placement.origin()))
            }
            AnalyticSupport::Cylinder { placement, radius } => {
                along(placement.z_axis())?;
                on_axis(placement.origin()).then_some(())?;
                line(1.0, 0.0, radius)
            }
            AnalyticSupport::Cone {
                placement,
                base_radius,
                semi_angle_deg,
            } => {
                let sigma = along(placement.z_axis())?;
                on_axis(placement.origin()).then_some(())?;
                let slope = sigma * det::tan(semi_angle_deg.to_radians());
                line(
                    1.0,
                    -slope,
                    base_radius - slope * height(placement.origin()),
                )
            }
            _ => None,
        }
    }

    /// Where two meridians cross, `None` where they are parallel.
    fn meet(self, other: Self) -> Option<(f64, f64)> {
        let det = self.n.0 * other.n.1 - self.n.1 * other.n.0;
        if det.abs() <= EFF_ZERO {
            return None;
        }
        Some((
            (self.c * other.n.1 - other.c * self.n.1) / det,
            (self.n.0 * other.c - other.n.0 * self.c) / det,
        ))
    }

    /// `moved` turned to run the same way as `self`, and how far it lies from it along
    /// `self.n`: `None` where the two are not parallel.
    fn shift(self, moved: Self) -> Option<(Self, f64)> {
        let cross = self.n.0 * moved.n.1 - self.n.1 * moved.n.0;
        if cross.abs() > EFF_ZERO {
            return None;
        }
        let moved = if self.n.0 * moved.n.0 + self.n.1 * moved.n.1 < 0.0 {
            Self {
                n: (-moved.n.0, -moved.n.1),
                c: -moved.c,
            }
        } else {
            moved
        };
        Some((moved, moved.c - self.c))
    }
}

/// (not upstream, #19904) The band the local operation would close: a face whose edges but its
/// seams each have one other face, and those are two faces (a ring between a cone and a
/// cylinder, or a cone between a ring and a hole, each side one closed edge or several arcs),
/// where the three surfaces are planes, cylinders and cones about one axis. Each side lies on
/// the circle where the face's surface meets the one across it: the point where their
/// meridians cross ([`Meridian`]), before the move
/// and after it (`surfaces`, each face's new surface or a copy of its own, in the order of
/// `faces`). Each moved meridian must run parallel to its old one, as an offset's does (a
/// draft's turns, and is not decided here), so moving the faces by a fraction `t` of their
/// move moves each meridian by `t` of its shift and the points where they cross by `t` of
/// theirs: the band's length along its meridian, `s0` before and `s1` after, is
/// `s0 + t (s1 - s0)`. Where it goes from more than the body's tolerance to less than its
/// negative, the band's two edges pass over each other at `t* = s0 / (s0 - s1)` and the face
/// would come out inside out; `largest` is `t*` times the move, where every moved face of the
/// three moves by one distance. Of several, the one that closes first. A band that stands, or
/// closes, within the tolerance of the axis or past it (onto a cone's other nappe) is not
/// decided here, nor is anything else: the operation goes on as before. Where the move ends
/// does not matter: a large move carries a crossing past the axis after the band has closed
/// off it, and that band closes all the same.
///
/// A countersink whose cone (r 3.99 at z = 1.5 to r 2 at z = 3.5, semi-angle θ) leaves a
/// ring 0.01 wide at z = 1.5 round a well of radius 4: the cone moved 2 into the material
/// meets the ring's plane at r = 3.99 + 2 / cos θ = 6.81, past the well, and the ring's
/// inner edge runs out at `1 / cos θ` of the move, so the ring closes at 0.01 cos θ = 0.00709.
///
/// # Errors
///
/// Those of the topology queries.
fn closing_band(
    b: &Brep,
    faces: &[FaceId],
    surfaces: &[Surface],
    gone: &[(FaceId, [FaceId; 2])],
) -> Result<Option<(FaceId, [FaceId; 2], f64)>> {
    let tolerance = b.tolerance();
    let index = |f: FaceId| faces.iter().position(|&g| g == f);
    let mut first: Option<(f64, FaceId, [FaceId; 2], f64)> = None;
    for &face in faces {
        if gone.iter().any(|&(g, _)| g == face) {
            continue;
        }
        let mut beside = Vec::new();
        let mut band = true;
        for e in face4::edges(b, face, None, false, None)? {
            let across = crate::topology::edge::faces(b, e, None)?;
            // a seam: the face meets only itself across it
            if across.iter().all(|&f| f == face) {
                continue;
            }
            let others: Vec<FaceId> = across.iter().copied().filter(|&f| f != face).collect();
            let (&[other], true) = (others.as_slice(), crate::topology::edge::is_manifold(b, e)?)
            else {
                band = false;
                break;
            };
            // across a band already gone, the face beyond it
            let other = match gone.iter().find(|&&(g, _)| g == other) {
                Some(&(_, [x, y])) if x == face => y,
                Some(&(_, [x, _])) => x,
                None => other,
            };
            if !beside.contains(&other) {
                beside.push(other);
            }
        }
        let (&[p, q], true) = (beside.as_slice(), band) else {
            continue;
        };
        let (Some(fi), Some(pi), Some(qi)) = (index(face), index(p), index(q)) else {
            continue;
        };
        let (Some(of), Some(op), Some(oq)) = (
            face_ops::surface(b, face)?,
            face_ops::surface(b, p)?,
            face_ops::surface(b, q)?,
        ) else {
            continue;
        };
        let (Some(nf), Some(np), Some(nq)) = (surfaces.get(fi), surfaces.get(pi), surfaces.get(qi))
        else {
            continue;
        };
        // the axis: the first cylinder's or cone's of the three as they stand
        let axis = [of, op, oq]
            .into_iter()
            .find_map(|s| match AnalyticSupport::of(s)? {
                AnalyticSupport::Cylinder { placement, .. }
                | AnalyticSupport::Cone { placement, .. } => {
                    Some((placement.origin(), placement.z_axis()))
                }
                _ => None,
            });
        let Some((origin, axis)) = axis else {
            continue;
        };
        let meridian = |s: &Surface| Meridian::of(s, origin, axis, tolerance);
        let [Some(lf), Some(lp), Some(lq), Some(mf), Some(mp), Some(mq)] =
            [of, op, oq, nf, np, nq].map(meridian)
        else {
            continue;
        };
        let (Some((mf, sf)), Some((mp, sp)), Some((mq, sq))) =
            (lf.shift(mf), lp.shift(mp), lq.shift(mq))
        else {
            continue;
        };
        // the moved faces' one distance
        let moves: Vec<f64> = [sf, sp, sq]
            .into_iter()
            .map(f64::abs)
            .filter(|m| *m > tolerance)
            .collect();
        let Some(&moved) = moves.first() else {
            continue;
        };
        if moves.iter().any(|m| (m - moved).abs() > tolerance) {
            continue;
        }
        let (Some(xp), Some(xq), Some(yp), Some(yq)) =
            (lf.meet(lp), lf.meet(lq), mf.meet(mp), mf.meet(mq))
        else {
            continue;
        };
        // the band as it stands lies off the axis
        if [xp, xq].iter().any(|x| x.0 <= tolerance) {
            continue;
        }
        // the band's length along its meridian, before and after
        let along = (-lf.n.1, lf.n.0);
        let length = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0) * along.0 + (b.1 - a.1) * along.1;
        let (s0, s1) = (length(xp, xq), length(yp, yq));
        let (s0, s1) = if s0 < 0.0 { (-s0, -s1) } else { (s0, s1) };
        if !(s0 > tolerance && s1 < -tolerance) {
            continue;
        }
        let t = s0 / (s0 - s1);
        // where it closes, the edges' common point at `t` of their move (each crossing moves on
        // a line, so it is off the axis there and all the way to it, wherever the move ends)
        if xp.0 + t * (yp.0 - xp.0) <= tolerance {
            continue;
        }
        if first.is_none_or(|(at, ..)| t < at) {
            first = Some((t, face, [p, q], t * moved));
        }
    }
    Ok(first.map(|(_, face, beside, largest)| (face, beside, largest)))
}

/// (not upstream, #19904) The rails of band `face` between `p` and `q` ([`closing_band`]), in
/// opposite pairs: its edges but its seams, each shared with `p` or with `q`, are arcs of
/// circles about the axis of the three coaxial surfaces (each side the meeting of the band's
/// surface with a neighbour's), and an arc on one side is opposite the arc on the other side
/// over the same angles. Each side is first split where the other has a vertex and it has
/// none (each neighbour's seam meets its side at its own angle; a split adds a vertex on
/// the edge's own curve and changes no surface), so the two sides are cut at the same angles;
/// arcs are then paired by the angle of their middles. `None` (nothing split) where an edge of
/// the band but a seam is on neither neighbour, a side has no edge, or the sides do not come
/// out in matching arcs.
///
/// # Errors
///
/// Those of the topology queries, the curve drops and evaluations and the edge split.
fn band_pairs(
    k: &mut Kernel,
    b: &mut Brep,
    face: FaceId,
    [p, q]: [FaceId; 2],
    notifications: &mut OffsetNotifications<'_>,
) -> Result<Option<Vec<(EdgeId, EdgeId)>>> {
    let tolerance = b.tolerance();
    let sides = |b: &Brep| -> Result<Option<[Vec<EdgeId>; 2]>> {
        let (mut on_p, mut on_q) = (Vec::new(), Vec::new());
        for e in face4::edges(b, face, None, false, None)? {
            let across = crate::topology::edge::faces(b, e, None)?;
            if across.contains(&p) {
                on_p.push(e);
            } else if across.contains(&q) {
                on_q.push(e);
            } else if !across.iter().all(|&f| f == face) {
                return Ok(None);
            }
        }
        Ok((!on_p.is_empty() && !on_q.is_empty()).then_some([on_p, on_q]))
    };
    let Some(mut both) = sides(b)? else {
        return Ok(None);
    };
    // the axis: the first cylinder's or cone's of the three
    let mut axis = None;
    for f in [face, p, q] {
        if let Some(s) = face_ops::surface(b, f)? {
            if let Some(
                AnalyticSupport::Cylinder { placement, .. }
                | AnalyticSupport::Cone { placement, .. },
            ) = AnalyticSupport::of(s)
            {
                axis = Some((placement.origin(), placement.z_axis()));
                break;
            }
        }
    }
    let Some((origin, axis)) = axis else {
        return Ok(None);
    };
    // a point's height along the axis, distance from it and unit direction away from it
    let polar = |x: Vec3| {
        let d = x - origin;
        let h = d.dot(axis);
        let radial = d - axis * h;
        let r = radial.length();
        (h, r, (r > 0.0).then(|| radial * (1.0 / r)))
    };
    let vertices_of = |b: &Brep, edges: &[EdgeId]| -> Result<Vec<Vec3>> {
        let mut points = Vec::new();
        for &e in edges {
            let (s, t) = crate::topology::edge::start_end_vertices(b, e)?;
            for v in [s, t].into_iter().flatten() {
                points.push(crate::topology::vertex::point(b, v)?);
            }
        }
        Ok(points)
    };
    // each side split at the angles of the other's vertices
    for (this, other) in [(0usize, 1usize), (1, 0)] {
        let (Some(here), Some(there)) = (both.get(this).cloned(), both.get(other).cloned()) else {
            return Ok(None);
        };
        let own = vertices_of(b, &here)?;
        let Some(&first) = own.first() else {
            return Ok(None);
        };
        let (h, r, _) = polar(first);
        for x in vertices_of(b, &there)? {
            let Some(u) = polar(x).2 else {
                return Ok(None);
            };
            let at = origin + axis * h + u * r;
            if vertices_of(
                b,
                &sides(b)?
                    .and_then(|s| s.get(this).cloned())
                    .unwrap_or_default(),
            )?
            .iter()
            .any(|v| v.distance(at) <= tolerance)
            {
                continue;
            }
            let mut split = None;
            for e in sides(b)?
                .and_then(|s| s.get(this).cloned())
                .unwrap_or_default()
            {
                let Some(curve) = crate::topology::edge::curve(b, e)? else {
                    continue;
                };
                let interval = crate::topology::edge::interval(b, e)?;
                let dropped = curve.drop_point(
                    k,
                    &interval,
                    at,
                    None,
                    tolerance,
                    None,
                    SolverOperation::Minimize,
                )?;
                if dropped.success && dropped.distance <= tolerance {
                    split = Some((e, dropped.parameter));
                    break;
                }
            }
            let Some((e, parameter)) = split else {
                return Ok(None);
            };
            let editing = b.editing_enabled();
            b.set_editing_enabled(true);
            let made = p9::make_vertex_split_edge_with_kernel_context(
                k,
                b,
                e,
                parameter,
                &mut NotificationStores {
                    records: &mut *notifications.records,
                    attributes: &mut *notifications.attributes,
                    key_of: notifications.original_key_of,
                },
                notifications.original_curve_ref,
            );
            b.set_editing_enabled(editing);
            if !made?.split {
                return Ok(None);
            }
        }
        both = match sides(b)? {
            Some(s) => s,
            None => return Ok(None),
        };
    }
    // the direction of each arc's middle
    let middle = |k: &Kernel, b: &Brep, e: EdgeId| -> Result<Option<Vec3>> {
        let Some(curve) = crate::topology::edge::curve(b, e)? else {
            return Ok(None);
        };
        let interval = crate::topology::edge::interval(b, e)?;
        Ok(polar(curve.evaluate_point(k, interval.evaluate(0.5))?).2)
    };
    let [on_p, on_q] = both;
    if on_p.len() != on_q.len() {
        return Ok(None);
    }
    let mut pairs = Vec::new();
    for &ep in &on_p {
        let Some(up) = middle(k, b, ep)? else {
            return Ok(None);
        };
        let mut best: Option<(f64, EdgeId)> = None;
        for &eq in &on_q {
            let Some(uq) = middle(k, b, eq)? else {
                return Ok(None);
            };
            let near = up.dot(uq);
            if best.is_none_or(|(n, _)| near > n) {
                best = Some((near, eq));
            }
        }
        let Some((_, eq)) = best else {
            return Ok(None);
        };
        if pairs.iter().any(|&(_, taken)| taken == eq) {
            return Ok(None);
        }
        pairs.push((ep, eq));
    }
    Ok(Some(pairs))
}

/// (not upstream, #22804) Moves the tube seam (`v` seam) of every kept closed-tube torus
/// face that borders a moved face into the middle of the widest gap its boundary leaves
/// around the tube.
///
/// A torus primitive is doubly periodic (`[0°, 360°] × [0°, 360°]`), with its tube seam
/// along the outer equator `v = 0° / 360°`. Cutting a half-torus at `z = 0` leaves that
/// closed torus on the face with its outer rim lying right on `v = 0°` and its boundary
/// covering only `v ∈ [0°, 180°]`. Moving the flat cut face outward (`z = 0 → z = -d`)
/// extends the torus into `v < 0°`, across the `v = 0° / 360°` periodic seam: the meridian
/// seam edge's extended minor circle has its seam at `v = 0°`, so no single parameter
/// interval of that circle gives the extended arc (`trim_extended_edge_ends`), leaving the
/// meridian seam unextended and failing `step_gaps` with `LoopGapUncertified`.
///
/// Re-parameterising the same analytic torus over `[u_min, u_max] × [v_seam, v_seam + 360°]`
/// with `v_seam` in the middle of the unused complement arc (for a half-torus `z ≥ 0`,
/// `v_seam = 270°` at the bottom of the tube) moves no point of the surface, preserves its
/// orientation and topology, keeps the tube seam strictly off the face, and gives equal
/// clearance on both rims for any outward move up to the tube's full room.
fn clear_torus_tube_seams(
    k: &Kernel,
    b: &mut Brep,
    all_faces: &[FaceId],
    moving: &[FaceId],
) -> Result<()> {
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Point2;
    use crate::math::EFF_ZERO_DEG;
    use crate::surface::torus::{Torus, TorusOptions};
    use crate::topology::edge;
    use crate::topology::face::p1 as face1;

    for &face in all_faces {
        if moving.contains(&face) {
            continue;
        }
        let mut touches_moving = false;
        for e in face4::edges(b, face, None, false, None)? {
            if edge::faces(b, e, None)?
                .iter()
                .any(|&n| n != face && moving.contains(&n))
            {
                touches_moving = true;
                break;
            }
        }
        if !touches_moving {
            continue;
        }
        let Some(surface) = face_ops::surface(b, face)? else {
            continue;
        };
        if surface.procedural_definition().is_some() {
            continue;
        }
        let SurfaceKind::Torus(torus) = surface.kind() else {
            continue;
        };
        if !torus.base().have_polar_conversion() {
            continue;
        }
        let anal = torus.base().step_uv_domain();
        let v_ivl = anal.v_interval();
        if (v_ivl.length() - 360.0).abs() > EFF_ZERO_DEG {
            continue;
        }
        let position = *torus.base().position();
        let major = torus.major_radius();
        let minor = torus.minor_radius();
        let swap_uv = torus.base().swap_uv();
        let inside_out = torus.inside_out();
        let u_ivl = anal.u_interval();
        let cur_seam = v_ivl.min().rem_euclid(360.0);

        let uv_box =
            face1::calculate_uv_domain_from_uv_trim_curves(k, b, face, true, false, false)?.domain;
        let Some(surface) = face_ops::surface(b, face)? else {
            continue;
        };
        let nurb_dom = surface.natural_uv_domain_with_nurb(k)?;
        let SurfaceKind::Torus(torus) = surface.kind() else {
            continue;
        };
        let (gen_face, gen_surf, mid_other) = if swap_uv {
            (
                uv_box.u_interval(),
                nurb_dom.u_interval(),
                nurb_dom.v_interval().mid(),
            )
        } else {
            (
                uv_box.v_interval(),
                nurb_dom.v_interval(),
                nurb_dom.u_interval().mid(),
            )
        };
        let surf_len = gen_surf.length();
        let face_len = gen_face.length();
        if !(surf_len.is_finite()
            && face_len.is_finite()
            && face_len > EFF_ZERO * (1.0 + surf_len)
            && face_len < surf_len * (1.0 - 1.0 / 360.0))
        {
            continue;
        }
        let pt = |g: f64| {
            if swap_uv {
                Point2::new(g, mid_other)
            } else {
                Point2::new(mid_other, g)
            }
        };
        let a_lo = torus
            .convert_uv_from_nurbs_to_step(k, pt(gen_face.min()))?
            .y;
        let a_mid = torus
            .convert_uv_from_nurbs_to_step(k, pt(gen_face.mid()))?
            .y;
        let a_hi = torus
            .convert_uv_from_nurbs_to_step(k, pt(gen_face.max()))?
            .y;
        if !(a_lo.is_finite() && a_mid.is_finite() && a_hi.is_finite()) {
            continue;
        }
        let (d_lo, d_hi) = if inside_out {
            (
                (a_lo - a_mid).rem_euclid(360.0),
                (a_mid - a_hi).rem_euclid(360.0),
            )
        } else {
            (
                (a_mid - a_lo).rem_euclid(360.0),
                (a_hi - a_mid).rem_euclid(360.0),
            )
        };
        let span = d_lo + d_hi;
        let gap = 360.0 - span;
        if !(d_lo > 0.0 && d_hi > 0.0 && gap > 1.0) {
            continue;
        }
        let v_hi = if inside_out {
            a_mid + d_lo
        } else {
            a_mid + d_hi
        };
        let v_seam = (v_hi + 0.5 * gap).rem_euclid(360.0);
        let diff = (v_seam - cur_seam).rem_euclid(360.0);
        if diff.min(360.0 - diff) <= 0.36 {
            continue;
        }

        let new_step_domain =
            Extent2d::from_bounds(u_ivl.min(), v_seam, u_ivl.max(), v_seam + 360.0);
        let new_torus = Surface::from(Torus::create_canonical(
            k,
            &position,
            major,
            minor,
            TorusOptions {
                swap_uv,
                inside_out,
                circle_nurb: None,
            },
            Some(&new_step_domain),
        )?);

        let editing = b.editing_enabled();
        b.set_editing_enabled(true);
        let replaced = (|| -> Result<()> {
            let mut state = p2::ArenaNotifyState::new(b);
            let mut env = state.env(None);
            let face_ref = b
                .face(face)?
                .surface
                .as_ref()
                .and_then(Surface::owner)
                .unwrap_or_else(|| (env.key_of)(EntityRef::Face(face)));
            p2::replace_surface(
                k,
                b,
                &mut env,
                face,
                new_torus,
                face_ref,
                p2::OldSurface::Delete,
                true,
            )?;
            let uv_domain =
                face1::calculate_uv_domain_from_uv_trim_curves(k, b, face, false, false, false)?
                    .domain;
            face_ops::set_uv_domain(b, face, &uv_domain)?;
            Ok(())
        })();
        b.set_editing_enabled(editing);
        replaced?;
    }
    Ok(())
}

/// (not upstream, solidcraft#26100) Turns the periodic seam of a closed cone or cylinder face
/// clear of features before the local operation runs, keeping any coaxial replacement cone in
/// `given` aligned to the same seam azimuth:
///
/// - **Open band (no seam edge):** an open arc of a closed periodic cone or cylinder (a boss
///   merged into a curved pocket wall, or a curved corner wall) has its unused chart seam in
///   the cut-away complement arc. When drafting or offsetting grows the face's angular span,
///   the moved boundary can cross that unused seam, splitting the surface-surface intersection
///   curve and causing `mate_edges` to pick the opposite branch (`LoopGapUncertified`).
///   Re-placing the cone about its axis puts the seam in the middle of the unused complement
///   arc, with equal angular clearance on both sides.
/// - **Closed band (with a seam edge):** a full-turn cone or cylinder with a rim feature or
///   inner loop (e.g. a pocket wall notched by a boss whose seam ends on or near the notch)
///   uses [`crate::offset::shell_seams::placement`] and [`crate::offset::shell_seams::turn_on_copy`]
///   to move the seam into the middle of the widest angular gap left by its features.
///
/// Turning a cone about its own axis moves no point of the body, preserves orientation and any
/// `DraftDefinition`, and leaves `b` untouched if a turn does not apply.
fn clear_cone_seams(
    k: &mut Kernel,
    b: &mut Brep,
    all_faces: &[FaceId],
    moving: &[FaceId],
    faces: &[FaceId],
    given: &mut [Option<Surface>],
) -> Result<bool> {
    use crate::geom::vector2d::Point2;
    use crate::math::{EFF_ZERO_DEG, PI};
    use crate::offset::shell_seams::{placement, turn_on_copy, Placement};
    use crate::topology::brep::seam_turn::{angle_about, turned_by};
    use crate::topology::edge;
    use crate::topology::face::p1 as face1;

    const TURN: f64 = 2.0 * PI;
    const MIN_GAP_RAD: f64 = PI / 180.0;
    const CLEAR_EPS_RAD: f64 = 0.001 * TURN;

    let mut turned_any = false;

    let make_uv = |ang: f64, lin: f64, swapped: bool| {
        if swapped {
            Point2::new(lin, ang)
        } else {
            Point2::new(ang, lin)
        }
    };
    let angle_at = |k: &Kernel,
                    position: &Axis2Placement,
                    surf: &Surface,
                    ang: f64,
                    lin_ivl: crate::geom::extent1d::Extent1d,
                    swapped: bool|
     -> Result<Option<f64>> {
        for lin in [lin_ivl.mid(), lin_ivl.min(), lin_ivl.max()] {
            let p = surf.evaluate_point(k, make_uv(ang, lin, swapped))?;
            if let Some(a) = angle_about(position, p) {
                return Ok(Some(a));
            }
        }
        Ok(None)
    };
    let align_replacement = |k: &Kernel,
                             position: &Axis2Placement,
                             new_surf: &Surface,
                             target: f64|
     -> Result<Option<Option<Surface>>> {
        let SurfaceKind::Cone(new_cone) = new_surf.kind() else {
            return Ok(None);
        };
        let new_swap = new_cone.rev().swap_uv();
        let new_dom = new_surf.natural_uv_domain_with_nurb(k)?;
        let (new_ang, new_lin) = if new_swap {
            (new_dom.v_interval(), new_dom.u_interval())
        } else {
            (new_dom.u_interval(), new_dom.v_interval())
        };
        let Some(new_seam) = angle_at(k, position, new_surf, new_ang.min(), new_lin, new_swap)?
        else {
            return Ok(None);
        };
        let by_new = (target - new_seam).rem_euclid(TURN);
        if by_new.min(TURN - by_new) <= CLEAR_EPS_RAD {
            return Ok(Some(None));
        }
        let draft_def = new_surf
            .procedural_blend()
            .and_then(|bl| bl.draft().cloned());
        let mut plain = new_surf.clone();
        plain.clear_definition();
        let mut turned_new = turned_by(k, &plain, position, by_new)?;
        if let Some(def) = draft_def {
            if def.recertify(k, &turned_new).is_ok() {
                turned_new.set_draft_definition(def);
            } else {
                return Ok(None);
            }
        }
        Ok(Some(Some(turned_new)))
    };

    for &face in all_faces {
        let is_moving = moving.contains(&face);
        if !is_moving {
            let mut touches_moving = false;
            for e in face4::edges(b, face, None, false, None)? {
                if edge::faces(b, e, None)?
                    .iter()
                    .any(|&n| n != face && moving.contains(&n))
                {
                    touches_moving = true;
                    break;
                }
            }
            if !touches_moving {
                continue;
            }
        }
        let Some(own_surface) = face_ops::surface(b, face)?.cloned() else {
            continue;
        };
        if !is_moving && own_surface.procedural_definition().is_some() {
            continue;
        }
        let SurfaceKind::Cone(own_cone) = own_surface.kind() else {
            continue;
        };
        let own_rev = own_cone.rev();
        if (own_rev.anal_uv_domain.u_interval().length() - 360.0).abs() > EFF_ZERO_DEG {
            continue;
        }
        let position = *own_rev.position();
        let swap_uv = own_rev.swap_uv();

        // If the face itself is moving, only turn it when its replacement is also a closed
        // periodic cone about the same axis (and carries at most a DraftDefinition).
        let given_index = if is_moving {
            let Some(idx) = faces.iter().position(|&f| f == face) else {
                continue;
            };
            let Some(new_surf) = given.get(idx).and_then(Option::as_ref) else {
                continue;
            };
            if new_surf.procedural_definition().is_some()
                && new_surf
                    .procedural_blend()
                    .and_then(|bl| bl.draft())
                    .is_none()
            {
                continue;
            }
            let SurfaceKind::Cone(new_cone) = new_surf.kind() else {
                continue;
            };
            let new_rev = new_cone.rev();
            if (new_rev.anal_uv_domain.u_interval().length() - 360.0).abs() > EFF_ZERO_DEG {
                continue;
            }
            let new_pos = *new_rev.position();
            let axis_tol = b.tolerance().max(1e-7);
            if position.z_axis().cross(new_pos.z_axis()).length() > 1e-9
                || (new_pos.origin() - position.origin())
                    .cross(position.z_axis())
                    .length()
                    > axis_tol
            {
                continue;
            }
            Some(idx)
        } else {
            None
        };

        let mut has_seam = false;
        for e in face4::edges(b, face, None, false, None)? {
            if edge::faces(b, e, None)?.as_slice() == [face] && edge::is_seam(k, b, e)? {
                has_seam = true;
                break;
            }
        }

        if has_seam {
            let placed = match placement(k, b, face) {
                Ok(Placement::Turn(placed)) => *placed,
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                Ok(Placement::Leave(_)) | Err(_) => continue,
            };
            let SurfaceKind::Cone(placed_cone) = placed.kind() else {
                continue;
            };
            let placed_swap = placed_cone.rev().swap_uv();
            let placed_dom = placed.natural_uv_domain_with_nurb(k)?;
            let (placed_ang, placed_lin) = if placed_swap {
                (placed_dom.v_interval(), placed_dom.u_interval())
            } else {
                (placed_dom.u_interval(), placed_dom.v_interval())
            };
            let Some(target) = angle_at(
                k,
                &position,
                &placed,
                placed_ang.min(),
                placed_lin,
                placed_swap,
            )?
            else {
                continue;
            };
            let replacement =
                match given_index.and_then(|idx| given.get(idx).and_then(Option::as_ref)) {
                    Some(new_surf) => match align_replacement(k, &position, new_surf, target)? {
                        Some(turned) => turned,
                        None => continue,
                    },
                    None => None,
                };
            if turn_on_copy(k, b, face, placed)?.is_none() {
                turned_any = true;
                if let (Some(idx), Some(turned_new)) = (given_index, replacement) {
                    if let Some(slot) = given.get_mut(idx) {
                        *slot = Some(turned_new);
                    }
                }
            }
            continue;
        }

        let uv_box =
            face1::calculate_uv_domain_from_uv_trim_curves(k, b, face, true, false, false)?.domain;
        let nurb_dom = own_surface.natural_uv_domain_with_nurb(k)?;
        let (ang_face, ang_surf, lin_face) = if swap_uv {
            (
                uv_box.v_interval(),
                nurb_dom.v_interval(),
                uv_box.u_interval(),
            )
        } else {
            (
                uv_box.u_interval(),
                nurb_dom.u_interval(),
                uv_box.v_interval(),
            )
        };
        let surf_len = ang_surf.length();
        let face_len = ang_face.length();
        if !(surf_len.is_finite()
            && face_len.is_finite()
            && face_len > EFF_ZERO * (1.0 + surf_len)
            && face_len < surf_len * (1.0 - 1.0 / 360.0))
        {
            continue;
        }
        let (Some(a_lo), Some(a_mid), Some(a_hi), Some(cur_seam)) = (
            angle_at(
                k,
                &position,
                &own_surface,
                ang_face.min(),
                lin_face,
                swap_uv,
            )?,
            angle_at(
                k,
                &position,
                &own_surface,
                ang_face.mid(),
                lin_face,
                swap_uv,
            )?,
            angle_at(
                k,
                &position,
                &own_surface,
                ang_face.max(),
                lin_face,
                swap_uv,
            )?,
            angle_at(
                k,
                &position,
                &own_surface,
                ang_surf.min(),
                lin_face,
                swap_uv,
            )?,
        ) else {
            continue;
        };
        let ccw_lo = (a_mid - a_lo).rem_euclid(TURN);
        let ccw_hi = (a_hi - a_mid).rem_euclid(TURN);
        let cw_lo = (a_lo - a_mid).rem_euclid(TURN);
        let cw_hi = (a_mid - a_hi).rem_euclid(TURN);
        let (gap, target) = if ccw_lo + ccw_hi < TURN {
            let gap = TURN - (ccw_lo + ccw_hi);
            (gap, (a_hi + 0.5 * gap).rem_euclid(TURN))
        } else if cw_lo + cw_hi < TURN {
            let gap = TURN - (cw_lo + cw_hi);
            (gap, (a_lo + 0.5 * gap).rem_euclid(TURN))
        } else {
            continue;
        };
        if gap <= MIN_GAP_RAD {
            continue;
        }

        // Prepare any coaxial replacement cone first so `own` and `new` stay in sync.
        let replacement = match given_index.and_then(|idx| given.get(idx).and_then(Option::as_ref))
        {
            Some(new_surf) => match align_replacement(k, &position, new_surf, target)? {
                Some(turned) => turned,
                None => continue,
            },
            None => None,
        };

        let by_own = (target - cur_seam).rem_euclid(TURN);
        if by_own.min(TURN - by_own) > CLEAR_EPS_RAD {
            let mut plain_own = own_surface.clone();
            if is_moving {
                plain_own.clear_definition();
            }
            let turned_own = turned_by(k, &plain_own, &position, by_own)?;
            let editing = b.editing_enabled();
            b.set_editing_enabled(true);
            let replaced = (|| -> Result<()> {
                let mut state = p2::ArenaNotifyState::new(b);
                let mut env = state.env(None);
                let face_ref = b
                    .face(face)?
                    .surface
                    .as_ref()
                    .and_then(Surface::owner)
                    .unwrap_or_else(|| (env.key_of)(EntityRef::Face(face)));
                p2::replace_surface(
                    k,
                    b,
                    &mut env,
                    face,
                    turned_own,
                    face_ref,
                    p2::OldSurface::Delete,
                    true,
                )?;
                let uv_domain = face1::calculate_uv_domain_from_uv_trim_curves(
                    k, b, face, false, false, false,
                )?
                .domain;
                face_ops::set_uv_domain(b, face, &uv_domain)?;
                Ok(())
            })();
            b.set_editing_enabled(editing);
            replaced?;
            turned_any = true;
        }
        if let (Some(idx), Some(turned_new)) = (given_index, replacement) {
            if let Some(slot) = given.get_mut(idx) {
                *slot = Some(turned_new);
                turned_any = true;
            }
        }
    }
    Ok(turned_any)
}

/// (not upstream, tangency-labs/solidcore#3478) Places the sphere of a kept face again, about
/// another axis through its centre, where a pole of the sphere is a vertex the face shares
/// with a moved plane and the move takes the rim off that pole.
///
/// A sphere's poles are its parameterisation, not a feature of the body: the sphere placed
/// about another axis through its centre is the same point set, as a seam turned about the
/// axis is ([`turn_seam`](crate::topology::brep::seam_turn::turn_seam)). A face whose loop
/// runs through a pole (a ball halved through its poles: the flat face's rim is a great
/// circle over both) has a vertex there, where its loop in parameters runs along the pole's
/// row. When the plane beside it moves off the pole, the pole lies inside the kept face or
/// outside it afterwards: the kept face's loops round it change, and the extended offset
/// keeps every face's loops. Offset Face refused the half ball's flat face moved out as an
/// edge vanishing, and a draft of it as not a manifold solid, though the same half ball cut
/// from a sphere placed with its poles off the rim builds both.
///
/// The pass decides from the geometry, and leaves the face as it is unless all of these
/// hold:
/// - the face is on a sphere with no procedural definition, and every moved face it shares
///   an edge with is a plane given a plane (`moved_planes`);
/// - a pole of the sphere is a vertex of the face and of a moved plane, and that vertex is
///   more than the tolerance off the plane's new position: the rim leaves the pole (a plane
///   turned about a line through the pole keeps it, and the face as it was);
/// - the axis from the centre through the point of the sphere at the middle of the face's
///   parameter box (from its trims) puts each new pole more than the tolerance off every
///   moved plane, on the same side of its old and its new position: off the rims the plane
///   makes before and after the move, and not between them ([`pole_side`]);
/// - each new pole is proved more than the tolerance off every edge of the face (a closest
///   point found; none found is no proof).
///
/// The tolerance is the body's, or the pole vertex's where larger. The new sphere faces the
/// way the old one did: [`Sphere::create_canonical`](crate::surface::sphere::Sphere::create_canonical)
/// does not swap its parameters, and a sphere's normal points away from its centre exactly
/// when its swap and its inside-out flags agree. The seam of the new placement is put in
/// where it crosses the face, splitting the edges it meets (`turn_seam`), so the face can
/// gain edges and vertices; no point of the body moves.
///
/// # Errors
///
/// Those of the topology queries, [`crate::topology::vertexuse::is_on_pole`], the face's UV
/// box, the sphere's construction, the edges' closest points and `turn_seam`.
fn clear_sphere_poles(
    k: &mut Kernel,
    b: &mut Brep,
    all_faces: &[FaceId],
    moving: &[FaceId],
    given: (&[FaceId], &[Option<Surface>]),
) -> Result<()> {
    use crate::nurbs::math::gamma;
    use crate::query::edge::closest_point;
    use crate::surface::sphere::Sphere;
    use crate::topology::brep::seam_turn::turn_seam;
    use crate::topology::face::p1 as face1;
    use crate::topology::{vertex, vertexuse};

    for &face in all_faces {
        if moving.contains(&face) {
            continue;
        }
        let Some(surface) = face_ops::surface(b, face)? else {
            continue;
        };
        if surface.procedural_definition().is_some() {
            continue;
        }
        let SurfaceKind::Sphere(sphere) = surface.kind() else {
            continue;
        };
        let centre = sphere.base().position().origin();
        let radius = sphere.radius();
        // outward exactly when the flags agree (`Sphere::evaluate_normal`); the canonical
        // sphere does not swap, so it is inside out where they differ
        let inside_out = sphere.base().swap_uv() != sphere.inside_out();
        let Some(planes) = moved_planes(b, face, moving, given)? else {
            continue;
        };
        let mut tol = b.tolerance();
        let mut leaves = false;
        for v in face4::vertices(b, face, None, false, None)? {
            let mut on_pole = false;
            for vu in vertex::vertexuses_of_face(b, v, Some(face), None)? {
                on_pole |= vertexuse::is_on_pole(k, b, vu)?;
            }
            if !on_pole {
                continue;
            }
            let at = vertex::faces(b, v)?;
            let point = b.vertex(v)?.point;
            let v_tol = b.vertex(v)?.tolerance.max(b.tolerance());
            for (mover, _, new) in &planes {
                if at.contains(mover) {
                    tol = tol.max(v_tol);
                    leaves |= pole_side(new, point, v_tol).is_some();
                }
            }
        }
        if !leaves {
            continue;
        }
        let uv = face1::calculate_uv_domain_from_uv_trim_curves(k, b, face, true, false, false)?
            .domain
            .evaluate(0.5, 0.5);
        let Some(surface) = face_ops::surface(b, face)? else {
            continue;
        };
        let middle = surface.evaluate_point(k, uv)?;
        if ![middle.x, middle.y, middle.z].iter().all(|c| c.is_finite()) {
            continue;
        }
        // the axis through the face's middle, the frame's x and y square to it
        let Ok([axis, x, y]) = (middle - centre).make_unit_ortho_vectors(None) else {
            continue;
        };
        // each pole as computed, off the sphere's by at most the rounding of c + r a
        let rounding = gamma(3) * (centre.x.abs().max(centre.y.abs()).max(centre.z.abs()) + radius);
        let margin = tol + 2.0 * rounding;
        let poles = [centre + axis * radius, centre - axis * radius];
        let mut clear = true;
        for q in poles {
            for (_, old, new) in &planes {
                let (a, z) = (pole_side(old, q, margin), pole_side(new, q, margin));
                clear &= a.is_some() && a == z;
            }
            for e in face4::edges(b, face, None, false, None)? {
                let e_margin = b.edge(e)?.tolerance.max(margin);
                clear &= closest_point(k, b, e, q)?.is_some_and(|c| c.distance > e_margin);
            }
        }
        if !clear {
            continue;
        }
        let signed = if inside_out { -radius } else { radius };
        let placed = Sphere::create_canonical(k, &Axis2Placement::new(centre, x, y), signed)?;
        turn_seam(k, b, face, Surface::from(placed))?;
    }
    Ok(())
}

/// The moved faces beside kept face `face` (sharing an edge with it), each with its own plane
/// and the plane it is given, from `given` (the faces and the surfaces given them); `None`
/// where one of them is not a plane given a plane, or there is none.
///
/// # Errors
///
/// Those of the topology queries.
#[allow(clippy::type_complexity)]
fn moved_planes(
    b: &Brep,
    face: FaceId,
    moving: &[FaceId],
    (faces, surfaces): (&[FaceId], &[Option<Surface>]),
) -> Result<Option<Vec<(FaceId, Axis2Placement, Axis2Placement)>>> {
    use crate::topology::edge;
    let mut out: Vec<(FaceId, Axis2Placement, Axis2Placement)> = Vec::new();
    for e in face4::edges(b, face, None, false, None)? {
        for n in edge::faces(b, e, None)? {
            if n == face || !moving.contains(&n) || out.iter().any(|(m, ..)| *m == n) {
                continue;
            }
            let own = face_ops::surface(b, n)?.map(Surface::kind);
            let new = faces
                .iter()
                .position(|&f| f == n)
                .and_then(|i| surfaces.get(i))
                .and_then(Option::as_ref)
                .map(Surface::kind);
            let (Some(SurfaceKind::Plane(own)), Some(SurfaceKind::Plane(new))) = (own, new) else {
                return Ok(None);
            };
            out.push((n, *own.position(), *new.position()));
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

/// The side of plane `p` point `q` is on, more than `margin` from it: `Some(1)` on the side
/// its normal `x × y` points to, `Some(-1)` on the other, `None` within `margin` of it (or
/// undecided where the exact arithmetic overflows). Decided exactly on the stored numbers:
/// `(q - o) · (x × y)` as the difference of two exact determinants against `margin` times an
/// upper bound on `|x × y|`, `|x| |y|` rounded up.
fn pole_side(p: &Axis2Placement, q: Point3, margin: f64) -> Option<i32> {
    use crate::nurbs::math::gamma;
    let (x, y) = (p.x_axis(), p.y_axis());
    let s = exact::sub(&exact::det3(x, y, q)?, &exact::det3(x, y, p.origin())?);
    let reach = margin * x.length() * y.length() * (1.0 + gamma(8));
    if !reach.is_finite() {
        return None;
    }
    if exact::sign(&exact::sub(&s, &[reach])) > 0 {
        Some(1)
    } else if exact::sign(&exact::add(&s, &[reach])) < 0 {
        Some(-1)
    } else {
        None
    }
}

/// (not upstream) The planes faces that keep their surfaces continue as: a face whose
/// B-spline surface has a pole (a side collapsed to a point) at a vertex of a moved face
/// (one of `moving`), and whose net lies on a plane ([`implicit::plane_of_net`],
/// certified to the rounding of its stored points), takes that plane, and moves with
/// the moved faces (its edges are intersected again, as those of a face given its own
/// plane are). The patch cannot be extended across its pole: a side's extension is a
/// strip of parameters whose width in space goes to nothing at the pole, so where the
/// moved faces split the vertex there (four faces at a pyramid's apex no longer meet in
/// one point, and two of them meet in a new edge), the split's vertices next to the pole
/// lie on no extension of it, and its edges to them stopped where they left the strip:
/// a vertex too many, and edges on one face alone. The plane holds them. A face that
/// meets itself across an edge (a seam), whose surface is closed, is left as it is.
///
/// # Errors
///
/// Those of the topology queries, [`crate::topology::vertexuse::is_on_pole`] and
/// [`implicit::plane_of_net`].
fn continued_planes(
    k: &Kernel,
    b: &mut Brep,
    all_faces: &[FaceId],
    moving: &[FaceId],
) -> Result<BTreeMap<FaceId, Surface>> {
    use crate::topology::{face::p4 as face4, vertex, vertexuse};
    let mut out = BTreeMap::new();
    for &face in all_faces {
        if moving.contains(&face)
            || !matches!(
                face_ops::surface(b, face)?.map(Surface::kind),
                Some(SurfaceKind::BSpline(_))
            )
            || meets_itself(b, face)?
        {
            continue;
        }
        let mut pole = false;
        for v in face4::vertices(b, face, None, false, None)? {
            if pole || !vertex::faces(b, v)?.iter().any(|f| moving.contains(f)) {
                continue;
            }
            for vu in vertex::vertexuses_of_face(b, v, Some(face), None)? {
                pole |= vertexuse::is_on_pole(k, b, vu)?;
            }
        }
        if !pole {
            continue;
        }
        let Some(SurfaceKind::BSpline(form)) = face_ops::surface(b, face)?.map(Surface::kind)
        else {
            continue;
        };
        if let Some(implicit::Implicit::Plane { origin, normal }) = implicit::plane_of_net(form)? {
            out.insert(face, Surface::from(Plane::from_normal(origin, normal)));
        }
    }
    Ok(out)
}

/// Whether `face` meets itself across one of its edges: more edge uses of the edge on
/// the face than its two sides' (a seam of a closed surface, where the face continues
/// round onto itself). A moved face's edges are found again by intersecting the new
/// surfaces of the faces on their two sides; across such an edge both sides are the
/// face itself, so an open surface (a plane) has no curve there: before this was refused,
/// the edge closed onto one vertex grown to the gap (13 units on fc0016's cylinder face
/// given its tangent plane), the shell stayed open, and the body kept was the wrong side
/// (manifold, volume -877.6).
fn meets_itself(b: &Brep, face: FaceId) -> Result<bool> {
    use crate::topology::edgeuse::p1 as eu1;
    for e in crate::topology::face::p4::edges(b, face, None, false, None)? {
        let mut on_face = 0_usize;
        for u in crate::topology::edge::edgeuses(b, e, None, None)? {
            if eu1::face(b, u)? == Some(face) {
                on_face = on_face.saturating_add(1);
            }
        }
        // (each side of the face has its own edge use: two for an ordinary edge)
        if on_face > 2 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Which end of the new surface's domain, in the seam's direction, a seam use's UV line
/// lies on ([`keeps_seams`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeamEnd {
    /// The domain's low end (`u = umin` for a seam in u).
    Low,
    /// The domain's high end.
    High,
}

/// A seam use's UV trim curve read exactly ([`uv_line`]): its control points (Euclidean
/// UV) and its two ends.
struct UvLine {
    points: Vec<crate::geom::vector2d::Point2>,
    ends: [crate::geom::vector2d::Point2; 2],
}

/// The rounding a UV coordinate is compared with a domain end to, at the parameter scale
/// `scale`: the two are one value computed two ways (the old surface's UV loops, the new
/// surface's domain), each within a few roundings of the scale, and a rational line's
/// coordinate is a quotient, one rounding more. A cylinder one rounding wider (`2π r` one
/// ulp off `2π`) is within it; a line a period or a part of one away is not.
fn uv_rounding(scale: f64) -> f64 {
    crate::nurbs::math::gamma(4) * scale
}

/// The coordinate of `p` in the seam's direction (`in_u`), or across it (`!in_u`).
fn coordinate(p: crate::geom::vector2d::Point2, in_u: bool) -> f64 {
    if in_u {
        p.x
    } else {
        p.y
    }
}

/// `curve` (a UV trim curve) as its control polygon and ends, or `None` for a kind without
/// one (a B-spline's and a line's NURB have one) or a weight not positive: a curve with
/// positive weights lies in its control points' hull, so a coordinate all of them share
/// to rounding is the curve's own.
///
/// # Errors
///
/// Those of the line's NURB and of the end evaluations.
fn uv_line(k: &Kernel, curve: &crate::curve::curve::Curve) -> Result<Option<UvLine>> {
    use crate::curve::curve::CurveKind;
    use crate::geom::vector2d::Point2;
    use crate::nurbs::math::NOW;
    let line_base;
    let nurb = match curve.kind() {
        CurveKind::BSpline(c) => c.gw_nurb(),
        CurveKind::Line(c) => {
            line_base = c.base_with_nurb()?;
            line_base.gw_nurb()
        }
        _ => None,
    };
    let Some(nurb) = nurb else {
        return Ok(None);
    };
    let mut points = Vec::new();
    for c in nurb.cpts() {
        if c.w == NOW {
            points.push(Point2::new(c.x, c.y));
        } else if c.w > 0.0 {
            points.push(Point2::new(c.x / c.w, c.y / c.w));
        } else {
            return Ok(None);
        }
    }
    let interval = curve.natural_interval();
    let a = curve.evaluate_point(k, interval.min())?;
    let b = curve.evaluate_point(k, interval.max())?;
    Ok(Some(UvLine {
        points,
        ends: [Point2::new(a.x, a.y), Point2::new(b.x, b.y)],
    }))
}

/// The end of `[low, high]` every control point of `line` lies on in the seam's direction
/// (`in_u`), to [`uv_rounding`]; `None` when it is neither.
fn seam_end(line: &UvLine, in_u: bool, low: f64, high: f64) -> Option<SeamEnd> {
    let r = uv_rounding(low.abs().max(high.abs()).max((high - low).abs()));
    let on = |end: f64| {
        line.points
            .iter()
            .all(|&p| (coordinate(p, in_u) - end).abs() <= r)
    };
    if on(low) {
        Some(SeamEnd::Low)
    } else if on(high) {
        Some(SeamEnd::High)
    } else {
        None
    }
}

/// The interval `line` covers across the seam (`in_u` the seam's direction): its ends'
/// coordinates, when every control point lies between them to `r` (the hull then holds
/// the curve's image there, and it reaches both ends, so the image is that interval);
/// `None` otherwise.
fn line_extent(line: &UvLine, in_u: bool, r: f64) -> Option<(f64, f64)> {
    let [a, b] = line.ends.map(|p| coordinate(p, !in_u));
    let (lo, hi) = (a.min(b), a.max(b));
    line.points
        .iter()
        .all(|&p| {
            let c = coordinate(p, !in_u);
            c >= lo - r && c <= hi + r
        })
        .then_some((lo, hi))
}

/// A certified bound on the distance between the surface's two boundary iso curves in
/// the seam's direction (`in_u`), `u = umin` and `u = umax` at each `v` for a seam in u,
/// over `domain` (the surface's natural domain), or `None` when there is no certificate:
/// - a surface evaluated through a B-spline net (a B-spline, a surface of revolution,
///   sphere, torus, extrusion, ball patch; a procedural blend's net within its bound of
///   its definition): the net clamped in that direction at the domain's ends, so its
///   boundary isos are its first and last columns, each pair of those columns' points of
///   one positive weight. Then `C_lo(v) - C_hi(v) = sum_j R_j(v) (P_j - Q_j)` with `R_j`
///   the one rational basis of both, non-negative and summing to one, so the gap is at
///   most `max_j |P_j - Q_j|` (plus twice a blend's bound);
/// - a cone or cylinder ([`cone_seam_gap`]).
///
/// A plane is never closed; a curve-bounded, STEP, offset or in-volume surface has no
/// certificate here. Neither is accepted.
///
/// # Errors
///
/// Those of the surface's NURB form and evaluations.
fn seam_gap(
    k: &Kernel,
    surface: &Surface,
    in_u: bool,
    domain: &crate::geom::extent2d::Extent2d,
) -> Result<Option<crate::geom::certified::Bounded>> {
    use crate::geom::certified::{distance, gamma, Bounded};
    use crate::geom::vector3d::Point3;
    use crate::nurbs::math::{CPoint, NOW};
    let blend = match surface.kind_with_nurb(k)? {
        SurfaceKind::Plane(_)
        | SurfaceKind::CurveBounded(_)
        | SurfaceKind::Step(_)
        | SurfaceKind::OffsetSurface(_)
        | SurfaceKind::SrfInVolume(_) => return Ok(None),
        SurfaceKind::Cone(c) => return cone_seam_gap(k, surface, c, in_u, domain),
        SurfaceKind::ProceduralBlend(pb) => pb.def.bound,
        SurfaceKind::BSpline(_)
        | SurfaceKind::BallPatch(_)
        | SurfaceKind::SurfOfRevolution(_)
        | SurfaceKind::SurfOfExtrusion(_)
        | SurfaceKind::Sphere(_)
        | SurfaceKind::Torus(_) => 0.0,
    };
    let Some(form) = crate::blend::fillet_section::station::as_b_spline(k, surface)? else {
        return Ok(None);
    };
    let Some(net) = form.gw_nurb() else {
        return Ok(None);
    };
    let (p, q) = net.degrees();
    let (knots, degree, low, high) = if in_u {
        (net.u_knots(), p, domain.min.x, domain.max.x)
    } else {
        (net.v_knots(), q, domain.min.y, domain.max.y)
    };
    let (Some(&first), Some(&last)) = (knots.first(), knots.last()) else {
        return Ok(None);
    };
    let clamped = knots.len() > degree.saturating_mul(2).saturating_add(1)
        && knots
            .iter()
            .take(degree.saturating_add(1))
            .all(|&t| t == first)
        && knots
            .iter()
            .rev()
            .take(degree.saturating_add(1))
            .all(|&t| t == last);
    if !clamped || first != low || last != high {
        return Ok(None);
    }
    let rows: Vec<&[CPoint]> = net.rows().collect();
    let pairs: Vec<(CPoint, CPoint)> = if in_u {
        let (Some(a), Some(b)) = (rows.first(), rows.last()) else {
            return Ok(None);
        };
        a.iter().copied().zip(b.iter().copied()).collect()
    } else {
        let mut pairs = Vec::new();
        for row in &rows {
            let (Some(&a), Some(&b)) = (row.first(), row.last()) else {
                return Ok(None);
            };
            pairs.push((a, b));
        }
        pairs
    };
    let euclid = |c: CPoint| {
        if c.w == NOW {
            Point3::new(c.x, c.y, c.z)
        } else {
            Point3::new(c.x / c.w, c.y / c.w, c.z / c.w)
        }
    };
    let (mut value, mut bound) = (0.0_f64, 0.0_f64);
    for (a, b) in pairs {
        let rational = a.w != NOW;
        if rational != (b.w != NOW) || (rational && !(a.w > 0.0 && a.w == b.w)) {
            return Ok(None);
        }
        let (pa, pb) = (euclid(a), euclid(b));
        let d = distance(pa, pb);
        // (a rational point is a quotient: each coordinate one rounding off)
        let quotient = if rational {
            gamma(1) * (pa.length() + pb.length())
        } else {
            0.0
        };
        value = value.max(d.value);
        bound = bound.max(d.bound + quotient);
    }
    Ok(Some(Bounded {
        value: value + 2.0 * blend,
        bound,
    }))
}

/// [`seam_gap`] of a cone or cylinder, evaluated by its STEP angle and height: the seam
/// must be its sweep coordinate (`u`, or `v` when its NURB's u is the linear direction).
/// Its point is `A + r(h) (cos θ X + sin θ Y) + h Z`, the angle `θ` a function of the
/// sweep parameter alone and the height `h` and radius `r(h)` affine in the other
/// (`cone_convert_uv_from_nurbs_to_step`), so the two rulings' gap at a height,
/// `|r(h)| 2 |sin(Δθ / 2)|`, is convex along them: its largest is at one of the domain's
/// two ends, the larger of the two corner distances. Each corner point is within
/// `gamma(16)` of its size (the angle's conversion, `cos` and `sin` at two roundings
/// each, the products and sums), added to the distance's own bound.
///
/// # Errors
///
/// Those of the evaluations.
fn cone_seam_gap(
    k: &Kernel,
    surface: &Surface,
    cone: &crate::surface::cone::Cone,
    in_u: bool,
    domain: &crate::geom::extent2d::Extent2d,
) -> Result<Option<crate::geom::certified::Bounded>> {
    use crate::geom::certified::{distance, gamma, Bounded};
    use crate::geom::vector2d::Point2;
    if in_u == cone.rev().swap_uv() {
        return Ok(None);
    }
    let (lo, hi) = (domain.min, domain.max);
    let corners = if in_u {
        [
            (Point2::new(lo.x, lo.y), Point2::new(hi.x, lo.y)),
            (Point2::new(lo.x, hi.y), Point2::new(hi.x, hi.y)),
        ]
    } else {
        [
            (Point2::new(lo.x, lo.y), Point2::new(lo.x, hi.y)),
            (Point2::new(hi.x, lo.y), Point2::new(hi.x, hi.y)),
        ]
    };
    let (mut value, mut bound) = (0.0_f64, 0.0_f64);
    for (a, b) in corners {
        let (p, q) = (surface.evaluate_point(k, a)?, surface.evaluate_point(k, b)?);
        let d = distance(p, q);
        value = value.max(d.value);
        bound = bound.max(d.bound + gamma(16) * (p.length() + q.length()));
    }
    Ok(Some(Bounded { value, bound }))
}

/// Whether `surface` keeps every seam `face` meets itself across (none for a face that
/// does not, [`meets_itself`]). The face's UV loops are copied onto the surface it takes,
/// so a seam's edge uses keep their UV lines, which on its own surface are the two ends
/// of the domain in the direction it is closed in (`u = 0` and `u = 2π` for a radius-1
/// cylinder's side). On the new surface the seam has an edge only where both lines lift
/// to one curve, decided exactly, without samples:
/// 1. every use's UV trim curve ([`uv_line`]) lies, by its control points, on one end of
///    the new surface's natural domain in one direction, to the parameters' rounding
///    ([`seam_end`]), and both ends are taken: the lines are the new surface's own seam
///    (a radius-0.5 cylinder's arc-length u of period π puts u = 2π off its domain, a
///    swapped cylinder puts the lines across its seam);
/// 2. the lines cover one interval across the seam ([`line_extent`]);
/// 3. the surface's two boundary isos there are within the edge's tolerance, by a
///    certified bound ([`seam_gap`], or [`offset_seam_within`] for an offset of a bare
///    B-spline net; no certificate refuses).
///
/// A use without a UV trim curve has one made on a scratch copy of `b` (as
/// `NormalizedEvaluate` makes it), so `b` is not changed. An edge whose uses all share one
/// UV line (a slit) lifts to one curve on any surface and is not a seam.
///
/// # Errors
///
/// Those of the topology queries, of the scratch copy and the UV trim curves, and of the
/// surface's NURB form and evaluations.
fn keeps_seams(k: &Kernel, b: &mut Brep, face: FaceId, surface: &Surface) -> Result<bool> {
    use crate::topology::edgeuse::{get_or_create_uv_trim_curve, p1 as eu1};
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    let mut scratch: Option<Brep> = None;
    for e in crate::topology::face::p4::edges(b, face, None, false, None)? {
        let mut uses = Vec::new();
        for u in crate::topology::edge::edgeuses(b, e, None, None)? {
            if eu1::face(b, u)? == Some(face) {
                uses.push(u);
            }
        }
        // (each side of the face has its own edge use: two for an ordinary edge)
        if uses.len() <= 2 {
            continue;
        }
        let mut lines = Vec::new();
        for &u in &uses {
            let line = if let Some(c) = eu1::uv_trim_curve(b, u)?.0 {
                uv_line(k, c)?
            } else {
                let s = match &mut scratch {
                    Some(s) => s,
                    slot => slot.insert(b.clone_standing_for_self()?),
                };
                let _ = get_or_create_uv_trim_curve(k, s, u, false, false, true)?;
                match eu1::uv_trim_curve(s, u)?.0 {
                    Some(c) => uv_line(k, c)?,
                    None => None,
                }
            };
            let Some(line) = line else {
                return Ok(false);
            };
            lines.push(line);
        }
        let one_line = |a: &UvLine, c: &UvLine| {
            a.points == c.points || a.points.iter().rev().eq(c.points.iter())
        };
        if let Some(first) = lines.first() {
            if lines.iter().all(|l| one_line(first, l)) {
                continue;
            }
        }
        let tolerance = crate::topology::edge::tolerance(b, e)?;
        let mut kept = false;
        for in_u in [true, false] {
            let ((low, high), (across_lo, across_hi)) = if in_u {
                ((domain.min.x, domain.max.x), (domain.min.y, domain.max.y))
            } else {
                ((domain.min.y, domain.max.y), (domain.min.x, domain.max.x))
            };
            let Some(ends) = lines
                .iter()
                .map(|l| seam_end(l, in_u, low, high))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            if !(ends.contains(&SeamEnd::Low) && ends.contains(&SeamEnd::High)) {
                continue;
            }
            let r = uv_rounding(
                across_lo
                    .abs()
                    .max(across_hi.abs())
                    .max((across_hi - across_lo).abs()),
            );
            let Some(extents) = lines
                .iter()
                .map(|l| line_extent(l, in_u, r))
                .collect::<Option<Vec<_>>>()
            else {
                return Ok(false);
            };
            let Some(&(lo, hi)) = extents.first() else {
                return Ok(false);
            };
            if !extents
                .iter()
                .all(|&(a, c)| (a - lo).abs() <= r && (c - hi).abs() <= r)
            {
                return Ok(false);
            }
            let closed_within = match surface.kind_with_nurb(k)? {
                SurfaceKind::OffsetSurface(offset) => {
                    offset_seam_within(k, offset, in_u, &domain, tolerance)?
                }
                _ => match seam_gap(k, surface, in_u, &domain)? {
                    Some(gap) => gap.at_most(tolerance).is_yes(),
                    None => false,
                },
            };
            if !closed_within {
                return Ok(false);
            }
            kept = true;
            break;
        }
        if !kept {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether an [`OffsetSurface`](crate::surface::offset_surface::OffsetSurface) of a bare
/// B-spline net (a B-spline, surface of revolution or extrusion) keeps its seam in
/// `in_u`'s direction over `domain` within `tolerance`, without samples: by the triangle
/// inequality, `|O_lo - O_hi| <= |S_lo - S_hi| + |d| |N_lo - N_hi|`. When `d == 0` the
/// base's position certificate ([`seam_gap`]) suffices; otherwise the base's position gap
/// is certified within `tolerance / 2` and
/// [`seam_normals_within`](crate::offset::construction::sheets::seam_normals_within)
/// certifies `|d| |N_lo - N_hi| <= tolerance / 2` over every pair of patches meeting
/// across the seam. Any other base kind (including a cone or nested offset) has no
/// certificate here and is refused.
///
/// # Errors
///
/// Those of the base surface's NURB form, [`seam_gap`] and [`seam_normals_within`].
fn offset_seam_within(
    k: &Kernel,
    offset: &crate::surface::offset_surface::OffsetSurface,
    in_u: bool,
    domain: &crate::geom::extent2d::Extent2d,
    tolerance: f64,
) -> Result<bool> {
    let d = offset.offset_distance();
    if !(d.is_finite() && tolerance.is_finite() && tolerance >= 0.0) {
        return Ok(false);
    }
    offset.with_extended_base_surface(|ext| {
        let base = ext.unwrap_or_else(|| offset.base_surface());
        if !matches!(
            base.kind_with_nurb(k)?,
            SurfaceKind::BSpline(_)
                | SurfaceKind::SurfOfRevolution(_)
                | SurfaceKind::SurfOfExtrusion(_)
        ) {
            return Ok(false);
        }
        let Some(gap) = seam_gap(k, base, in_u, domain)? else {
            return Ok(false);
        };
        if d == 0.0 {
            return Ok(gap.at_most(tolerance).is_yes());
        }
        if !gap.at_most(0.5 * tolerance).is_yes() {
            return Ok(false);
        }
        let Some(form) = crate::blend::fillet_section::station::as_b_spline(k, base)? else {
            return Ok(false);
        };
        let Some(net) = form.gw_nurb() else {
            return Ok(false);
        };
        crate::offset::construction::sheets::seam_normals_within(net, in_u, d, tolerance)
    })
}

/// A checked rigid motion of a face. Keep the original axis and displacement for
/// exact tangency decisions, which rounding a transformed frame could change.
#[derive(Debug)]
pub struct FaceMotion {
    axis: Vec3,
    translate: Vec3,
    angle: f64,
    placement: Axis2Placement,
}

impl FaceMotion {
    /// Rotate about `axis` through `origin` by `angle` radians, then translate.
    ///
    /// # Errors
    /// A non-finite argument, a zero rotation axis, or an overflowing placement.
    pub fn new(translate: Vec3, origin: Vec3, axis: Vec3, angle: f64) -> Result<Self> {
        let invalid = |reason| SolidError::invalid_input("FaceMotion::new", reason);
        let finite = |p: Vec3| p.to_array().into_iter().all(f64::is_finite);
        if !(finite(origin) && finite(translate) && angle.is_finite()) {
            return Err(invalid("non-finite pivot, translation or angle"));
        }
        let (_, unit) = axis
            .length_and_unit()
            .ok_or_else(|| invalid("non-finite or zero rotation axis"))?;
        let mut placement = Axis2Placement::IDENTITY;
        if angle != 0.0 {
            placement.rotate_about_axis_at_point(angle, origin, unit);
        }
        placement.translate(translate);
        if !finite(placement.origin()) {
            return Err(invalid("the pivoted motion overflows its placement"));
        }
        Ok(Self {
            axis,
            translate,
            angle,
            placement,
        })
    }
}

/// The selected face's support under `motion`. Returns `None` for an invariant
/// support; otherwise the replacement is an independent copy, including its definition.
///
/// # Errors
///
/// A missing face or surface, a motion the surface transform cannot represent,
/// or the copy or transform's own error.
pub fn transformed_face_surface(
    k: &Kernel,
    b: &Brep,
    face: FaceId,
    motion: &FaceMotion,
) -> Result<Option<Surface>> {
    const TRANSFORM: &str = "topology::brep::local_operation::transformed_face_surface";
    let invalid = |reason| SolidError::invalid_input(TRANSFORM, reason);
    let (translate, axis, angle) = (motion.translate, motion.axis, motion.angle);
    let own = face_ops::surface(b, face)?
        .ok_or_else(|| SolidError::topology(TRANSFORM, TopologyFailure::FaceWithoutSurface))?;
    if angle == 0.0 && translate == Vec3::ZERO {
        return Ok(None);
    }

    // Test a translation on the original support: adding it to a distant origin
    // can round a tangent vector out of its plane, or erase a real normal move.
    let invariant = match own.kind() {
        SurfaceKind::Plane(p) => {
            let p = p.position();
            let (x, y) = (p.x_axis(), p.y_axis());
            if spans(p) == Some(true)
                && (angle == 0.0
                    || [x, y]
                        .into_iter()
                        .all(|v| exact::dot(v, axis).is_some_and(|d| exact::is_zero(&d))))
            {
                exact::det3(x, y, translate).map(|d| exact::is_zero(&d))
            } else {
                None
            }
        }
        SurfaceKind::Cone(c) if angle == 0.0 && c.cylinder => {
            let p = &c.rev.position;
            exact::dot(p.x_axis(), translate)
                .zip(exact::dot(p.y_axis(), translate))
                .map(|(x, y)| exact::is_zero(&x) && exact::is_zero(&y))
        }
        SurfaceKind::Cone(_) | SurfaceKind::Sphere(_) | SurfaceKind::Torus(_) if angle == 0.0 => {
            Some(false)
        }
        SurfaceKind::BSpline(net) if angle == 0.0 && own.procedural_definition().is_none() => {
            net_slides_in_plane(net, translate)
        }
        _ => None,
    };
    if invariant == Some(true) {
        return Ok(None);
    }
    // The surface transform itself skips placements within EFF_ZERO of identity.
    // That is not a proof of an invariant support. Do not retrim on an unmoved
    // copy (or silently accept a genuinely normal displacement) in that case.
    if motion.placement.is_identity(EFF_ZERO) {
        return Err(invalid(
            "the face's rigid motion is below the surface transform's resolution",
        ));
    }
    let mut moved = own.copy(k)?;
    moved.transform(k, &motion.placement, None)?;
    if is_own_surface(own, &moved) {
        if invariant == Some(false) {
            return Err(invalid(
                "the displacement is not resolved on the face's support",
            ));
        }
        return Ok(None);
    }
    Ok(Some(moved))
}

/// A bare net whose control points all lie in a plane parallel to `delta` slides
/// in that plane. A chord not parallel to `delta` nominates the second direction;
/// rounding that chord cannot produce a false positive: [`net_plane_coordinate`]
/// tests every homogeneous point against the two *stored* directions exactly.
fn net_slides_in_plane(net: &BSplineSurface, delta: Vec3) -> Option<bool> {
    let mut pts = net.gw_nurb()?.rows().flatten().map(|c| {
        let h = Vec3::new(c.x, c.y, c.z);
        if c.w == NOW {
            h
        } else {
            h / c.w
        }
    });
    let origin = pts.next()?;
    let chord = pts.map(|p| p - origin).find(|&v| {
        exact::cross(delta, v).is_some_and(|cross| cross.iter().any(|c| !exact::is_zero(c)))
    })?;
    net_plane_coordinate(net, delta, chord).map(|_| true)
}

/// Whether `given` is the surface `own` lies on, exactly: both of one analytic kind
/// ([`AnalyticSupport`]) with equal radii and semi-angle, and the same placement where it
/// matters, each comparison made without rounding (error-free products and sums,
/// [`exact`]):
/// - a plane: the plane `own` spans (its origin and its two axes) holds the given plane's
///   origin, and its two axes span the same plane;
/// - a cylinder: the same axis line (either sense);
/// - a cone: the same axis line and sense and the same origin (where its radius is the
///   base radius), or the opposite sense with the semi-angle negated;
/// - a sphere: the same centre;
/// - a torus: the same centre and axis line (either sense).
///
/// Not a tolerance: a surface off by a rounding is another surface, and its face moves.
/// A placement whose products fall out of the exact range (a subnormal coordinate, or a
/// product that could underflow: [`exact`]) is not shown the same either, and its face
/// moves to the given surface. The extent and parametrisation are not compared (a face's
/// surface is extended as its neighbours need, whatever its extent, and its own copy keeps
/// its own parameters).
fn is_own_surface(own: &Surface, given: &Surface) -> bool {
    use AnalyticSupport as A;
    let (Some(own), Some(given)) = (AnalyticSupport::of(own), AnalyticSupport::of(given)) else {
        return false;
    };
    match (own, given) {
        (A::Plane { placement: p, .. }, A::Plane { placement: q, .. }) => same_plane(&p, &q),
        (
            A::Cylinder {
                placement: p,
                radius: r,
            },
            A::Cylinder {
                placement: q,
                radius: s,
            },
        ) => r == s && same_axis(&p, &q),
        (
            A::Cone {
                placement: p,
                base_radius: r,
                semi_angle_deg: a,
            },
            A::Cone {
                placement: q,
                base_radius: s,
                semi_angle_deg: b,
            },
        ) => {
            // (the axes are parallel exactly, so their unit z axes' dot is +-1 to
            // rounding: its sign is the sense)
            let same_sense = p.z_axis().dot(q.z_axis()) > 0.0;
            r == s
                && (if same_sense { a == b } else { a == -b })
                && same_point(p.origin(), q.origin())
                && same_axis(&p, &q)
        }
        (
            A::Sphere {
                placement: p,
                radius: r,
            },
            A::Sphere {
                placement: q,
                radius: s,
            },
        ) => r == s && same_point(p.origin(), q.origin()),
        (
            A::Torus {
                placement: p,
                major_radius: r1,
                minor_radius: r2,
            },
            A::Torus {
                placement: q,
                major_radius: s1,
                minor_radius: s2,
            },
        ) => r1 == s1 && r2 == s2 && same_point(p.origin(), q.origin()) && same_axis(&p, &q),
        _ => false,
    }
}

fn same_point(a: Vec3, b: Vec3) -> bool {
    a.x == b.x && a.y == b.y && a.z == b.z
}

/// Whether `p`'s axes span a plane, exactly; `None` when a product is out of the exact
/// range ([`exact`]).
fn spans(p: &Axis2Placement) -> Option<bool> {
    Some(
        exact::cross(p.x_axis(), p.y_axis())?
            .iter()
            .any(|c| !exact::is_zero(c)),
    )
}

/// Whether the plane `p` spans (its origin and its two axes) is the one `q` spans: `q`'s
/// axes lie in `p`'s and its origin on it, each determinant exact. A product out of the
/// exact range ([`exact`]: a subnormal coordinate, or one that underflows) is not shown
/// the same: false.
fn same_plane(p: &Axis2Placement, q: &Axis2Placement) -> bool {
    let (a, b, o) = (p.x_axis(), p.y_axis(), p.origin());
    let (x, y, g) = (q.x_axis(), q.y_axis(), q.origin());
    let same = || {
        Some(
            spans(p)?
                && spans(q)?
                && exact::is_zero(&exact::det3(a, b, x)?)
                && exact::is_zero(&exact::det3(a, b, y)?)
                && exact::is_zero(&exact::sub(&exact::det3(a, b, g)?, &exact::det3(a, b, o)?)),
        )
    };
    same().unwrap_or(false)
}

/// Whether `p`'s z axis line (through its origin along `x × y`) is `q`'s, either sense:
/// `q`'s axis `x' × y'` is normal to `p`'s x and y axes (so parallel to `x × y`), and the
/// origins' difference is too, each product exact. A product out of the exact range
/// ([`exact`]) is not shown the same: false.
fn same_axis(p: &Axis2Placement, q: &Axis2Placement) -> bool {
    let (a, b, o) = (p.x_axis(), p.y_axis(), p.origin());
    let (x, y, g) = (q.x_axis(), q.y_axis(), q.origin());
    let same = || {
        Some(
            spans(p)?
                && spans(q)?
                && exact::is_zero(&exact::det3(x, y, a)?)
                && exact::is_zero(&exact::det3(x, y, b)?)
                && exact::is_zero(&exact::sub(&exact::dot(a, g)?, &exact::dot(a, o)?))
                && exact::is_zero(&exact::sub(&exact::dot(b, g)?, &exact::dot(b, o)?)),
        )
    };
    same().unwrap_or(false)
}

/// Whether every edge of `face` is lamina (`SmEdge::IsLamina`): the face is a lone
/// sheet's face, its two face uses the same face, so no edge of it is rebuilt from
/// another face's surface; the face constructor lifts the face's own UV trims onto
/// whatever surface it is given.
fn a_lone_lamina_face(b: &Brep, face: FaceId) -> Result<bool> {
    let edges = face4::edges(b, face, None, false, None)?;
    if edges.is_empty() {
        return Ok(false);
    }
    for e in edges {
        if !crate::topology::edgeuse::p1::edge_is_lamina(b, e)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The origin of `p`'s plane moved along `q`'s rounded normal onto `q`'s plane: `None`
/// unless both frames span planes, `p`'s axes lie in `q`'s, their orientations agree, and
/// the distance and moved origin are finite. Containment and displacement use exact
/// determinants of `q`'s stored axes, not perpendicularity to its rounded normal.
fn own_plane_moved_origin(p: &Axis2Placement, q: &Axis2Placement) -> Option<Vec3> {
    let (a, b, o) = (p.x_axis(), p.y_axis(), p.origin());
    let (x, y, m, g) = (q.x_axis(), q.y_axis(), q.z_axis(), q.origin());
    if !spans(p)? || !spans(q)? {
        return None;
    }
    // parallel: own's axes lie in the given plane
    if !exact::is_zero(&exact::det3(x, y, a)?) || !exact::is_zero(&exact::det3(x, y, b)?) {
        return None;
    }
    // the same way round: (a × b) · given_z is positive, with no unresolved overflow
    let orientation = exact::det3(a, b, m)?;
    if !orientation.iter().all(|c| c.is_finite()) || exact::sign(&orientation) <= 0 {
        return None;
    }
    // det(x, y, o + m*d) = det(x, y, g), using separate determinants rather than
    // rounding g-o before the proof. m need not be exactly perpendicular to x and y.
    let numerator = exact::to_f64(&exact::sub(&exact::det3(x, y, g)?, &exact::det3(x, y, o)?));
    let denominator_expansion = exact::det3(x, y, m)?;
    if exact::sign(&denominator_expansion) <= 0 {
        return None;
    }
    let denominator = exact::to_f64(&denominator_expansion);
    if !(numerator.is_finite() && denominator.is_finite() && denominator > 0.0) {
        return None;
    }
    let distance = numerator / denominator;
    if !distance.is_finite() {
        return None;
    }
    let origin = o + m * distance;
    [origin.x, origin.y, origin.z]
        .iter()
        .all(|c| c.is_finite())
        .then_some(origin)
}

/// The common coordinate `det(x, y, H_i)/w_i` of all the net's control points,
/// as its first point's weight and determinant. Exact even for a rational net:
/// compare the cross products of the two fractions, not rounded Euclidean points.
fn net_plane_coordinate(net: &BSplineSurface, x: Vec3, y: Vec3) -> Option<(f64, Vec<f64>)> {
    let nurb = net.gw_nurb()?;
    let weight = |c: &CPoint| if c.w == NOW { 1.0 } else { c.w };
    let first = nurb.rows().flatten().next()?;
    let (w0, a0) = (
        weight(first),
        exact::det3(x, y, Vec3::new(first.x, first.y, first.z))?,
    );
    if !(w0.is_finite() && w0 > 0.0) {
        return None;
    }
    for point in nurb.rows().flatten() {
        let wi = weight(point);
        if !(wi.is_finite() && wi > 0.0) {
            return None;
        }
        let ai = exact::det3(x, y, Vec3::new(point.x, point.y, point.z))?;
        let common = exact::sub(&exact::scale(&ai, w0)?, &exact::scale(&a0, wi)?);
        if !exact::is_zero(&common) {
            return None;
        }
    }
    Some((w0, a0))
}

/// The translation along `q`'s rounded normal that moves `net`'s plane onto `q`'s plane.
/// Exact determinants of `q`'s stored axes prove the homogeneous control points have
/// the same plane coordinate per positive finite weight. The displacement uses the
/// matching determinant ratio; its doubles are estimates ([`exact::to_f64`]). The sense
/// is `own`'s evaluated normal against `q`'s rounded normal, finite and positive.
fn net_moved_translation(
    net: &BSplineSurface,
    k: &Kernel,
    own: &Surface,
    q: &Axis2Placement,
) -> Option<Vec3> {
    let (x, y, m, g) = (q.x_axis(), q.y_axis(), q.z_axis(), q.origin());
    // a degenerate given frame has no normal to be parallel to (`z_axis` is (0, 0, 1) for
    // parallel or zero axes)
    if !spans(q)? {
        return None;
    }
    // det(x, y, H_i)*w0 = det(x, y, H_0)*wi, not H_i dot m: unitizing the
    // cross product rounds m, so its exact perpendicular plane can differ from q's.
    let (w0, a0) = net_plane_coordinate(net, x, y)?;
    // a net whose normal cannot be evaluated is not shown this construction
    let domain = own.natural_uv_domain_with_nurb(k).ok()?;
    let own_normal = own
        .evaluate_normal(k, domain.mid(), Side::Left, Side::Left)
        .ok()?;
    let sense = own_normal.dot(m);
    if !(sense.is_finite() && sense > 0.0) {
        return None;
    }
    // det(x,y,H_i + wi*m*d) = wi*det(x,y,g), so
    // d = (w0*det(x,y,g) - det(x,y,H_0)) / (w0*det(x,y,m)).
    let numerator = exact::to_f64(&exact::sub(&exact::scale(&exact::det3(x, y, g)?, w0)?, &a0));
    if !numerator.is_finite() {
        return None;
    }
    let denominator_expansion = exact::scale(&exact::det3(x, y, m)?, w0)?;
    if exact::sign(&denominator_expansion) <= 0 {
        return None;
    }
    let denominator = exact::to_f64(&denominator_expansion);
    if !(denominator.is_finite() && denominator > 0.0) {
        return None;
    }
    let distance = numerator / denominator;
    if !distance.is_finite() {
        return None;
    }
    let translation = m * distance;
    [translation.x, translation.y, translation.z]
        .iter()
        .all(|c| c.is_finite())
        .then_some(translation)
}

/// (not upstream, #21188) The moved cone `new` of a face on the cone `own`, as `own` moved
/// along its axis onto it and run on to its apex, where the face's UV domain runs past `new`'s
/// apex.
///
/// A cone's offset keeps the face's parameters, at `S + d n`, and is truncated at its new apex
/// ([`Cone::create_offset_surface`]). Moved toward its axis by more than an edge's radius over
/// the cosine of the semi-angle, that edge's image `r - d cos θ` has passed the axis: it lifts
/// onto no surface past the apex, and the moved face is built without it, its loop open (a
/// countersink's cone between a hole r 2 and a well r 4, moved 2.9 off the material: the
/// hole's circle at `2 - 2.9 cos 45° < 0`). The same cone is `own` moved along its axis by the
/// distance between their apexes ([`Cone::moved_along_axis_to_apex`], built as the offset's
/// truncation is, its apex exactly on the axis). There each of the face's parameters keeps the
/// radius it has on `own`: the face's whole domain lies on the cone and each edge lifts onto
/// the circle of its own radius (for a neighbour on the same axis, the circle the neighbour
/// meets the cone in). The edges are rebuilt from there where the new surfaces meet, as every
/// moved face's are.
///
/// `None`, and the cone used as it came, unless both are cones with apexes (not cylinders)
/// without a procedural definition, the face's domain is inside `own`'s and not inside
/// `new`'s, and the moved cone holds the face's domain and, over all of it, is `own`'s NURB
/// moved by the shift at each parameter and lies within `tolerance` of `new`'s cone, on its own
/// nappe, more than `tolerance` in radius from its apex. That is proved, nothing sampled
/// (solidcore#3472): the moved cone against `own` at the same parameters by
/// [`Cone::moved_parameter_gap`] (on the two NURBs, over `own`'s whole domain: the moved cone
/// is built as a full turn, so on a cone that sweeps less, starts at another angle or was
/// trimmed each parameter lands at another angle and it is not taken); its distance from
/// `new`'s cone by [`implicit::off_surface_bound`] (the cone's equation in Bernstein form
/// on its net cut to the face's domain), and `new`'s radius `r + t s` over that cut by
/// [`implicit::cone_radius_floor`] (linear in the height, the cut in its control points'
/// hull).
///
/// [`Cone::create_offset_surface`]: crate::surface::cone::Cone::create_offset_surface
/// [`Cone::moved_along_axis_to_apex`]: crate::surface::cone::Cone::moved_along_axis_to_apex
/// [`Cone::moved_parameter_gap`]: crate::surface::cone::Cone::moved_parameter_gap
///
/// # Errors
///
/// Those of the apexes and the construction, of the moved cone's NURB form
/// (`as_b_spline`) and of [`implicit::off_surface_bound`]'s and
/// [`implicit::cone_radius_floor`]'s reading of its cut.
fn moved_cone_past_its_apex(
    k: &Kernel,
    own: &Surface,
    new: &Surface,
    face_domain: &crate::geom::extent2d::Extent2d,
    tolerance: f64,
) -> Result<Option<Surface>> {
    use crate::blend::fillet_section::station::as_b_spline;
    use crate::boolean::topology_intersector::curved_strip::net_cut;

    if own.procedural_definition().is_some() || new.procedural_definition().is_some() {
        return Ok(None);
    }
    let (SurfaceKind::Cone(own_cone), SurfaceKind::Cone(new_cone)) = (own.kind(), new.kind())
    else {
        return Ok(None);
    };
    if own_cone.cylinder
        || new_cone.cylinder
        || face_domain.is_contained_by(&new.natural_uv_domain_with_nurb(k)?, EFF_ZERO)
        || !face_domain.is_contained_by(&own.natural_uv_domain_with_nurb(k)?, EFF_ZERO)
    {
        return Ok(None);
    }
    let (own_apex, new_apex) = (own_cone.apex(k)?, new_cone.apex(k)?);
    if own_apex.is_cylinder || new_apex.is_cylinder {
        return Ok(None);
    }
    let Some(equation) = AnalyticSupport::of(new).map(|label| label.implicit()) else {
        return Ok(None);
    };
    if !matches!(equation, implicit::Implicit::Cone { .. }) {
        return Ok(None);
    }
    // `own` moved along its own axis by the distance between the apexes
    let own_axis = own_cone.rev.position.z_axis();
    let shift = (new_apex.point - own_apex.point).dot(own_axis);
    let Some(moved) = own_cone.moved_along_axis_to_apex(k, shift)? else {
        return Ok(None);
    };
    // each of `own`'s parameters keeps its point, moved by the shift
    if !own_cone
        .moved_parameter_gap(&moved, shift)
        .is_some_and(|gap| gap <= tolerance)
    {
        return Ok(None);
    }
    let moved = Surface::from(moved);
    if !face_domain.is_contained_by(&moved.natural_uv_domain_with_nurb(k)?, EFF_ZERO) {
        return Ok(None);
    }
    // it is, over the face's whole domain: the moved cone's net cut to it within
    // `tolerance` of `new`'s cone, at heights where `new`'s radius `r + t X . a` is past
    // `tolerance` (its own nappe)
    let Some(form) = as_b_spline(k, &moved)? else {
        return Ok(None);
    };
    let Some(cut) = net_cut(&form, face_domain) else {
        return Ok(None);
    };
    // (borrowed: no knot fixup, the net certified is the cut itself)
    let cut = BSplineSurface::from_nurb(cut, true);
    let off = implicit::off_surface_bound(&cut, &equation, &form)?;
    let least = implicit::cone_radius_floor(&cut, &equation, &form)?;
    let holds = off.is_some_and(|d| d <= tolerance) && least.is_some_and(|r| r > tolerance);
    Ok(holds.then_some(moved))
}

/// The face's own surface moved along its normal onto `given`'s plane, when `given` is a
/// plane exactly parallel and the same way round as the face's own surface's plane: a
/// lone lamina face's boundary is its own UV trims lifted onto its surface, so on this
/// surface the lift is the pointwise normal translation the two planes define, not a
/// boundary turned by `given`'s frame (a `Plane::from_normal`'s canonical axes are not
/// the face's).
///
/// Own is a plane, or a B-spline net lying in one:
/// - a plane keeps its placement — its origin moved along its normal onto the given
///   plane, its axes, UV scale and analytic domain;
/// - a net is an exact copy (no knot fix-up from a copy constructor) moved by that
///   translation in its stored homogeneous control points, `H_i + w_i t`, its knots,
///   weights and parameterisation unchanged.
///
/// Either is the given plane to the rounding of that translation distance (a double
/// estimate, see [`exact::to_f64`]), and the face's UV trims lift to its own boundary
/// translated.
///
/// Certified exactly ([`exact`]) on the stored values: for a plane, both frames span a
/// plane, the own axes lie in the given one and `(x × y) · given_z` is positive; for a
/// net, `det(q.x, q.y, H_i) * w_0 = det(q.x, q.y, H_0) * w_i` for all homogeneous
/// control points with positive finite weights, so its plane is parallel to the given
/// stored axes. Both move along the finite rounded normal `m = q.z`, using the matching
/// ratio `(w_0 * det(q.x,q.y,g) - det(q.x,q.y,H_0)) / (w_0 * det(q.x,q.y,m))`
/// (a plane takes `H_0 = origin`, `w_0 = 1`). The denominator is exactly positive;
/// the ratio and translated coordinates must be finite. The net's orientation is its
/// evaluated normal at the natural domain's middle against `m`, finite and positive.
/// `None` for every other surface: a non-plane given
/// surface, an own or given surface with a procedural definition (its net alone is not
/// proof of a bare plane, and moving the net would not move the definition), a plane not
/// exactly parallel, one the other way round, a net not in such a plane, a zero normal, a
/// non-finite numerator, denominator, distance, origin or translated control point, or a
/// product out of the exact range; the caller's surface is then used as it came.
///
/// # Errors
///
/// Those of the net's NURB access.
fn moved_surface_on_own_frame(
    k: &Kernel,
    own: &Surface,
    given: &Surface,
) -> Result<Option<Surface>> {
    // a surface that is the net of a kept definition is not proved a bare plane by that
    // net, and moving the net alone would not move its definition: only a bare own and
    // given surface take this construction
    if own.procedural_definition().is_some() || given.procedural_definition().is_some() {
        return Ok(None);
    }
    let SurfaceKind::Plane(given_plane) = given.kind() else {
        return Ok(None);
    };
    let q = given_plane.position();
    match own.kind() {
        SurfaceKind::Plane(own) => {
            let p = own.position();
            let Some(origin) = own_plane_moved_origin(p, q) else {
                return Ok(None);
            };
            Ok(Some(Surface::from(Plane::new(
                origin,
                p.x_axis(),
                p.y_axis(),
                own.uv_scale(),
                &own.step_uv_domain(),
            ))))
        }
        SurfaceKind::BSpline(net) => {
            let Some(translation) = net_moved_translation(net, k, own, q) else {
                return Ok(None);
            };
            // the copy is exact (no knot fix-up), so the face keeps its own
            // parameterisation; the move is on the stored homogeneous control points,
            // H_i + w_i t, which leaves knots and weights as they were
            let mut moved = net.clone_exact();
            {
                let nurb = moved.get_or_create_gw_nurb()?;
                let (nu, nv) = (nurb.n(), nurb.m());
                for i in 0..=nu {
                    for j in 0..=nv {
                        let point = nurb.cpt_mut(i, j)?;
                        let w = if point.w == NOW { 1.0 } else { point.w };
                        let (x, y, z) = (
                            point.x + w * translation.x,
                            point.y + w * translation.y,
                            point.z + w * translation.z,
                        );
                        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                            return Ok(None);
                        }
                        point.x = x;
                        point.y = y;
                        point.z = z;
                    }
                }
            }
            Ok(Some(Surface::from(moved)))
        }
        _ => Ok(None),
    }
}

/// `RemoveFaces(GetFaces)` of `b`, then `pNewBrep->CopyFaces(GetFaces, b)`.
fn move_faces(k: &mut Kernel, b: &mut Brep, new_brep: &mut Brep) -> Result<()> {
    let old_faces = bp1::faces(b, None)?;
    p5::remove_faces(k, b, true, &old_faces)?;
    // (not upstream) the read's kept-trim cover record ([`Brep::trim_cover_raises`]) names
    // edges and vertices of the faces just removed: none of them is in the body now, so
    // the record keeps none of them (a writer reads each edge and vertex it names)
    let mut raises = b.trim_cover_raises().clone();
    raises
        .edges
        .retain(|&e, _| b.is_live_entity(EntityRef::Edge(e)));
    raises
        .vertices
        .retain(|&v, _| b.is_live_entity(EntityRef::Vertex(v)));
    b.set_trim_cover_raises(raises);
    let new_faces = bp1::faces(new_brep, None)?;
    // (not upstream: upstream's surface owner is the face itself) the copied faces'
    // surfaces are owned under the identity `b`'s naming scheme names a face by when it
    // records none: the notification identity of a `Notify` B-rep, else the arena
    // identity (tangency-labs/solidcore#2047)
    let naming = b.naming();
    let face_ref = |face| crate::topology::scheme_owner_identity(naming, EntityRef::Face(face));
    // the arena entry carries no attribute records: the copy notifies through an
    // arena-only store (a default record per object of both B-reps) whose source
    // identities are distinct from `b`'s, holding both B-reps' attributes; `b` gets the
    // attributes its objects end with (the merge branch of `p7::copy_faces`)
    crate::boolean::merge::p3::copy_component(k, new_brep, &new_faces, b, &face_ref)?;
    // (not upstream, as for the surfaces) the copied edges' curves and edge uses' UV trim
    // curves are owned under the copy's notification identities; a B-rep not named by
    // them names its edges and edge uses by the arena identities: rebound to those, so
    // the body's geometry names the entities it lies on (`SmBrep` test #61, Bad Edge)
    crate::topology::brep::p3::rebind_geometry_owners(
        b,
        crate::topology::loopuse::notify_ref,
        |e| crate::topology::scheme_owner_identity(naming, e),
    )
}

#[cfg(test)]
#[path = "local_operation_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
