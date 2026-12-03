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
//! The strips are handed to [`create_skin_srf_boundary_continuity_mapped`] as `NL_C1` data
//! (the derivative itself), with the sections already compatible and the skinning parameters
//! the lengths were measured with, so the one skinning implementation interpolates them.
//!
//! A skin of planar sections takes its directions from the sections' planes ([`SkinEnd`],
//! [`end_tangents_of`]): square to the end section's plane, on the side the next section's
//! centre is on. A centre within the body's tolerance of that plane is in it, and the end has
//! no side to leave to: that is refused, never guessed.
//!
//! | Rust                        | Upstream |
//! |-----------------------------|----------|
//! | [`EndTangent`]              | (none)   |
//! | [`skin_with_end_tangents`]  | (none; builds the `der`, `ts` of `N_CreateSkinSrfBoundaryContinuity`) |
//! | [`skinned_surface_with_end_tangents`] | (none; the conversions of `CreateSkinnedSurface`) |
//! | [`SkinEnd`], [`end_tangents_of`] | (none) |

use crate::error::{Result, SolidError};
use crate::math::{Point3, Vec3};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::b_spline_surface_n_lib::p1::create_nlib_curve;
use crate::nurbs::crv_basic::{Boundary, Curve};
use crate::nurbs::crv_fit::p1::{DataDir, ParamMethod};
use crate::nurbs::crv_tool::p2::{make_compatible_knot_tol_mapped, KnotMap};
use crate::nurbs::geom::dist_pt_pt;
use crate::nurbs::math::CPoint;
use crate::nurbs::srf_adv::p5::{
    create_skin_srf_boundary_continuity_mapped, BoundaryContinuity, SkinBoundaryOptions,
};
use crate::nurbs::srf_basic::{Direction, Surface};
use crate::nurbs::srf_fit::interp_params;

const OP: &str = "sweep::skin_ends::skin_with_end_tangents";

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
}

/// How a skin of planar sections leaves an end section.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SkinEnd {
    /// As the interpolation through the sections runs: no condition.
    #[default]
    Free,
    /// Square to the section's plane, towards the side the next section is on, each point
    /// with `weight` times the speed of its straight row to the next section
    /// ([`EndTangent::weight`]).
    Square {
        /// The length of the derivative over the speed of the straight row (above 0).
        weight: f64,
    },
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
        let SkinEnd::Square { weight } = end else {
            return Ok(None);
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
        Ok(Some(EndTangent { direction, weight }))
    };
    let [start, end] = ends;
    Ok([
        one(start, Some(0), Some(1), false)?,
        one(end, last, before_last, true)?,
    ])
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
    let leave = |e: Option<EndTangent>| -> Result<Option<(Vec3, f64)>> {
        let Some(e) = e else { return Ok(None) };
        // (written to accept: a NaN weight or direction fails the comparison)
        if !(e.weight > 0.0 && e.weight.is_finite()) {
            return Err(bad("an end condition's weight is a number above 0"));
        }
        let unit = e
            .direction
            .unitize()
            .ok()
            .filter(|u| u.x.is_finite() && u.y.is_finite() && u.z.is_finite())
            .ok_or_else(|| bad("an end condition's direction has no length"))?;
        Ok(Some((unit, e.weight)))
    };
    let (start, end) = (leave(start)?, leave(end)?);

    // The sections in one form, as the skinning brings them: 3D, rational all or none.
    for c in cur.iter_mut() {
        if !c.is_3d() {
            c.to_3d();
        }
        if c.is_rational() {
            c.prune_rat(false);
        }
    }
    if cur.iter().any(Curve::is_rational) {
        for c in cur.iter_mut() {
            if !c.is_rational() {
                c.non_rat_to_rat();
            }
        }
    }
    make_compatible_knot_tol_mapped(cur, 0.0, maps)?;

    // The skinning parameters the lengths are measured with.
    let ts: Vec<f64> = match params {
        Some(p) if p.len() == k + 1 => p.to_vec(),
        Some(_) => return Err(bad("one skinning parameter for each section")),
        None => {
            let net: Vec<Vec<CPoint>> = cur.iter().map(|c| c.cpts().to_vec()).collect();
            interp_params(&net, ParamMethod::ChordLength, DataDir::U)?
        }
    };
    if ts.len() != k + 1 {
        return Err(bad("one skinning parameter for each section"));
    }

    // The derivative strip of an end: the end section and its copy moved by each control
    // point's own derivative (linear across, over a unit knot span: the strip's derivative
    // across the section is the difference of its two rows).
    let strip = |at: usize, beside: usize, (unit, weight): (Vec3, f64), last: bool| {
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
        let row: Vec<CPoint> = section.cpts().to_vec();
        if neighbour.cpts().len() != row.len() {
            return Err(bad("the sections are not compatible"));
        }
        let mut moved = Vec::new();
        for (p, q) in row.iter().zip(neighbour.cpts()) {
            let speed = dist_pt_pt(p.to_euclid(), q.to_euclid()) / dt;
            // (a finite weight over a tiny step, or a point near the largest coordinate, can
            // still overflow: refused, never carried into the strip)
            let length = weight * speed;
            if !length.is_finite() {
                return Err(bad("an end derivative that is not a finite number"));
            }
            let d = unit * length;
            // The first section's strip ends at the section (its last row), the last
            // section's starts there.
            let m = p.translate(if last { d } else { -d });
            if ![m.x, m.y, m.z, m.w].iter().all(|c| c.is_finite()) {
                return Err(bad("an end derivative that is not a finite number"));
            }
            moved.push(m);
        }
        let net = if last {
            vec![row, moved]
        } else {
            vec![moved, row]
        };
        let mut s = Surface::new(
            net,
            1,
            section.degree(),
            vec![0.0, 0.0, 1.0, 1.0],
            section.knots().to_vec(),
        )?;
        if dir == Direction::V {
            s.swap_uv();
        }
        Ok(s)
    };
    let d0 = start.map(|e| strip(0, 1, e, false)).transpose()?;
    let d1 = end.map(|e| strip(k, k - 1, e, true)).transpose()?;

    // One condition per section and per end: no more degree than they carry.
    let conditions = k + usize::from(d0.is_some()) + usize::from(d1.is_some());
    let mut opt = SkinBoundaryOptions {
        der: Some([d0, d1]),
        cmp: true,
        cnt: [BoundaryContinuity::C1, BoundaryContinuity::C1],
        bnd: if dir == Direction::U {
            [Boundary::Right, Boundary::Left]
        } else {
            [Boundary::Top, Boundary::Bottom]
        },
        rail: None,
        deg: deg.min(conditions),
        es,
        dir,
        ts: Some(ts),
        kns: None,
    };
    create_skin_srf_boundary_continuity_mapped(cur, &mut opt, None)
}

#[cfg(test)]
#[path = "skin_ends_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
