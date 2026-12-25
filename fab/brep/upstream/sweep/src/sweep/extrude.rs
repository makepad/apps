//! A planar profile extruded along a direction as given (any length): straight, by the
//! linear sweep, or drafted, by the taper extrusion, whose height's sign picks the side
//! of the profile's plane the direction points to.
//!
//! Not upstream: SolidCraft's extrude entry (the direction made unit, the drafted
//! profile checked to be one closed loop square to it). Deviations: none (no upstream
//! counterpart). No recursion.

use crate::curve::composite_curve::OffsetCornerType;
use crate::curve::curve::p3::compute_crvs_normal;
use crate::curve::curve::Curve;
use crate::curve::path::{closed_loop, profile_square_to};
use crate::error::{Result, SolidError};
use crate::geom::certified::{dot, unit, unit_error, Bounded};
use crate::geom::vector3d::Vec3;
use crate::kernel::Kernel;
use crate::sweep::api_brep::{create_linear_sweep, create_taper_extrude_along, TaperExtrude};

/// The operation name of every refusal of [`extrude`]'s own checks.
pub const OP: &str = "sweep::extrude::extrude";

/// A draft: its angle (degrees; the sign picks the side, as
/// [`create_taper_extrude_with_corner`](crate::sweep::api_brep::create_taper_extrude_with_corner) takes it) and its corner rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Draft {
    /// The angle in degrees.
    pub angle_deg: f64,
    /// How the walls meet at a corner.
    pub corner: OffsetCornerType,
}

/// The tolerances a drafted profile is checked with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtrudeTolerances {
    /// How far apart consecutive curves' ends (and the last's end and the first's
    /// start) may be for the profile to be one closed loop.
    pub loop_gap: f64,
    /// How far the profile may lie off the plane square to the direction, relative to
    /// its size (at least 1) ([`profile_square_to`]).
    pub parallel: f64,
}

/// `curves` extruded `distance` along `direction` (any length): straight without a
/// draft (the linear sweep), or drafted with one (the taper extrusion), capped at both
/// ends with `cap`. A drafted profile must be proved one closed loop (to
/// `tol.loop_gap`) lying in the plane square to the direction (every control point
/// within `tol.parallel` of the profile's size of it, [`profile_square_to`]); the height
/// is `distance` towards the side the direction points to, read from the sign of the
/// dot of [`compute_crvs_normal`]'s normal (as a given vector) with the direction, which
/// must be proved away from 0.
///
/// # Errors
///
/// `InvalidInput` (operation [`OP`]) for a direction without a usable length, a
/// distance not finite and positive, a drafted profile not proved one closed loop in
/// the plane square to the direction, or one whose normal is not proved along it; those of [`create_linear_sweep`],
/// [`compute_crvs_normal`] and [`create_taper_extrude_along`].
pub fn extrude(
    k: &mut Kernel,
    curves: &[Curve],
    direction: Vec3,
    distance: f64,
    draft: Option<Draft>,
    cap: bool,
    tol: &ExtrudeTolerances,
) -> Result<TaperExtrude> {
    let Some(dir) = unit(direction) else {
        return Err(SolidError::invalid_input(
            OP,
            "a direction without a usable length",
        ));
    };
    if !(distance.is_finite() && distance > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a distance not finite and positive",
        ));
    }
    let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
    let Some(draft) = draft else {
        return create_linear_sweep(k, &refs, dir, distance, cap).map(TaperExtrude::Solid);
    };
    if !closed_loop(k, curves, tol.loop_gap)?.is_yes() {
        return Err(SolidError::invalid_input(
            OP,
            "the profile is not proved one closed loop",
        ));
    }
    if !profile_square_to(curves, dir, tol.parallel)?.is_yes() {
        return Err(SolidError::invalid_input(
            OP,
            "the profile is not proved square to the direction",
        ));
    }
    // Only the side: the taper extrusion's own normal, made unit and taken as a given
    // vector, must be proved along the direction one way or the other (its dot with it
    // away from 0 by a half), so its sign is the side.
    let Some(normal) = compute_crvs_normal(k, curves).ok().and_then(unit) else {
        return Err(SolidError::invalid_input(OP, "the profile has no normal"));
    };
    let along = dot(normal, dir, unit_error(), unit_error());
    let away = Bounded {
        value: along.value.abs(),
        ..along
    };
    if !away.above(0.5).is_yes() {
        return Err(SolidError::invalid_input(
            OP,
            "the profile's normal is not along the direction",
        ));
    }
    let (height, side) = if along.value > 0.0 {
        (distance, dir)
    } else {
        (-distance, -dir)
    };
    // The direction is the extrusion's normal, given (#29562): worked out from the curves,
    // upstream's snaps one within about 11.5° of ±Z to ±Z.
    create_taper_extrude_along(
        k,
        &refs,
        side,
        height,
        draft.angle_deg,
        if cap { 3 } else { 0 },
        draft.corner,
    )
}

#[cfg(test)]
#[path = "extrude_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
