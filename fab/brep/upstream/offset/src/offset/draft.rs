//! Not upstream (SolidCraft's draft, tangency-labs/smlib#27, #53): the surface a face of a
//! solid takes when it is drafted, turned by an angle about its line or circle on a neutral
//! plane so that it leans in going along a pull direction, kept with its definition.
//!
//! | Rust | SolidCraft |
//! |------|-----------|
//! | [`Draft`] | `smlib_draft`'s `unit` checks of the neutral normal and the pull |
//! | [`draft_surface`] | `draft_faces`: a plane tilted, a cone or cylinder about the pull drafted |
//! | [`Cone::drafted_about_plane`] | `drafted_cone` |
//! | [`DraftDefinition`] | none: the drafted surface's definition (#2485's contract) |
//! | [`DraftRefusal`] | the capi's `SMLIB_ERR_UNSUPPORTED` / `SMLIB_ERR_ARGUMENT` refusals in them |
//! | [`largest_clear_angle`], [`refuse_closing_wall`] | none: a draft into a cavity's wall refused naming the largest angle (#20767) |
//!
//! **A plane** parallel to the pull turns about its hinge, the line where it meets the
//! neutral plane (with n the face's outward normal and N the neutral normal, the line along
//! n × N through the point of both planes), in the sense that leans it in along the pull p,
//! until it makes the draft angle θ with the pull: the draft angle is the face's angle to
//! the pull, whatever the neutral plane. With d the hinge's unit direction, chosen so that
//! sin α = (d × n) · p > 0 (α the angle between the hinge and the pull, in the face), the
//! normal goes to n cos φ + (d × n) sin φ (Rodrigues' formula) with sin φ = sin θ / sin α,
//! so that its component along the pull is sin θ; a draft steeper than the hinge allows
//! (|sin θ| > sin α) is refused. For p along N, α is square and φ = θ: SolidCraft's turn
//! about n × p. SolidCraft hinged the plane on the face's internal point moved along the
//! pull onto the neutral plane, about n × p: for a pull oblique to N that line is not on the
//! neutral plane's trace, and the plane depends on which interior point the face gives. A
//! face parallel to the neutral plane, or so near it that its hinge is not proved, is
//! refused.
//!
//! **A cone or cylinder** about the pull keeps its NURB's parameters and each control point
//! moves radially: with R0 the radius on the neutral plane and t the slope of the radius
//! along the pull, the drafted radius at height h along the pull is R0 + h tan(atan t − s θ),
//! s = 1 where the face looks away from the axis (a pin), −1 where it looks towards it (a
//! hole). Its hinge is the circle where its axis crosses the neutral plane: for a neutral
//! plane oblique to the axis that circle is not the plane's trace on the cone (an ellipse),
//! so a plane and a cone drafted about the same oblique neutral plane are hinged by
//! different rules. A rational circle scaled about its axis stays exact, and the rows of a cone's net
//! run straight along its generators, so the edit is exact (Piegl and Tiller, *The NURBS
//! Book*, 2nd ed., §8.4–8.5). The sense s is a proved sign: the surface's normal against
//! the direction away from the axis at a corner of its net, a polynomial in the stored
//! numbers enclosed in rounded interval arithmetic, refused where the enclosure holds 0.
//!
//! **What is proved.** The input thresholds are SolidCraft's acceptance tests on the input
//! (a plane within 1e-6 of parallel to the pull, a pull or axis at least 1e-12 out of the
//! neutral plane, an axis within 1e-9 of the pull), compared as computed. The geometric
//! decisions (the hinge's existence and conditioning, the side a plane leans to, a cone's
//! sense) are proved.
//!
//! **The contract** (#2485, #2488): a drafted surface is a plane or a cone, so it keeps its
//! analytic kind and is its definition (bound 0). The definition rides on the surface
//! ([`crate::surface::surface::Surface::procedural_blend`]): the face's surface before the
//! draft, the sense of its outer faceuse and the [`Draft`]. It is re-certified by the label
//! and the derivation: the net's analytic surface is the drafted one's kind, and its NURBS
//! form lies on both that analytic surface and the one derived from the definition
//! ([`lies_on`], to the rounding of checking it). A radial edit retains the source
//! frame on its positive neutral circle: fitted end circles supply parameter conventions,
//! while [`AnalyticSupport::build`] certifies the intended support on the edited form.

#[cfg(test)]
use crate::blend::fillet_section::interval::Ivl;
#[cfg(test)]
use crate::blend::fillet_section::station::as_b_spline;
use crate::error::{offset::OffsetFailure, Failure};
use crate::geom::axis2_placement::Axis2Placement;
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::Point3;
use crate::math::Vec3;
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::srf_basic::{Direction, Surface as Nurb};
use crate::nurbs::srf_tool::p1::insert_knots;
use crate::offset::construction::sheets::{certified_offset, certify_regular, Regularity};
#[cfg(test)]
use crate::surface::cone::Cone;
#[cfg(test)]
use crate::surface::implicit::lies_on;
#[cfg(test)]
use crate::surface::implicit::Implicit;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::topology::face::p2::outer_faceuse;
use crate::topology::{Brep, FaceId};
use crate::{Result, SolidError};

pub(crate) use definition::net_sense;
#[cfg(test)]
use definition::proved_sign;
use definition::{cone_draft, plane_draft, wall_distance, wall_of, wall_target, OP};
pub use definition::{Draft, DraftDefinition, DraftRefusal};
pub use solidcore_kernel::offset::draft::definition;

/// The knots of `from` past those of `to`, interior values only, each as many times as
/// `from` has it more than `to` (to make `to`'s knot vector hold `from`'s).
fn missing_knots(to: &[f64], from: &[f64]) -> Vec<f64> {
    let (Some(&lo), Some(&hi)) = (from.first(), from.last()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&x) = from.get(i) {
        let run = from.iter().skip(i).take_while(|&&y| y == x).count().max(1);
        if x > lo && x < hi {
            let have = to.iter().filter(|&&y| y == x).count();
            out.extend(std::iter::repeat_n(x, run.saturating_sub(have)));
        }
        i += run;
    }
    out
}

/// Not upstream (#22809): the drafted surface of a face on `source`, a surface swept
/// straight along the pull (the side of an extruded outline), about a neutral plane across
/// the pull. Each point C(u) of the section on the neutral plane moves along the section's
/// outward normal n(u) by `-h tan(angle)` at height h along the pull, so every ruling turns
/// by the draft angle about the section's tangent: S(u, h) = C(u) + h (p - tan(angle) n(u)).
/// The offset of a spline section is no spline, so the net is certified, not exact: the
/// ruled net between the wall's two rows, each the boundary row of the certified offset
/// ([`certified_offset`]) of the source continued to the wall by that row's distance, their
/// knots merged, then certified as a whole ([`wall_distance`]) within [`wall_target`]. The
/// net keeps the source's parameters (its straight direction stretched past the face by
/// [`WALL_MARGIN`]), so the face's trims stay on it. Both rows' offsets must be proved
/// regular ([`certify_regular`]): the offset distance is linear in the height and each
/// point's regularity `1 - d k` linear in the distance, so the two rows prove the wall.
///
/// # Errors
///
/// Those of [`wall_of`], the offsets and the certificate. A source not swept along the pull,
/// a wall that folds or one not certified is an `Ok(Err(refusal))`.
fn drafted_extrusion(
    k: &Kernel,
    source: &Surface,
    outward: bool,
    draft: &Draft,
) -> Result<std::result::Result<Surface, DraftRefusal>> {
    let wall = match wall_of(k, source, outward, draft, None)? {
        Ok(w) => w,
        Err(refusal) => return Ok(Err(refusal)),
    };
    for &d in &wall.d {
        match certify_regular(k, &wall.net, d, None)? {
            Regularity::Regular => {}
            Regularity::Folds { .. } => return Ok(Err(DraftRefusal::WallFolds)),
            Regularity::NotCertified => return Ok(Err(DraftRefusal::WallNotCertified)),
        }
    }
    let target = wall_target(k);
    // each row's offset is built to a quarter of the wall's bound: the wall's certificate
    // bounds the row, swept along the pull, by its own Bernstein forms, which are looser
    // than the offset's (a factor of about 2 on the issue's outline)
    let row_target = 0.25 * target;
    let [da, db] = wall.d;
    let ga = match certified_offset(k, &wall.net, da, row_target) {
        Ok(g) => g.surface,
        Err(SolidError::NotConverged { .. }) => return Ok(Err(DraftRefusal::WallNotCertified)),
        Err(e) => return Err(e),
    };
    let gb = match certified_offset(k, &wall.net, db, row_target) {
        Ok(g) => g.surface,
        Err(SolidError::NotConverged { .. }) => return Ok(Err(DraftRefusal::WallNotCertified)),
        Err(e) => return Err(e),
    };
    // both offsets on one knot vector: each refined by the knots the other has more of
    let refined = |g: &Nurb, other: &Nurb| -> Result<Nurb> {
        let extra = missing_knots(g.u_knots(), other.u_knots());
        if extra.is_empty() {
            Ok(g.clone())
        } else {
            insert_knots(g, &extra, Direction::U)
        }
    };
    let (ga, gb) = (refined(&ga, &gb)?, refined(&gb, &ga)?);
    if ga.u_knots() != gb.u_knots() || ga.degrees().0 != gb.degrees().0 {
        return Err(SolidError::invalid_input(
            OP,
            "a drafted wall's two offsets are not on one knot vector",
        ));
    }
    let mut rows = Vec::new();
    for (ra, rb) in ga.rows().zip(gb.rows()) {
        let (Some(&a), Some(&b)) = (ra.first(), rb.last()) else {
            return Err(SolidError::invalid_input(
                OP,
                "a drafted wall's offset has no row",
            ));
        };
        rows.push(vec![a, b]);
    }
    let net = Nurb::new(
        rows,
        ga.degrees().0,
        1,
        ga.u_knots().to_vec(),
        wall.net.v_knots().to_vec(),
    )?;
    let bound = wall_distance(k, &wall, &net)?;
    if bound
        .partial_cmp(&target)
        .is_none_or(std::cmp::Ordering::is_gt)
    {
        return Ok(Err(DraftRefusal::WallNotCertified));
    }
    let mut net = net;
    if wall.swapped {
        net.swap_uv();
    }
    Ok(Ok(Surface::from(BSplineSurface::from_nurb(net, false))))
}

/// The refusal of face `f` of the caller's body, which has no surface or no face use
/// (`missing_surface`), with the capi's status for it, `SM_ERR_INVALID_INPUT`.
fn invalid(f: FaceId, missing_surface: bool) -> SolidError {
    let failure = if missing_surface {
        OffsetFailure::FaceHasNoSurface { face: f }
    } else {
        OffsetFailure::FaceHasNoOuterFaceuse { face: f }
    };
    Failure::new(OP, failure)
        .with_status(crate::error::SM_ERR_INVALID_INPUT)
        .into_error()
}

/// The surface face `f` of a solid takes drafted by `draft`, with its definition
/// ([`DraftDefinition`], re-certified before it is returned): a plane parallel to the pull
/// turned about its hinge on the neutral plane, a cone or cylinder about the pull the cone
/// [`Cone::drafted_about_plane`] gives. The face's outward sense is read off its outer
/// faceuse ([`outer_faceuse`]).
///
/// # Errors
///
/// `SM_ERR_INVALID_INPUT` for a face without a surface or without an outer faceuse; those
/// of the surface's kind, copy, transform and evaluations, and of the re-certification. A
/// face that cannot be drafted is an `Ok(Err(refusal))`.
pub fn draft_surface(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    draft: &Draft,
) -> Result<std::result::Result<Surface, DraftRefusal>> {
    let fu = outer_faceuse(b, f)?;
    let surf = b.face(f)?.surface.as_ref();
    let (Some(surf), Some(fu)) = (surf, fu) else {
        return Err(invalid(f, surf.is_none()));
    };
    let outward = b.faceuse(fu)?.orientation == OrientType::Same;
    let mut drafted = match surf.kind_with_nurb(k)? {
        SurfaceKind::Cone(c) => match c.drafted_about_plane(k, outward, draft)? {
            Ok(cone) => Surface::from(cone),
            Err(refusal) => return Ok(Err(refusal)),
        },
        SurfaceKind::Plane(plane) => {
            let mut n = plane.position().z_axis();
            if !outward {
                n = -n;
            }
            let d = match plane_draft(plane.position().origin(), n, draft) {
                Ok(d) => d,
                Err(refusal) => return Ok(Err(refusal)),
            };
            let mut tilted = surf.copy(k)?;
            tilted.clear_definition();
            let mut turn = Axis2Placement::IDENTITY;
            turn.rotate_about_axis_at_point(d.turn, d.hinge, d.axis);
            tilted.transform(k, &turn, None)?;
            tilted
        }
        _ => match drafted_extrusion(k, surf, outward, draft)? {
            Ok(wall) => wall,
            Err(refusal) => return Ok(Err(refusal)),
        },
    };
    let definition = DraftDefinition::create(k, surf, outward, *draft)?;
    definition.recertify(k, &drafted)?;
    drafted.set_draft_definition(definition);
    Ok(Ok(drafted))
}

/// Not upstream (#20767): the largest draft angle at which face `f` of `b`, a cone or
/// cylinder about the pull, stays clear of another shell of the body (a cavity's wall, or
/// another lump), with the face of that shell it meets first; `None` where no shell is
/// reached by a draft the way `draft` leans, or none is of the kind the bound is exact for.
///
/// Drafted by θ, the face's cone is the radius r0 + h tan(atan t − s θ) at height h along
/// the pull above its hinge circle (radius r0, slope t, sense s: the module's header). It
/// passes through a point at height h and distance ρ from the axis where s θ is
/// ψ = atan t − atan σ, σ = (ρ − r0) / h: as θ grows from 0 the cone sweeps, at each height,
/// the points whose ψ lies between 0 and s θ, so it reaches a shell first at the least |ψ|
/// of the shell's points on that side. For a shell all of whose faces are cones or cylinders
/// about the same axis or planes across it, lying wholly on one side of the neutral plane
/// and within the face's span of heights, that least |ψ| is at a vertex: on a plane across
/// the axis σ is monotone in ρ; along a generator of a cone σ is a ratio of linear functions of
/// h without a pole, so monotone; on a circle about the axis it is constant; and every
/// edge of such a shell is a circle about the axis or a generator, each with its vertices.
/// A shell of another kind is not bounded here (the local operation's check still
/// judges the body built).
///
/// "About the same axis" is held to the body's tolerance over the shell's own extent, not to
/// a direction's rounding: a cone's axis may leave the drafted axis by no more than the
/// tolerance beside each of its vertices (the departure is linear along it, so largest at
/// the ends of its span), and the tilt of a cone's axis or a plane's normal, times the
/// farthest of its points from the axis, may move them along the pull by no more than the
/// tolerance. A shell coaxial only to a direction's rounding (a radius-9 circle 900 up an
/// axis 4e-5 off sits 0.036 off the axis) gets no bound: on a circle off the axis ψ is not
/// constant, and its least could lie between the circle's vertices.
///
/// A shell holding a face of `drafted` (the faces the same call drafts) gets no bound: its
/// faces move too, so its undrafted vertices say nothing of where the drafted walls meet.
/// Such a draft is left to the local operation's check.
///
/// The angle is computed as the doubles give it, not enclosed: a draft within rounding of
/// it may be decided either way, as at that angle the wall is a line wide. A shell off the
/// axis by up to the tolerance moves the angle by about tolerance / h.
///
/// # Errors
///
/// `SM_ERR_INVALID_INPUT` for a face without a surface or an outer faceuse; those of the
/// surfaces' kinds and of the topology queries.
pub fn largest_clear_angle(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    drafted: &[FaceId],
    draft: &Draft,
) -> Result<Option<(f64, FaceId)>> {
    use crate::topology::face::p4::vertices;
    use std::collections::{BTreeMap, BTreeSet};
    let fu = outer_faceuse(b, f)?;
    let surf = b.face(f)?.surface.as_ref();
    let (Some(surf), Some(fu)) = (surf, fu) else {
        return Err(invalid(f, surf.is_none()));
    };
    let outward = b.faceuse(fu)?.orientation == OrientType::Same;
    let d = match surf.kind_with_nurb(k)? {
        SurfaceKind::Cone(cone) => match cone_draft(cone, outward, draft)? {
            Ok(d) => d,
            Err(_) => return Ok(None),
        },
        _ => return Ok(None),
    };
    let lean = d.lean * draft.angle;
    let height = |p: Point3| (p - d.centre).dot(d.along);
    let off_axis = |p: Point3| {
        let r = p - d.centre;
        (r - d.along * r.dot(d.along)).length()
    };
    // the sine of the angle between a direction and the axis, `None` for no direction
    let tilt = |v: Vec3| {
        let len = v.length();
        (len > 0.0 && len.is_finite()).then(|| (v.cross(d.along).length() / len).min(1.0))
    };
    // the face's span of heights, from its vertices (its edges are circles about the axis or
    // generators)
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in vertices(b, f, None, false, None)? {
        let h = height(b.vertex(v)?.point);
        lo = lo.min(h);
        hi = hi.max(h);
    }
    // the shells a face's two faceuses lie in
    let shells_of = |g: FaceId| -> Result<BTreeSet<crate::topology::ShellId>> {
        let mut out = BTreeSet::new();
        if let Some(use_) = b.face(g)?.faceuse {
            let use_ = b.faceuse(use_)?;
            out.extend(use_.shell);
            if let Some(mate) = use_.mate {
                out.extend(b.faceuse(mate)?.shell);
            }
        }
        Ok(out)
    };
    let own = shells_of(f)?;
    let mut others: BTreeMap<crate::topology::ShellId, Vec<FaceId>> = BTreeMap::new();
    for g in crate::topology::brep::p1::faces(b, None)? {
        for s in shells_of(g)? {
            if !own.contains(&s) {
                others.entry(s).or_default().push(g);
            }
        }
    }
    let tolerance = b.tolerance();
    let mut least: Option<(f64, FaceId)> = None;
    'shells: for faces in others.values() {
        if faces.iter().any(|g| drafted.contains(g)) {
            continue;
        }
        let mut shell_least: Option<(f64, FaceId)> = None;
        let mut side = 0.0;
        for &g in faces {
            let Some(surface) = b.face(g)?.surface.as_ref() else {
                continue 'shells;
            };
            let mut points = Vec::new();
            for v in vertices(b, g, None, false, None)? {
                points.push(b.vertex(v)?.point);
            }
            let reach = points.iter().fold(0.0_f64, |m, &p| m.max(off_axis(p)));
            let about_axis = match surface.kind_with_nurb(k)? {
                // a plane across the axis: its tilt moves no point of it (within `reach` of
                // the axis, its origin's distance more) along the pull past the tolerance
                SurfaceKind::Plane(plane) => {
                    let frame = plane.position();
                    tilt(frame.z_axis())
                        .is_some_and(|t| t * (reach + off_axis(frame.origin())) <= tolerance)
                }
                // a cone about the axis: its axis beside each vertex within the tolerance of
                // the drafted axis, and its tilt moving no point along the pull past it
                SurfaceKind::Cone(cone) => {
                    let frame = cone.canonical().origin;
                    let z = frame.x_axis().cross(frame.y_axis());
                    let o = frame.origin();
                    tilt(z).is_some_and(|t| {
                        let z = z * (1.0 / z.length());
                        t * reach <= tolerance
                            && points
                                .iter()
                                .all(|&p| off_axis(o + z * (p - o).dot(z)) <= tolerance)
                    })
                }
                _ => false,
            };
            if !about_axis {
                continue 'shells;
            }
            for p in points {
                let h = height(p);
                // on one side of the neutral plane, off it by more than the tolerance, inside
                // the face's span
                if !(h > lo && h < hi && h.abs() > tolerance) || h.signum() * side < 0.0 {
                    continue 'shells;
                }
                side = h.signum();
                let psi = det::atan(d.slope) - det::atan((off_axis(p) - d.r0) / h);
                if psi * lean > 0.0 && shell_least.is_none_or(|(at, _)| psi.abs() < at) {
                    shell_least = Some((psi.abs(), g));
                }
            }
        }
        if let Some((at, g)) = shell_least {
            if least.is_none_or(|(was, _)| at < was) {
                least = Some((at, g));
            }
        }
    }
    Ok(least)
}

/// Not upstream (#20767): refuses the draft of `faces` of `b` by `draft` where the drafted
/// cone of one of them would reach another shell of the body, closing the wall between them
/// ([`largest_clear_angle`], each face against the shells none of `faces` lies on):
/// [`OffsetFailure::DraftClosesWall`] with the largest angle that keeps the wall, for the
/// first of `faces` that reaches one. A face of another kind, or a shell the bound does not
/// cover, passes.
///
/// # Errors
///
/// [`OffsetFailure::DraftClosesWall`]; those of [`largest_clear_angle`].
pub fn refuse_closing_wall(k: &Kernel, b: &Brep, faces: &[FaceId], draft: &Draft) -> Result<()> {
    for &f in faces {
        if let Some((largest, wall)) = largest_clear_angle(k, b, f, faces, draft)? {
            if draft.angle.abs() >= largest {
                return Err(Failure::new(
                    OP,
                    OffsetFailure::DraftClosesWall {
                        face: f,
                        wall,
                        largest,
                    },
                )
                .into_error());
            }
        }
    }
    Ok(())
}

/// Points tried on each edge of a face by [`drafted_through`], its ends included.
const THROUGH_POINTS: usize = 17;

/// A face a draft would have to cut through ([`drafted_through`]): the drafted face, the face
/// it runs into, a point of that face inside the band the draft takes off or adds, and how far
/// that point lies past the drafted plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DraftedThrough {
    /// The drafted face.
    pub drafted: FaceId,
    /// The face it runs into.
    pub through: FaceId,
    /// A point of `through` in the band between the face's plane and its drafted plane.
    pub at: Point3,
    /// The point's distance past the drafted plane: the face reaches at least this far in.
    pub depth: f64,
}

/// Not upstream: a face of `b` that drafting the plane faces `faces` onto the planes `surfaces`
/// (in the same order) would cut through. A draft replaces each face by its drafted plane and
/// extends or trims the faces around it ([`crate::topology::brep::local_operation`]); a face that
/// meets no drafted face, not even at a vertex, but has a point between a drafted face's plane
/// and its drafted plane, over the face itself, would be cut through, a change of topology the
/// draft does not make (a hole whose wall passes within the draft of the side, #19686).
///
/// The point is proved, not estimated: it is one of the face's vertices or a point evaluated on
/// one of its edges' curves, and it lies past each plane by more than the edge's or vertex's
/// tolerance and the rounding of the comparison. It lies over the drafted face when its foot on
/// the face's plane is classified inside the face's trimmed area, off its edges and vertices, by
/// the face's own point classification against its loops
/// ([`crate::query::face::p1::point_3d_classify_at`]), so a point beside a face that is not a
/// rectangle (an L, a face with a hole) is not taken for one over it. The classification runs on
/// `b` in place, its lazy caches as upstream's const query keeps them. A face with no such point
/// among those tried is not reported; a pair that is not two planes is skipped.
///
/// # Errors
///
/// Those of reading the faces, edges, vertices and surfaces, of evaluating the curves and of
/// the point classification.
pub fn drafted_through(
    k: &Kernel,
    b: &mut Brep,
    faces: &[FaceId],
    surfaces: &[Surface],
) -> Result<Option<DraftedThrough>> {
    use crate::intersect::point_class::{PointClassType, PointClassification};
    use crate::query::face::p1::{point_3d_classify_at, Point3dClassifyOptions};
    use crate::topology::face::p4::{edges, vertices};
    // each drafted plane face: its plane's origin and outward normal, and its drafted plane's
    let mut bands = Vec::new();
    for (&f, drafted) in faces.iter().zip(surfaces) {
        let (Some(surf), Some(fu)) = (b.face(f)?.surface.as_ref(), outer_faceuse(b, f)?) else {
            continue;
        };
        let (SurfaceKind::Plane(plane), SurfaceKind::Plane(tilted)) =
            (surf.kind_with_nurb(k)?, drafted.kind_with_nurb(k)?)
        else {
            continue;
        };
        let sense = if b.faceuse(fu)?.orientation == OrientType::Same {
            1.0
        } else {
            -1.0
        };
        let (at, tilted_at) = (plane.position(), tilted.position());
        bands.push((
            f,
            at.origin(),
            at.z_axis() * sense,
            tilted_at.origin(),
            tilted_at.z_axis() * sense,
        ));
    }
    if bands.is_empty() {
        return Ok(None);
    }
    // what touches a drafted face: its edges' and vertices' other faces are trimmed or extended
    let mut near_edges = Vec::new();
    let mut near_vertices = Vec::new();
    for &f in faces {
        near_edges.extend(edges(b, f, None, false, None)?);
        near_vertices.extend(vertices(b, f, None, false, None)?);
    }
    for g in crate::topology::brep::p1::faces(b, None)? {
        if faces.contains(&g) {
            continue;
        }
        let g_edges = edges(b, g, None, false, None)?;
        let g_vertices = vertices(b, g, None, false, None)?;
        if g_edges.iter().any(|e| near_edges.contains(e))
            || g_vertices.iter().any(|v| near_vertices.contains(v))
        {
            continue;
        }
        let mut points = Vec::new();
        for &vx in &g_vertices {
            let vertex = b.vertex(vx)?;
            points.push((vertex.point, vertex.tolerance));
        }
        for &e in &g_edges {
            let edge = b.edge(e)?;
            let Some(curve) = edge.curve.as_ref() else {
                continue;
            };
            let (t0, t1) = (edge.interval.min(), edge.interval.max());
            if !(t0.is_finite() && t1.is_finite() && t0 <= t1) {
                continue;
            }
            for i in 0..THROUGH_POINTS {
                let s = i as f64 / (THROUGH_POINTS - 1) as f64;
                points.push((curve.evaluate_point(k, t0 + (t1 - t0) * s)?, edge.tolerance));
            }
        }
        let mut deepest: Option<DraftedThrough> = None;
        for &(f, origin, n, hinge, normal) in &bands {
            for &(q, tol) in &points {
                let (to_face, to_drafted) = (q - origin, q - hinge);
                // the comparisons' rounding: a few units in the last place of the largest term
                let scale = [
                    q.x, q.y, q.z, origin.x, origin.y, origin.z, hinge.x, hinge.y, hinge.z,
                ]
                .iter()
                .fold(1.0_f64, |m, c| m.max(c.abs()));
                let margin = tol.max(0.0) + 64.0 * f64::EPSILON * scale;
                let (a, d) = (n.dot(to_face), normal.dot(to_drafted));
                let between = (a < -margin && d > margin) || (a > margin && d < -margin);
                if !between || deepest.is_some_and(|w| d.abs() <= w.depth) {
                    continue;
                }
                // its foot on the face's plane, inside the face's trimmed area
                let mut pc = PointClassification::new(margin);
                point_3d_classify_at(
                    k,
                    b,
                    f,
                    q - n * a,
                    margin,
                    true,
                    &mut pc,
                    Point3dClassifyOptions::default(),
                )?;
                if pc.point_class() == PointClassType::Face {
                    deepest = Some(DraftedThrough {
                        drafted: f,
                        through: g,
                        at: q,
                        depth: d.abs(),
                    });
                }
            }
        }
        if deepest.is_some() {
            return Ok(deepest);
        }
    }
    Ok(None)
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1, T1.
