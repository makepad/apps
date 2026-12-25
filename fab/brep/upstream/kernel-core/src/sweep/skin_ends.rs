//! Not upstream: a skin that leaves an end section along a given direction, each point as far
//! as its own way to the next section asks.
//!
//! Upstream's skin with cross-boundary derivatives (`N_CreateSkinSrfBoundaryContinuity`) takes
//! a derivative strip per end and, for a direction alone (`NL_G1`), one length for the whole
//! section: the chordal length of the skin along the section's ends. Where two parts of a
//! section are near the next section and far from it, that one length is too long for the near
//! part: the skin runs past the next section there and turns back.
//!
//! [`skin_with_end_tangents`] gives every control point of the end section its own length.
//! With the sections made compatible, control point `j` of the end section `P[j]` and of its
//! neighbour `Q[j]` are the ends of one row of the skin across the sections, and the skin leaves
//! `P[j]` with the derivative
//!
//! ```text
//! D[j] = weight * |Q[j] - P[j]| / dt * direction
//! ```
//!
//! `dt` the step of the skinning parameter between the two sections. `|Q[j] - P[j]| / dt` is
//! the speed of the straight row from `P[j]` to `Q[j]`, so a weight of 1 along the row's own
//! direction is that straight row, and between two sections on parallel planes, one square
//! above the other, a row stays between the planes for every weight up to 3 at both ends (its
//! Bezier points then lie between them). In homogeneous coordinates the strip's rows are
//! `(w P, w)` and `(w (P + D), w)`, so the derivative of the weight across the end is zero and
//! the skin's derivative there is `sum R[j](v) D[j]`, `R` the section's rational basis: along
//! `direction` at every point of the section, never only at the control points.
//!
//! A control point of a circle's arc between the arc's ends lies off the circle, farther from
//! its partner than the points of the arc are, so by that rule the wall leaves faster between
//! the arcs' ends than at them: creased at the ends, and not round between two circles about
//! one axis. Where the end section and its neighbour are each arcs of one circle, the speed is
//! therefore measured between points of the curves (`end_speeds`), and the skin between such
//! circles is a surface of revolution. [`EndTangent::by_control_points`] keeps the first rule.
//!
//! Every end condition is a field: one homogeneous derivative across the end section per
//! control point of the compatible section (`skin_through_fields`, the one strip builder). The
//! fields go to the interpolation of each column of control points with its end derivatives
//! (the knot vector and the column solve `N_CreateSkinSrfBoundaryContinuity` takes for `NL_C1`
//! data, shared with it: `p5::skin_knots`, `p5::skin_column`), at the skinning parameters the
//! lengths were measured with. P5 itself takes derivative strips, not derivative curves, so the
//! fields go to those two steps directly rather than through a strip.
//!
//! A [`Leave`] measures an end against the skin with no condition there: its derivative across
//! the section, turned about the section's tangent and scaled ([`skin_leaving`]). Both ends are
//! conditioned, the skin is cubic across the sections on today's parameters, and at angle 0 and
//! strength 1 it is today's skin.
//!
//! A skin of planar sections takes its directions from the sections' planes ([`SkinEnd`],
//! [`end_tangents_of`]): square to the end section's plane, on the side the next section's
//! centre is on. A centre within the body's tolerance of that plane is in it, and the end has
//! no side to leave to: that is refused, never guessed.
//!
//! A square end can hold more than the direction ([`EndTangent::order`]): order 2 also asks
//! the second derivative across the section to vanish, order 3 the third as well. Each row of
//! the skin then leaves its section along `direction` and, near the section, is
//! `P + v l(u) direction + O(v^(order+1))`: up to a change of parameter it is the straight
//! prism `P + t direction` through the section to that order, so the skin meets that prism
//! (an extrusion of the section square to its plane) with G2 or G3, exactly (Peters,
//! "Geometric continuity", in the Handbook of CAGD, 2002: contact of order k is equality of
//! derivatives up to k after a regular change of parameter). The homogeneous derivatives are
//! `(w D, 0)`, `0` and `0`, so the weight's derivatives across the end vanish too and the
//! Euclidean ones are those. Each column is the B-spline Hermite interpolant of its points and
//! those derivatives ([`skin_through_hermite`]): degree `max(3, order + 1)` across the sections,
//! its knots averaged from the parameters with each end's repeated once per derivative (the
//! averaging of Piegl and Tiller, The NURBS Book, 9.2.2, extended to repeated parameters as de
//! Boor, A Practical Guide to Splines, XIII, does for osculatory data), which keeps the
//! Schoenberg-Whitney conditions, so the system has one solution. Order 1 at both ends is the
//! skin with end tangents as it always was.
//!
//! | Rust                        | Upstream |
//! |-----------------------------|----------|
//! | [`EndTangent`]              | (none)   |
//! | [`skin_with_end_tangents`]  | (none; builds the `der`, `ts` of `N_CreateSkinSrfBoundaryContinuity`) |
//! | [`skin_through_hermite`], [`hermite_knots`], [`SQUARE_MOST_ORDER`] | (none) |
//! | [`skinned_surface_with_end_tangents`] | (none; the conversions of `CreateSkinnedSurface`) |
//! | [`SkinEnd`], [`end_tangents_of`], [`open_end_tangents`] | (none) |
//! | [`Leave`], [`skin_leaving`], [`skinned_surface_leaving`] | (none) |
//! | [`AngleFrame`], [`smooth`], [`GAUSS_8`], [`span_swept`] | (none) |

use crate::error::{sweep::SweepFailure, Result, SolidError};
use crate::kernel::Kernel;
use crate::math::{det, Point3, Vec3, EFF_ZERO_RAD};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::b_spline_surface_n_lib::p1::create_nlib_curve;
use crate::nurbs::crv_basic::{cross_bound_deriv_crv_non_rat_srf, Boundary, Curve};
use crate::nurbs::crv_fit::p1::{DataDir, ParamMethod};
use crate::nurbs::crv_fit::p2::{calc_matrix, MatrixEnds};
use crate::nurbs::crv_tool::p2::{
    make_compatible_knot_tol_mapped, make_compatible_knots_resolved_mapped, KnotMap,
};
use crate::nurbs::geom::dist_pt_pt;
use crate::nurbs::knots::{KnotVector, Side};
use crate::nurbs::math::{gamma, CPoint, MatrixType, RealMatrix, MODEL_TOL, NOW, NOZ};
use crate::nurbs::srf_adv::p5::{matrix_ends, skin_column, skin_knots};
use crate::nurbs::srf_basic::{Direction, Surface};
use crate::nurbs::srf_fit::interp_params;
use crate::nurbs::srf_tool::p4::remove_knots_constrained;
use cad_geom::interval::{round_up, Ivl};

const OP: &str = "sweep::skin_ends::skin_with_end_tangents";

/// The eight-point Gauss-Legendre rule on `[-1, 1]`.
pub const GAUSS_8: [(f64, f64); 8] = [
    (-0.960_289_856_497_536_3, 0.101_228_536_290_376_26),
    (-0.796_666_477_413_626_7, 0.222_381_034_453_374_47),
    (-0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (-0.183_434_642_495_649_8, 0.362_683_783_378_362),
    (0.183_434_642_495_649_8, 0.362_683_783_378_362),
    (0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (0.796_666_477_413_626_7, 0.222_381_034_453_374_47),
    (0.960_289_856_497_536_3, 0.101_228_536_290_376_26),
];

/// Whether two derivatives meet without a corner: both of some length, turning by no more than
/// the kernel's angular zero.
#[must_use]
pub fn smooth(arrives: Vec3, leaves: Vec3) -> bool {
    let (la, ll) = (arrives.length(), leaves.length());
    if !(la > 0.0 && ll > 0.0) {
        return false;
    }
    let cos = arrives.dot(leaves) / (la * ll);
    let sin = arrives.cross(leaves).length() / (la * ll);
    cos > 0.0 && sin <= EFF_ZERO_RAD
}

/// How a skin leaves an end section: along `direction`, each control point with `weight` times
/// the speed of its straight row to the next section.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndTangent {
    /// The direction the skin runs on in at this section (from the first section into the
    /// skin, into the last section from the skin); its length does not count.
    pub direction: Vec3,
    /// The length of the derivative over the speed of the straight row (above 0; 1 is that
    /// speed).
    pub weight: f64,
    /// How many derivatives across the section the end fixes, 1 to [`SQUARE_MOST_ORDER`]: 1
    /// the first alone (the direction, G1); 2 also a second derivative of 0 (no bend across
    /// the section: G2 to the straight prism through it along `direction`); 3 also a third of
    /// 0 (G3 to that prism).
    pub order: usize,
    /// The draft (radians, within [`DRAFT_MOST_ANGLE`] either way): how far each point's
    /// direction turns from `direction` towards the section's outward normal in its plane, on
    /// the way into the skin, so that the skin leaves along the section's drafted extrusion
    /// (its lines along planes, its circle arcs along cones about their centres;
    /// [`SkinEnd::Drafted`]). 0 leaves along `direction` everywhere.
    pub angle: f64,
    /// The speeds are measured between control points on circles too, as before
    /// tangency-labs/solidcraft#38055: for a caller that keeps the shape of a loft it made then.
    /// No effect on other sections, nor with a draft.
    pub by_control_points: bool,
}

/// The largest draft a [`SkinEnd::Drafted`] end takes either way: 85 degrees, in radians.
pub const DRAFT_MOST_ANGLE: f64 = 85.0 * std::f64::consts::PI / 180.0;

/// The most derivatives across a section an [`EndTangent`] fixes: G3.
pub const SQUARE_MOST_ORDER: usize = 3;

/// The largest angle a [`Leave`] turns by either way: 85 degrees, in radians.
pub const LEAVE_MOST_ANGLE: f64 = 85.0 * std::f64::consts::PI / 180.0;
/// A [`Leave`]'s strength is below this (and above 0): at 3 on both ends of a two-section
/// skin the derivative across it vanishes half way, past 3 the skin folds back.
pub const LEAVE_STRENGTH_BELOW: f64 = 3.0;

/// How a skin leaves an end section, measured against the skin through the sections with no
/// condition there (today's skin): its derivative across the section `D0` at each control
/// point turned by `angle` about the section's tangent and scaled by `strength`
/// ([`skin_leaving`]). `(0, 1)` is today's skin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leave {
    /// The angle (radians, within [`LEAVE_MOST_ANGLE`] either way) the leaving direction turns
    /// by about the section's tangent: positive from the section plane's normal towards the
    /// section's outward normal in its plane. Not 0 only on a section that lies in a plane.
    pub angle: f64,
    /// The derivative's length over today's (above 0, below [`LEAVE_STRENGTH_BELOW`]).
    pub strength: f64,
}

impl Default for Leave {
    fn default() -> Self {
        Self {
            angle: 0.0,
            strength: 1.0,
        }
    }
}

impl Leave {
    /// Whether it leaves as today's skin does: angle 0 and strength 1.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.angle == 0.0 && self.strength == 1.0
    }
}

/// Where a skin starts each closed section (not upstream).
///
/// [`SkinStarts::default`] is the skin as it was before this choice existed: a section whose
/// plane turns from the one before (or faces back from it) has its start moved to the one
/// nearest the section before, and a loop that is one full circle, after a full circle on a
/// parallel section, is started at the angle the circle before starts at, so the wall between
/// them does not twist (tangency-labs/solidcraft#33724).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkinStarts {
    /// The sections come matched, wound and started alike
    /// ([`crate::sweep::loft_sections::match_loft_section_runs`]): every start is kept as given
    /// (a turned section is only wound the way the one before winds), circles included.
    pub matched: bool,
    /// On sections not `matched`: a full circle after a full circle on a parallel section is
    /// started at the angle the circle before starts at (`true`, the default). `false` keeps
    /// each circle's start where it was drawn from, so a ruled skin between two circles drawn
    /// from angles a quarter turn apart joins the point at angle θ on one to θ + 90° on the
    /// other: a hyperboloid of one sheet, not a cylinder.
    pub align_circle_seams: bool,
    /// The sections are spaced as before #33625, by the distances between their homogeneous
    /// control points, which moves a skin through arcs or conics with where it lies: for a
    /// caller that keeps the shape of a loft it made then. No effect where the sections are
    /// spaced by their planes, nor through sections of plain (not rational) curves.
    pub homogeneous_spacing: bool,
}

impl SkinStarts {
    /// Sections matched and started alike: every start kept.
    pub const MATCHED: Self = Self {
        matched: true,
        align_circle_seams: true,
        homogeneous_spacing: false,
    };
}

impl Default for SkinStarts {
    fn default() -> Self {
        Self {
            matched: false,
            align_circle_seams: true,
            homogeneous_spacing: false,
        }
    }
}

/// How a skin of planar sections leaves an end section.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SkinEnd {
    /// As the interpolation through the sections runs: no condition.
    #[default]
    Free,
    /// Square to the section's plane, towards the side the next section is on, each point
    /// with `weight` times the speed of its straight row to the next section
    /// ([`EndTangent::weight`]), and with `order` derivatives across the section fixed
    /// ([`EndTangent::order`]): 1 tangent to the section's prism square to its plane, 2 with
    /// its curvature, 3 with its change of curvature.
    Square {
        /// The length of the derivative over the speed of the straight row (above 0).
        weight: f64,
        /// The derivatives across the section fixed, 1 to [`SQUARE_MOST_ORDER`].
        order: usize,
        /// Between circles, as before #38055 ([`EndTangent::by_control_points`]).
        by_control_points: bool,
    },
    /// Along the section's drafted extrusion: each straight piece of the section leaves along
    /// the plane through it that leans `angle` (radians) from square to the section's plane,
    /// outward from the section's inside (positive) or in over it (negative), on the way into
    /// the skin; each circle arc along the cone about its centre that leans so. The
    /// derivatives across the section, the weight and `order` are those of
    /// [`SkinEnd::Square`], with one length for the whole section (the weight times the mean
    /// speed of the rows to the next section): the skin meets the drafted extrusion with G1,
    /// G2 or G3 exactly. Only for one closed loop of lines and circle arcs, whose corners join
    /// two lines or are smooth ([`EndTangent::angle`]); at 0 it is [`SkinEnd::Square`].
    Drafted {
        /// The draft, radians, within [`DRAFT_MOST_ANGLE`] either way.
        angle: f64,
        /// The length of the derivative over the mean speed of the straight rows (above 0).
        weight: f64,
        /// The derivatives across the section fixed, 1 to [`SQUARE_MOST_ORDER`].
        order: usize,
    },
    /// Today's derivative across the section turned and scaled ([`Leave`]). Where either end
    /// is a leave that is not the default, both ends are conditioned (a free end as the
    /// default leave), cubic across the sections ([`skin_leaving`]); with every leave the
    /// default the skin is the free one.
    Leave(Leave),
}

/// The end tangents `ends` ask for of a skin whose sections lie on planes: `sections` each
/// section's plane as a point of it (its loops' centre) and its unit normal, either way round,
/// `None` for a section that is not planar. A [`SkinEnd::Square`] end leaves along its plane's
/// normal turned to the side the neighbouring section's centre is on (for the last section:
/// away from the one before it).
///
/// # Errors
///
/// `InvalidInput` for a square end without two sections, an end section or its neighbour that
/// is not planar, and a neighbour's centre within `tol` of the end section's plane (or not
/// comparable with it): the end has no side to leave to.
pub(crate) fn end_tangents_of(
    sections: &[Option<(Point3, Vec3)>],
    ends: [SkinEnd; 2],
    tol: f64,
) -> Result<[Option<EndTangent>; 2]> {
    const OP: &str = "sweep::skin_ends::end_tangents_of";
    let bad = |reason: &'static str| SolidError::invalid_input(OP, reason);
    let plane = |i: Option<usize>| -> Result<(Point3, Vec3)> {
        i.and_then(|i| sections.get(i))
            .copied()
            .flatten()
            .ok_or_else(|| bad("an end square to its section needs planar sections"))
    };
    let last = sections.len().checked_sub(1);
    let before_last = last.and_then(|l| l.checked_sub(1));
    let one = |end: SkinEnd, at: Option<usize>, beside: Option<usize>, arriving: bool| {
        let (weight, order, angle) = match end {
            SkinEnd::Square { weight, order, .. } => (weight, order, 0.0),
            SkinEnd::Drafted {
                angle,
                weight,
                order,
            } => (weight, order, angle),
            SkinEnd::Free | SkinEnd::Leave(_) => return Ok(None),
        };
        let (centre, normal) = plane(at)?;
        let (other, _) = plane(beside)?;
        // The height of the neighbour's centre over the end section's plane; the skin runs
        // from the first section to its neighbour, and from the neighbour into the last.
        let run = if arriving {
            centre - other
        } else {
            other - centre
        };
        let side = normal.dot(run);
        // (written to accept: NaN fails both comparisons)
        let direction = if side > tol {
            normal
        } else if side < -tol {
            -normal
        } else {
            return Err(bad(
                "the next section's centre lies in the end section's plane: no side to leave to",
            ));
        };
        Ok(Some(EndTangent {
            direction,
            weight,
            order,
            angle,
            by_control_points: matches!(
                end,
                SkinEnd::Square {
                    by_control_points: true,
                    ..
                }
            ),
        }))
    };
    let [start, end] = ends;
    Ok([
        one(start, Some(0), Some(1), false)?,
        one(end, last, before_last, true)?,
    ])
}

/// Certified plane and control-hull diameter of a B-spline section curve within `tol`, or `None`
/// when the curve is not planar or spans no unique plane (a straight line or a point).
///
/// The plane is certified on the curve's Euclidean control hull with per-component rounding
/// ([`crate::curve::plane_of::plane_of_points`]).
///
/// # Errors
///
/// Cancellation via `k.check_cancelled`, those of [`BSplineCurve::nurb_ref`] and
/// [`crate::curve::plane_of::plane_of_points`], and `InvalidInput` for a non-positive weight.
fn curve_plane_and_size(
    k: &Kernel,
    curve: &BSplineCurve,
    tol: f64,
) -> Result<Option<(crate::curve::plane_of::PlaneOf, Vec3, f64)>> {
    const OP_PLANE: &str = "sweep::skin_ends::curve_section_plane";
    let nurb = curve.nurb_ref()?;
    let cpts = nurb.cpts();
    let mut points = Vec::new();
    for cp in cpts {
        k.check_cancelled(OP_PLANE)?;
        let z = if cp.z == NOZ { 0.0 } else { cp.z };
        if cp.w == NOW {
            points.push((Point3::new(cp.x, cp.y, z), Vec3::ZERO));
        } else {
            if !(cp.w.is_finite() && cp.w > 0.0) {
                return Err(SolidError::invalid_input(OP_PLANE, "a weight not positive"));
            }
            let q = Point3::new(cp.x / cp.w, cp.y / cp.w, z / cp.w);
            let e = Vec3::new(
                gamma(1) * q.x.abs(),
                gamma(1) * q.y.abs(),
                gamma(1) * q.z.abs(),
            );
            points.push((q, e));
        }
    }
    let Some(plane) = crate::curve::plane_of::plane_of_points(&points, tol)? else {
        return Ok(None);
    };
    let origin_err = points.first().map_or(Vec3::ZERO, |&(_, e)| e);
    let size = points.iter().fold(0.0_f64, |m, &(p, _)| {
        let d = (p - plane.origin).length();
        if d.is_finite() {
            m.max(d)
        } else {
            m
        }
    });
    Ok(Some((plane, origin_err, size)))
}

/// Certified plane and arc-length centroid interval box of a B-spline section curve, narrowed to
/// `target_radius` in the curve's own frame, or `None` when the curve is not planar or spans no
/// unique plane.
#[cfg(test)]
fn curve_section_plane_box(
    k: &Kernel,
    curve: &BSplineCurve,
    tol: f64,
    target_radius: f64,
) -> Result<Option<([Ivl; 3], Vec3)>> {
    let Some((plane, _, _)) = curve_plane_and_size(k, curve, tol)? else {
        return Ok(None);
    };
    let centre_box =
        crate::curve::length_bound::bspline_centroid_enclosure(k, curve, target_radius)?
            .world_box()?;
    Ok(Some((centre_box, plane.normal)))
}

/// The end tangents `ends` ask for of a skin whose sections are B-spline curves (`profiles`,
/// without planar faces: open profiles or non-planar wires), certified against `tol`.
///
/// Each active end section and its neighbour must lie in a unique certified plane
/// ([`crate::curve::plane_of::plane_of_points`]). The leaving side is decided by a certified
/// interval enclosure of the neighbour's arc-length centroid height over the end section's
/// certified plane origin ([`crate::curve::length_bound::bspline_centroid_enclosure`]): first at
/// coarse width `1e-4` of the neighbour's size, refined to `0.05 * tol` only when the enclosure
/// straddles `±tol`. A side not proved past `±tol` is refused, never guessed.
///
/// # Errors
///
/// Cancellation via `k.check_cancelled`, malformed/hostile curve errors (non-positive weights,
/// non-finite coordinates, overflow), and the refusals of [`end_tangents_of`].
pub(crate) fn open_end_tangents(
    k: &Kernel,
    profiles: &[BSplineCurve],
    ends: [SkinEnd; 2],
    tol: f64,
) -> Result<[Option<EndTangent>; 2]> {
    const OP_END: &str = "sweep::skin_ends::end_tangents_of";
    const COARSE_SHARE: f64 = 1e-4;
    struct CachedSection {
        idx: usize,
        plane: crate::curve::plane_of::PlaneOf,
        origin_err: Vec3,
        size: f64,
        centroid: Option<(crate::curve::length_bound::CentroidEnclosure, bool)>,
    }
    let bad = |reason: &'static str| SolidError::invalid_input(OP_END, reason);
    let needs_plane = |e: SkinEnd| matches!(e, SkinEnd::Square { .. } | SkinEnd::Drafted { .. });
    let [start_end, end_end] = ends;
    if !needs_plane(start_end) && !needs_plane(end_end) {
        return Ok([None, None]);
    }
    let last = profiles.len().checked_sub(1);
    let before_last = last.and_then(|l| l.checked_sub(1));
    // Cache certified plane, origin rounding, size, and optional neighbour centroid (at most 4).
    let mut cache: Vec<CachedSection> = Vec::new();
    let get_plane = |cache: &mut Vec<CachedSection>, idx: Option<usize>| -> Result<usize> {
        let Some(idx) = idx else {
            return Err(bad("an end square to its section needs planar sections"));
        };
        if let Some(pos) = cache.iter().position(|entry| entry.idx == idx) {
            return Ok(pos);
        }
        let Some(profile) = profiles.get(idx) else {
            return Err(bad("an end square to its section needs planar sections"));
        };
        let Some((plane, origin_err, size)) = curve_plane_and_size(k, profile, tol)? else {
            return Err(bad("an end square to its section needs planar sections"));
        };
        let pos = cache.len();
        cache.push(CachedSection {
            idx,
            plane,
            origin_err,
            size,
            centroid: None,
        });
        Ok(pos)
    };
    let ensure_centroid = |cache: &mut Vec<CachedSection>,
                           pos: usize,
                           fine_needed: bool|
     -> Result<crate::curve::length_bound::CentroidEnclosure> {
        let Some(entry) = cache.get_mut(pos) else {
            return Err(bad("an end square to its section needs planar sections"));
        };
        let fine = 0.05 * tol;
        if let Some((enc, is_fine)) = entry.centroid {
            if !fine_needed || is_fine {
                return Ok(enc);
            }
        }
        let Some(profile) = profiles.get(entry.idx) else {
            return Err(bad("an end square to its section needs planar sections"));
        };
        let target = if fine_needed {
            fine
        } else {
            (COARSE_SHARE * entry.size).max(fine)
        };
        let enc = crate::curve::length_bound::bspline_centroid_enclosure(k, profile, target)?;
        entry.centroid = Some((enc, fine_needed || target <= fine));
        Ok(enc)
    };
    let signed_height = |plane_origin: Point3,
                         plane_origin_err: Vec3,
                         normal: Vec3,
                         other_c: crate::curve::length_bound::CentroidEnclosure,
                         arriving: bool| {
        let axis_diff = |bo: f64, be: f64, ao: f64, ae: f64, bl: Ivl| {
            let mut d = Ivl::from(bo) - Ivl::from(ao);
            let err = round_up(be + ae);
            if !err.is_finite() {
                return Ivl::whole();
            }
            if err > 0.0 {
                d = d + Ivl::checked(-err, err);
            }
            d + bl
        };
        let [bx, by, bz] = other_c.rel;
        let dx = axis_diff(
            other_c.origin.x,
            other_c.origin_err.x,
            plane_origin.x,
            plane_origin_err.x,
            bx,
        );
        let dy = axis_diff(
            other_c.origin.y,
            other_c.origin_err.y,
            plane_origin.y,
            plane_origin_err.y,
            by,
        );
        let dz = axis_diff(
            other_c.origin.z,
            other_c.origin_err.z,
            plane_origin.z,
            plane_origin_err.z,
            bz,
        );
        let h = dx.mul_f64(normal.x) + dy.mul_f64(normal.y) + dz.mul_f64(normal.z);
        if arriving {
            h.mul_f64(-1.0)
        } else {
            h
        }
    };
    let mut one = |end: SkinEnd, at: Option<usize>, beside: Option<usize>, arriving: bool| {
        let (weight, order, angle) = match end {
            SkinEnd::Square { weight, order, .. } => (weight, order, 0.0),
            SkinEnd::Drafted {
                angle,
                weight,
                order,
            } => (weight, order, angle),
            SkinEnd::Free | SkinEnd::Leave(_) => return Ok(None),
        };
        let p_at = get_plane(&mut cache, at)?;
        let p_beside = get_plane(&mut cache, beside)?;
        let (plane_origin, plane_origin_err, normal) = {
            let Some(entry_at) = cache.get(p_at) else {
                return Err(bad("an end square to its section needs planar sections"));
            };
            (
                entry_at.plane.origin,
                entry_at.origin_err,
                entry_at.plane.normal,
            )
        };
        let beside_c = ensure_centroid(&mut cache, p_beside, false)?;
        let mut side = signed_height(plane_origin, plane_origin_err, normal, beside_c, arriving);
        // If the coarse enclosure straddles ±tol, refine the neighbour centroid before deciding.
        let straddles = !(side.lo > tol || side.hi < -tol || (side.lo >= -tol && side.hi <= tol));
        if straddles {
            let beside_fine = ensure_centroid(&mut cache, p_beside, true)?;
            side = signed_height(
                plane_origin,
                plane_origin_err,
                normal,
                beside_fine,
                arriving,
            );
        }
        let direction = if side.lo > tol {
            normal
        } else if side.hi < -tol {
            -normal
        } else {
            return Err(bad(
                "the next section's centre lies in the end section's plane: no side to leave to",
            ));
        };
        Ok(Some(EndTangent {
            direction,
            weight,
            order,
            angle,
            by_control_points: matches!(
                end,
                SkinEnd::Square {
                    by_control_points: true,
                    ..
                }
            ),
        }))
    };
    Ok([
        one(start_end, Some(0), Some(1), false)?,
        one(end_end, last, before_last, true)?,
    ])
}

/// The leaves `ends` ask for: `None` where no end is a [`SkinEnd::Leave`] other than the
/// default (the skin is then the one without them), otherwise both ends' leaves (a free end
/// the default).
///
/// # Errors
///
/// `InvalidInput` for a leave beside a [`SkinEnd::Square`] end.
pub(crate) fn leaves_of(ends: [SkinEnd; 2]) -> Result<Option<[Leave; 2]>> {
    let asked = ends
        .iter()
        .any(|e| matches!(e, SkinEnd::Leave(l) if !l.is_default()));
    if !asked {
        return Ok(None);
    }
    let mut out = [Leave::default(); 2];
    for (slot, end) in out.iter_mut().zip(ends) {
        match end {
            SkinEnd::Leave(l) => *slot = l,
            SkinEnd::Free => {}
            SkinEnd::Square { .. } | SkinEnd::Drafted { .. } => {
                return Err(SolidError::invalid_input(
                    "sweep::skin_ends::leaves_of",
                    "an end square to its section beside an end with an angle or strength",
                ))
            }
        }
    }
    Ok(Some(out))
}

/// [`skin_with_end_tangents`] through B-spline `cross_sections`, which become the skin's
/// isoparameter curves the way [`BSplineSurface::create_skinned_surface`]'s do by default
/// (`SurfParamType::U`), `approx_tol` its `es`; with `want_maps` also where each section's
/// knots went in the skin's knots along the sections ([`KnotMap`], one per section).
///
/// # Errors
///
/// Those of [`skin_with_end_tangents`] and of the curves' conversion.
pub(crate) fn skinned_surface_with_end_tangents(
    cross_sections: &[BSplineCurve],
    ends: [Option<EndTangent>; 2],
    degree: usize,
    approx_tol: f64,
    section_params: Option<&[f64]>,
    homogeneous_spacing: bool,
    want_maps: bool,
) -> Result<(BSplineSurface, Option<Vec<Option<KnotMap>>>)> {
    let mut curves: Vec<Curve> = cross_sections
        .iter()
        .map(create_nlib_curve)
        .collect::<Result<_>>()?;
    let mut maps: Option<Vec<Option<KnotMap>>> = want_maps.then(|| {
        curves
            .iter()
            .map(|c| Some(KnotMap::identity(c.knots())))
            .collect()
    });
    let skin = skin_with_end_tangents(
        &mut curves,
        ends,
        degree,
        approx_tol,
        Direction::U,
        section_params,
        homogeneous_spacing,
        maps.as_deref_mut(),
    )?;
    Ok((BSplineSurface::from_gw_nurb(&skin), maps))
}

/// [`skin_leaving`] through B-spline `cross_sections`, `natural` today's skin through them
/// (made as [`BSplineSurface::create_skinned_surface`] makes it, with no end condition, at the
/// parameters `section_params` or chord-length ones when `None`), as
/// [`skinned_surface_with_end_tangents`] takes them.
///
/// # Errors
///
/// Those of [`skin_leaving`] and of the curves' conversion; `PortInvariant` for a `natural`
/// with no NURB.
pub(crate) fn skinned_surface_leaving(
    cross_sections: &[BSplineCurve],
    natural: &BSplineSurface,
    leaves: [Leave; 2],
    approx_tol: f64,
    section_params: Option<&[f64]>,
    homogeneous_spacing: bool,
    want_maps: bool,
) -> Result<(BSplineSurface, Option<Vec<Option<KnotMap>>>)> {
    let today = natural.gw_nurb().ok_or(SolidError::PortInvariant {
        operation: OP_LEAVE,
        reason: "today's skin was made from its NURB and has one",
    })?;
    let mut curves: Vec<Curve> = cross_sections
        .iter()
        .map(create_nlib_curve)
        .collect::<Result<_>>()?;
    let mut maps: Option<Vec<Option<KnotMap>>> = want_maps.then(|| {
        curves
            .iter()
            .map(|c| Some(KnotMap::identity(c.knots())))
            .collect()
    });
    let skin = skin_leaving(
        &mut curves,
        today,
        leaves,
        approx_tol,
        section_params,
        homogeneous_spacing,
        maps.as_deref_mut(),
    )?;
    Ok((BSplineSurface::from_gw_nurb(&skin), maps))
}

/// The sections made ready for a skin with end conditions as the skin without them makes
/// them: 3D, rational all or none, compatible (and `maps` composed with where each section's
/// knots went); and their skinning parameters: `params` (one per section, from 0 to 1) or,
/// with `None`, the chord-length parameters of the compatible control points. `riders` are
/// made ready with them and take no part in the parameters: a curve on the knots and weights
/// of a section goes through exactly the steps that section does (each step a linear map of
/// a curve's homogeneous control points given its knots), so it stays on the section's
/// compatible knots, the same linear image of the new control points ([`drafted_rider`]).
///
/// With `exact` the curves are made compatible on the union of their knots, so each stays the
/// curve it was (not upstream, SolidCraft #15863), except that knots of different sections
/// closer than the kernel's knot resolution (`EFF_ZERO_PARAM`) become the least of them
/// ([`make_compatible_knots_resolved_mapped`]): a B-spline surface keeps no two distinct knots
/// that close, so the skin keeps the knots it is made on. Without `exact` they are made as
/// upstream's `N_CrvsMakeCompatibleKnotTol` makes them, which moves distinct knots of different
/// sections within a thousandth of the range to one value and keeps the control points: every
/// such section changes shape (by 33 µm on the six ellipses of #15863), and the skin passes
/// through the changed sections. The union keeps short spans that upstream's tolerance merges.
fn prepared(
    cur: &mut [Curve],
    params: Option<&[f64]>,
    maps: Option<&mut [Option<KnotMap>]>,
    riders: &mut Vec<Curve>,
    exact: bool,
    homogeneous_spacing: bool,
) -> Result<Vec<f64>> {
    let compatible = |all: &mut [Curve], maps: Option<&mut [Option<KnotMap>]>| {
        if exact {
            make_compatible_knots_resolved_mapped(all, maps)
        } else {
            make_compatible_knot_tol_mapped(all, 0.0, maps)
        }
    };
    let bad = |reason: &'static str| SolidError::invalid_input(OP, reason);
    let sections = cur.len();
    let mut all: Vec<Curve> = cur.iter().cloned().chain(std::mem::take(riders)).collect();
    for c in &mut all {
        if !c.is_3d() {
            c.to_3d();
        }
        if c.is_rational() {
            c.prune_rat(false);
        }
    }
    if all.iter().any(Curve::is_rational) {
        for c in &mut all {
            if !c.is_rational() {
                c.non_rat_to_rat();
            }
        }
    }
    if all.len() == sections {
        compatible(&mut all, maps)?;
    } else {
        // (the riders map nowhere: the maps are the sections')
        let mut every: Option<Vec<Option<KnotMap>>> = maps.as_ref().map(|m| {
            m.iter()
                .cloned()
                .chain(std::iter::repeat_n(None, all.len() - sections))
                .collect()
        });
        compatible(&mut all, every.as_deref_mut())?;
        if let (Some(maps), Some(every)) = (maps, every) {
            for (to, from) in maps.iter_mut().zip(every) {
                *to = from;
            }
        }
    }
    let mut all = all.into_iter();
    for c in cur.iter_mut() {
        *c = all
            .next()
            .ok_or_else(|| bad("the sections are not compatible"))?;
    }
    riders.extend(all);
    let ts: Vec<f64> = match params {
        Some(p) if p.len() == cur.len() => p.to_vec(),
        Some(_) => return Err(bad("one skinning parameter for each section")),
        None if homogeneous_spacing => crate::nurbs::srf_adv::p4::homogeneous_params(cur)?,
        None => {
            if let Some(pts) = crate::nurbs::srf_adv::p4::skin_sample_grid(cur)? {
                interp_params(&pts, ParamMethod::ChordLength, DataDir::U)?
            } else {
                let net: Vec<Vec<CPoint>> = cur.iter().map(|c| c.cpts().to_vec()).collect();
                interp_params(&net, ParamMethod::ChordLength, DataDir::U)?
            }
        }
    };
    if ts.len() != cur.len() {
        return Err(bad("one skinning parameter for each section"));
    }
    Ok(ts)
}

/// The skin through B-spline `cross_sections` whose first and last ends, as `ends` asks, leave
/// toward their neighbouring sections (the chord end condition, not upstream: SolidCraft
/// #15863), the others free: at the first section each control point's derivative across it is
/// the step to the same control point of the second section over their parameters' step, at
/// the last the step from the one before, homogeneous. The sections are made compatible on the
/// union of their knots ([`prepared`] exactly, at the kernel's knot resolution), so the skin
/// passes through each section as it was and its ends are its end sections; the surface is
/// wrapped on the sections' knots it was made on (no two distinct ones closer than that
/// resolution, which the wrap's knot fix-up would move), and the maps say where they are. At `section_params`
/// or, with `None`, the chord-length
/// parameters (as before #33625 with `homogeneous_spacing`); `degree`, `approx_tol` and
/// `want_maps` as
/// [`skinned_surface_with_end_tangents`] takes them.
///
/// The free skin's ends follow its interpolant, which on sections that step far sideways for a
/// small step along their normal can leave an end section backwards; here such an end leaves
/// along the straight step to its neighbour, which moves on from the end section's plane
/// wherever the neighbour lies beyond it.
///
/// # Errors
///
/// Named [`SweepFailure`] causes of class `InvalidInput`: fewer than two sections
/// ([`SweepFailure::LoftChordEndSections`]), no parameter step between an end section and its
/// neighbour ([`SweepFailure::LoftChordEndNoStep`]), a leaving derivative that is not finite
/// ([`SweepFailure::LoftChordEndNotFinite`]); a [`SweepFailure::Defect`] for compatible
/// sections that do not pair control point for control point; those of the curves'
/// conversion, [`prepared`] and [`skin_through_fields`].
pub(crate) fn skinned_surface_with_chord_ends(
    cross_sections: &[BSplineCurve],
    ends: [bool; 2],
    degree: usize,
    approx_tol: f64,
    section_params: Option<&[f64]>,
    homogeneous_spacing: bool,
    want_maps: bool,
) -> Result<(BSplineSurface, Option<Vec<Option<KnotMap>>>)> {
    let sections = cross_sections.len();
    if sections < 2 {
        return Err(SolidError::sweep(
            OP,
            SweepFailure::LoftChordEndSections { sections },
        ));
    }
    let mut curves: Vec<Curve> = cross_sections
        .iter()
        .map(create_nlib_curve)
        .collect::<Result<_>>()?;
    let mut maps: Option<Vec<Option<KnotMap>>> = want_maps.then(|| {
        curves
            .iter()
            .map(|c| Some(KnotMap::identity(c.knots())))
            .collect()
    });
    let ts = prepared(
        &mut curves,
        section_params,
        maps.as_deref_mut(),
        &mut Vec::new(),
        true,
        homogeneous_spacing,
    )?;
    // (two sections or more, checked above; [`prepared`] keeps one curve per section)
    let k = sections.saturating_sub(1);
    // The step from section `from` to section `to` at end `end`, control point by control
    // point, over their parameters' step.
    let chord = |end: usize, from: usize, to: usize| -> Result<Vec<CPoint>> {
        let (Some(a), Some(b), Some(ta), Some(tb)) =
            (curves.get(from), curves.get(to), ts.get(from), ts.get(to))
        else {
            return Err(SolidError::sweep_defect(
                OP,
                "the prepared sections or their parameters are fewer than the sections given",
            ));
        };
        let dt = tb - ta;
        if !(dt > 0.0 && dt.is_finite()) {
            return Err(SolidError::sweep(
                OP,
                SweepFailure::LoftChordEndNoStep { end },
            ));
        }
        if a.cpts().len() != b.cpts().len() {
            return Err(SolidError::sweep_defect(
                OP,
                "sections made compatible do not have the same number of control points",
            ));
        }
        a.cpts()
            .iter()
            .zip(b.cpts())
            .map(|(p, q)| {
                let d = CPoint::diff(*q, *p).scale(1.0 / dt);
                if [d.x, d.y, d.z].iter().all(|c| c.is_finite()) && (d.w == NOW || d.w.is_finite())
                {
                    Ok(d)
                } else {
                    Err(SolidError::sweep(
                        OP,
                        SweepFailure::LoftChordEndNotFinite { end },
                    ))
                }
            })
            .collect()
    };
    let fields = [
        ends[0].then(|| chord(0, 0, 1)).transpose()?,
        ends[1]
            .then(|| chord(1, k.saturating_sub(1), k))
            .transpose()?,
    ];
    let skin = skin_through_fields(&curves, fields, degree, approx_tol, Direction::U, &ts)?;
    Ok((BSplineSurface::from_gw_nurb(&skin), maps))
}

/// The skin through the compatible sections `cur[0..=k]` at the parameters `ts` that crosses
/// `cur[0]` with the derivative `fields[0]` and `cur[k]` with `fields[1]` (`None`: that end is
/// free): one homogeneous derivative across the section per control point of it, the field's
/// curve on the section's knots. Each column of control points is interpolated with its end
/// derivatives at `ts` (knots by `knot_vector_end_derivs`, or `knot_vector_deriv` for one end),
/// of degree `deg` where the conditions allow it; `es` above 0 removes knots across the
/// sections within it; [`Direction::V`] swaps the result's parameters. The one strip builder
/// of every end condition: [`EndTangent`]s and [`Leave`]s are fields.
fn skin_through_fields(
    cur: &[Curve],
    fields: [Option<Vec<CPoint>>; 2],
    deg: usize,
    es: f64,
    dir: Direction,
    ts: &[f64],
) -> Result<Surface> {
    let bad = |reason: &'static str| SolidError::invalid_input(OP, reason);
    let k = cur
        .len()
        .checked_sub(1)
        .filter(|k| *k >= 1)
        .ok_or_else(|| bad("a skin with an end condition needs two sections"))?;
    let first = cur.first().ok_or_else(|| bad("an end section"))?;
    let (nc, pc, uc) = (first.n(), first.degree(), first.knots().to_vec());
    if cur.iter().any(|c| c.n() != nc) || ts.len() != k + 1 {
        return Err(bad("the sections are not compatible"));
    }
    for c in cur {
        if c.is_rational() {
            c.weights_are_valid()?;
        }
    }
    let [start, end] = fields;
    if [&start, &end]
        .iter()
        .any(|f| matches!(f, Some(f) if f.len() != nc + 1))
    {
        return Err(bad(
            "one end derivative for each control point of the section",
        ));
    }
    let (d_start, d_end) = (start.is_some(), end.is_some());
    if !(d_start || d_end) {
        return Err(bad("no end condition"));
    }
    let count = usize::from(d_start) + usize::from(d_end);
    // One condition per section and per end: no more degree than they carry.
    let ps = deg.min(k + count);
    let ns = k + count;
    if ns < ps {
        return Err(bad("too few sections for the degree"));
    }
    // The knots and the columns as the skin without these fields chooses them (P5's).
    let knots = skin_knots(ts, ps, d_start, d_end)?;
    let ends = matrix_ends(d_start, d_end);
    let net = fields_net(cur, [&start, &end], ps, ns, ts, ends, &knots)?;
    let mut s = Surface::new(net, ps, pc, knots, uc)?;
    if es > 0.0 {
        s = remove_knots_constrained(&s, None, None, es, Direction::U)?;
    }
    if dir == Direction::V {
        s.swap_uv();
    }
    s.weights_are_valid()?;
    Ok(s)
}

/// The control net of [`skin_through_fields`] (rows across the sections): each column of the
/// sections' control points interpolated at `ts` with its end derivatives, degree `ps`, on
/// `knots`, `ns + 1` points.
fn fields_net(
    cur: &[Curve],
    [start, end]: [&Option<Vec<CPoint>>; 2],
    ps: usize,
    ns: usize,
    ts: &[f64],
    ends: MatrixEnds,
    knots: &[f64],
) -> Result<Vec<Vec<CPoint>>> {
    let bad = |reason: &'static str| SolidError::invalid_input(OP, reason);
    let nc = cur.first().map_or(0, Curve::n);
    let kv = KnotVector::from_slice(knots)?;
    let cm = calc_matrix(&kv, ps, ts, ends)?;
    let at = |f: &Option<Vec<CPoint>>, j: usize| f.as_ref().and_then(|f| f.get(j)).copied();
    let mut net: Vec<Vec<CPoint>> = vec![Vec::new(); ns + 1];
    for j in 0..=nc {
        let qw: Vec<CPoint> = cur
            .iter()
            .map(|c| c.cpts().get(j).copied())
            .collect::<Option<_>>()
            .ok_or_else(|| bad("the sections are not compatible"))?;
        let (ds, de) = (at(start, j), at(end, j));
        if ds.is_none() && de.is_none() {
            return Err(bad("one end derivative for each control point"));
        }
        let column = skin_column(&qw, ps, &kv, ds, de, &cm)?;
        if column.len() != ns + 1 {
            return Err(bad(
                "the interpolation gave another number of control points",
            ));
        }
        for (row, p) in net.iter_mut().zip(column) {
            row.push(p);
        }
    }
    Ok(net)
}

/// The skin through the cross sections `cur[0..=k]` that leaves `cur[0]` as `ends[0]` says
/// and arrives at `cur[k]` as `ends[1]` says (`None`: that end is free), of degree `deg` across
/// the sections where they and the end conditions allow it (lower for fewer conditions than
/// `deg + 1`). `es` above 0 removes knots across the sections within that tolerance, as the
/// skin without end conditions does; 0 interpolates.
///
/// The sections are made compatible in place (and `maps`, one per section when given, composed
/// with where each section's knots went). `params` are the sections' skinning parameters,
/// increasing from 0 to 1; `None` takes the chord-length parameters of the compatible control
/// points, as the skin without end conditions does (as before #33625 with
/// `homogeneous_spacing`). With [`Direction::U`] the sections are
/// v-curves (skinning in u), with [`Direction::V`] u-curves.
///
/// # Errors
///
/// `InvalidInput` for fewer than two sections, no end condition at all, [`Direction::UV`], a
/// direction that is not finite or has no length, a weight that is not finite and above 0,
/// `params` of another length than the sections, and two end sections with no parameter step
/// between them; the errors of the compatibility, parametrisation and skinning routines.
pub(crate) fn skin_with_end_tangents(
    cur: &mut [Curve],
    ends: [Option<EndTangent>; 2],
    deg: usize,
    es: f64,
    dir: Direction,
    params: Option<&[f64]>,
    homogeneous_spacing: bool,
    maps: Option<&mut [Option<KnotMap>]>,
) -> Result<Surface> {
    let bad = |reason: &'static str| SolidError::invalid_input(OP, reason);
    let k = cur
        .len()
        .checked_sub(1)
        .filter(|k| *k >= 1)
        .ok_or_else(|| bad("a skin with an end condition needs two sections"))?;
    if dir == Direction::UV {
        return Err(bad("the skinning direction is u or v"));
    }
    let [start, end] = ends;
    if start.is_none() && end.is_none() {
        return Err(bad("no end condition"));
    }
    let leave = |e: Option<EndTangent>| -> Result<Option<(Vec3, f64, f64, bool)>> {
        let Some(e) = e else { return Ok(None) };
        // (written to accept: a NaN weight or direction fails the comparison)
        if !(e.weight > 0.0 && e.weight.is_finite()) {
            return Err(bad("an end condition's weight is a number above 0"));
        }
        if !(1..=SQUARE_MOST_ORDER).contains(&e.order) {
            return Err(bad("an end condition fixes 1 to 3 derivatives"));
        }
        if e.angle.is_nan() || e.angle.abs() > DRAFT_MOST_ANGLE {
            return Err(bad(
                "an end condition's draft is a number within 85 degrees",
            ));
        }
        let unit = e
            .direction
            .unitize()
            .ok()
            .filter(|u| u.x.is_finite() && u.y.is_finite() && u.z.is_finite())
            .ok_or_else(|| bad("an end condition's direction has no length"))?;
        Ok(Some((unit, e.weight, e.angle, e.by_control_points)))
    };
    let orders = ends.map(|e| e.map_or(0, |e| e.order));
    let (start, end) = (leave(start)?, leave(end)?);
    // A drafted end's directions, one per control point of its section as given (its unit
    // field: the section moved by them), made compatible with the sections.
    let mut riders = Vec::new();
    let mut rider_of = [None, None];
    for (slot, (e, at, toward)) in rider_of.iter_mut().zip([(start, 0, 1.0), (end, k, -1.0)]) {
        if let Some((unit, _, angle, _)) = e.filter(|(_, _, a, _)| *a != 0.0) {
            let section = cur.get(at).ok_or_else(|| bad("an end section"))?;
            *slot = Some(riders.len());
            riders.push(drafted_rider(section, unit, angle * toward)?);
        }
    }
    let ts = prepared(cur, params, maps, &mut riders, false, homogeneous_spacing)?;

    // The derivative field of an end: each control point's own derivative, homogeneous (the
    // section's point moved by it, less the point: the weight does not change across the end).
    let field = |at: usize,
                 beside: usize,
                 (unit, weight, _, by_control_points): (Vec3, f64, f64, bool),
                 last: bool,
                 rider: Option<usize>| {
        let section = cur.get(at).ok_or_else(|| bad("an end section"))?;
        let neighbour = cur.get(beside).ok_or_else(|| bad("an end section"))?;
        let (ta, tb) = match (ts.get(at), ts.get(beside)) {
            (Some(a), Some(b)) => (*a, *b),
            _ => return Err(bad("an end section's parameter")),
        };
        let dt = (tb - ta).abs();
        if !(dt > 0.0 && dt.is_finite()) {
            return Err(bad("no parameter step between an end section and the next"));
        }
        if neighbour.cpts().len() != section.cpts().len() {
            return Err(bad("the sections are not compatible"));
        }
        if let Some(r) = rider {
            // A drafted end: one length for the section, the weight times the mean speed of
            // its rows, along each point's drafted direction (the rider less the section).
            let rider = riders.get(r).ok_or_else(|| bad("an end section"))?;
            if rider.cpts().len() != section.cpts().len() {
                return Err(bad("the sections are not compatible"));
            }
            let mut sum = 0.0;
            for (p, q) in section.cpts().iter().zip(neighbour.cpts()) {
                sum += dist_pt_pt(p.to_euclid(), q.to_euclid());
            }
            #[allow(clippy::cast_precision_loss)] // a section's control points
            let length = weight * sum / (dt * section.cpts().len() as f64);
            if !(length > 0.0 && length.is_finite()) {
                return Err(bad("an end derivative that is not a finite number"));
            }
            let mut out = Vec::new();
            for (p, m) in section.cpts().iter().zip(rider.cpts()) {
                let d = CPoint::diff(*m, *p).scale(length);
                if ![d.x, d.y, d.z].iter().all(|c| c.is_finite()) {
                    return Err(bad("an end derivative that is not a finite number"));
                }
                // (the weight does not change across the end)
                out.push(CPoint::new(
                    d.x,
                    d.y,
                    d.z,
                    if p.w == NOW { NOW } else { 0.0 },
                ));
            }
            return Ok(out);
        }
        let speeds = end_speeds(section, neighbour, dt, by_control_points)?;
        let mut out = Vec::new();
        for (p, speed) in section.cpts().iter().zip(speeds) {
            // (a finite weight over a tiny step, or a point near the largest coordinate, can
            // still overflow: refused, never carried into the field)
            let length = weight * speed;
            if !length.is_finite() {
                return Err(bad("an end derivative that is not a finite number"));
            }
            let d = unit * length;
            // The first section's derivative runs from the point moved back by it to the
            // point, the last section's from the point to the point moved on.
            let (from, to) = if last {
                (*p, p.translate(d))
            } else {
                (p.translate(-d), *p)
            };
            let moved = if last { to } else { from };
            if ![moved.x, moved.y, moved.z, moved.w]
                .iter()
                .all(|c| c.is_finite())
            {
                return Err(bad("an end derivative that is not a finite number"));
            }
            out.push(CPoint::diff(to, from));
        }
        Ok(out)
    };
    let [r0, r1] = rider_of;
    let f0 = start.map(|e| field(0, 1, e, false, r0)).transpose()?;
    let f1 = end.map(|e| field(k, k - 1, e, true, r1)).transpose()?;
    // A tangent alone at each end is the skin as it always was; a higher order fixes the
    // derivatives past the first too.
    if orders.iter().all(|o| *o <= 1) {
        return skin_through_fields(cur, [f0, f1], deg, es, dir, &ts);
    }
    let [o0, o1] = orders;
    skin_through_hermite(
        cur,
        [f0.map(|f| (f, o0)), f1.map(|f| (f, o1))],
        es,
        dir,
        &ts,
    )
}

/// The speed each control point of the end section `section` leaves at for a weight of 1:
/// how far it is from the same control point of the compatible `neighbour`, over the step `dt`
/// of the skinning parameter between them.
///
/// Where both sections are arcs of one circle each ([`on_one_circle`]) and not
/// `by_control_points`, a control point off the curve takes the distance between the two
/// curves' points at its Greville parameter instead. An arc's end, where the curve passes
/// through the control point, takes the speeds of its two neighbours in the share it lies
/// between them ([`joint_share`]; an open section's two ends keep their own). About one axis all
/// these distances are one, the one between the arcs' ends, so the derivative's length is one
/// all round (`sum R[j] D` is `D`) and the skin is a surface of revolution. Off one axis the
/// control points of every row across the skin lie about an arc's end as the section's do, so
/// the skin has no crease there where the two sections' arcs are split alike.
///
/// # Errors
///
/// Those of the curves' evaluation.
fn end_speeds(
    section: &Curve,
    neighbour: &Curve,
    dt: f64,
    by_control_points: bool,
) -> Result<Vec<f64>> {
    let mut speeds: Vec<f64> = section
        .cpts()
        .iter()
        .zip(neighbour.cpts())
        .map(|(p, q)| dist_pt_pt(p.to_euclid(), q.to_euclid()) / dt)
        .collect();
    if by_control_points || !on_one_circle(section)? || !on_one_circle(neighbour)? {
        return Ok(speeds);
    }
    let (p, knots) = (section.degree(), section.knots());
    #[allow(clippy::cast_precision_loss)] // the degree
    let over = 1.0 / p.max(1) as f64;
    let mut joints = Vec::new();
    for (j, speed) in speeds.iter_mut().enumerate() {
        let window = knots.get(j + 1..=j + p).unwrap_or(&[]);
        if window.first() == window.last() {
            joints.push(j);
            continue;
        }
        let greville = window.iter().sum::<f64>() * over;
        let on = section.eval(greville, Side::Left)?;
        let beside = neighbour.eval(greville, Side::Left)?;
        *speed = dist_pt_pt(on, beside) / dt;
    }
    let points: Vec<Vec3> = section.cpts().iter().map(|c| c.to_euclid()).collect();
    let closed = section.is_closed();
    for j in joints {
        let Some((before, after, share)) = joint_share(&points, j, closed) else {
            continue;
        };
        let (Some(&a), Some(&b)) = (speeds.get(before), speeds.get(after)) else {
            continue;
        };
        if let Some(speed) = speeds.get_mut(j) {
            *speed = a * (1.0 - share) + b * share;
        }
    }
    Ok(speeds)
}

/// The control points before and after `points[j]`, one the curve passes through smoothly, and
/// the share of the way from the first to the second it lies at (between 0 and 1). The first
/// and last control points of a `closed` curve are one point. `None` at an open curve's ends and
/// where the point does not lie between the two.
fn joint_share(points: &[Vec3], j: usize, closed: bool) -> Option<(usize, usize, f64)> {
    let last = points.len().checked_sub(1)?;
    if !closed && (j == 0 || j == last) {
        return None;
    }
    let own = if j == 0 { last } else { j };
    let before = own.checked_sub(1)?;
    let after = if j == last { 1 } else { j + 1 };
    let (a, at, b) = (*points.get(before)?, *points.get(j)?, *points.get(after)?);
    let way = b - a;
    let share = (at - a).dot(way) / way.dot(way);
    (share > 0.0 && share < 1.0).then_some((before, after, share))
}

/// Whether `c` runs on one circle all along, an arc of it or the whole, within `MODEL_TOL`.
/// Along a span of degree `p` the distance from the centre is that of a circle's points where a
/// polynomial of degree `2 p` vanishes, so `2 p + 1` points of the span on the circle put the
/// whole span on it.
fn on_one_circle(c: &Curve) -> Result<bool> {
    // (a polynomial curve is no circle)
    if !c.is_rational() {
        return Ok(false);
    }
    let p = c.degree();
    let steps = 2 * p.max(1);
    let mut points = Vec::new();
    for pair in c.knots().get(p..=c.cpts().len()).unwrap_or(&[]).windows(2) {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        if a < b {
            for i in 0..=steps {
                #[allow(clippy::cast_precision_loss)] // twice the degree at most
                let t = i as f64 / steps as f64;
                points.push(c.eval(a + (b - a) * t, Side::Left)?);
            }
        }
    }
    let third = points.len() / 3;
    let (Some(&a), Some(&b), Some(&d)) = (points.first(), points.get(third), points.get(2 * third))
    else {
        return Ok(false);
    };
    let Some((centre, axis)) = circle_through(a, b, d) else {
        return Ok(false);
    };
    let Ok(axis) = axis.unitize() else {
        return Ok(false);
    };
    let radius = (a - centre).length();
    Ok(radius > MODEL_TOL
        && radius.is_finite()
        && points.iter().all(|q| {
            let r = *q - centre;
            (r.length() - radius).abs() <= MODEL_TOL && r.dot(axis).abs() <= MODEL_TOL
        }))
}

/// The knots across the sections of [`skin_through_hermite`]: degree `p`, the parameters `ts`
/// (`ts[0..=k]`, increasing) with `ts[0]` taking `rs` derivatives and `ts[k]` taking `re`. The
/// parameters with each end repeated once per derivative, `s[0..=n]` for `n = k + rs + re`,
/// are averaged `p` at a time for the interior knots, `u[j + p] = (s[j] + ... + s[j + p - 1]) /
/// p` for `j = 1..=n - p`, between `p + 1` knots at each end (The NURBS Book, 9.2.2, with
/// repeated parameters). With at most `p - 1` derivatives at an end, no interior knot falls on
/// an end, and two interior knots are equal only where `p + 1` parameters in a row are: none,
/// for increasing `ts`.
///
/// # Errors
///
/// `InvalidInput` for fewer than two parameters, a degree below 1, an end with `p` or more
/// derivatives, and parameters that do not increase or are not finite.
pub(crate) fn hermite_knots(ts: &[f64], p: usize, rs: usize, re: usize) -> Result<Vec<f64>> {
    let bad = |reason: &'static str| SolidError::invalid_input(OP_HERMITE, reason);
    let (Some(&t0), Some(&tk)) = (ts.first(), ts.last()) else {
        return Err(bad("two sections' parameters"));
    };
    if ts.len() < 2 || p == 0 || rs >= p || re >= p {
        return Err(bad("an end takes fewer derivatives than the degree"));
    }
    if !ts
        .windows(2)
        .all(|w| matches!(w, [a, b] if a < b && b.is_finite()))
        || !t0.is_finite()
    {
        return Err(bad("the sections' parameters increase"));
    }
    let interior = ts.get(1..ts.len() - 1).unwrap_or(&[]);
    let s: Vec<f64> = std::iter::repeat_n(t0, rs + 1)
        .chain(interior.iter().copied())
        .chain(std::iter::repeat_n(tk, re + 1))
        .collect();
    let n = s.len() - 1;
    let mut knots: Vec<f64> = vec![t0; p + 1];
    #[allow(clippy::cast_precision_loss)] // the degree is at most 4
    let over = 1.0 / p as f64;
    for j in 1..=n.saturating_sub(p) {
        let sum: f64 = s.get(j..j + p).map_or(f64::NAN, |w| w.iter().sum());
        knots.push(sum * over);
    }
    knots.extend(std::iter::repeat_n(tk, p + 1));
    Ok(knots)
}

const OP_HERMITE: &str = "sweep::skin_ends::skin_through_hermite";

/// The skin through the compatible sections `cur[0..=k]` at the parameters `ts` whose ends fix
/// more than a tangent: `fields[0]` at `cur[0]`, `fields[1]` at `cur[k]` (`None`: that end is
/// free), each the first derivative across the section per control point (homogeneous, as
/// [`skin_through_fields`] takes it) and the number of derivatives fixed, 1 to
/// [`SQUARE_MOST_ORDER`]; the derivatives past the first are 0. Each column of control points
/// is the B-spline Hermite interpolant of degree `max(3, most order + 1)` on [`hermite_knots`]:
/// its points at `ts` and those derivatives, one square system for every column (the
/// basis and its derivatives at the parameters), solved once with pivoting. `es` and `dir` as
/// [`skin_through_fields`] takes them.
///
/// # Errors
///
/// `InvalidInput` for fewer than two sections, sections that are not compatible, a field of
/// another length than the section's control points, an order outside 1 to
/// [`SQUARE_MOST_ORDER`] or no end condition; a singular system and the errors of the basis,
/// the surface and the weights' check.
fn skin_through_hermite(
    cur: &[Curve],
    fields: [Option<(Vec<CPoint>, usize)>; 2],
    es: f64,
    dir: Direction,
    ts: &[f64],
) -> Result<Surface> {
    let bad = |reason: &'static str| SolidError::invalid_input(OP_HERMITE, reason);
    let k = cur
        .len()
        .checked_sub(1)
        .filter(|k| *k >= 1)
        .ok_or_else(|| bad("a skin with an end condition needs two sections"))?;
    let first = cur.first().ok_or_else(|| bad("an end section"))?;
    let (nc, pc, uc) = (first.n(), first.degree(), first.knots().to_vec());
    if cur.iter().any(|c| c.n() != nc) || ts.len() != k + 1 {
        return Err(bad("the sections are not compatible"));
    }
    for c in cur {
        if c.is_rational() {
            c.weights_are_valid()?;
        }
    }
    // (made rational all or none by `prepared`)
    let rational = first.is_rational();
    let [start, end] = fields;
    let order = |f: &Option<(Vec<CPoint>, usize)>| -> Result<usize> {
        match f {
            None => Ok(0),
            Some((f, o)) if f.len() == nc + 1 && (1..=SQUARE_MOST_ORDER).contains(o) => Ok(*o),
            Some(_) => Err(bad(
                "one end derivative for each control point, and 1 to 3 derivatives",
            )),
        }
    };
    let (rs, re) = (order(&start)?, order(&end)?);
    if rs + re == 0 {
        return Err(bad("no end condition"));
    }
    let p = (rs.max(re) + 1).max(3);
    let n = k + rs + re;
    let knots = hermite_knots(ts, p, rs, re)?;
    let kv = KnotVector::from_slice(&knots)?;
    let (t0, tk) = (
        ts.first().copied().unwrap_or(0.0),
        ts.last().copied().unwrap_or(1.0),
    );
    // The rows: the first section, its derivatives, the sections between, the last section's
    // derivatives, the last section; each the basis (or its derivative) at its parameter.
    let mut rows: Vec<(f64, Side, usize)> = vec![(t0, Side::Right, 0)];
    rows.extend((1..=rs).map(|d| (t0, Side::Right, d)));
    rows.extend(
        ts.get(1..k)
            .unwrap_or(&[])
            .iter()
            .map(|t| (*t, Side::Right, 0)),
    );
    rows.extend((1..=re).map(|d| (tk, Side::Left, d)));
    rows.push((tk, Side::Left, 0));
    if rows.len() != n + 1 {
        return Err(bad("the sections are not compatible"));
    }
    let mut m = RealMatrix::new(n, n, MatrixType::Full, 0)?;
    for (r, (t, side, d)) in rows.iter().enumerate() {
        for j in 0..=n {
            let ders = kv.basis_i_derivs(j, p, *t, *side, *d)?;
            let v = ders.get(*d).copied().unwrap_or(0.0);
            if v != 0.0 {
                m.set(r, j, v)?;
            }
        }
    }
    let pivots = m.lu_decompose_pivot()?;
    // The right-hand side of row `r` for column `j`: a point, the first derivative, or 0.
    let rhs = |r: usize, j: usize| -> Option<CPoint> {
        let (_, _, d) = rows.get(r)?;
        let field =
            |f: &Option<(Vec<CPoint>, usize)>| f.as_ref().and_then(|(f, _)| f.get(j)).copied();
        match (r, *d) {
            (_, 0) => {
                // The sections in order: row 0, then the interior rows after the start's
                // derivatives, then the last row.
                let i = if r == 0 {
                    0
                } else if r == n {
                    k
                } else {
                    r - rs
                };
                cur.get(i).and_then(|c| c.cpts().get(j)).copied()
            }
            (r, 1) if r <= rs => field(&start),
            (_, 1) => field(&end),
            _ => Some(CPoint::new(0.0, 0.0, 0.0, 0.0)),
        }
    };
    let mut net: Vec<Vec<CPoint>> = (0..=n).map(|_| Vec::new()).collect();
    for j in 0..=nc {
        let b: Vec<CPoint> = (0..=n)
            .map(|r| rhs(r, j))
            .collect::<Option<_>>()
            .ok_or_else(|| bad("the sections are not compatible"))?;
        // Homogeneous coordinates; non-rational sections carry no weight (`NOW`), which stays.
        let mut coords = [
            b.iter().map(|q| q.x).collect::<Vec<f64>>(),
            b.iter().map(|q| q.y).collect(),
            b.iter().map(|q| q.z).collect(),
            b.iter().map(|q| q.w).collect(),
        ];
        let solved = if rational { 4 } else { 3 };
        for c in coords.iter_mut().take(solved) {
            m.for_back_pivot(&pivots, c)?;
        }
        let [x, y, z, w] = &coords;
        for (i, row) in net.iter_mut().enumerate() {
            let w = if rational {
                w.get(i).copied()
            } else {
                Some(NOW)
            };
            match (x.get(i), y.get(i), z.get(i), w) {
                (Some(x), Some(y), Some(z), Some(w)) => row.push(CPoint::new(*x, *y, *z, w)),
                _ => {
                    return Err(bad(
                        "the interpolation gave another number of control points",
                    ))
                }
            }
        }
    }
    if net
        .iter()
        .flatten()
        .any(|q| ![q.x, q.y, q.z].iter().all(|c| c.is_finite()) || (rational && !q.w.is_finite()))
    {
        return Err(bad("an end derivative that is not a finite number"));
    }
    let mut s = Surface::new(net, p, pc, knots, uc)?;
    if es > 0.0 {
        s = remove_knots_constrained(&s, None, None, es, Direction::U)?;
    }
    if dir == Direction::V {
        s.swap_uv();
    }
    s.weights_are_valid()?;
    Ok(s)
}

const OP_LEAVE: &str = "sweep::skin_ends::skin_leaving";

/// The skin through the cross sections `cur[0..=k]` (v-curves, skinned in u) that leaves
/// `cur[0]` and arrives at `cur[k]` as `leaves` say, measured against `natural`, today's skin
/// through them with no end condition (made at the parameters `params`, or chord-length ones
/// when `None`): cubic across the sections on the knots `knot_vector_end_derivs(ts, 3)` at
/// today's parameters `ts`, with both ends conditioned.
///
/// An end's field is today's derivative across the section (`D0`, the difference of the first
/// or last two control rows of `natural` in homogeneous space over its knot step, one per
/// control point of the compatible section) turned and scaled per control point. With `L` a
/// control point's Euclidean leaving derivative (into the loft, `(l_xyz - P l_w) / w`), `n` the
/// section plane's normal towards the loft, `T` the section's unit tangent (at the control
/// point's Greville parameter) and `N` its outward normal in the plane (from the winding for a
/// closed section, `T × n` for an open one), the turned derivative is
/// `(L·T) T + (α cos a + H sin a) N + (H cos a - α sin a) n` for `α = L·N`, `H = L·n`; at a
/// corner (two pieces meeting there with tangents `runs::smooth` does not join) it is
/// `h n + q`, `h` the mean of the two pieces' turned heights `h_i = H cos a - α_i sin a` and
/// `q` in the plane with `q·N_i = h (α_i cos a + H sin a) / h_i`: both walls' tangent planes
/// there turn by exactly `a`. The homogeneous derivative is `w L' + P l_w` with `l_w` kept, then
/// scaled by the strength. Exact on straight pieces with corners alike on either side.
///
/// On a rational section a control point off the curve does not take the unit normal `N`: it
/// takes the control vector `M` of the normal at it (for an arc `(P - C) / r`, `C` the centre
/// and `r` the radius: longer than 1 between two quarters' ends), and `α` is read along `M`
/// (`α = L·M / M·M`, the change `α (cos a - 1) M + H sin a M` in the plane). On arcs about one
/// axis with one `α` and `H` the turned field is then the turned direction at every point of
/// the section, so the skin between coaxial circles is a surface of revolution. At a smooth
/// joint of a rational section the joint's change is the one its two neighbours' changes make
/// there (the joint's own for coaxial circles), so the skin stays tangent-continuous across
/// the joint where today's is; for other sections the turn at the joint is then near `a`, not
/// exactly `a`.
///
/// At angle 0 and strength 1 on both ends the skin is `natural` to rounding: today's skin lies
/// in the space of the conditioned one (its knots are among these, Schoenberg-Whitney holds) and
/// meets the same conditions, and the interpolant is unique.
///
/// # Errors
///
/// [`SweepFailure::LoftEndStrength`] for a strength that is not a number above 0 and below
/// [`LEAVE_STRENGTH_BELOW`], [`SweepFailure::LoftEndAngle`] for an angle that is not a number
/// within [`LEAVE_MOST_ANGLE`], [`SweepFailure::LoftEndAngleOffPlane`] for an angle at a
/// section whose control points do not lie in a plane (within `MODEL_TOL`), and
/// [`SweepFailure::LoftEndTurnedFlat`] where today's skin leaves along the section's plane or
/// a turned corner direction would; `PortInvariant` for a `natural` that is not a skin through
/// the compatible sections; those of the compatibility, parametrisation and interpolation.
pub(crate) fn skin_leaving(
    cur: &mut [Curve],
    natural: &Surface,
    leaves: [Leave; 2],
    es: f64,
    params: Option<&[f64]>,
    homogeneous_spacing: bool,
    maps: Option<&mut [Option<KnotMap>]>,
) -> Result<Surface> {
    for (end, l) in leaves.iter().enumerate() {
        if !(l.strength > 0.0 && l.strength < LEAVE_STRENGTH_BELOW) {
            return Err(SolidError::sweep(
                OP_LEAVE,
                SweepFailure::LoftEndStrength {
                    end,
                    strength: l.strength,
                },
            ));
        }
        // (not a number refused too)
        if l.angle.is_nan() || l.angle.abs() > LEAVE_MOST_ANGLE {
            return Err(SolidError::sweep(
                OP_LEAVE,
                SweepFailure::LoftEndAngle {
                    end,
                    angle: l.angle,
                },
            ));
        }
    }
    let k = cur
        .len()
        .checked_sub(1)
        .filter(|k| *k >= 1)
        .ok_or_else(|| SolidError::invalid_input(OP_LEAVE, "a loft end needs two sections"))?;
    let ts = prepared(
        cur,
        params,
        maps,
        &mut Vec::new(),
        false,
        homogeneous_spacing,
    )?;
    let not_today = || SolidError::PortInvariant {
        operation: OP_LEAVE,
        reason: "today's skin is a skin through the compatible sections, in u",
    };
    // Today's derivatives across the first and the last section (both along increasing u).
    let mut d0: Option<Curve> = None;
    let mut d1: Option<Curve> = None;
    cross_bound_deriv_crv_non_rat_srf(natural, Boundary::Left, &mut d0)?;
    cross_bound_deriv_crv_non_rat_srf(natural, Boundary::Right, &mut d1)?;
    let mut fields: [Option<Vec<CPoint>>; 2] = [None, None];
    for (end, (derivative, at)) in [(d0, 0), (d1, k)].into_iter().enumerate() {
        let derivative = derivative.ok_or_else(not_today)?;
        let section = cur.get(at).ok_or_else(not_today)?;
        if derivative.cpts().len() != section.cpts().len()
            || derivative.degree() != section.degree()
        {
            return Err(not_today());
        }
        let leave = leaves.get(end).copied().unwrap_or_default();
        // Into the loft at both ends: the last section's derivative points out of it.
        let sign = if end == 0 { 1.0 } else { -1.0 };
        let into: Vec<CPoint> = derivative.cpts().iter().map(|d| d.scale(sign)).collect();
        let turned = if leave.angle == 0.0 {
            into
        } else {
            turned_field(section, &into, leave.angle, end)?
        };
        let out: Vec<CPoint> = turned
            .iter()
            .map(|d| d.scale(leave.strength * sign))
            .collect();
        if let Some(slot) = fields.get_mut(end) {
            *slot = Some(out);
        }
    }
    skin_through_fields(cur, fields, 3, es, Direction::U, &ts)
}

/// The conditioned skin `skin` ([`skin_leaving`]) proved regular: its reduced normal does not
/// vanish on any of its Bezier patches, so it neither folds to a cusp nor turns over
/// (`offset::construction::sheets::certify_regular` at distance 0, whose forms are then the
/// squared normal; a bounded number of patches, the kernel's cancel polled). Today's skin is
/// never checked: only a skin a non-default leave made.
///
/// # Errors
///
/// [`SweepFailure::LoftEndFolds`] naming the ends whose leave is not the default where
/// regularity is not proved; `PortInvariant` for a skin with no NURB; those of the proof.
pub(crate) fn leave_regular(k: &Kernel, skin: &BSplineSurface, leaves: [Leave; 2]) -> Result<()> {
    use crate::offset::construction::sheets::{certify_regular, Regularity};
    let nurb = skin.gw_nurb().ok_or(SolidError::PortInvariant {
        operation: OP_LEAVE,
        reason: "a skin made from its NURB has one",
    })?;
    if certify_regular(k, nurb, 0.0, None)? == Regularity::Regular {
        return Ok(());
    }
    let [first, last] = leaves.map(|l| !l.is_default());
    Err(SolidError::sweep(
        OP_LEAVE,
        SweepFailure::LoftEndFolds { first, last },
    ))
}

/// The unit tangent of `c` at `u`, from the span `side` says.
fn unit_tangent(c: &Curve, u: f64, side: Side) -> Option<Vec3> {
    let d = c.derivs(u, side, 1).ok()?;
    let t = *d.get(1)?;
    t.unitize()
        .ok()
        .filter(|t| t.x.is_finite() && t.y.is_finite() && t.z.is_finite())
}

/// Twice the area the closed curve `c` sweeps about `n` (positive counter-clockwise), span by
/// span ([`span_swept`]) over its knot spans, from exact evaluations.
fn winding(c: &Curve, n: Vec3) -> Option<f64> {
    let origin = c.cpts().first()?.to_euclid();
    let mut area = 0.0;
    for pair in c.knots().windows(2) {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        if a.is_nan() || b.is_nan() || b <= a {
            continue;
        }
        area += span_swept(origin, n, a, b, |t| {
            let d = c.derivs(t, Side::Left, 1).ok()?;
            Some((*d.first()?, *d.get(1)?))
        })?;
    }
    area.is_finite().then_some(area)
}

/// Twice the area a curve sweeps about `n`, seen from `origin`, over its span from `a` to `b`
/// (`∫ (p - origin) × p' · n`), from `at`, the curve's point and first derivative at a
/// parameter: the triangle from `origin` over the span's chord, exact, plus the span's bulge
/// from its chord, `∫ (p - p(a)) × p' · n`, by the eight-point Gauss rule. On a straight span
/// the bulge is 0 at every point however the parameter runs (a rational span of very uneven
/// weights), so the sum of a closed loop's spans is the exact polygon through its knot points
/// plus the bulges of its curved spans alone.
pub fn span_swept(
    origin: Vec3,
    n: Vec3,
    a: f64,
    b: f64,
    at: impl Fn(f64) -> Option<(Vec3, Vec3)>,
) -> Option<f64> {
    let (start, _) = at(a)?;
    let (end, _) = at(b)?;
    let (mid, half) = (0.5 * (a + b), 0.5 * (b - a));
    let mut bulge = 0.0;
    for (x, w) in GAUSS_8 {
        let (p, dp) = at(mid + half * x)?;
        bulge += w * half * (p - start).cross(dp).dot(n);
    }
    Some((start - origin).cross(end - start).dot(n) + bulge)
}

/// The control vector of the section's unit normal at the control point `at` off the curve:
/// `N + κ (at - X)`, `X` the curve's point at the control point's Greville parameter `u`, `N`
/// the unit normal `outward` there and `κ` the curvature (positive where the curve turns away
/// from `N`), in the plane of normal `n`. On an arc this is `(at - C) / r` from its centre `C`
/// and radius `r`, on a straight piece `N`; on another curve, that of the circle which
/// osculates it at `X`.
fn normal_control(section: &Curve, u: f64, at: Vec3, outward: Vec3, n: Vec3) -> Option<Vec3> {
    let d = section.derivs(u, Side::Left, 2).ok()?;
    let (x, d1, d2) = (*d.first()?, *d.get(1)?, *d.get(2)?);
    let curvature = -d2.dot(outward) / d1.dot(d1);
    let m = outward + (at - x) * curvature;
    let m = m - n * m.dot(n);
    let size = m.dot(m);
    (size > 0.0 && size.is_finite()).then_some(m)
}

/// Gives each smooth joint in `joints` the change (turned less today's, `turns` holding today's
/// and the turned derivative per control point) that its two neighbours' changes make there: a
/// joint at the share `s` of the way from one neighbour to the other takes `1 - s` of the first
/// change and `s` of the second. The same relation holds between the control points, weights
/// included, so the turn adds no crease across the joint. The first and last control points of
/// a closed section are one joint.
///
/// From degree 2 on, no joint reads a change that another joint here has set. A joint `j` has its
/// `p` knots `j + 1 ..= j + p` equal, so two joints side by side would share a knot and need one of
/// multiplicity `p + 1`, which no valid knot vector has inside. Both ends of a closed section read
/// the same two neighbours, which are not joints either. At degree 1 every control point is one:
/// on a polyline of unequal weights (equal ones never come here), a joint in a straight run reads
/// the change already set at the joint before it.
fn join_turns(turns: &mut [(Vec3, Vec3)], joints: &[usize], points: &[Vec3]) {
    let last = points.len().saturating_sub(1);
    for &j in joints {
        let prev = if j == 0 {
            last.saturating_sub(1)
        } else {
            j - 1
        };
        let next = if j == last { 1 } else { j + 1 };
        let (Some(&a), Some(&p), Some(&b)) = (points.get(prev), points.get(j), points.get(next))
        else {
            continue;
        };
        let chord = b - a;
        let share = (p - a).dot(chord) / chord.dot(chord);
        if !(share > 0.0 && share < 1.0) {
            continue;
        }
        let change = |i: usize| turns.get(i).map(|(today, turned)| *turned - *today);
        let (Some(from), Some(to)) = (change(prev), change(next)) else {
            continue;
        };
        if let Some((today, turned)) = turns.get_mut(j) {
            *turned = *today + from * (1.0 - share) + to * share;
        }
    }
}

/// The leaving derivatives `field` (homogeneous, one per control point of `section`, into the
/// loft) turned by `angle` about the section's tangent ([`skin_leaving`]'s rule), for the end
/// `end` (0 the first, 1 the last).
fn turned_field(section: &Curve, field: &[CPoint], angle: f64, end: usize) -> Result<Vec<CPoint>> {
    let off = || SolidError::sweep(OP_LEAVE, SweepFailure::LoftEndAngleOffPlane { end });
    let flat = || SolidError::sweep(OP_LEAVE, SweepFailure::LoftEndTurnedFlat { end });
    let cpts = section.cpts();
    if cpts.len() != field.len() {
        return Err(SolidError::invalid_input(
            OP_LEAVE,
            "one end derivative for each control point of the section",
        ));
    }
    // A control point's Euclidean point and weight (1 for a non-rational one).
    let point = |p: &CPoint| (p.to_euclid(), if p.w == NOW { 1.0 } else { p.w });
    let euclid = |l: &CPoint, p: &CPoint| -> Vec3 {
        let (at, w) = point(p);
        let l3 = Vec3::new(l.x, l.y, l.z);
        if l.w == NOW {
            l3
        } else {
            (l3 - at * l.w) * (1.0 / w)
        }
    };
    let points: Vec<Vec3> = cpts.iter().map(|p| point(p).0).collect();
    let leaves: Vec<Vec3> = field.iter().zip(cpts).map(|(l, p)| euclid(l, p)).collect();
    let frame = AngleFrame::of(&points, &leaves, section.is_closed(), |n| {
        winding(section, n)
    })
    .map_err(|e| match e {
        FrameFailure::OffPlane => off(),
        FrameFailure::Flat => flat(),
    })?;
    let n = frame.n;
    let outward = |t: Vec3| frame.outward(t);
    let in_plane = |t: Vec3| (t - n * t.dot(n)).unitize().ok();
    let (cos, sin) = (det::cos(angle), det::sin(angle));
    let inside = |l: Vec3, t: Vec3| {
        let nn = outward(t);
        let (al, h) = (l.dot(nn), l.dot(n));
        t * l.dot(t) + nn * (al * cos + h * sin) + n * (h * cos - al * sin)
    };
    let p = section.degree();
    let knots = section.knots();
    let (Some(&u_min), Some(&u_max)) = (knots.first(), knots.last()) else {
        return Err(off());
    };
    let last = cpts.len().saturating_sub(1);
    let closed = section.is_closed();
    // Unequal weights: the control points off the curve take the normal's control vector.
    let weight = cpts.first().map_or(1.0, |c| point(c).1);
    let rational = cpts.iter().any(|c| (point(c).1 - weight).abs() > 0.0);
    // `inside` with the normal's control vector `m` for the unit normal.
    let along = |l: Vec3, m: Vec3| {
        let h = l.dot(n);
        let al = (l - n * h).dot(m) / m.dot(m);
        l - n * h + m * (al * (cos - 1.0) + h * sin) + n * (h * cos - al * sin)
    };
    let mut turns = Vec::new();
    let mut joints = Vec::new();
    for (j, (l, cp)) in field.iter().zip(cpts).enumerate() {
        let window = knots.get(j + 1..=j + p).ok_or_else(off)?;
        let greville = window.iter().sum::<f64>() / p.max(1) as f64;
        // A control point the curve passes through (its knot repeated the degree times) can
        // be a corner between two pieces.
        let through = window.first() == window.last();
        let (before, after) = if through {
            let before = if j == 0 {
                closed
                    .then(|| unit_tangent(section, u_max, Side::Right))
                    .flatten()
            } else {
                unit_tangent(section, greville, Side::Right)
            };
            let after = if j == last {
                closed
                    .then(|| unit_tangent(section, u_min, Side::Left))
                    .flatten()
            } else {
                unit_tangent(section, greville, Side::Left)
            };
            (before.and_then(in_plane), after.and_then(in_plane))
        } else {
            let t = unit_tangent(section, greville, Side::Left).and_then(in_plane);
            (t, t)
        };
        let ll = euclid(l, cp);
        if rational && through && matches!((before, after), (Some(a), Some(b)) if smooth(a, b)) {
            joints.push(j);
        }
        let turned = match (before, after) {
            (Some(a), Some(b)) if !smooth(a, b) => {
                let (n1, n2) = (outward(a), outward(b));
                let m = n.cross(n1);
                let across = m.dot(n2);
                if across.abs() < 1e-9 {
                    // Pieces that turn back on each other: no plane meets both.
                    inside(ll, b)
                } else {
                    let h = ll.dot(n);
                    let (a1, a2) = (ll.dot(n1), ll.dot(n2));
                    let (h1, h2) = (h * cos - a1 * sin, h * cos - a2 * sin);
                    let same_side = h1 * h2;
                    if same_side.is_nan() || same_side <= 0.0 {
                        return Err(flat());
                    }
                    let mean = 0.5 * (h1 + h2);
                    let (r1, r2) = (
                        mean * (a1 * cos + h * sin) / h1,
                        mean * (a2 * cos + h * sin) / h2,
                    );
                    let beta = (r2 - r1 * n1.dot(n2)) / across;
                    n * mean + n1 * r1 + m * beta
                }
            }
            (a, b) => {
                let t = b.or(a).ok_or_else(off)?;
                if rational && !through {
                    let m = normal_control(section, greville, point(cp).0, outward(t), n);
                    along(ll, m.ok_or_else(off)?)
                } else {
                    inside(ll, t)
                }
            }
        };
        turns.push((ll, turned));
    }
    join_turns(&mut turns, &joints, &points);
    let mut out = Vec::new();
    for ((l, cp), (_, turned)) in field.iter().zip(cpts).zip(turns) {
        // One rule for every point: the turned direction leaves into the loft.
        let height = turned.dot(n);
        if height.is_nan() || height <= 0.0 {
            return Err(flat());
        }
        let (at, w) = point(cp);
        let back = if l.w == NOW {
            CPoint::new(turned.x, turned.y, turned.z, NOW)
        } else {
            let xyz = turned * w + at * l.w;
            CPoint::new(xyz.x, xyz.y, xyz.z, l.w)
        };
        if ![back.x, back.y, back.z, back.w]
            .iter()
            .all(|c| c.is_finite() || *c == NOW)
        {
            return Err(flat());
        }
        out.push(back);
    }
    Ok(out)
}

const OP_DRAFT: &str = "sweep::skin_ends::drafted_rider";

/// One smooth piece of a drafted end's section, between two of its knots the curve passes
/// through: a line, its outward normal in the section's plane; or a circle arc, its centre,
/// radius and which way its outward normal runs (`1` away from the centre, `-1` towards it).
#[derive(Clone, Copy, Debug)]
enum DraftPiece {
    Line {
        tangent: Vec3,
        outward: Vec3,
    },
    Arc {
        centre: Vec3,
        radius: f64,
        away: f64,
    },
}

impl DraftPiece {
    /// The drafted direction at a point `p` of the piece's control polygon (not of unit length
    /// off the curve): `cos a n + sin a m(p)`, `m` the outward normal, for an arc
    /// `(p - centre) / radius` signed, which is affine in `p`.
    fn at(&self, p: Vec3, n: Vec3, (cos, sin): (f64, f64)) -> Vec3 {
        match *self {
            Self::Line { outward, .. } => n * cos + outward * sin,
            Self::Arc {
                centre,
                radius,
                away,
            } => n * cos + (p - centre) * (sin * away / radius),
        }
    }
}

/// The rider curve of a drafted end ([`SkinEnd::Drafted`]): `section` with each control
/// point `P` moved by its drafted direction `cos a n + sin a m(P)`, `n` the unit `direction`
/// the end leaves along at draft 0 and `m` the section's outward normal in its plane (outward
/// from its winding about `n`), on the section's knots and weights. The rider less the section
/// is the end's derivative field at unit length.
///
/// The field is exact on the drafted extrusion. On a line the outward normal is one vector.
/// On a circle arc about `c` of radius `r`, `W m = (X - W c) / r` (`X`, `W` the homogeneous
/// point and weight of the curve) is the same affine map of the homogeneous control points as
/// of the curve, so the field's curve, `sum N_j w_j (cos a n + sin a (P_j - c) / r)`, is
/// `W (cos a n + sin a m)` at every point of the arc: the skin leaves along the cone's rulings
/// all along it, however the arc is held. The pieces are the spans between the knots the curve
/// passes through (repeated the degree times); a control point between two pieces (its
/// Greville abscissa on that knot) takes the direction both give where they join smoothly, and
/// at a corner of two lines the line both drafted planes share, of the same height.
///
/// # Errors
///
/// `InvalidInput` for a section that is not closed or winds about nothing, a piece that is
/// neither a line nor a circle arc about `n` (within `MODEL_TOL`), a corner where a circle arc
/// meets another piece, and a corner whose drafted planes share no line that rises.
fn drafted_rider(section: &Curve, direction: Vec3, angle: f64) -> Result<Curve> {
    let bad = |reason: &'static str| SolidError::invalid_input(OP_DRAFT, reason);
    let n = direction
        .unitize()
        .map_err(|_| bad("an end condition's direction has no length"))?;
    if !section.is_closed() {
        return Err(bad("a drafted end needs a closed section"));
    }
    let turn = winding(section, n)
        .filter(|w| *w != 0.0)
        .ok_or_else(|| bad("a drafted end needs a section that winds about its direction"))?;
    let sense = if turn > 0.0 { 1.0 } else { -1.0 };
    let p = section.degree();
    let knots = section.knots();
    let cpts = section.cpts();
    let (Some(&u0), Some(&u1)) = (knots.get(p), knots.get(cpts.len())) else {
        return Err(bad("a drafted end needs a clamped section"));
    };
    if !(u1 > u0 && u1.is_finite()) {
        return Err(bad("a drafted end needs a clamped section"));
    }
    // The knots the curve passes through: the pieces' ends.
    let mut breaks = vec![u0];
    let mut i = p + 1;
    while i < cpts.len() {
        let Some(&u) = knots.get(i) else { break };
        let repeats = knots.iter().skip(i).take_while(|k| **k == u).count();
        if repeats >= p && u > u0 && u < u1 {
            breaks.push(u);
        }
        i += repeats.max(1);
    }
    breaks.push(u1);
    let point = |u: f64| section.eval(u, Side::Left);
    let mut pieces = Vec::new();
    for pair in breaks.windows(2) {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        let samples: Vec<Vec3> = (0..=8u8)
            .map(|i| point(a + (b - a) * f64::from(i) / 8.0))
            .collect::<Result<_>>()?;
        pieces.push(draft_piece(section, &samples, (a + b) * 0.5, n, sense)?);
    }
    let (cos, sin) = (det::cos(angle), det::sin(angle));
    let span = u1 - u0;
    #[allow(clippy::cast_precision_loss)] // the degree
    let over = 1.0 / p.max(1) as f64;
    let last_piece = pieces.len().saturating_sub(1);
    let mut moved = Vec::new();
    for (j, cp) in cpts.iter().enumerate() {
        let window = knots
            .get(j + 1..=j + p)
            .ok_or_else(|| bad("the section's knots"))?;
        let greville = window.iter().sum::<f64>() * over;
        let at = cp.to_euclid();
        let on_break = breaks
            .iter()
            .position(|b| (greville - b).abs() <= 1e-12 * span);
        let d = if let Some(b) = on_break {
            // (the closed curve's ends are one point between its last piece and its first)
            let before = if b == 0 { last_piece } else { b - 1 };
            let after = if b + 1 == breaks.len() { 0 } else { b };
            let (Some(pa), Some(pb)) = (pieces.get(before), pieces.get(after)) else {
                return Err(bad("the section's pieces"));
            };
            let (da, db) = (pa.at(at, n, (cos, sin)), pb.at(at, n, (cos, sin)));
            if (da - db).length() <= 1e-9 {
                da
            } else if let (
                DraftPiece::Line { tangent: ta, .. },
                DraftPiece::Line { tangent: tb, .. },
            ) = (pa, pb)
            {
                // The line both drafted planes share, risen as far as the planes' rulings.
                let e = ta.cross(da).cross(tb.cross(db));
                let h = e.dot(n);
                if !(h.abs() > 1e-9 * e.length() && h.is_finite()) {
                    return Err(bad(
                        "a corner of a drafted end whose planes share no line that rises",
                    ));
                }
                e * (cos / h)
            } else {
                return Err(bad(
                    "a drafted end turns a corner only between two lines: a circle arc there must join smoothly",
                ));
            }
        } else {
            let piece = breaks
                .windows(2)
                .position(|w| matches!(w, [a, b] if greville > *a && greville < *b))
                .and_then(|i| pieces.get(i))
                .ok_or_else(|| bad("the section's pieces"))?;
            piece.at(at, n, (cos, sin))
        };
        if !(d.x.is_finite() && d.y.is_finite() && d.z.is_finite()) {
            return Err(bad("an end derivative that is not a finite number"));
        }
        moved.push(cp.translate(d));
    }
    Curve::new(moved, p, knots.to_vec())
}

/// The piece of a drafted end's section through `samples` (its points at nine even steps of
/// its parameter, ends included), `mid` the parameter half way: a line, or a circle arc about
/// an axis along `n`, both within `MODEL_TOL`; outward from the section's winding `sense`
/// about `n`.
fn draft_piece(
    section: &Curve,
    samples: &[Vec3],
    mid: f64,
    n: Vec3,
    sense: f64,
) -> Result<DraftPiece> {
    let bad = |reason: &'static str| SolidError::invalid_input(OP_DRAFT, reason);
    let (Some(&first), Some(&last)) = (samples.first(), samples.last()) else {
        return Err(bad("the section's pieces"));
    };
    let tangent = unit_tangent(section, mid, Side::Left)
        .ok_or_else(|| bad("a drafted end's section has no tangent"))?;
    let outward = tangent
        .cross(n)
        .unitize()
        .map_err(|_| bad("a drafted end's section runs along its direction"))?
        * sense;
    let chord = last - first;
    if let Ok(along) = chord.unitize() {
        if samples
            .iter()
            .all(|q| (*q - first).cross(along).length() <= MODEL_TOL)
        {
            return Ok(DraftPiece::Line {
                tangent: along,
                outward,
            });
        }
    }
    // A circle through three of the points, in a plane square to `n`, through all of them.
    let (Some(&a), Some(&b), Some(&c)) = (samples.get(1), samples.get(4), samples.get(7)) else {
        return Err(bad("the section's pieces"));
    };
    let not_arc = || bad("a drafted end follows only lines and circle arcs about its direction");
    let (centre, w) = circle_through(a, b, c).ok_or_else(not_arc)?;
    if w.cross(n).length() > 1e-9 * det::sqrt(w.dot(w)) {
        return Err(not_arc());
    }
    let radius = (a - centre).length();
    if !(radius > MODEL_TOL && radius.is_finite())
        || samples.iter().any(|q| {
            ((*q - centre).length() - radius).abs() > MODEL_TOL
                || (*q - centre).dot(n).abs() > MODEL_TOL
        })
    {
        return Err(not_arc());
    }
    let at = section.eval(mid, Side::Left)?;
    let away = if (at - centre).dot(outward) > 0.0 {
        1.0
    } else {
        -1.0
    };
    Ok(DraftPiece::Arc {
        centre,
        radius,
        away,
    })
}

/// The centre of the circle through three points and a normal of its plane (twice the
/// triangle's area long); `None` for points on one line.
fn circle_through(a: Vec3, b: Vec3, c: Vec3) -> Option<(Vec3, Vec3)> {
    let (u, v) = (a - c, b - c);
    let w = u.cross(v);
    let ww = w.dot(w);
    (ww > 0.0 && ww.is_finite()).then(|| {
        let centre = c + (v * u.dot(u) - u * v.dot(v)).cross(w) * (0.5 / ww);
        (centre, w)
    })
}

/// The plane through `points` (a unit normal, either way round) when they all lie within
/// `MODEL_TOL` of it: through their mean, spanned by the farthest point from it and the
/// point that turns farthest from that.
fn plane_of(points: &[Vec3]) -> Option<Vec3> {
    let n = points.len();
    if n < 3 {
        return None;
    }
    let mean = points.iter().fold(Vec3::ZERO, |a, p| a + *p) * (1.0 / n as f64);
    let far = points
        .iter()
        .map(|p| *p - mean)
        .max_by(|a, b| a.length().total_cmp(&b.length()))?;
    let normal = points
        .iter()
        .map(|p| far.cross(*p - mean))
        .max_by(|a, b| a.length().total_cmp(&b.length()))?
        .unitize()
        .ok()?;
    points
        .iter()
        .all(|p| (*p - mean).dot(normal).abs() <= MODEL_TOL)
        .then_some(normal)
}

/// Why an end section has no frame for an angle ([`AngleFrame::of`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameFailure {
    /// Its control points do not lie in one plane (within `MODEL_TOL`), or a closed section
    /// sweeps no area about its normal.
    OffPlane,
    /// Today's skin leaves along the plane, on the whole: no side towards the loft.
    Flat,
}

/// The frame an end's angle turns in, one for the build ([`turned_field`]) and the handles
/// (the end frames of `solidcore-sweep`'s `loft_end_frames`): the section plane's unit normal
/// towards the loft and the section's winding about it.
#[derive(Debug, Clone, Copy)]
pub struct AngleFrame {
    /// The plane's unit normal on the side today's skin leaves to.
    pub n: Vec3,
    /// Whether the section winds counter-clockwise about `n` (an open section counts as one).
    pub counter: bool,
}

impl AngleFrame {
    /// The frame of an end section from its control points `points` (in the plane of
    /// [`plane_of`]), today's leaving derivative at each, into the loft (`leaves`, summed for the
    /// side), whether it closes, and `winding`, twice the area it sweeps about a normal.
    ///
    /// # Errors
    ///
    /// [`FrameFailure::OffPlane`] where the points lie in no plane or a closed section sweeps
    /// no area; [`FrameFailure::Flat`] where today's skin leaves along the plane.
    pub fn of(
        points: &[Vec3],
        leaves: &[Vec3],
        closed: bool,
        winding: impl Fn(Vec3) -> Option<f64>,
    ) -> std::result::Result<Self, FrameFailure> {
        let plane = plane_of(points).ok_or(FrameFailure::OffPlane)?;
        let height: f64 = leaves.iter().map(|l| l.dot(plane)).sum();
        let n = if height > 0.0 {
            plane
        } else if height < 0.0 {
            -plane
        } else {
            return Err(FrameFailure::Flat);
        };
        let counter = if closed {
            winding(n)
                .filter(|a| *a != 0.0)
                .ok_or(FrameFailure::OffPlane)?
                > 0.0
        } else {
            true
        };
        Ok(Self { n, counter })
    }

    /// The section's outward normal in its plane at the unit tangent `t` (along the section's
    /// parameter): `t × n` counter-clockwise (and for an open section), `n × t` otherwise.
    pub fn outward(&self, t: Vec3) -> Vec3 {
        if self.counter {
            t.cross(self.n)
        } else {
            self.n.cross(t)
        }
    }
}

#[cfg(test)]
#[path = "skin_ends_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
