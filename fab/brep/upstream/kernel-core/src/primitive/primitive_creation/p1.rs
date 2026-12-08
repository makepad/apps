//! Primitive creation state, planar-path helpers and primitive entry points.
//!
//! Upstream: `source/SMLib/inc/SmPrimitiveCreation.h`,
//! `source/SMLib/src/SmPrimitiveCreation.cpp`.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`PrimitiveCreation`] | `SmPrimitiveCreation` |
//! | [`EntityMaps`] | the four `m_vMap*` members |
//! | [`PrimitiveCreation::init_entity_maps`] | `InitEntityMaps` |
//! | [`PrimitiveCreation::copy_entity_maps`] | `CopyEntityMaps` |
//! | [`find_pivot_point`] | `sm_FindPivotPoint` |
//! | [`extend_path_curves`] | `ExtendPathCurves` |
//! | [`position_profile_curves`] | `PositionProfileCurves` |
//! | [`offset_profile`] | static `OffsetProfile` |
//!
//! Deviations: owned curves and typed arena ids replace pointers. The four maps
//! use ordered maps; comparisons observe counts and lookups, never address hash order.
//! `CopyEntityMaps` copies FROM the primitive TO the sweep, despite its name.
//! `position_profile_curves` returns the first failed box, normal, evaluation or
//! placement status, where upstream ignores them (WR-632, #483).
//! Pivot selection and path extension return failed curve evaluations and extensions
//! (#483), where upstream ignores them and goes on with the unextended curve or an
//! undefined point. The `SetCanonical` of
//! an identity profile-normal frame is elided (it always succeeds upstream).
//! Placement is made in the whole path's own XY frame (WR-660); XY and straight paths keep upstream arithmetic.
//! No recursion. Primitive topology construction stops at the first unported
//! B-rep edit; it never fabricates faces from arena records.

mod boolean;
mod offset_profile;
mod primitives;

pub use offset_profile::offset_profile;
pub use primitives::{analytic_rotational_sweep, create_circle, create_rectangle, Boolean2d};

use std::collections::BTreeMap;

use crate::curve::curve::p2::Curve;
use crate::curve::curve::p3::compute_crvs_normal;
use crate::error::{EntityRef, Result};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent3d::Extent3d;
use crate::geom::geom_utility::p2::ContinuityType;
use crate::kernel::Kernel;
use crate::math::{Point3, Vec3};
use crate::nurbs::b_spline_curve::p1::BSplineCurve;
use crate::nurbs::b_spline_curve::p2::BoundingBoxRequest;
use crate::nurbs::crv_adv::p1::CurveEnd;
use crate::topology::RegionId;

/// Why the legacy profile placement finds no first curve on its path.
const NO_PATH_CURVE: &str =
    "the path has no first curve, though its normal was just computed from \
                             its curves, and an empty path gives no normal";
/// Why the path's start evaluation gives no point and tangent.
const NO_PATH_TANGENT: &str =
    "the path's first curve, evaluated at its start with one derivative, \
                               gave fewer than two vectors, though an evaluation gives the point \
                               and each derivative asked for";

/// Four topology associations of a primitive or topology sweep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntityMaps {
    /// Original entity to its translated counterpart.
    pub to_same: BTreeMap<EntityRef, EntityRef>,
    /// Original entity to the entity swept from it.
    pub to_higher: BTreeMap<EntityRef, EntityRef>,
    /// Translated entity to its original.
    pub from_same: BTreeMap<EntityRef, EntityRef>,
    /// Swept entity to its generating entity.
    pub from_lower: BTreeMap<EntityRef, EntityRef>,
}

/// Target region, tag and associations of `SmPrimitiveCreation`.
#[derive(Debug, Clone, Default)]
pub struct PrimitiveCreation {
    region: Option<RegionId>,
    tag_id: i64,
    /// Topology associations from the latest operation.
    pub maps: EntityMaps,
}

impl PrimitiveCreation {
    /// Constructor. `use_analytics` is unused upstream too.
    #[must_use]
    pub fn new(region: Option<RegionId>, tag_id: i64, _use_analytics: bool) -> Self {
        Self {
            region,
            tag_id,
            maps: EntityMaps::default(),
        }
    }

    /// The target region (`NULL` for the protected default constructor).
    #[must_use]
    pub const fn region(&self) -> Option<RegionId> {
        self.region
    }

    /// The caller's tag (`0` means no tagging).
    #[must_use]
    pub const fn tag_id(&self) -> i64 {
        self.tag_id
    }

    /// Change the target region (`Become`).
    pub fn become_region(&mut self, region: Option<RegionId>) {
        self.region = region;
    }

    /// Empty all four maps, retaining the region and tag.
    pub fn init_entity_maps(&mut self) {
        self.maps = EntityMaps::default();
    }

    /// Replace the sweep's maps with this primitive's maps (`CopyEntityMaps`).
    pub fn copy_entity_maps(&self, sweep: &mut EntityMaps) {
        sweep.clone_from(&self.maps);
    }
}

/// Join point of two links. Upstream compares squared distance with `tol`,
/// without squaring that tolerance; otherwise it returns the second curve's end.
/// Failed evaluations propagate before their outputs are compared or returned (#483;
/// upstream keeps the default undefined point).
pub fn find_pivot_point(first: &BSplineCurve, second: &BSplineCurve, tol: f64) -> Result<Point3> {
    let a = first.natural_interval();
    let b = second.natural_interval();
    let start1 = first.evaluate_point(a.min())?;
    let start2 = second.evaluate_point(b.min())?;
    if (start1 - start2).length_squared() < tol {
        return Ok(start2);
    }
    let end1 = first.evaluate_point(a.max())?;
    if (end1 - start2).length_squared() < tol {
        return Ok(start2);
    }
    second.evaluate_point(b.max())
}

fn evaluate_keep(curve: &BSplineCurve, t: f64, from_left: bool, out: &mut [Vec3; 2]) -> Result<()> {
    let values = curve.evaluate(t, 1, from_left, false)?;
    for (target, value) in out.iter_mut().zip(values) {
        *target = value;
    }
    Ok(())
}

fn extend(curve: &mut BSplineCurve, distance: f64, end: CurveEnd) -> Result<()> {
    if let Some(next) =
        curve.create_extended_curve_by_distance(distance, end, ContinuityType::G1)?
    {
        *curve = next;
    }
    Ok(())
}

/// Extend non-parallel path joins by arc length. The original input list stays
/// unchanged: each output replaces the local pointer upstream, while neighbours
/// are always read from the original list. The derivative buffers persist across
/// iterations, just as the two upstream stack arrays do. Failed evaluations and
/// extensions propagate (#483; upstream goes on with the curve unextended).
pub fn extend_path_curves(
    paths: &[BSplineCurve],
    closed: bool,
    periodic: bool,
    distance: f64,
) -> Result<Vec<BSplineCurve>> {
    let mut output = Vec::new();
    let mut before = [Vec3::UNDEF; 2];
    let mut after = [Vec3::UNDEF; 2];
    for (index, source) in paths.iter().enumerate() {
        let mut path = source.clone();
        if let Some(previous) = index.checked_sub(1).and_then(|i| paths.get(i)) {
            evaluate_keep(
                previous,
                previous.natural_interval().max(),
                true,
                &mut before,
            )?;
            evaluate_keep(&path, path.natural_interval().min(), false, &mut after)?;
            if !before
                .get(1)
                .copied()
                .unwrap_or(Vec3::UNDEF)
                .is_parallel_to(after.get(1).copied().unwrap_or(Vec3::UNDEF), 2.0)
            {
                extend(&mut path, distance, CurveEnd::Start)?;
            }
        } else if closed && !periodic {
            extend(&mut path, distance, CurveEnd::Start)?;
        }
        if let Some(next) = paths.get(index + 1) {
            evaluate_keep(&path, path.natural_interval().max(), true, &mut before)?;
            evaluate_keep(next, next.natural_interval().min(), false, &mut after)?;
            if !before
                .get(1)
                .copied()
                .unwrap_or(Vec3::UNDEF)
                .is_parallel_to(after.get(1).copied().unwrap_or(Vec3::UNDEF), 2.0)
            {
                extend(&mut path, distance, CurveEnd::End)?;
            }
        } else if closed && !periodic {
            extend(&mut path, distance, CurveEnd::End)?;
        }
        output.push(path);
    }
    Ok(output)
}

/// Copy and position a profile at the path start (`PositionProfileCurves`).
/// The tolerance is unused upstream. Copies are appended before transforming
/// the entire output list, including any entries supplied by the caller.
///
/// The first failing status of bounding boxes, profile normals, angles, path
/// evaluations, the two `SetCanonical` calls, the three transforms or
/// `MakeUnitOrthoVectors` is returned (not upstream, WR-632, #483, which ignores them);
/// the edits already made stay, and the partial axes are not used after a failed
/// `MakeUnitOrthoVectors`.
///
/// Paths with a plane outside
/// XY place the profile in that plane's frame at the path's start and map it back
/// (WR-660). Paths parallel to XY keep the exact legacy placement, with either normal,
/// and straight paths the legacy placement.
///
/// # Errors
///
/// The path-frame opt-in propagates failed frame evaluations and transforms.
/// Copy failures and unported callees propagate, and so do failures of the box,
/// normal, angle, evaluation, placement and transform calls, without rolling back
/// earlier edits.
pub fn position_profile_curves(
    k: &Kernel,
    profiles: &[Curve],
    tol: f64,
    path: &Curve,
    output: &mut Vec<Curve>,
) -> Result<()> {
    position_profile_curves_impl(k, profiles, tol, path, output, std::slice::from_ref(path))
}

pub(super) fn position_profile_curves_impl(
    k: &Kernel,
    profiles: &[Curve],
    tol: f64,
    path: &Curve,
    output: &mut Vec<Curve>,
    whole_path: &[Curve],
) -> Result<()> {
    // WR-660: perform the legacy placement in the whole path's own XY frame, one frame
    // for all its pieces. Both of its rotations use global axes; changing just the final
    // Y axis leaves the profile-normal rotation (and its roll) pose dependent.
    // No normal: a straight path does not determine a plane.
    if let Ok(normal) = compute_crvs_normal(k, whole_path) {
        // Preserve upstream arithmetic for paths in or parallel to XY,
        // regardless of the direction in which the path turns.
        if normal.x.abs() > crate::math::EFF_ZERO || normal.y.abs() > crate::math::EFF_ZERO {
            use crate::error::primitive::PrimitiveFailure;
            const OP: &str = "primitive::position_profile_curves";
            let Some(first) = whole_path.first() else {
                let why = NO_PATH_CURVE;
                return Err(crate::error::SolidError::primitive(
                    OP,
                    PrimitiveFailure::Defect { why },
                ));
            };
            let start = first.evaluate(k, first.natural_interval().min(), 1, true, true)?;
            let [origin, tangent, ..] = start.as_slice() else {
                let why = NO_PATH_TANGENT;
                return Err(crate::error::SolidError::primitive(
                    OP,
                    PrimitiveFailure::Defect { why },
                ));
            };
            let (origin, tangent) = (*origin, tangent.unitize()?);
            let x = tangent.cross(normal).unitize()?;
            let frame = Axis2Placement::new(origin, x, tangent);
            let inverse = frame.invert();
            let mut local_profiles = profiles.to_vec();
            for curve in &mut local_profiles {
                curve.transform(k, &inverse, None)?;
            }
            let mut local_path = path.clone();
            local_path.transform(k, &inverse, None)?;
            let mut local_output = output.clone();
            for curve in &mut local_output {
                curve.transform(k, &inverse, None)?;
            }
            position_profile_curves_legacy(
                k,
                &local_profiles,
                tol,
                &local_path,
                &mut local_output,
            )?;
            for curve in &mut local_output {
                curve.transform(k, &frame, None)?;
            }
            *output = local_output;
            return Ok(());
        }
    }
    position_profile_curves_legacy(k, profiles, tol, path, output)
}

fn position_profile_curves_legacy(
    k: &Kernel,
    profiles: &[Curve],
    _tol: f64,
    path: &Curve,
    output: &mut Vec<Curve>,
) -> Result<()> {
    let mut total = Extent3d::new();
    let mut bounds = Extent3d::new();
    for profile in profiles {
        let boxes = profile.calculate_bounding_box(
            k,
            &profile.natural_interval(),
            BoundingBoxRequest {
                normal: true,
                ..BoundingBoxRequest::default()
            },
            true,
        )?;
        if let Some(normal) = boxes.normal {
            bounds = normal;
        }
        total.add_point(bounds.min());
        total.add_point(bounds.max());
        // A failed Copy produces NULL upstream, then Transform dereferences it.
        output.push(profile.copy(k)?);
    }
    let mut translation = Axis2Placement::IDENTITY;
    translation.set_canonical(-total.mid(), Vec3::X, Vec3::Y)?;
    for curve in output.iter_mut() {
        curve.transform(k, &translation, None)?;
    }
    let normal = compute_crvs_normal(k, profiles)?;
    let mut orientation = Axis2Placement::IDENTITY;
    let angle = Vec3::X.angle_between(normal)?;
    orientation.rotate_about_axis(-angle, Vec3::X.cross(normal));
    for curve in output.iter_mut() {
        curve.transform(k, &orientation, None)?;
    }
    let start = path.evaluate(k, path.natural_interval().min(), 1, true, true)?;
    let origin = start.first().copied().unwrap_or(Vec3::UNDEF);
    let tangent = start.get(1).copied().unwrap_or(Vec3::UNDEF);
    let mut y = Vec3::Z.cross(tangent);
    if tangent.z.abs() > tangent.x.abs() && tangent.z.abs() > tangent.y.abs() {
        y = Vec3::Y;
    }
    // Not upstream (WR-632): a failed MakeUnitOrthoVectors is returned; upstream
    // ignores it and places the profiles with the partially written axes.
    let [x, y, _] = tangent.make_unit_ortho_vectors(Some(y))?;
    let mut placement = Axis2Placement::IDENTITY;
    placement.set_canonical(origin, x, y)?;
    for curve in output.iter_mut() {
        curve.transform(k, &placement, None)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "p1_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
