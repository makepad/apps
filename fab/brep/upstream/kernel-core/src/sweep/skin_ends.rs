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
//! | [`SkinEnd`], [`end_tangents_of`] | (none) |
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
use crate::nurbs::crv_tool::p2::{make_compatible_knot_tol_mapped, KnotMap};
use crate::nurbs::geom::dist_pt_pt;
use crate::nurbs::knots::{KnotVector, Side};
use crate::nurbs::math::{CPoint, MatrixType, RealMatrix, MODEL_TOL, NOW};
use crate::nurbs::srf_adv::p5::{matrix_ends, skin_column, skin_knots};
use crate::nurbs::srf_basic::{Direction, Surface};
use crate::nurbs::srf_fit::interp_params;
use crate::nurbs::srf_tool::p4::remove_knots_constrained;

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
            SkinEnd::Square { weight, order } => (weight, order, 0.0),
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
        }))
    };
    let [start, end] = ends;
    Ok([
        one(start, Some(0), Some(1), false)?,
        one(end, last, before_last, true)?,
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
fn prepared(
    cur: &mut [Curve],
    params: Option<&[f64]>,
    maps: Option<&mut [Option<KnotMap>]>,
    riders: &mut Vec<Curve>,
) -> Result<Vec<f64>> {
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
        make_compatible_knot_tol_mapped(&mut all, 0.0, maps)?;
    } else {
        // (the riders map nowhere: the maps are the sections')
        let mut every: Option<Vec<Option<KnotMap>>> = maps.as_ref().map(|m| {
            m.iter()
                .cloned()
                .chain(std::iter::repeat_n(None, all.len() - sections))
                .collect()
        });
        make_compatible_knot_tol_mapped(&mut all, 0.0, every.as_deref_mut())?;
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
        None => {
            let net: Vec<Vec<CPoint>> = cur.iter().map(|c| c.cpts().to_vec()).collect();
            interp_params(&net, ParamMethod::ChordLength, DataDir::U)?
        }
    };
    if ts.len() != cur.len() {
        return Err(bad("one skinning parameter for each section"));
    }
    Ok(ts)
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
/// points, as the skin without end conditions does. With [`Direction::U`] the sections are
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
    let leave = |e: Option<EndTangent>| -> Result<Option<(Vec3, f64, f64)>> {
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
        Ok(Some((unit, e.weight, e.angle)))
    };
    let orders = ends.map(|e| e.map_or(0, |e| e.order));
    let (start, end) = (leave(start)?, leave(end)?);
    // A drafted end's directions, one per control point of its section as given (its unit
    // field: the section moved by them), made compatible with the sections.
    let mut riders = Vec::new();
    let mut rider_of = [None, None];
    for (slot, (e, at, toward)) in rider_of.iter_mut().zip([(start, 0, 1.0), (end, k, -1.0)]) {
        if let Some((unit, _, angle)) = e.filter(|(_, _, a)| *a != 0.0) {
            let section = cur.get(at).ok_or_else(|| bad("an end section"))?;
            *slot = Some(riders.len());
            riders.push(drafted_rider(section, unit, angle * toward)?);
        }
    }
    let ts = prepared(cur, params, maps, &mut riders)?;

    // The derivative field of an end: each control point's own derivative, homogeneous (the
    // section's point moved by it, less the point: the weight does not change across the end).
    let field = |at: usize,
                 beside: usize,
                 (unit, weight, _): (Vec3, f64, f64),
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
        let mut out = Vec::new();
        for (p, q) in section.cpts().iter().zip(neighbour.cpts()) {
            let speed = dist_pt_pt(p.to_euclid(), q.to_euclid()) / dt;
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
/// scaled by the strength. Exact on straight pieces with corners alike on either side; on an
/// arc the turn between control points falls short (about 4.5 degrees of 30 on a quarter
/// circle).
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
    let ts = prepared(cur, params, maps, &mut Vec::new())?;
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
    let mut out = Vec::new();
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
            (a, b) => inside(ll, b.or(a).ok_or_else(off)?),
        };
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
    let (u, v) = (a - c, b - c);
    let w = u.cross(v);
    let ww = w.dot(w);
    let not_arc = || bad("a drafted end follows only lines and circle arcs about its direction");
    if !(ww > 0.0 && ww.is_finite()) || w.cross(n).length() > 1e-9 * det::sqrt(ww) {
        return Err(not_arc());
    }
    let centre = c + (v * u.dot(u) - u * v.dot(v)).cross(w) * (0.5 / ww);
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
