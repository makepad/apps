//! Tight-corner bridge (tangency-labs/solidcraft#17346 / solidcore#2546): a constant circular round of
//! radius `R` passing across a tighter same-convexity vertical corner cylinder of radius `r < R`
//! (either a concave pocket corner or a convex outer corner) between two planar walls square to
//! the base plane (pocket floor or outer top/bottom face).
//!
//! Concave-over-concave and convex-over-convex are exact solid/air geometric duals: in both
//! cases, when a rolling ball of radius `R` runs along a tangent chain `W1/F -> Cr/F -> W2/F`,
//! the ball lies inside `Cr` and does not fit (`1 - R/r < 0`), while the two flanking straight
//! rounds on `W1/F` and `W2/F` still exist and their base-plane rails meet at the exact
//! sharp-corner offset point `P` on `F`, at distance `R` from both walls `W1` and `W2`:
//!
//! - Let `n_F` be the unit ball-side normal of the base plane `F` (into air / upward on a
//!   concave pocket floor; into material / downward on a convex top face), `O_r` the point of
//!   `Cr`'s axis in `F`, and `n_1`, `n_2` (square to `n_F`) the unit ball-side normals of the
//!   flanking walls `W1`, `W2` (pointing toward `O_r`).
//! - The wall contacts on `F` are `V_1 = O_r - r n_1` and `V_2 = O_r - r n_2`; the turn angle
//!   is `theta_0 = acos(n_1 . n_2) in (0, pi)`, with half-angle cosine
//!   `c_h = cos(theta_0 / 2) = ||n_1 + n_2|| / 2` and unit bisector
//!   `b = (n_1 + n_2) / ||n_1 + n_2||`.
//! - The virtual sharp corner is `V_0 = O_r - (r / c_h) b`, the base apex is
//!   `P = O_r + ((R - r) / c_h) b`, and the wall rail ends on `Cr` are `U_i = V_i + R n_F`.
//! - The corner surface is the exact degree-(2, 2) rational Bézier patch with `3 x 3` control
//!   net:
//!   - `v = 0` (arc on `Cr` at offset `R` along `n_F`): `[U_1, V_0 + R n_F, U_2]`, weights `[1, c_h, 1]`
//!   - `v` middle row (on `F`): `[V_1, V_0, V_2]`, weights `[1/sqrt(2), c_h/sqrt(2), 1/sqrt(2)]`
//!   - `v = 1` (degenerate pole on `F`): `[P, P, P]`, weights `[1, c_h, 1]`
//!
//! Properties proved by direct algebra (zero approximation error):
//! 1. Along `v = 0`, the patch lies on the cylinder `Cr` at offset `R` and meets `Cr` with exact
//!    G1 continuity (`dS/dv` is purely along `-n_F`).
//! 2. Along `u = 0` and `u = 1`, the seam curves are the exact rational quadratic planar
//!    quarter-ellipses `[U_i, V_i, P]` (weights `[1, 1/sqrt(2), 1]`), lying identically on the
//!    flanking `R`-cylinders and meeting them with exact G1 continuity (`dS/du` is purely along
//!    each cylinder's ruling).
//! 3. At the pole `v = 1`, the limiting tangent plane is the base plane `F` (exact G1 to `F`),
//!    with strictly regular non-folding normal throughout `(0, 1) x (0, 1)`.
//! 4. At `R = r`, `P = O_r` and the patch coincides identically with the exact corner sphere of
//!    radius `r` about `O_r + r n_F`; as `r -> 0+`, it limits continuously to the sharp mitre.
//!
//! A chamfer of distance `R` along the same chain (#12127) is the round's chord: its section is
//! the straight segment between the round's two feet, so its rails are the round's. Past `r`
//! its rail on the base is the walls' offset by `R`, which comes to the sharp corner `P`, and
//! its rail on `Cr` stays the arc at depth `R`. Its corner is the chord surface of the patch
//! above, ruled from that arc straight to `P` (`TightCornerSpec::chord_patch_for_rails`): an
//! exact oblique cone, apex `P`, degree `(2, 1)`, rows `[U_1, V_0 + R n_F, U_2]` and `[P, P, P]`,
//! both weighted `[1, c_h, 1]`. Its seams `U_i -> P` are straight and lie on the flanking chamfer
//! planes, which are its tangent planes there (G1), with linear UV trims on both. At `R = r` it
//! is the chamfer's right cone over the arc with its apex on the base, as built without the
//! bridge.
//!
//! Not upstream. No recursion.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::blend::blend_corner::ball::BallSolvers;
pub use crate::blend::blend_corner::tight_spec::TightCornerSpec;
use crate::blend::blend_corner::tight_spec::ORTHO_TOL;
use crate::blend::blend_corner::{BlendCorner, BlendCornerEvent, BlendEnd, BlendTurn};
use crate::blend::fillet_corner::p3::FilletCorner;
use crate::blend::fillet_exact::{BlendQuadric, QuadricKind};
use crate::blend::fillet_geom::p1::{
    FilStatus, FilletBrep, FilletEdgeType, FilletSolverId, FilletVertexType,
};
use crate::blend::fillet_geom::p4::set_edge_curve;
use crate::blend::fillet_solver::p1::{
    FilletSolver, FilletSurfaceGenerator, FilletSurfaceGeneratorType,
};
use crate::blend::fillet_solver::p2::store_parts;
use crate::curve::curve::Curve;
use crate::error::{EntityRef, Result, SolidError};
use crate::geom::global_solver::SolverOperation;
use crate::intersect::point_class::{PointClassType, PointClassification};
use crate::intersect::surface_intersector::p1::{SrfIndex, TsectPnt};
use crate::kernel::Kernel;
#[cfg(test)]
use crate::math::det;
use crate::math::{Point2, Point3, Vec3, BIG_DOUBLE, EFF_ZERO};
#[cfg(test)]
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::knots::Side;
use crate::query::face::p1::{point_3d_classify, Point3dClassifyOptions};
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::topology::edgeuse::p1 as eu1;
use crate::topology::face::p2 as face2;
use crate::topology::{edge, vertex, Brep, EdgeId, FaceId, VertexId};

const OP_BRIDGE: &str = "blend::blend_corner::tight_corner";

/// Active tight-corner corner bridge detected during corner classification: links a tight
/// same-convexity vertical cylinder solver (`bridge_solver`, radius `r < R`) to its two flanking
/// planar-wall round solvers (`flank_solvers`, radius `R`) across their shared `base_face`, with
/// geometric room proved on `base_face`, both flanking edges, both vertical seam edges, and the
/// corner cylinder.
#[derive(Debug, Clone)]
pub struct TightCornerBridge {
    /// Exact corner geometry (`wall_normals[0]` at `vertices[0]`, `wall_normals[1]` at `vertices[1]`).
    pub spec: TightCornerSpec,
    /// Solver on the tight vertical cylinder / base arc edge.
    pub bridge_solver: FilletSolverId,
    /// Flanking straight-edge solvers `[s_0, s_1]` at `[vertices[0], vertices[1]]`.
    pub flank_solvers: [FilletSolverId; 2],
    /// Target vertices `[v_start, v_end]` of the tight cylinder arc edge.
    pub vertices: [VertexId; 2],
    /// Flanking straight edges `[fe_0, fe_1]` in `target`.
    pub flank_edges: [EdgeId; 2],
    /// Exact straight lengths of `flank_edges` (for cross-bridge room checks on shared edges).
    pub flank_edge_lengths: [f64; 2],
    /// Shared base plane face in `target`.
    pub base_face: FaceId,
    /// Vertical corner cylinder face in `target`.
    pub cyl_face: FaceId,
    /// Flanking planar wall faces `[f_wall_0, f_wall_1]` in `target`.
    pub wall_faces: [FaceId; 2],
    /// Whether rail 0 of `bridge_solver` rolls on `base_face` (else rail 1).
    pub base_is_rail0: bool,
    /// For each flanking solver, whether rail 0 rolls on `base_face` (else rail 1).
    pub flank_base_is_rail0: [bool; 2],
    /// Construction tolerance (`approx_tol_3d`).
    pub tol: f64,
    /// Whether the three solvers are chamfers (#12127): the corner is then the chord surface
    /// of the round's patch, the cone from the arc on `Cr` to `P`
    /// ([`TightCornerSpec::chord_patch_for_rails`]), and its seams the straight `U_i -> P`.
    pub chord: bool,
}

/// Per-corner state carried on each of the two [`BlendCornerEvent::TightCornerJoin`] corners
/// flanking a [`TightCornerBridge`].
#[derive(Debug, Clone)]
pub struct TightCornerJoin {
    /// Shared tight-corner bridge geometry.
    pub bridge: Arc<TightCornerBridge>,
    /// Which end of the tight cylinder arc this Join sits on (`0` = `vertices[0]`, `1` = `vertices[1]`).
    pub side: usize,
}

impl TightCornerBridge {
    /// Returns [`Self::spec`] oriented so `u = 0` matches `pseudo`'s cylinder rail start vertex.
    #[must_use]
    pub fn oriented_spec(&self, u_reversed: bool) -> TightCornerSpec {
        if !u_reversed {
            return self.spec;
        }
        let [n0, n1] = self.spec.wall_normals;
        TightCornerSpec {
            wall_normals: [n1, n0],
            ..self.spec
        }
    }

    /// Returns [`Self::wall_faces`] oriented so index `0` matches `u = 0` and index `1` matches
    /// `u = 1` on `pseudo`'s cylinder rail.
    #[must_use]
    pub const fn oriented_wall_faces(&self, u_reversed: bool) -> [FaceId; 2] {
        let [w0, w1] = self.wall_faces;
        if u_reversed {
            [w1, w0]
        } else {
            [w0, w1]
        }
    }
}

/// Drops `point` onto `surface`, projecting analytically onto infinite planes so an apex or
/// wall contact outside a trimmed face still yields an exact UV for downstream overflow checks.
fn drop_on_surface(k: &Kernel, surface: &Surface, point: Point3) -> Result<Option<Point2>> {
    if let SurfaceKind::Plane(plane) = surface.kind() {
        return Ok(Some(plane.project_point_to_uv_domain(point)));
    }
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    let dropped =
        surface.drop_point::<NoObject>(k, point, &domain, &DropPointOptions::default())?;
    Ok(dropped.success.then_some(dropped.result_uv))
}

/// Classifies `base` as a [`BlendQuadric`] near `point`, returning `Ok(None)` when the surface
/// is not a clean natural quadric (propagating cancellation / unported errors).
fn classify_base_quadric(
    k: &Kernel,
    base: &Surface,
    point: Point3,
    tol: f64,
) -> Result<Option<BlendQuadric>> {
    let Some(uv) = drop_on_surface(k, base, point)? else {
        return Ok(None);
    };
    match BlendQuadric::from_surface(k, base, uv, tol) {
        Ok(q) if q.kind != QuadricKind::None => Ok(Some(q)),
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        Ok(_) | Err(_) => Ok(None),
    }
}

/// Whether `solver` is a constant circular ball round, or a chamfer (#12127: the chord of that
/// ball's section), with equal positive offset magnitude `R`: `(R, offsets, chord)`, `chord`
/// set for the chamfer.
fn constant_equal_offset(solver: &FilletSolver) -> Result<Option<(f64, [f64; 2], bool)>> {
    let chord = match solver
        .fsg
        .as_ref()
        .map(FilletSurfaceGenerator::fillet_surface_generator_type)
    {
        Some(FilletSurfaceGeneratorType::Circular) => false,
        Some(FilletSurfaceGeneratorType::Linear) => true,
        _ => return Ok(None),
    };
    let (Some(s0), Some(s1)) = (solver.surface(0)?, solver.surface(1)?) else {
        return Ok(None);
    };
    let d0 = s0.surface.offset_distance();
    let d1 = s1.surface.offset_distance();
    let r = d0.abs();
    let tol = solver.approx_tol_3d.max(EFF_ZERO);
    if !(r.is_finite() && r > EFF_ZERO && (d1.abs() - r).abs() <= tol) {
        return Ok(None);
    }
    Ok(Some((r, [d0, d1], chord)))
}

/// Returns the unique edge at `v` shared by `face_a` and `face_b` (the vertical tangent seam
/// between a flanking wall plane and the vertical corner cylinder), or `None` if zero or more
/// than one such edge exists.
fn find_single_seam_edge(
    target: &Brep,
    v: VertexId,
    face_a: FaceId,
    face_b: FaceId,
) -> Result<Option<EdgeId>> {
    let mut found = None;
    for e in vertex::edges(target, v, None)? {
        let Some(prim) = eu1::primary_edgeuse(target, e)? else {
            continue;
        };
        let Some(rad) = eu1::radial(target, prim)? else {
            continue;
        };
        if let (Some(fa), Some(fb)) = (eu1::face(target, prim)?, eu1::face(target, rad)?) {
            if (fa == face_a && fb == face_b) || (fa == face_b && fb == face_a) {
                if found.is_some() {
                    return Ok(None);
                }
                found = Some(e);
            }
        }
    }
    Ok(found)
}

/// Whether `edge_id` is a straight line segment on its own parameter interval (works both
/// before and after `create_smooth_edge_sequence` replaces the curve with a joined chain),
/// returning its chord length when straight.
fn straight_edge_length(
    k: &Kernel,
    target: &Brep,
    edge_id: EdgeId,
    tol: f64,
) -> Result<Option<f64>> {
    let Some(curve) = edge::curve(target, edge_id)? else {
        return Ok(None);
    };
    let ivl = edge::interval(target, edge_id)?;
    let p0 = curve.evaluate_point(k, ivl.min())?;
    let p1 = curve.evaluate_point(k, ivl.max())?;
    let chord = p1 - p0;
    let len = chord.length();
    if len <= tol {
        return Ok(None);
    }
    let dir = chord * (1.0 / len);
    for frac in [0.125, 0.25, 0.5, 0.75, 0.875] {
        let p = curve.evaluate_point(k, ivl.evaluate(frac))?;
        let rel = p - p0;
        let perp = rel - dir * rel.dot(dir);
        if perp.length() > tol {
            return Ok(None);
        }
    }
    Ok(Some(len))
}

/// Whether `point` classifies inside `face`'s trimmed domain (`strictly_inside` requires
/// `PointClassType::Face`, excluding boundary edges/vertices; otherwise any non-`Unknown` hit
/// accepts contacts lying on a trim edge such as `U_i` on the vertical tangent seam).
fn contact_in_face(
    k: &Kernel,
    target: &mut Brep,
    face: FaceId,
    point: Point3,
    strictly_inside: bool,
) -> Result<bool> {
    let zone = face2::tolerance(target, face)?;
    let mut class = PointClassification::new(zone);
    point_3d_classify(
        k,
        target,
        face,
        point,
        zone,
        true,
        &mut class,
        Point3dClassifyOptions::default(),
    )?;
    Ok(if strictly_inside {
        class.point_class() == PointClassType::Face
    } else {
        class.point_class() != PointClassType::Unknown
    })
}

/// Unit tangent direction of `edge_id` leaving vertex `v` into the interior of the edge.
fn edge_tangent_leaving(
    k: &Kernel,
    target: &Brep,
    edge_id: EdgeId,
    v: VertexId,
) -> Result<Option<Vec3>> {
    let Some(curve) = edge::curve(target, edge_id)? else {
        return Ok(None);
    };
    let ivl = edge::interval(target, edge_id)?;
    let (start_v, end_v) = edge::start_end_vertices(target, edge_id)?;
    let (param, sign) = if start_v == Some(v) {
        (ivl.min(), 1.0)
    } else if end_v == Some(v) {
        (ivl.max(), -1.0)
    } else {
        return Ok(None);
    };
    let pv = curve.evaluate(k, param, 1, true, true)?;
    let Some(&deriv) = pv.get(1) else {
        return Ok(None);
    };
    if deriv.length() <= EFF_ZERO {
        return Ok(None);
    }
    Ok(Some((deriv * sign).unitize()?))
}

/// Strict dihedral convexity of a manifold edge bounding solid material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeConvexity {
    /// Material wedge spans more than a half turn (e.g. pocket floor).
    Concave,
    /// Material wedge spans less than a half turn (e.g. box top perimeter).
    Convex,
}

/// Read-only convexity classification on `edge_id` at its midpoint: returns `Some(Concave)`
/// or `Some(Convex)` for a manifold edge bounding solid material with a non-tangent dihedral
/// angle, or `None` for a sheet/wire/tangent edge, without modifying `target`.
fn edge_convexity_readonly(
    k: &Kernel,
    target: &Brep,
    edge_id: EdgeId,
) -> Result<Option<EdgeConvexity>> {
    let mut mat_eu = None;
    for u in edge::edgeuses(target, edge_id, None, None)? {
        if !eu1::is_loop_edgeuse(target, u)? {
            continue;
        }
        let Some(shell) = eu1::shell(target, u)? else {
            continue;
        };
        let Some(region) = crate::topology::shell::shell_region(target, shell)? else {
            continue;
        };
        if target.region(region)?.is_void() != 0 {
            continue;
        }
        mat_eu = Some(u);
        break;
    }
    let Some(eu) = mat_eu else {
        return Ok(None);
    };
    let Some(rad) = eu1::radial(target, eu)? else {
        return Ok(None);
    };
    let Some(curve) = edge::curve(target, edge_id)? else {
        return Ok(None);
    };
    let ivl = edge::interval(target, edge_id)?;
    let pv = curve.evaluate(k, ivl.evaluate(0.5), 1, true, true)?;
    let (Some(&pt), Some(&raw_tan)) = (pv.first(), pv.get(1)) else {
        return Ok(None);
    };
    if raw_tan.length() <= EFF_ZERO {
        return Ok(None);
    }

    let eval_side = |u: crate::topology::EdgeuseId| -> Result<Option<(Vec3, Vec3)>> {
        let Some(f) = eu1::face(target, u)? else {
            return Ok(None);
        };
        let Some(fu) = eu1::faceuse(target, u)? else {
            return Ok(None);
        };
        let Some(surf) = face2::surface(target, f)? else {
            return Ok(None);
        };
        let Some(uv) = drop_on_surface(k, surf, pt)? else {
            return Ok(None);
        };
        let mut normal = surf.evaluate_normal(k, uv, Side::Left, Side::Left)?;
        if target.faceuse(fu)?.orientation == OrientType::Opposite {
            normal = -normal;
        }
        let tan = if eu1::orientation(target, u)? == OrientType::Opposite {
            -raw_tan
        } else {
            raw_tan
        };
        let binormal = normal.cross(tan);
        if normal.length() <= EFF_ZERO || binormal.length() <= EFF_ZERO {
            return Ok(None);
        }
        Ok(Some((normal.unitize()?, binormal.unitize()?)))
    };

    let (Some((n1, b1)), Some((n2, b2))) = (eval_side(eu)?, eval_side(rad)?) else {
        return Ok(None);
    };
    let first_dot = n2.dot(b1);
    let second_dot = n1.dot(b2);
    if !first_dot.is_finite() || !second_dot.is_finite() {
        return Ok(None);
    }
    if first_dot < -EFF_ZERO && second_dot < -EFF_ZERO {
        Ok(Some(EdgeConvexity::Concave))
    } else if first_dot > EFF_ZERO && second_dot > EFF_ZERO {
        Ok(Some(EdgeConvexity::Convex))
    } else {
        Ok(None)
    }
}

/// Detects whether `bridge_solver_id` qualifies as a tight-corner bridge (concave-over-concave
/// or convex-over-convex) flanked at both ends by same-size, same-convexity, same-kind planar-wall
/// blends on the shared base plane (constant circular rounds, or equal chamfers, #12127: all
/// three of one kind), derives its exact corner geometry directly from the four actual faces,
/// and proves single-corner geometric room (`P` strictly inside `base_face`, `setback` inside
/// both flanking edges, `U_i` inside both vertical seam edges and wall faces, and the top arc
/// midpoint inside `cyl_face`). A chamfer is also declined while its `setback` is within the fit
/// margin (a thousand of the arc edge's tolerances): `setback > 0` is an open bound, honoured
/// less the fit margin as every open bound of the blend is.
///
/// `incident` returns all live solvers incident to a target vertex as `(id, rolls_a_ball,
/// solver_ref)`; the caller passes `bridge_solver` only when it rolls a ball too (equal
/// offsets to `EFF_ZERO`, `ball_regular::rolls_a_ball`). Any vertex with other than one
/// non-bridge solver, or with one that does not roll a ball, is cleanly declined (`Ok(None)`).
///
/// # Errors
///
/// Cancellation, unported operations, or topology query failures.
pub fn detect_bridge_for_solver<'s>(
    k: &Kernel,
    target: &mut Brep,
    bridge_solver_id: FilletSolverId,
    bridge_solver: &FilletSolver,
    incident: &dyn Fn(VertexId) -> Vec<(FilletSolverId, bool, &'s FilletSolver)>,
) -> Result<Option<TightCornerBridge>> {
    let Some((big_r, [d0, d1], chord)) = constant_equal_offset(bridge_solver)? else {
        return Ok(None);
    };
    let tol = bridge_solver
        .approx_tol_3d
        .max(target.tolerance())
        .max(1e-6);
    let (Some(eu0), Some(eu1)) = (bridge_solver.edgeuse(0)?, bridge_solver.edgeuse(1)?) else {
        return Ok(None);
    };
    let Some(e_m) = eu1::edge(target, eu0)? else {
        return Ok(None);
    };
    let (Some(v_start), Some(v_end)) = edge::start_end_vertices(target, e_m)? else {
        return Ok(None);
    };
    if v_start == v_end {
        return Ok(None);
    }
    let (Some(f0), Some(f1)) = (eu1::face(target, eu0)?, eu1::face(target, eu1)?) else {
        return Ok(None);
    };
    if f0 == f1 {
        return Ok(None);
    }
    let Some(curve_m) = edge::curve(target, e_m)? else {
        return Ok(None);
    };
    let ivl_m = edge::interval(target, e_m)?;
    let mid_pt = curve_m.evaluate_point(k, ivl_m.evaluate(0.5))?;
    let (Some(srf0), Some(srf1)) = (bridge_solver.surface(0)?, bridge_solver.surface(1)?) else {
        return Ok(None);
    };
    let (Some(q0), Some(q1)) = (
        classify_base_quadric(k, srf0.surface.base_surface(), mid_pt, tol)?,
        classify_base_quadric(k, srf1.surface.base_surface(), mid_pt, tol)?,
    ) else {
        return Ok(None);
    };

    let (base_is_rail0, q_base, d_base, f_base, q_cyl, d_cyl, f_cyl) = match (q0.kind, q1.kind) {
        (QuadricKind::Plane, QuadricKind::Cylinder) => (true, q0, d0, f0, q1, d1, f1),
        (QuadricKind::Cylinder, QuadricKind::Plane) => (false, q1, d1, f1, q0, d0, f0),
        _ => return Ok(None),
    };

    // Strictly tighter than R: equal-radius r == R stays on #2403 ClosedPointBall.
    let r = q_cyl.radius;
    if !(r > EFF_ZERO && r < big_r - tol) {
        return Ok(None);
    }
    let Some(convexity) = edge_convexity_readonly(k, target, e_m)? else {
        return Ok(None);
    };

    // Ball-side normals align with each solver surface's offset sign (into air on concave
    // pocket floors; into material on convex outer top/bottom faces).
    let base_normal_hint = (q_base.dir * d_base.signum()).unitize()?;
    let cyl_axis = q_cyl.dir.unitize()?;
    if cyl_axis.dot(base_normal_hint).abs() < 1.0 - ORTHO_TOL {
        return Ok(None);
    }
    let axis_origin_hint =
        q_cyl.point - base_normal_hint * (q_cyl.point - q_base.point).dot(base_normal_hint);

    // Ball must sit on the inside of the r-cylinder (excludes mixed-convexity boss/rim tori,
    // whose ball rolls outside on radius r + R).
    let n_cyl_ball = (q_cyl.normal(mid_pt) * d_cyl.signum()).unitize()?;
    let radial_in = (axis_origin_hint - mid_pt)
        - base_normal_hint * (axis_origin_hint - mid_pt).dot(base_normal_hint);
    if (radial_in.length() - r).abs() > 10.0 * tol || radial_in.dot(n_cyl_ball) <= 0.0 {
        return Ok(None);
    }

    // Inspect both flanking corners at v_start (side 0) and v_end (side 1).
    let mut flank_solvers_opt: [Option<FilletSolverId>; 2] = [None, None];
    let mut wall_faces_opt: [Option<FaceId>; 2] = [None, None];
    let mut wall_normals_arr = [Vec3::ZERO; 2];
    let mut flank_base_flags = [false; 2];
    let mut flank_edges_opt: [Option<EdgeId>; 2] = [None, None];
    let mut flank_lengths = [0.0_f64; 2];
    let mut seam_edges_opt: [Option<EdgeId>; 2] = [None, None];
    let mut seam_lengths = [0.0_f64; 2];

    for (side, v_i) in [v_start, v_end].into_iter().enumerate() {
        let mut others = incident(v_i)
            .into_iter()
            .filter(|(sid, _, _)| *sid != bridge_solver_id);
        let Some((flank_id, is_const_circ, flank_solver)) = others.next() else {
            return Ok(None);
        };
        if others.next().is_some() || !is_const_circ {
            return Ok(None);
        }
        let Some((flank_r, [fd0, fd1], flank_chord)) = constant_equal_offset(flank_solver)? else {
            return Ok(None);
        };
        // a round's corner between rounds, a chamfer's between chamfers
        if (flank_r - big_r).abs() > tol || flank_chord != chord {
            return Ok(None);
        }
        let (Some(feu0), Some(feu1)) = (flank_solver.edgeuse(0)?, flank_solver.edgeuse(1)?) else {
            return Ok(None);
        };
        let Some(e_i) = eu1::edge(target, feu0)? else {
            return Ok(None);
        };
        if e_i == e_m || edge_convexity_readonly(k, target, e_i)? != Some(convexity) {
            return Ok(None);
        }
        let Some(flank_len) = straight_edge_length(k, target, e_i, 10.0 * tol)? else {
            return Ok(None);
        };
        let (Some(ff0), Some(ff1)) = (eu1::face(target, feu0)?, eu1::face(target, feu1)?) else {
            return Ok(None);
        };
        let (flank_base_is_rail0, f_wall, wall_rail, d_wall) = if ff0 == f_base {
            (true, ff1, 1_usize, fd1)
        } else if ff1 == f_base {
            (false, ff0, 0_usize, fd0)
        } else {
            return Ok(None);
        };
        if f_wall == f_base || f_wall == f_cyl {
            return Ok(None);
        }
        let Some(seam_e) = find_single_seam_edge(target, v_i, f_wall, f_cyl)? else {
            return Ok(None);
        };
        let Some(seam_len) = straight_edge_length(k, target, seam_e, 10.0 * tol)? else {
            return Ok(None);
        };
        let Some(wall_srf) = flank_solver.surface(wall_rail)? else {
            return Ok(None);
        };
        let v_pt = vertex::point(target, v_i)?;
        let Some(q_wall) = classify_base_quadric(k, wall_srf.surface.base_surface(), v_pt, tol)?
        else {
            return Ok(None);
        };
        if q_wall.kind != QuadricKind::Plane {
            return Ok(None);
        }
        let n_wall = (q_wall.dir * d_wall.signum()).unitize()?;
        if n_wall.dot(base_normal_hint).abs() > ORTHO_TOL {
            return Ok(None);
        }
        // Wall plane must meet the cylinder tangentially at v_i.
        let expected_v = axis_origin_hint - n_wall * r;
        if expected_v.distance(v_pt) > 10.0 * tol {
            return Ok(None);
        }
        if let Some(slot) = flank_solvers_opt.get_mut(side) {
            *slot = Some(flank_id);
        }
        if let Some(slot) = wall_faces_opt.get_mut(side) {
            *slot = Some(f_wall);
        }
        if let Some(slot) = wall_normals_arr.get_mut(side) {
            *slot = n_wall;
        }
        if let Some(slot) = flank_base_flags.get_mut(side) {
            *slot = flank_base_is_rail0;
        }
        if let Some(slot) = flank_edges_opt.get_mut(side) {
            *slot = Some(e_i);
        }
        if let Some(slot) = flank_lengths.get_mut(side) {
            *slot = flank_len;
        }
        if let Some(slot) = seam_edges_opt.get_mut(side) {
            *slot = Some(seam_e);
        }
        if let Some(slot) = seam_lengths.get_mut(side) {
            *slot = seam_len;
        }
    }

    let (
        [Some(fs0), Some(fs1)],
        [Some(wf0), Some(wf1)],
        [Some(fe0), Some(fe1)],
        [Some(se0), Some(se1)],
    ) = (
        flank_solvers_opt,
        wall_faces_opt,
        flank_edges_opt,
        seam_edges_opt,
    )
    else {
        return Ok(None);
    };

    // Derive the exact corner geometry directly from the four actual target face surfaces.
    let (Some(base_surf), Some(cyl_surf), Some(w0_surf), Some(w1_surf)) = (
        face2::surface(target, f_base)?,
        face2::surface(target, f_cyl)?,
        face2::surface(target, wf0)?,
        face2::surface(target, wf1)?,
    ) else {
        return Ok(None);
    };
    let (spec, _v_sharp, p_apex) = match TightCornerSpec::derive_from_supports(
        k,
        base_surf,
        cyl_surf,
        [w0_surf, w1_surf],
        big_r,
        base_normal_hint,
        wall_normals_arr,
        tol,
    ) {
        Ok(derived) => derived,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };

    // Arc must lie on the minor corner side (V_0 side of O_r, never a reflex > 180 deg arc).
    let bisector = spec.bisector()?;
    if (mid_pt - spec.axis_origin).dot(bisector) >= 0.0 {
        return Ok(None);
    }

    // Room proof 1: both flanking straight edges leave v_start / v_end outward along walls
    // W1, W2 and have strictly more length than the base apex overhang `(R - r) tan(theta_0 / 2)`.
    let setback = spec.base_setback_from_tangent()?;
    if !(setback.is_finite() && setback > EFF_ZERO) {
        return Ok(None);
    }
    // (#12127) a chamfer's flanks end on the seam to `P`, which stands `setback` past their
    // end sections on the base. `setback > 0` is an open bound (at 0 the corner is the arc's
    // own cone), so it is honoured less the fit margin (a thousand of the arc's edge
    // tolerances, §3.5 of the generic blend, as every open bound of the blend): within it the
    // chamfer is the arc's own, refused naming `r`, the largest size up to the one asked
    // that builds
    if chord && setback <= 1000.0 * edge::tolerance(target, e_m)? {
        return Ok(None);
    }
    let [t0, t1] = spec.flanking_wall_tangents()?;
    for (((e_i, len_i), v_i), t_i) in [(fe0, flank_lengths[0]), (fe1, flank_lengths[1])]
        .into_iter()
        .zip([v_start, v_end])
        .zip([t0, t1])
    {
        if setback >= len_i - tol {
            return Ok(None);
        }
        let Some(dir) = edge_tangent_leaving(k, target, e_i, v_i)? else {
            return Ok(None);
        };
        if dir.dot(t_i) < 1.0 - 1.0e-3 {
            return Ok(None);
        }
    }

    // Room proof 2: both vertical wall-cylinder seam edges leave v_start / v_end along
    // `+base_normal` and have strictly more length than `R`, keeping `U_0` and `U_1` inside
    // the walls and corner cylinder.
    let [u0, u1] = spec.wall_rail_ends();
    for ((((se_i, s_len), v_i), f_wall), u_i) in [(se0, seam_lengths[0]), (se1, seam_lengths[1])]
        .into_iter()
        .zip([v_start, v_end])
        .zip([wf0, wf1])
        .zip([u0, u1])
    {
        if big_r >= s_len - tol {
            return Ok(None);
        }
        let Some(dir) = edge_tangent_leaving(k, target, se_i, v_i)? else {
            return Ok(None);
        };
        if dir.dot(spec.base_normal) < 1.0 - 1.0e-3 {
            return Ok(None);
        }
        if !contact_in_face(k, target, f_wall, u_i, false)? {
            return Ok(None);
        }
    }

    // Room proof 3: the floor apex `P` lies strictly inside the trimmed base face `f_base`,
    // and the top arc midpoint lies inside the trimmed corner cylinder `f_cyl`.
    if !contact_in_face(k, target, f_base, p_apex, true)? {
        return Ok(None);
    }
    let top_arc_mid =
        spec.axis_origin - bisector * spec.corner_radius + spec.base_normal * spec.round_radius;
    if !contact_in_face(k, target, f_cyl, top_arc_mid, false)? {
        return Ok(None);
    }

    Ok(Some(TightCornerBridge {
        spec,
        bridge_solver: bridge_solver_id,
        flank_solvers: [fs0, fs1],
        vertices: [v_start, v_end],
        flank_edges: [fe0, fe1],
        flank_edge_lengths: flank_lengths,
        base_face: f_base,
        cyl_face: f_cyl,
        wall_faces: [wf0, wf1],
        base_is_rail0,
        flank_base_is_rail0: flank_base_flags,
        tol,
        chord,
    }))
}

/// Session-level corner classification pass (called at the end of `create_corners`):
/// identifies every tight-corner bridge whose two endpoint vertices already classified as
/// [`BlendCornerEvent::Join`], proves single-corner and cross-bridge room (ensuring combined
/// setbacks on any shared flanking edge stay strictly below that edge's length), and upgrades
/// both endpoint corners to [`BlendCornerEvent::TightCornerJoin`].
///
/// # Errors
///
/// Cancellation, unported operations, or topology query failures.
pub fn classify_tight_corners<'s>(
    k: &Kernel,
    target: &mut Brep,
    live_solvers: &[(FilletSolverId, bool, &'s FilletSolver)],
    corners: &mut [FilletCorner],
) -> Result<()> {
    // Map each target vertex that currently holds an ordinary Join corner to its corner index.
    let mut join_corner_at: BTreeMap<VertexId, usize> = BTreeMap::new();
    for (idx, corner) in corners.iter().enumerate() {
        if corner
            .blend
            .is_some_and(|b| b.event == BlendCornerEvent::Join)
        {
            if let Some(v) = corner.filleted_vertex() {
                join_corner_at.insert(v, idx);
            }
        }
    }
    if join_corner_at.is_empty() {
        return Ok(());
    }

    // Build vertex -> live solvers adjacency for constant-circular incidence checks.
    let mut vertex_solvers: BTreeMap<VertexId, Vec<(FilletSolverId, bool, &'s FilletSolver)>> =
        BTreeMap::new();
    let mut candidates = Vec::new();
    for &(sid, is_const_circ, solver) in live_solvers {
        let Some(eu0) = solver.edgeuse(0)? else {
            continue;
        };
        let Some(edge_id) = eu1::edge(target, eu0)? else {
            continue;
        };
        let (sv, ev) = edge::start_end_vertices(target, edge_id)?;
        for v in [sv, ev].into_iter().flatten() {
            let entry = vertex_solvers.entry(v).or_default();
            if !entry.iter().any(|(existing, _, _)| *existing == sid) {
                entry.push((sid, is_const_circ, solver));
            }
        }
        if is_const_circ {
            if let (Some(v0), Some(v1)) = (sv, ev) {
                if join_corner_at.contains_key(&v0) && join_corner_at.contains_key(&v1) {
                    candidates.push((sid, solver));
                }
            }
        }
    }
    if candidates.is_empty() {
        return Ok(());
    }

    let incident = |v: VertexId| -> Vec<(FilletSolverId, bool, &'s FilletSolver)> {
        vertex_solvers.get(&v).cloned().unwrap_or_default()
    };

    let mut found: Vec<TightCornerBridge> = Vec::new();
    for (sid, solver) in candidates {
        if let Some(bridge) = detect_bridge_for_solver(k, target, sid, solver, &incident)? {
            found.push(bridge);
        }
    }
    if found.is_empty() {
        return Ok(());
    }

    // Cross-bridge room proof: when two tight corners share a flanking straight edge, the sum
    // of their base-apex setbacks must stay strictly below that edge's length.
    let mut edge_demand: BTreeMap<EdgeId, (f64, f64, f64)> = BTreeMap::new();
    for bridge in &found {
        let setback = bridge.spec.base_setback_from_tangent()?;
        for (&fe, &len) in bridge.flank_edges.iter().zip(&bridge.flank_edge_lengths) {
            let entry = edge_demand.entry(fe).or_insert((0.0, len, bridge.tol));
            entry.0 += setback;
            entry.1 = entry.1.min(len);
            entry.2 = entry.2.max(bridge.tol);
        }
    }
    let overcrowded: BTreeSet<EdgeId> = edge_demand
        .into_iter()
        .filter_map(|(fe, (sum, len, tol))| (sum >= len - tol).then_some(fe))
        .collect();

    for bridge in found {
        if bridge.flank_edges.iter().any(|fe| overcrowded.contains(fe)) {
            continue;
        }
        let [v0, v1] = bridge.vertices;
        let (Some(&c0), Some(&c1)) = (join_corner_at.get(&v0), join_corner_at.get(&v1)) else {
            continue;
        };
        if c0 == c1 {
            continue;
        }
        let shared = Arc::new(bridge);
        for (side, corner_idx) in [(0_usize, c0), (1_usize, c1)] {
            if let Some(corner) = corners.get_mut(corner_idx) {
                corner.blend = Some(BlendCorner {
                    event: BlendCornerEvent::TightCornerJoin,
                    turn: BlendTurn::Mitre,
                    end: BlendEnd::OnEndFace,
                });
                corner.tight_corner = Some(TightCornerJoin {
                    bridge: Arc::clone(&shared),
                    side,
                });
            }
        }
    }
    Ok(())
}

/// Computes the exact parameter of `point` along `edge_id`'s curve (analytically along the
/// infinite line when linear, else via `drop_point`).
fn side_edge_param(k: &Kernel, target: &Brep, edge_id: EdgeId, point: Point3) -> Result<f64> {
    let curve = edge::curve(target, edge_id)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "side edge without curve"))?;
    let ivl = edge::interval(target, edge_id)?;
    let p_a = curve.evaluate_point(k, ivl.min())?;
    let p_b = curve.evaluate_point(k, ivl.max())?;
    let ab = p_b - p_a;
    let len2 = ab.dot(ab);
    if len2 > EFF_ZERO && curve.is_line(k, 10, 1e-6)?.is_some() {
        let frac = (point - p_a).dot(ab) / len2;
        return Ok(ivl.min() + (ivl.max() - ivl.min()) * frac);
    }
    let dropped = curve.drop_point(
        k,
        &ivl,
        point,
        None,
        BIG_DOUBLE,
        None,
        SolverOperation::Minimize,
    )?;
    if dropped.success {
        Ok(dropped.parameter)
    } else {
        Ok(ivl.min())
    }
}

/// Stage 8 hook: places the Join corner's wall vertex at `U_i = V_i + R n_F`, its floor vertex
/// at the exact floor apex `P`, and stores the orthogonal `V_i` section `TsectPnt` on the
/// flanking `R`-cylinder's vertex uses (so the cylinder surface spans all the way to `V_i`
/// while its floor rail trims at `P`).
///
/// Returns `Ok(true)` if the Join corner matched and was populated, `Ok(false)` to let the
/// standard vertex calculator run.
///
/// # Errors
///
/// Topology/geometry lookup errors or surface projection failures.
pub fn set_bridge_join_vertices(
    k: &Kernel,
    target: &Brep,
    pseudo: &mut FilletBrep,
    corner: &FilletCorner,
    bridge: &TightCornerBridge,
    side: usize,
    bridge_solver: &FilletSolver,
    flank_solver: &FilletSolver,
) -> Result<bool> {
    let mut v_wall = None;
    let mut side_eu = None;
    let mut v_floor = None;
    for &fv in &corner.vertices {
        let rec = pseudo.fillet_vertex(fv)?;
        match (
            rec.fillet_vertex_type(),
            rec.point_classification().object(),
        ) {
            (FilletVertexType::RailXEdgeuse, Some(EntityRef::Edgeuse(eu))) => {
                v_wall = Some(fv);
                side_eu = Some(eu);
            }
            (FilletVertexType::Mate, Some(EntityRef::Face(face))) if face == bridge.base_face => {
                v_floor = Some(fv);
            }
            _ => {}
        }
    }
    let (Some(v_wall), Some(side_eu), Some(v_floor)) = (v_wall, side_eu, v_floor) else {
        return Ok(false);
    };

    let [u0, u1] = bridge.spec.wall_rail_ends();
    let [q0, q1] = bridge.spec.flanking_base_contacts();
    let [flank_floor0, flank_floor1] = bridge.flank_base_is_rail0;
    let (u_pt, q_floor, flank_base_is_rail0) = match side {
        0 => (u0, q0, flank_floor0),
        1 => (u1, q1, flank_floor1),
        _ => return Ok(false),
    };
    let p_apex = bridge.spec.base_apex()?;

    // 1. Wall vertex U_i on vertical tangent side edge.
    let side_edge = eu1::edge(target, side_eu)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "side edgeuse without edge"))?;
    let t_u = side_edge_param(k, target, side_edge, u_pt)?;
    pseudo.set_vertex_point(v_wall, u_pt)?;
    {
        let fv_mut = pseudo.fillet_vertex_mut(v_wall)?;
        fv_mut.set_original_t_param(t_u);
        fv_mut.set_status(FilStatus::Processed);
    }

    // 2. Floor vertex at exact floor apex P.
    let floor_surface = face2::surface(target, bridge.base_face)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "floor face without surface"))?;
    let uv_floor_p = drop_on_surface(k, floor_surface, p_apex)?.ok_or_else(|| {
        SolidError::invalid_input(OP_BRIDGE, "floor apex did not project onto floor surface")
    })?;
    pseudo.set_vertex_point(v_floor, p_apex)?;
    {
        let fv_mut = pseudo.fillet_vertex_mut(v_floor)?;
        fv_mut.set_original_uv(uv_floor_p);
        fv_mut.set_status(FilStatus::Processed);
    }

    // 3. Orthogonal V_i section TsectPnt on flank_solver's vertex uses (so its cylinder spans
    //    fully to V_i / U_i while its floor rail trims at P).
    let flank_geom = flank_solver.first_fillet_geom()?;
    let flank_floor_rail = usize::from(!flank_base_is_rail0);
    let flank_wall_rail = 1 - flank_floor_rail;
    let flank_wall_base = flank_solver
        .surface(flank_wall_rail)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "flank solver missing wall surface"))?
        .surface
        .base_surface();
    let flank_floor_base = flank_solver
        .surface(flank_floor_rail)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "flank solver missing floor surface"))?
        .surface
        .base_surface();
    let uv_wall_u = drop_on_surface(k, flank_wall_base, u_pt)?.ok_or_else(|| {
        SolidError::invalid_input(OP_BRIDGE, "wall rail end did not project onto wall surface")
    })?;
    let uv_floor_q = drop_on_surface(k, flank_floor_base, q_floor)?.ok_or_else(|| {
        SolidError::invalid_input(
            OP_BRIDGE,
            "flanking floor contact did not project onto floor surface",
        )
    })?;
    let mut flank_tsect = TsectPnt::new();
    let (f_first, f_second) = if flank_base_is_rail0 {
        (uv_floor_q, uv_wall_u)
    } else {
        (uv_wall_u, uv_floor_q)
    };
    *flank_tsect.uv_pos_mut(SrfIndex::First) = f_first;
    *flank_tsect.uv_pos_mut(SrfIndex::Second) = f_second;
    for v in [v_wall, v_floor] {
        if let Some(vu) = pseudo.vu_at_rail_end(v, Some(flank_geom), None, None)? {
            pseudo.fillet_vertexuse_mut(vu)?.set_tsect_pnt(&flank_tsect);
        }
    }

    // 4. Clean TsectPnt on bridge_solver's vertex uses as well.
    let bridge_geom = bridge_solver.first_fillet_geom()?;
    let bridge_cyl_rail = usize::from(bridge.base_is_rail0);
    let bridge_cyl_base = bridge_solver
        .surface(bridge_cyl_rail)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "bridge solver missing cyl surface"))?
        .surface
        .base_surface();
    if let Some(uv_cyl_u) = drop_on_surface(k, bridge_cyl_base, u_pt)? {
        let mut bridge_tsect = TsectPnt::new();
        let (b_first, b_second) = if bridge.base_is_rail0 {
            (uv_floor_p, uv_cyl_u)
        } else {
            (uv_cyl_u, uv_floor_p)
        };
        *bridge_tsect.uv_pos_mut(SrfIndex::First) = b_first;
        *bridge_tsect.uv_pos_mut(SrfIndex::Second) = b_second;
        for v in [v_wall, v_floor] {
            if let Some(vu) = pseudo.vu_at_rail_end(v, Some(bridge_geom), None, None)? {
                pseudo
                    .fillet_vertexuse_mut(vu)?
                    .set_tsect_pnt(&bridge_tsect);
            }
        }
    }

    Ok(true)
}

/// Determines whether `bridge_solver`'s cylinder rail in `pseudo` runs from `vertices[1]` to
/// `vertices[0]` (so `u = 0` on the tight-corner patch aligns with the rail's start vertex).
fn bridge_u_reversed(
    pseudo: &FilletBrep,
    bridge: &TightCornerBridge,
    bridge_solver: &FilletSolver,
) -> Result<bool> {
    let bridge_geom = bridge_solver.first_fillet_geom()?;
    let cyl_rail = usize::from(bridge.base_is_rail0);
    let rail_edge = pseudo
        .geom(bridge_geom)?
        .rail(cyl_rail)
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "bridge geometry missing cyl rail"))?;
    let prim = eu1::primary_edgeuse(pseudo.brep(), rail_edge)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "bridge rail missing primary eu"))?;
    let vu0 =
        pseudo.brep().edgeuse(prim)?.vertexuse.ok_or_else(|| {
            SolidError::invalid_input(OP_BRIDGE, "bridge rail eu missing vertexuse")
        })?;
    let v0 = crate::topology::vertexuse::vertex(pseudo.brep(), vu0)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "bridge rail vu missing vertex"))?;
    let p0 = pseudo.vertex_point(v0)?;
    let [u0, u1] = bridge.spec.wall_rail_ends();
    Ok(p0.distance(u1) < p0.distance(u0))
}

/// Corner-kind Stage 8 dispatch for [`BlendCornerEvent::TightCornerJoin`]: places the corner's
/// wall vertex at `U_i = V_i + R n_F`, its base vertex at the exact sharp-corner apex `P`, and
/// stores the orthogonal `V_i` section `TsectPnt` on the flanking `R`-cylinder's vertex uses.
///
/// # Errors
///
/// Missing corner state, missing live solvers, or topology/geometry lookup failures.
pub fn place_tight_corner_vertices(
    k: &Kernel,
    target: &Brep,
    pseudo: &mut FilletBrep,
    corner: &FilletCorner,
    solvers: &impl BallSolvers,
) -> Result<()> {
    let tc = corner.tight_corner.as_ref().ok_or_else(|| {
        SolidError::invalid_input(OP_BRIDGE, "tight-corner join missing bridge state")
    })?;
    let bridge = &tc.bridge;
    let side = tc.side;
    let [flank0, flank1] = bridge.flank_solvers;
    let flank_id = if side == 0 { flank0 } else { flank1 };
    let bridge_solver = solvers.solver(bridge.bridge_solver)?;
    let flank_solver = solvers.solver(flank_id)?;
    if !set_bridge_join_vertices(
        k,
        target,
        pseudo,
        corner,
        bridge,
        side,
        bridge_solver,
        flank_solver,
    )? {
        return Err(SolidError::invalid_input(
            OP_BRIDGE,
            "tight-corner join topology did not match expected wall and base vertices",
        ));
    }
    Ok(())
}

/// Stage 10 hook: builds the corner's [`FilletGeomParts`] directly from the four actual target
/// support faces (`base`, `cylinder`, `walls`) and stores them into `bridge_solver`'s first
/// fillet geometry. A round's corner is the exact `3 x 3` rational biquadratic, carrying
/// [`crate::surface::procedural_blend::corner::CornerDefinition::TightCorner`] (bound `0`); a
/// chamfer's (`bridge.chord`, #12127) is the exact rational degree-`(2, 1)` cone of
/// [`TightCornerSpec::build_chord_geom_parts`], which carries no procedural definition.
///
/// # Errors
///
/// Those of geometry lookup, support derivation, patch construction, and [`store_parts`].
pub fn build_bridge_solver_geom(
    k: &Kernel,
    target: &Brep,
    pseudo: &mut FilletBrep,
    bridge: &TightCornerBridge,
    bridge_solver: &FilletSolver,
) -> Result<()> {
    let u_reversed = bridge_u_reversed(pseudo, bridge, bridge_solver)?;
    let oriented = bridge.oriented_spec(u_reversed);
    let [wf0, wf1] = bridge.oriented_wall_faces(u_reversed);
    let base_surf = face2::surface(target, bridge.base_face)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "base face without surface"))?;
    let cyl_surf = face2::surface(target, bridge.cyl_face)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "cylinder face without surface"))?;
    let w0_surf = face2::surface(target, wf0)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "wall 0 face without surface"))?;
    let w1_surf = face2::surface(target, wf1)?
        .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "wall 1 face without surface"))?;

    let parts = if bridge.chord {
        oriented.build_chord_geom_parts(
            k,
            base_surf,
            cyl_surf,
            [w0_surf, w1_surf],
            bridge.base_is_rail0,
            bridge.tol,
        )?
    } else {
        oriented.build_fillet_geom_parts(
            k,
            base_surf,
            cyl_surf,
            [w0_surf, w1_surf],
            bridge.base_is_rail0,
            bridge.tol,
        )?
    };
    store_parts(bridge_solver, pseudo, None, parts)
}

/// Corner-kind Stage 15 dispatch for [`BlendCornerEvent::TightCornerJoin`]: sets the exact 3D
/// seam curve and exact 2D UV trim curves on the Join corner's `CrossSection` edge, and marks
/// it `Precomputed` ([`build_bridge_join_edge`]).
///
/// # Errors
///
/// Missing corner state, missing live solvers, or exact curve / UV lift failures.
pub fn tight_corner_edge_geom(
    k: &Kernel,
    pseudo: &mut FilletBrep,
    corner: &FilletCorner,
    solvers: &impl BallSolvers,
) -> Result<()> {
    let tc = corner.tight_corner.as_ref().ok_or_else(|| {
        SolidError::invalid_input(OP_BRIDGE, "tight-corner join missing bridge state")
    })?;
    let bridge = &tc.bridge;
    let side = tc.side;
    let [flank0, flank1] = bridge.flank_solvers;
    let flank_id = if side == 0 { flank0 } else { flank1 };
    let bridge_solver = solvers.solver(bridge.bridge_solver)?;
    let flank_solver = solvers.solver(flank_id)?;
    if !build_bridge_join_edge(k, pseudo, corner, bridge, side, bridge_solver, flank_solver)? {
        return Err(SolidError::invalid_input(
            OP_BRIDGE,
            "tight-corner join missing cross-section seam edge",
        ));
    }
    Ok(())
}

/// Stage 15 helper: sets the exact 3D seam curve and exact 2D UV trim curves on the Join
/// corner's `CrossSection` edge, and marks it `Precomputed`. For a round: the rational
/// quadratic elliptical seam, a linear iso-`u` trim on the tight-corner patch and a rational
/// cubic on the flanking `R`-cylinder. For a chamfer (`bridge.chord`, #12127): the straight
/// seam `U_i -> P`, a linear iso-`u` trim on the cone and a straight UV line on the flanking
/// chamfer's plane ([`TightCornerSpec::line_seam_uv_curve`]).
///
/// # Errors
///
/// Those of topology/surface lookup, exact curve construction, or UV lifting failure.
pub fn build_bridge_join_edge(
    k: &Kernel,
    pseudo: &mut FilletBrep,
    corner: &FilletCorner,
    bridge: &TightCornerBridge,
    side: usize,
    bridge_solver: &FilletSolver,
    flank_solver: &FilletSolver,
) -> Result<bool> {
    let u_reversed = bridge_u_reversed(pseudo, bridge, bridge_solver)?;
    let bridge_geom = bridge_solver.first_fillet_geom()?;
    let flank_geom = flank_solver.first_fillet_geom()?;

    let mut handled = false;
    for &section in &corner.edges {
        if pseudo.fillet_edge(section)?.fillet_edge_type() != FilletEdgeType::CrossSection
            || pseudo.brep().edge(section)?.curve.is_some()
        {
            continue;
        }
        let start = edge::vertex(pseudo.brep(), section)?
            .ok_or_else(|| SolidError::invalid_input(OP_BRIDGE, "join section missing start"))?;
        let from_wall_to_floor =
            pseudo.fillet_vertex(start)?.fillet_vertex_type() == FilletVertexType::RailXEdgeuse;

        let prim = eu1::primary_edgeuse(pseudo.brep(), section)?.ok_or_else(|| {
            SolidError::invalid_input(OP_BRIDGE, "join section missing primary edgeuse")
        })?;
        let mate = eu1::mate(pseudo.brep(), prim)?.ok_or_else(|| {
            SolidError::invalid_input(OP_BRIDGE, "join section missing mate edgeuse")
        })?;
        let g_prim = pseudo.fillet_edgeuse(prim)?.fillet_geom();
        let g_mate = pseudo.fillet_edgeuse(mate)?.fillet_geom();
        let (eu_bridge, eu_flank) = if g_prim == Some(bridge_geom) && g_mate == Some(flank_geom) {
            (prim, mate)
        } else if g_prim == Some(flank_geom) && g_mate == Some(bridge_geom) {
            (mate, prim)
        } else {
            continue;
        };

        let curve_3d = Curve::from(if bridge.chord {
            bridge.spec.chord_seam_curve(side, from_wall_to_floor)?
        } else {
            bridge.spec.seam_curve(side, from_wall_to_floor)?
        });
        let patch_side = if u_reversed { 1 - side } else { side };
        let oriented = bridge.oriented_spec(u_reversed);
        // the iso-u line of the patch: the chord patch is linear in v too, so it holds the
        // straight seam pointwise as the round's patch holds its conic
        let uv_bridge = Curve::from(oriented.patch_seam_uv_curve(
            patch_side,
            bridge.base_is_rail0,
            from_wall_to_floor,
        )?);
        let flank_surface = pseudo
            .geom(flank_geom)?
            .fillet_surface(None)?
            .ok_or_else(|| {
                SolidError::invalid_input(OP_BRIDGE, "flanking solver missing fillet surface")
            })?
            .clone();
        let uv_flank = if bridge.chord {
            TightCornerSpec::line_seam_uv_curve(k, &flank_surface, &curve_3d, bridge.tol)?
                .ok_or_else(|| {
                    SolidError::invalid_input(
                        OP_BRIDGE,
                        "failed to lift the straight seam's UV line onto the flanking chamfer",
                    )
                })?
        } else {
            TightCornerSpec::cylinder_seam_uv_curve(k, &flank_surface, &curve_3d, bridge.tol)?
                .ok_or_else(|| {
                    SolidError::invalid_input(
                        OP_BRIDGE,
                        "failed to lift exact rational cubic seam UV curve onto flanking cylinder",
                    )
                })?
        };

        set_edge_curve(pseudo.brep_mut(), section, Some(curve_3d))?;
        pseudo.set_edgeuse_uv_curve(eu_bridge, Some(uv_bridge), true, true)?;
        pseudo
            .geom_mut(bridge_geom)?
            .add_side_fillet_edgeuse(eu_bridge);
        pseudo.set_edgeuse_uv_curve(eu_flank, Some(Curve::from(uv_flank)), true, true)?;
        pseudo
            .geom_mut(flank_geom)?
            .add_side_fillet_edgeuse(eu_flank);
        pseudo
            .fillet_edge_mut(section)?
            .set_fillet_edge_type(FilletEdgeType::Precomputed);
        handled = true;
    }
    Ok(handled)
}

#[cfg(test)]
#[path = "tight_corner_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, T1.
