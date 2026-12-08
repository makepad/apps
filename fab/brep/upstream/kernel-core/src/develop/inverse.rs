//! The certified inverse of a development: the surface point a flat point folds back to.
//!
//! The development `f` of the neutral surface is a local isometry. A flat point `p` within `rho`
//! of `f(X)` lifts through `f` as the straight flat segment from `f(X)` to `p` does: a path of
//! the surface from `X` of the same length, while its parameter length stays within the box in
//! which the least stretch `s` of the neutral surface is enclosed (do Carmo §5-6, path lifting).
//! The box has half width `2 rho / s0`, so the lift stays in it and a preimage exists within
//! `rho` on the surface and `rho / s` in parameters (S. M. Rump, "Verification methods", Acta
//! Numerica 19 (2010)).
//!
//! Upstream: none (not in SMLib).
//!
//! References: M. P. do Carmo, *Differential Geometry of Curves and Surfaces* (1976), §3-3 (the
//! Weingarten equations), §5-6 (covering maps, path lifting); S. M. Rump, "Verification methods:
//! rigorous results using floating-point arithmetic", *Acta Numerica* 19 (2010); R. E. Moore,
//! *Interval Analysis* (1966), for the enclosures.
//!
//! | Rust                  | Upstream |
//! |-----------------------|----------|
//! | [`Preimage`]          | (none)   |
//! | [`preimage`]          | (none)   |
//!
//! Refusals ([`DevelopFailure`]): `NotFinite` for a non-finite input or a target not positive;
//! `NoCertifiedInverse` when the flat point is not proved within the target; `NoCertifiedReach`
//! when the lift reaches past its box; `Singular`, `PastFocal` and `OffSurface` for the patch or
//! the Newton step that is not proved.
//!
//! Deviations: no upstream counterpart. No recursion. The Newton steps are at most
//! `INVERSE_STEPS`. The preimage is proved to exist within `bound` of the flat point and reached
//! within `reach` of the guess in parameters. It is not proved to be the only preimage in its box:
//! the development is a path integral, so its Jacobian is not enclosed over a box, and a caller
//! that needs uniqueness adds that check inside one cell.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::blend::fillet_section::interval::Ivl;
use crate::blend::fillet_section::series::V3;
use crate::develop::edge::{mid_rad, Pose};
use crate::develop::flat::Flat;
use crate::develop::patch::{patch, tangents, Unproved};
use crate::develop::walk::{carry, Join, Stand};
use crate::develop::DevelopFailure;
use crate::kernel::Kernel;
use crate::math::{Point2, Vec3};
use crate::{Result, SolidError};

const OP: &str = "develop::inverse";

/// The share of the target the carried stand may widen by. The other half is left for the
/// residual the step proves within the target, so no proved bound exceeds `target`.
const STAND_SHARE: f64 = 0.5;

/// The Newton steps taken at most (docs/definitions-and-certificates.md §7 invariant 12: a
/// root's enclosure runs a fixed count, 8).
const INVERSE_STEPS: usize = 8;

/// A flat point's preimage: the neutral surface's point at `uv` is within `bound` of a point whose
/// development is the flat point, and that point is within `reach` of `uv` in the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preimage {
    /// The parameter point the preimage is found at.
    pub uv: [f64; 2],
    /// The proved distance on the neutral surface from the preimage's development to the flat point.
    pub bound: f64,
    /// The proved distance in parameters between `uv` and the preimage's parameters.
    pub reach: f64,
}

/// The refusal of a box or a step that is not proved, taken at the parameter point `t`.
pub(crate) fn refuse(why: Unproved, t: [f64; 2]) -> SolidError {
    let failure = match why {
        Unproved::Singular => DevelopFailure::Singular { t },
        Unproved::Focal => DevelopFailure::PastFocal { t },
        Unproved::Off => DevelopFailure::OffSurface { t },
    };
    SolidError::develop(OP, failure)
}

/// Whether the parameter box `bx` (`[u range, v range]`) lies within the knot range of the flat.
/// A box past it is not a box of the face: nothing is clipped or clamped to fit it.
fn inside(flat: &Flat, bx: [[f64; 2]; 2]) -> Result<bool> {
    let cn = flat.nurbs();
    match (
        cn.u.get(cn.p),
        cn.u.get(cn.nu),
        cn.v.get(cn.q),
        cn.v.get(cn.nv),
    ) {
        (Some(&u0), Some(&u1), Some(&v0), Some(&v1)) => {
            Ok(u0 <= bx[0][0] && bx[0][1] <= u1 && v0 <= bx[1][0] && bx[1][1] <= v1)
        }
        _ => Err(SolidError::develop(OP, DevelopFailure::NotSpline)),
    }
}

fn radius(p: &Pose) -> f64 {
    mid_rad(p.point).1
}

fn mid3(v: V3<Ivl>) -> Vec3 {
    Vec3 {
        x: v.x.mid(),
        y: v.y.mid(),
        z: v.z.mid(),
    }
}

/// The unit vector of `v`; a zero vector is a vanishing rate, refused as singular.
fn unit3(v: Vec3, x: [f64; 2]) -> Result<Vec3> {
    let l = v.length();
    if !(l > 0.0) {
        return Err(refuse(Unproved::Singular, x));
    }
    Ok(Vec3 {
        x: v.x / l,
        y: v.y / l,
        z: v.z / l,
    })
}

/// One Newton step in doubles: the flat residual of `p` from the carried stand, pulled back to the
/// parameters by the neutral partials (the least squares step of the metric's normal equations).
fn step(flat: &Flat, depth: f64, x: [f64; 2], p: Point2, s: &Stand) -> Result<[f64; 2]> {
    let tg = tangents(flat, depth, x)?.map_err(|w| refuse(w, x))?;
    let m = [s.pose.point[0].mid(), s.pose.point[1].mid()];
    let dir = [s.pose.direction[0].mid(), s.pose.direction[1].mid()];
    let tau = unit3(mid3(s.frame.tangent), x)?;
    let nn = mid3(s.frame.normal);
    let r = [p.x - m[0], p.y - m[1]];
    let a = r[0] * dir[0] + r[1] * dir[1];
    let b = -r[0] * dir[1] + r[1] * dir[0];
    let w = nn.cross(tau);
    let g = Vec3 {
        x: a * tau.x + b * w.x,
        y: a * tau.y + b * w.y,
        z: a * tau.z + b * w.z,
    };
    let (du, dv) = (tg.du, tg.dv);
    let (duu, duv, dvv) = (du.dot(du), du.dot(dv), dv.dot(dv));
    let det = duu * dvv - duv * duv;
    if !(det > 0.0) {
        return Err(refuse(Unproved::Singular, x));
    }
    let (bu, bv) = (du.dot(g), dv.dot(g));
    let xu = (dvv * bu - duv * bv) / det;
    let xv = (duu * bv - duv * bu) / det;
    Ok([x[0] + xu, x[1] + xv])
}

/// The preimage at `x`, proved from the development's residual `bound`: the box of half width
/// `2 bound / s0` about `x` holds the lift, so a preimage lies within `reach` of `x`. A point on
/// the domain's boundary is refused: its box leaves the knots.
fn verify(flat: &Flat, depth: f64, x: [f64; 2], bound: f64, target: f64) -> Result<Preimage> {
    let s0 = patch(flat, depth, [Ivl::from(x[0]), Ivl::from(x[1])])?
        .map_err(|w| refuse(w, x))?
        .shrink;
    let delta = (Ivl::from(2.0) * Ivl::from(bound) / Ivl::from(s0)).hi;
    let width = Ivl::new(-delta, delta);
    let far = [Ivl::from(x[0]) + width, Ivl::from(x[1]) + width];
    let within = inside(flat, [[far[0].lo, far[0].hi], [far[1].lo, far[1].hi]])?;
    if !within {
        return Err(SolidError::develop(
            OP,
            DevelopFailure::NoCertifiedInverse { bound, target },
        ));
    }
    let sb = patch(flat, depth, far)?.map_err(|w| refuse(w, x))?.shrink;
    let reach = (Ivl::from(bound) / Ivl::from(sb)).hi;
    if !(reach <= delta) {
        return Err(SolidError::develop(
            OP,
            DevelopFailure::NoCertifiedReach { reach, delta },
        ));
    }
    Ok(Preimage {
        uv: x,
        bound,
        reach,
    })
}

/// The preimage of `p` under the development pinned at `anchor`, sought from `near`, with
/// `bound <= target`. It proves that a preimage exists within `bound` of `p` and within `reach` of
/// `near` in parameters, on the sheet of `near` (as `Chart::param`'s `near_u`); it does not prove
/// that it is the only preimage in that box.
///
/// # Errors
///
/// `NotFinite` for a non-finite input or a target not positive; `NoCertifiedInverse` when no step
/// brings the flat point within `target`; `NoCertifiedReach` when the lift reaches past its box;
/// `Singular`, `PastFocal` and `OffSurface` for a patch or step that is not proved. Points on the
/// domain's boundary are refused: a `near`, a step or a verification box outside the knots is
/// refused, nothing is clipped or clamped to the knots.
pub fn preimage(
    k: &Kernel,
    flat: &Flat,
    depth: f64,
    anchor: &Stand,
    p: Point2,
    near: [f64; 2],
    target: f64,
) -> Result<Preimage> {
    if !(depth.is_finite()
        && target > 0.0
        && p.x.is_finite()
        && p.y.is_finite()
        && near.iter().all(|v| v.is_finite()))
    {
        return Err(SolidError::develop(OP, DevelopFailure::NotFinite));
    }
    if !inside(flat, [[near[0], near[0]], [near[1], near[1]]])? {
        return Err(SolidError::develop(
            OP,
            DevelopFailure::NoCertifiedInverse {
                bound: f64::INFINITY,
                target,
            },
        ));
    }
    let mut x = near;
    let r0 = radius(&anchor.pose);
    let budget = STAND_SHARE * target - r0;
    if !(budget > 0.0) {
        return Err(SolidError::develop(
            OP,
            DevelopFailure::NoCertifiedInverse { bound: r0, target },
        ));
    }
    let mut bound = f64::INFINITY;
    for _ in 0..INVERSE_STEPS {
        k.check_cancelled(OP)?;
        let s = carry(
            k,
            flat,
            depth,
            anchor,
            [x[0], x[1], 1.0],
            budget,
            Join::Connect { level: None },
        )?
        .joined()?
        .stand;
        let dx = Ivl::from(p.x) - s.pose.point[0];
        let dy = Ivl::from(p.y) - s.pose.point[1];
        bound = (Ivl::from(dx.mag()) * Ivl::from(dx.mag())
            + Ivl::from(dy.mag()) * Ivl::from(dy.mag()))
        .sqrt()
        .hi;
        if bound <= target {
            return verify(flat, depth, x, bound, target);
        }
        x = step(flat, depth, x, p, &s)?;
        if !inside(flat, [[x[0], x[0]], [x[1], x[1]]])? {
            return Err(SolidError::develop(
                OP,
                DevelopFailure::NoCertifiedInverse { bound, target },
            ));
        }
    }
    Err(SolidError::develop(
        OP,
        DevelopFailure::NoCertifiedInverse { bound, target },
    ))
}

#[cfg(test)]
#[path = "inverse_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
