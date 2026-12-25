//! The surface validity checks (`AssertValid`): the base class `SmSurface` and its
//! virtual dispatch over the B-spline, plane, cone, cylinder, sphere, torus,
//! surface-of-revolution, surface-of-extrusion and curve-bounded overrides, with the predicates only
//! they use.
//!
//! Upstream: `source/SMLib/src/SmSurface.cpp`, `source/SMLib/src/SmBSplineSurface.cpp`,
//! `source/SMLib/src/SmNurbsSrf.cpp`, `source/SMLib/src/SmPlane.cpp`,
//! `source/SMLib/src/SmCone.cpp`, `source/SMLib/src/SmCylinder.cpp`,
//! `source/SMLib/src/SmSphere.cpp`, `source/SMLib/src/SmTorus.cpp`,
//! `source/SMLib/src/SmSurfOfRevolution.cpp`, `source/SMLib/src/SmSurfOfExtrusion.cpp`,
//! `source/SMLib/src/SmAxis2Placement.cpp`, `source/SMLib/src/SmCurveBoundedSurface.cpp`,
//! `source/SMLib/src/SmPointSet.cpp`, `source/SMLib/inc/SmAssertArray.h`.
//!
//! | Rust                                  | Upstream                                              |
//! |---------------------------------------|-------------------------------------------------------|
//! | [`Surface::assert_valid`]             | `SmSurface::AssertValid` (virtual)                    |
//! | [`Surface::assert_valid_with_face_context`] | `SmSurface::AssertValid` of a face's surface (`GetFace()` reached by its solves) |
//! | `surface_assert_valid` (private)      | `SmSurface::AssertValid`                              |
//! | `assert_test_surface1` .. `6` (private) | `sm_AssertTestSurface1`, `4`, `5`, `6`              |
//! | `b_spline_surface_assert_valid` (private) | `SmBSplineSurface::AssertValid`                   |
//! | `plane_assert_valid` (private)        | `SmPlane::AssertValid`                                |
//! | `cone_assert_valid` (private)         | `SmCone::AssertValid`                                 |
//! | `cylinder_assert_valid` (private)     | `SmCylinder::AssertValid`                             |
//! | `sphere_assert_valid` (private)       | `SmSphere::AssertValid`                               |
//! | `torus_assert_valid` (private)        | `SmTorus::AssertValid`                                |
//! | `surf_of_revolution_assert_valid` (private) | `SmSurfOfRevolution::AssertValid`               |
//! | `surf_of_extrusion_assert_valid` (private) | `SmSurfOfExtrusion::AssertValid`                 |
//! | `curve_bounded_surface_assert_valid` (private) | `SmCurveBoundedSurface::AssertValid`             |
//! | [`axis2_placement_assert_valid`]      | `SmAxis2Placement::AssertValid`                       |
//! | [`has_knot_multiplicity_greater_than_degree`] | `SmBSplineSurface::HasKnotMultiplicityGreaterThanDegree`, `sm_HasKnotMultiplicityGreaterThanDegree` |
//! | [`has_internal_pole`]                 | `SmBSplineSurface::HasInternalPole`                   |
//! | [`has_degenerate_control_point_row`]  | `SmBSplineSurface::HasDegenerateControlPointRow`      |
//! | `has_same_parameterization` (private) | `SmBSplineSurface::HasSameParameterization` (curve)   |
//! | [`grid_has_non_monotonic_points`]     | `SmPointGrid(...)`, `SmPointGrid::SetUpMonotonic`, `HasNonMonotonicPoints` |
//! | [`LEVEL_GIVEN`]                       | `SM_LEVEL_GIVEN`                                      |
//! | `wrapped` (private module)            | `SmOffsetSurface::AssertValid`, `SmSrfInVolume::AssertValid` |
//!
//! Deviations:
//! - **Closed control nets (#2683).** Both monotonicity walks compare their last
//!   direction with their first, completing the cycle upstream leaves open. The
//!   rounding-aware walk also closes across steps that carry no direction (WR-737).
//! - **Levels.** `level` is the `SmAssertTestLevel` value (`SM_LEVEL_0` .. `SM_LEVEL_2`,
//!   [`LEVEL_GIVEN`]). As the release build's report macros do, a test runs when
//!   `level >= ` its test level and `pTestRequests` is ignored; [`LEVEL_GIVEN`] skips
//!   the base-class calls but runs every test.
//! - **Report identities.** Reports name the surface by `key` (reporter and owner);
//!   the reporting type (`GetClassType()`, static) is the class whose method runs the
//!   test and the owner type string (`GetClassString()`, virtual) the surface's own
//!   class. The placement's reports (`m_vPosition.AssertValid`, its own object
//!   upstream) also name `key`: their reporting type differs, so they never collide
//!   with the surface's.
//! - **Context tests** (`SmSurfOfRevolution` 0, 1, `SmSurfOfExtrusion` 27 and
//!   `SmCurveBoundedSurface` 3..5) always
//!   hold: one kernel is the only context.
//! - **Generator owner** (`SmSurfOfRevolution` 14, `SmSurfOfExtrusion` 26): the
//!   generator is held by value, so it is owned by the surface unless its owner handle
//!   names another object. Upstream dereferences a missing generator there (and in
//!   `SmSurfOfExtrusion` 7 and 8); that is [`SolidError::InvalidInput`].
//! - **Angles** (`SmSurfOfExtrusion` 10, 12, 14, 16, 18, 20): a failed `AngleBetween`
//!   (a zero-length vector) is the angle `0` it writes, as upstream, which ignores its
//!   status. The `GlobalPropertyAnalysis` of tests 21 and 23 fails for a zero-length
//!   extrusion vector (its `LocalSolve` `SER`s the same `AngleBetween`); upstream
//!   ignores that status too and reads the solutions it reset on entry, so it is no
//!   solution found (`no_tangent_along`).
//! - **Warnings.** `SmBSplineSurface::AssertValid`'s repeated-end-control-point
//!   check only issues a `WARN`, so `HasRepeatedEndControlPoints` is not run.
//! - **Interior poles (WR-788).** Both knot walks decide from the active control
//!   points. Upstream's U-only Greville check can lie off the knot line and miss
//!   an iso span whose control points coincide exactly.
//! - **Undefined behaviour.** Index arithmetic of `HasInternalPole` that leaves the
//!   control net (unclamped knot vectors), the first/last polar angle of an empty
//!   table, missing iso boundaries and a continuity output `CalculateContinuities`
//!   never wrote are [`SolidError::InvalidInput`]. A failed `CalculateContinuities`
//!   (status ignored) answers the minimum continuity it had reached. In
//!   `SmSurfOfExtrusion::AssertValid` a `plane_point_distance` error is mapped to
//!   [`SolidError::InvalidInput`]: upstream would read `dDist` uninitialised there, which
//!   is unreachable, since `IsPlanar`'s normal is never longer than unit.
//! - **Statuses.** Upstream ignores the statuses of the evaluations and queries in
//!   these tests; the port propagates their errors (as `validation.rs` does; except
//!   the extrusion's `GlobalPropertyAnalysis`, see **Angles**), and a
//!   failed `MakeNurb` is ignored, as upstream.
//! - **Extrusion origin zero (WR-511, #1508).** Test 8 point-solves the origin with
//!   `SM_EFF_ZERO * (1 + origin.max_dimension())`, where upstream uses an unscaled
//!   `SM_EFF_ZERO`; that solve only.
//! - **Extrusion rounding.** Tests 5 and 9 allow the same zero at their own points, where
//!   upstream's limits do not know the coordinates: test 5 as an angle of the generator
//!   (`arc_angle_rounding`), test 9 as the distance it is.
//! - `SmSTEPSurface` has no override and runs the base check.
//! - **Contained checks.** Curve-bounded basis checks carry an explicit nesting
//!   counter bounded by `MAX_GEOMETRY_NESTING` (32; fixtures reach at most 3).
//!   Contained report keys are assigned in traversal order, distinct from the root
//!   even when its key is `u64::MAX`; callers accumulating checks can supply a
//!   contained-key resolver when accumulating independent geometry checks.
//!   Boundary curves are exact evaluation copies
//!   for the existing mutable virtual curve validator; lazily made NURBs on those
//!   copies are not retained by this const surface check.
//! - **Curve-bounded labels.** Upstream declares a six-entry table but omits this
//!   class from `SM_GetAssertLabelList`: failed test 0 uses the one-entry default
//!   table, and a failed test 1..5 with a report list reads past it. The port keeps
//!   that lookup for test 0 and labels tests 1..5 from the class's own table
//!   (`labels::CURVE_BOUNDED_SURFACE`, UB-273). With no report list,
//!   failed boundary checks return false normally, as upstream. At levels 0..2,
//!   the inherited base continuity test reads an unwritten output: this class uses
//!   the generic failing `GetKnots`. Continuities that cannot be computed fail test 4
//!   (WR-663, as the fork); `LEVEL_GIVEN` skips that base call.
//! - **Wrapping surfaces.** `SmOffsetSurface` and `SmSrfInVolume` are in the `wrapped`
//!   submodule (its own deviations); the latter calls `Volume::assert_valid`.
//! - **Face context.** Upstream's solves reach a face-owned surface's face through the
//!   surface (`smsurf_GetSurfaceCache` and `GetFace()`). The port's surfaces cannot,
//!   so a check of a face's surface takes the caller's face-aware cache context
//!   ([`Surface::assert_valid_with_face_context`]) and the solves of this surface
//!   (`SmOffsetSurface` test 2) run through it; contained surfaces (bases, a basis)
//!   are not face-owned and run without it.
//! - **Recursion.** A surface in a volume also recurses (into its base surface), after
//!   checking its owned geometry nests at most `MAX_GEOMETRY_NESTING` (32) deep.

use crate::math::det;
use std::borrow::Cow;
use std::collections::BTreeSet;

use crate::curve::curve::p1::GlobalPointSolveOptions;
use crate::curve::curve::p2::TANGENT_FIELD_TYPE;
use crate::curve::curve::p7::PropertyAnalysisOptions;
use crate::curve::curve::{Curve, CurveKind, CurvePropertyType};
use crate::error::nurbs::NurbsFailure;
use crate::error::{ignore_status, Result, SolidError};
use crate::geom::a_object;
use crate::geom::assert_array::labels::{
    AXIS2_PLACEMENT_TYPE, B_SPLINE_SURFACE_TYPE, CONE_TYPE, CRV_ON_SURF_TYPE, CYLINDER_TYPE,
    FACE_TYPE, OFFSET_SURFACE_TYPE, PLANE_TYPE, SPHERE_TYPE, SRF_IN_VOLUME_TYPE, SURFACE_TYPE,
    SURF_OF_EXTRUSION_TYPE, SURF_OF_REVOLUTION_TYPE, TORUS_TYPE, TORUS_WITH_SPINDLE_APEX,
};
use crate::geom::assert_array::{
    assert_label_list, AssertArray, AssertReport, AssertReportLabel, ObjectKey, ReportSpec,
};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::extent3d::Extent3d;
use crate::geom::geom_utility::p1::{line_point_distance, plane_point_distance};
use crate::geom::geom_utility::p2::ContinuityType;
use crate::geom::global_solver::{SolutionRequested, SolverOperation};
use crate::geom::solution_array::{OperandObject, SolutionType};
use crate::geom::tol::{
    approx_tol3d, approx_tol_3d, are_same, are_same_to_tol, contact_reach, is_degenerate_curve,
    is_zero, is_zero_to_tol, tol3d, xsect_tol_3d_from_zones, zone_tol_3d, zone_tol_3d_of_curve,
    SmallTopoType, ANG_TOL_DEG, ZONE_TOL_3D,
};
use crate::geom::vector3d::asin as sm_asin;
use crate::kernel::Kernel;
use crate::math::{
    max2, min2, rad_to_deg, Point2, Point3, Vec3, EFF_ZERO, EFF_ZERO_DEG, EFF_ZERO_RAD,
    EFF_ZERO_SQ, EFF_ZERO_SQRT, PI, UNDEF_DOUBLE,
};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::p1::ControlPointNet;
use crate::nurbs::b_spline_surface::{BSplineSurface, SurfParamType};
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
use crate::nurbs::knots::{KnotVector, Side};
use crate::nurbs::math::{gamma, UNIT};
use crate::surface::cone::Cone;
use crate::surface::plane::Plane;
use crate::surface::sphere::Sphere;
use crate::surface::surf_of_extrusion::{CurveOrientType, SurfOfExtrusion};
use crate::surface::surf_of_revolution::SurfOfRevolution;
use crate::surface::torus::Torus;

use crate::topology::brep_cache::CacheObject;

use super::p1::SurfaceSolveContext;
use super::p2::{CURVE_BOUNDED_SURFACE_TYPE, MAX_GEOMETRY_NESTING};
use super::{Surface, SurfaceKind};

mod wrapped;

/// `SM_LEVEL_GIVEN`: run the tests of the called class only (base classes skipped).
pub const LEVEL_GIVEN: u8 = 4;

const OP: &str = "surface::surface::assert_valid";

/// `SmBoolean` reports go out with an undefined tolerance and value.
const UNDEF: f64 = UNDEF_DOUBLE;

fn invalid(reason: &'static str) -> SolidError {
    SolidError::invalid_input(OP, reason)
}

/// The report state of one `AssertValid` run: the list (`pAList`), the surface's
/// identity, the level and the surface's class name (`GetClassString()`).
struct Reporter<'a> {
    list: Option<&'a mut AssertArray>,
    key: ObjectKey,
    level: u8,
    class_string: &'static str,
    /// The face-aware cache context of a face's surface and the handle naming the
    /// surface in it (see the module docs, **Face context**); `None` for a surface
    /// without face.
    face: Option<FaceSolve<'a>>,
}

/// The caller's face-aware cache context and the handle of the checked surface in it.
type FaceSolve<'a> = (
    &'a mut (dyn SurfaceSolveContext<CacheObject> + 'a),
    CacheObject,
);

impl Reporter<'_> {
    /// Whether the base-class call runs (`eTestLevel != SM_LEVEL_GIVEN`).
    fn bases(&self) -> bool {
        self.level != LEVEL_GIVEN
    }

    /// `SM_ASSERT_OBJ_VALUE_REPORT` / `SM_ASSERT_OBJ_BOOLEAN_REPORT` (release build):
    /// a test at `test_level` is skipped (passes) when `level < test_level`; a failed
    /// one adds a report of check `test` of class `class` (owner type `owner_type`,
    /// owner string `owner_string`) with `tol` and `val`.
    #[allow(clippy::too_many_arguments)]
    fn report_as(
        &mut self,
        class: i64,
        owner_type: i64,
        owner_string: &'static str,
        test: u64,
        test_level: u8,
        passed: bool,
        tol: f64,
        val: f64,
    ) -> Result<bool> {
        let labels = assert_label_list(class, 0);
        self.report_from(
            labels,
            class,
            owner_type,
            owner_string,
            test,
            test_level,
            passed,
            tol,
            val,
        )
    }

    /// [`Reporter::report_as`] with check `test` labelled from `labels` (not upstream:
    /// an opt-in check reporting from its class's extended table,
    /// [`AssertReport::with_labels`]).
    #[allow(clippy::too_many_arguments)]
    fn report_from(
        &mut self,
        labels: &'static [AssertReportLabel],
        class: i64,
        owner_type: i64,
        owner_string: &'static str,
        test: u64,
        test_level: u8,
        passed: bool,
        tol: f64,
        val: f64,
    ) -> Result<bool> {
        if self.level < test_level || passed {
            if let Some(l) = self.list.as_deref_mut() {
                l.set_last_add(false);
            }
            return Ok(true);
        }
        if let Some(l) = self.list.as_deref_mut() {
            let spec = ReportSpec {
                reporter: Some(self.key),
                test_index: test,
                test_class: class,
                owner: Some(self.key),
                owner_type,
                owner_type_string: Some(owner_string),
                other: None,
                other_type: 0,
                other_type_string: Some("NULL"),
                tol3d: tol3d(tol),
                value: val,
                list_index: 0,
                message: None,
            };
            l.add_unique_delete_duplicate(AssertReport::with_labels(spec, labels)?);
        }
        Ok(false)
    }

    /// [`Reporter::report_as`] about the surface (`SM_ASSERT_VALUE_REPORT` /
    /// `SM_ASSERT_BOOLEAN_REPORT` in the method of class `class`).
    fn report(
        &mut self,
        class: i64,
        test: u64,
        test_level: u8,
        passed: bool,
        tol: f64,
        val: f64,
    ) -> Result<bool> {
        let s = self.class_string;
        self.report_as(class, class, s, test, test_level, passed, tol, val)
    }
}

/// Per-call identities and depth for checks on owned geometry. No addresses or
/// global state participate in the identities of reports.
struct ContainedChecks<'a> {
    allocate: &'a mut dyn FnMut(u64) -> Result<ObjectKey>,
    root: ObjectKey,
    assigned: BTreeSet<ObjectKey>,
    ordinal: u64,
    depth: usize,
}

impl ContainedChecks<'_> {
    fn key(&mut self) -> Result<ObjectKey> {
        self.ordinal = self
            .ordinal
            .checked_add(1)
            .ok_or_else(|| invalid("contained report key space exhausted"))?;
        let key = (self.allocate)(self.ordinal)?;
        if key == self.root || !self.assigned.insert(key) {
            return Err(invalid(
                "contained report key duplicates another geometry key",
            ));
        }
        Ok(key)
    }
}

impl Surface {
    /// `AssertValid` (virtual, `SM_NO_WALK`; the walk argument is unused by every
    /// surface): the checks of this surface's class and, unless `level` is
    /// [`LEVEL_GIVEN`], of its base classes, reporting failures about the surface
    /// `key` into `list`. Returns `true` when every test that ran passed.
    ///
    /// # Errors
    ///
    /// [`SolidError::Unported`] for the surface kinds with their own unported check
    /// (curve bounded) and from callees; the
    /// errors of the evaluations and queries the tests run (statuses upstream
    /// ignores); [`SolidError::InvalidInput`] where upstream's behaviour is undefined
    /// (see the module docs).
    /// For a compound surface, contained keys are `key + ordinal` (wrapping),
    /// in traversal order. Reserve that range when accumulating independent checks,
    /// or use [`Surface::assert_valid_with_keys`] with the caller's identity map.
    pub fn assert_valid(
        &self,
        k: &Kernel,
        list: Option<&mut AssertArray>,
        level: u8,
        key: ObjectKey,
    ) -> Result<bool> {
        self.assert_valid_with_keys(k, list, level, key, &mut |ordinal| {
            Ok(ObjectKey(key.0.wrapping_add(ordinal)))
        })
    }

    /// Runs [`Surface::assert_valid`] with identities for contained geometry.
    ///
    /// `contained_key` receives each contained object's one-based traversal ordinal.
    /// It must return a distinct key for each ordinal, separate from `key` and the
    /// keys of other objects in the accumulating report list. Repeated checks of
    /// the same surface should resolve an ordinal to the same key. A curve's
    /// embedded polar converter also reserves an ordinal.
    ///
    /// # Errors
    ///
    /// Those of [`Surface::assert_valid`], the key callback, or `InvalidInput` for
    /// a repeated contained key or input-driven validity nesting deeper than 32.
    pub fn assert_valid_with_keys(
        &self,
        k: &Kernel,
        list: Option<&mut AssertArray>,
        level: u8,
        key: ObjectKey,
        contained_key: &mut dyn FnMut(u64) -> Result<ObjectKey>,
    ) -> Result<bool> {
        let mut walk = ContainedChecks {
            allocate: contained_key,
            root: key,
            assigned: BTreeSet::new(),
            ordinal: 0,
            depth: 0,
        };
        self.assert_valid_with_walk(k, list, level, key, &mut walk, None)
    }

    /// [`Surface::assert_valid_with_keys`] of a face's surface: the solves of the
    /// checks (`SmOffsetSurface` test 2's self-intersection) build their caches
    /// through `context`, in which `handle` names this surface, so they reach the
    /// face that owns it (upstream's `GetFace()`).
    ///
    /// # Errors
    ///
    /// Those of [`Surface::assert_valid_with_keys`] and of the context's cache
    /// preparation.
    pub fn assert_valid_with_face_context(
        &self,
        k: &Kernel,
        list: Option<&mut AssertArray>,
        level: u8,
        key: ObjectKey,
        contained_key: &mut dyn FnMut(u64) -> Result<ObjectKey>,
        context: &mut dyn SurfaceSolveContext<CacheObject>,
        handle: CacheObject,
    ) -> Result<bool> {
        let mut walk = ContainedChecks {
            allocate: contained_key,
            root: key,
            assigned: BTreeSet::new(),
            ordinal: 0,
            depth: 0,
        };
        self.assert_valid_with_walk(k, list, level, key, &mut walk, Some((context, handle)))
    }

    fn assert_valid_with_walk<'a>(
        &self,
        k: &Kernel,
        list: Option<&'a mut AssertArray>,
        level: u8,
        key: ObjectKey,
        walk: &mut ContainedChecks<'_>,
        face: Option<FaceSolve<'a>>,
    ) -> Result<bool> {
        if walk.depth > MAX_GEOMETRY_NESTING {
            return Err(invalid("contained surface validity nesting exceeds 32"));
        }
        let mut r = Reporter {
            list,
            key,
            level,
            class_string: self.class_string(),
            face,
        };
        match self.kind() {
            SurfaceKind::BSpline(_)
            | SurfaceKind::ProceduralBlend(_)
            | SurfaceKind::BallPatch(_) => b_spline_surface_assert_valid(k, self, &mut r),
            SurfaceKind::Plane(_) => plane_assert_valid(k, self, &mut r),
            SurfaceKind::Cone(c) if c.is_cylinder_class() => cylinder_assert_valid(k, self, &mut r),
            SurfaceKind::Cone(_) => cone_assert_valid(k, self, &mut r),
            SurfaceKind::Sphere(_) => sphere_assert_valid(k, self, &mut r),
            SurfaceKind::Torus(_) => torus_assert_valid(k, self, &mut r),
            SurfaceKind::SurfOfRevolution(_) => surf_of_revolution_assert_valid(k, self, &mut r),
            SurfaceKind::Step(_) => surface_assert_valid(k, self, &mut r),
            SurfaceKind::CurveBounded(_) => {
                curve_bounded_surface_assert_valid(k, self, &mut r, walk)
            }
            SurfaceKind::SrfInVolume(_) => wrapped::srf_in_volume_assert_valid(k, self, &mut r),
            SurfaceKind::OffsetSurface(_) => wrapped::offset_surface_assert_valid(k, self, &mut r),
            SurfaceKind::SurfOfExtrusion(_) => surf_of_extrusion_assert_valid(k, self, &mut r),
        }
    }
}

/// `SmCurveBoundedSurface::AssertValid`, retaining the order of the contained
/// checks and the separate context reports. Its declared label table is not used
/// by upstream's global label dispatcher; `Reporter` uses the same default table.
fn curve_bounded_surface_assert_valid(
    k: &Kernel,
    s: &Surface,
    r: &mut Reporter<'_>,
    walk: &mut ContainedChecks<'_>,
) -> Result<bool> {
    let SurfaceKind::CurveBounded(bounded) = s.kind() else {
        return Err(invalid(
            "curve-bounded validity requires a curve-bounded surface",
        ));
    };
    let mut rtn = if r.bases() {
        surface_assert_valid(k, s, r)?
    } else {
        true
    };

    let basis_key = walk.key()?;
    let depth = walk.depth;
    walk.depth = depth + 1;
    let basis_result = bounded.basis().assert_valid_with_walk(
        k,
        r.list.as_deref_mut(),
        r.level,
        basis_key,
        walk,
        None,
    );
    walk.depth = depth;
    let basis_ok = basis_result?;
    rtn &= curve_bounded_report(r, 0, basis_ok)?;
    // Every owned value is evaluated through the same kernel context.
    rtn &= curve_bounded_report(r, 3, true)?;

    for (curves, test, context_test) in [
        (bounded.boundaries_3d(), 1, 4),
        (bounded.boundaries_uv(), 2, 5),
    ] {
        for curve in curves {
            let key = walk.key()?;
            let polar_key = walk.key()?;
            let mut curve = curve.clone_for_evaluation()?;
            let ok = crate::topology::brep::validation::standalone_curve_assert_valid(
                k,
                &mut curve,
                r.list.as_deref_mut(),
                r.level,
                key,
                polar_key,
            )?;
            rtn &= curve_bounded_report(r, test, ok)?;
            rtn &= curve_bounded_report(r, context_test, true)?;
        }
    }
    Ok(rtn)
}

/// `SM_ASSERT_BOOLEAN_REPORT(test, SM_LEVEL_0, passed)` of `SmCurveBoundedSurface`.
/// Upstream's label lookup gives the class [`DEFAULT`](crate::geom::assert_array::labels::DEFAULT),
/// one entry long: test 0 is labelled from it, as upstream; a later test, which upstream
/// reads past its end, takes its label from the class's own
/// `sAssertCurveBoundedSurface_list` (not upstream).
fn curve_bounded_report(r: &mut Reporter<'_>, test: u64, passed: bool) -> Result<bool> {
    let upstream = assert_label_list(CURVE_BOUNDED_SURFACE_TYPE, 0);
    if usize::try_from(test).is_ok_and(|t| t < upstream.len()) {
        return r.report(CURVE_BOUNDED_SURFACE_TYPE, test, 0, passed, UNDEF, UNDEF);
    }
    let class_string = r.class_string;
    r.report_from(
        crate::geom::assert_array::labels::CURVE_BOUNDED_SURFACE,
        CURVE_BOUNDED_SURFACE_TYPE,
        CURVE_BOUNDED_SURFACE_TYPE,
        class_string,
        test,
        0,
        passed,
        UNDEF,
        UNDEF,
    )
}

// ---- SmSurface ----------------------------------------------------------------------

/// `SmSurface::AssertValid`.
fn surface_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    // check base class validity
    let mut rtn = true;

    // call the base class AssertValid
    rtn &= if r.bases() {
        a_object::assert_valid(false)
    } else {
        true
    };

    /*  0 */
    // check type of SmSurface::m_pOwner
    let owner_ok = s.owner().is_none_or(|o| {
        matches!(
            o.type_code,
            FACE_TYPE
                | OFFSET_SURFACE_TYPE
                | CRV_ON_SURF_TYPE
                | TANGENT_FIELD_TYPE
                | SRF_IN_VOLUME_TYPE
        )
    });
    rtn &= r.report(SURFACE_TYPE, 0, 0, owner_ok, UNDEF, UNDEF)?;

    /*  1 */
    // Surface Su and Sv Tangents in at least one corner are parallel (SM_EFF_ZERO_DEG)
    let (ok1, tol1, val1) = assert_test_surface1(k, s)?;
    rtn &= r.report(SURFACE_TYPE, 1, 0, ok1, tol1, val1)?;

    /*  2 */
    // Point size measures the control net in model units, as in the B-spline check.
    let tol_3d = ZONE_TOL_3D / 10.0;
    let degen_point = s.is_degenerate_point(k, tol_3d, None)?;
    rtn &= r.report(SURFACE_TYPE, 2, 0, !degen_point, tol_3d, UNDEF)?;

    /*  3 */
    // Surface should not degenerate into a curve
    let degen_curve = s.is_degenerate_curve(k, EFF_ZERO_DEG, None, tol_3d)?;
    rtn &= r.report(SURFACE_TYPE, 3, 0, !degen_curve, EFF_ZERO_DEG, UNDEF)?;

    /*  4 */
    // Surface should not contain a G1 or C0 discontinuity (run at every level)
    let ok4 = assert_test_surface4(k, s)?;
    let level = r.level;
    rtn &= r.report(SURFACE_TYPE, 4, level, ok4, UNDEF, UNDEF)?;

    /*  5 */
    // NonSingular Surface approximates a Singular Surface
    let ok5 = assert_test_surface5(k, s)?;
    rtn &= r.report(SURFACE_TYPE, 5, 0, ok5, UNDEF, UNDEF)?;

    /*  6 */
    // Open surface has G0 discontinuities
    let ok6 = assert_test_surface6(k, s)?;
    rtn &= r.report(SURFACE_TYPE, 6, 0, ok6, UNDEF, UNDEF)?;

    // all done
    Ok(rtn)
}

/// `sm_AssertTestSurface1`: no natural corner is a flat corner to `SM_ANG_TOL_DEG`
/// (`!HasFlatCorners`), with the report tolerance and value.
fn assert_test_surface1(k: &Kernel, s: &Surface) -> Result<(bool, f64, f64)> {
    let rtn = s.flat_corners(k, ANG_TOL_DEG, false)?.flags == 0;
    Ok((rtn, ANG_TOL_DEG, UNDEF_DOUBLE))
}

/// `sm_AssertTestSurface4`: at least G1 across every knot in both directions.
fn assert_test_surface4(k: &Kernel, s: &Surface) -> Result<bool> {
    // Surface continuities across U and V knots
    // (continuities that cannot be computed fail the test, as the fork does, WR-663,
    // tangency-labs/smlib 21dcf69: `None`)
    let cont = |dir| -> Result<Option<ContinuityType>> {
        let mut reached = None;
        match s.calculate_continuities_reached(k, dir, &mut reached) {
            Ok((c, _)) => Ok(Some(c)),
            Err(e) if e.is_unported_or_cancelled() => Err(e),
            Err(_) => Ok(None),
        }
    };
    let Some(cont_u) = cont(SurfParamType::U)? else {
        return Ok(false);
    };
    let Some(cont_v) = cont(SurfParamType::V)? else {
        return Ok(false);
    };

    // Good Surfaces have at least G1 continuity across every knot IsoParam curve
    let g1 = ContinuityType::G1 as i32;
    Ok(cont_u as i32 >= g1 && cont_v as i32 >= g1)
}

/// `sm_AssertTestSurface5`: no side is approximately singular without being singular.
fn assert_test_surface5(k: &Kernel, s: &Surface) -> Result<bool> {
    let sing = s.get_singularities(k, false, false)?;

    // valid when surface has no ApproxSingularities (ULONG subtraction)
    Ok(sing.approx_singular.wrapping_sub(sing.singular) == 0)
}

/// `SmTol::GetApproxTol3d(pSurface)`: half the zone tolerance of the surface's face,
/// else of the system.
pub(crate) fn surface_approx_tol(k: &Kernel, s: &Surface) -> Result<f64> {
    if let Some(zone) = s.face_zone_tol_3d()? {
        return Ok(approx_tol3d(k, 0.5 * zone));
    }
    Ok(approx_tol_3d(k, SmallTopoType::NormalSize))
}

/// `sm_AssertTestSurface6`: an open surface's opposite natural boundaries are not
/// partially coincident.
fn assert_test_surface6(k: &Kernel, s: &Surface) -> Result<bool> {
    // Locals
    let a_tol = surface_approx_tol(k, s)?;

    // Compare opposite boundaries for overlap
    // U direction 1st pass, V dir second.
    for dir in [SurfParamType::U, SurfParamType::V] {
        // boundaries that cannot be built or compared fail the test
        if opposite_boundaries_coincide(k, s, dir, a_tol)? != Some(false) {
            return Ok(false);
        }
    }

    // Good Surfaces are closed or don't have a non-seam closure
    Ok(true)
}

/// Test #6 ([`Surface::assert_valid`]) in one direction, with `a_tol` the approximation
/// tolerance of `s`'s face (`SmTol::GetApproxTol3d`): whether `s`'s opposite natural
/// boundaries in `dir` coincide over a range (`Some(true)`, a failure of the test), or the
/// surface is closed in `dir`, a boundary degenerate or the two apart (`Some(false)`), or
/// the boundaries could not be built or compared (`None`, which fails the test as well).
///
/// # Errors
///
/// Those of the domain, closure and degeneracy queries; an unported or cancelled boundary
/// build or comparison; `InvalidInput` where no boundaries are given.
pub(crate) fn opposite_boundaries_coincide(
    k: &Kernel,
    s: &Surface,
    dir: SurfParamType,
    a_tol: f64,
) -> Result<Option<bool>> {
    // Okay if the surface is closed
    let domain = s.natural_uv_domain_with_nurb(k)?;
    let (closed, _) = s.is_closed(k, &domain, dir, None, false)?;
    if closed {
        return Ok(Some(false));
    }

    // Get iso parameter boundaries
    // (a failed CreateIsoBoundaries leaves the curves uninitialised upstream;
    // boundaries that cannot be built or compared fail the test, as the fork does,
    // WR-663, tangency-labs/smlib 21dcf69)
    let (crv1, crv2) = match s.create_iso_boundaries(k, dir, a_tol) {
        Ok(Some(c)) => c,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
        _ => {
            return Err(invalid(
                "no iso boundaries (upstream reads uninitialised curves)",
            ))
        }
    };

    if crv1.is_degenerate(k, EFF_ZERO, None)? || crv2.is_degenerate(k, EFF_ZERO, None)? {
        return Ok(Some(false));
    }

    // Look for partial coincidence or G0 discontinuous
    let x_tol = xsect_tol_3d_from_zones(
        k,
        zone_tol_3d_of_curve(k, &crv1)?,
        zone_tol_3d_of_curve(k, &crv2)?,
    );
    let ivl1 = crv1.natural_interval();
    let ivl2 = crv2.natural_interval();
    let found = match crv1.global_coincidence_checker(
        k,
        &ivl1,
        &crv2,
        &ivl2,
        x_tol,
        true,
        [
            Some(OperandObject::Curve(0, ivl1)),
            Some(OperandObject::Curve(1, ivl2)),
        ],
    ) {
        Ok(f) => f,
        Err(e) if !e.is_unported_or_cancelled() => return Ok(None),
        Err(e) => return Err(e),
    };

    // Range of Values implies G0 discontinuous non-seam closure of surface
    Ok(Some(found.solutions.iter().any(|sol| {
        sol.solution_type == SolutionType::RangeOfValues
    })))
}

// ---- SmBSplineSurface ---------------------------------------------------------------

/// The `SmBSplineSurface` part of a surface derived from it, as it is now (no NURB is
/// made); `None` for the other kinds.
fn b_spline_part(s: &Surface) -> Option<&BSplineSurface> {
    match s.kind() {
        SurfaceKind::BSpline(b) => Some(b),
        SurfaceKind::Plane(p) => Some(p.base()),
        SurfaceKind::Cone(c) => Some(c.rev().base()),
        SurfaceKind::Sphere(sp) => Some(sp.base().base()),
        SurfaceKind::Torus(t) => Some(t.base().base()),
        SurfaceKind::SurfOfRevolution(sr) => Some(sr.base()),
        SurfaceKind::SurfOfExtrusion(e) => Some(e.base()),
        // (the fork's SmProceduralBlend inherits SmBSplineSurface::AssertValid: its net)
        SurfaceKind::ProceduralBlend(pb) => Some(pb.net()),
        // (the fork's SmBallPatch inherits SmBSplineSurface::AssertValid: its net)
        SurfaceKind::BallPatch(bp) => Some(bp.net()),
        _ => None,
    }
}

/// `m_pNurb != NULL` of the `SmBSplineSurface` part, as it is now.
fn has_nurb(s: &Surface) -> bool {
    b_spline_part(s).is_some_and(|b| b.gw_nurb().is_some())
}

/// `MakeNurb` of a surface without NURB (`SM_CONST_CAST`; status ignored), then the
/// `SmBSplineSurface` part.
fn make_nurb<'a>(k: &Kernel, s: &'a Surface) -> Result<Option<Cow<'a, BSplineSurface>>> {
    Ok(match s.kind() {
        SurfaceKind::Plane(p) => Some(p.base_for_query()),
        SurfaceKind::BSpline(b) => Some(Cow::Borrowed(b)),
        _ => {
            if !has_nurb(s) {
                s.kind_with_nurb(k)?;
            }
            b_spline_part(s).map(Cow::Borrowed)
        }
    })
}

/// (not upstream) Whether `s` fails `SmBSplineSurface` test #2 as [`Surface::assert_valid`]
/// runs it: degree + 1 control points of a span of its net coincident within the test's
/// tolerance, `ZONE_TOL_3D / 10` ([`has_internal_pole`]). A surface whose net is one point or
/// one curve (where the test is not run) never fails it.
///
/// # Errors
///
/// Those of the NURB's making, the degeneracy tests and [`has_internal_pole`].
pub(crate) fn fails_internal_pole_test(k: &Kernel, s: &Surface) -> Result<bool> {
    let Some(part) = make_nurb(k, s)? else {
        return Ok(false);
    };
    let tol = ZONE_TOL_3D / 10.0;
    if s.is_degenerate_point(k, tol, None)? || s.is_degenerate_curve(k, EFF_ZERO_DEG, None, tol)? {
        return Ok(false);
    }
    has_internal_pole(k, s, &part, tol)
}

/// `SmBSplineSurface::AssertValid`.
fn b_spline_surface_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    let mut rtn = true;

    rtn &= if r.bases() {
        surface_assert_valid(k, s, r)?
    } else {
        true
    };

    let part = make_nurb(k, s)?.ok_or_else(|| invalid("not an SmBSplineSurface"))?;
    let has = part.gw_nurb().is_some();

    /*  0 */
    // m_pNurb can't be non-NULL"
    rtn &= r.report(B_SPLINE_SURFACE_TYPE, 0, 0, has, UNDEF, UNDEF)?;

    /*  1 */
    // Knot multiplicity too high
    let high = has_knot_multiplicity_greater_than_degree(&part)?;
    rtn &= r.report(B_SPLINE_SURFACE_TYPE, 1, 0, !high, EFF_ZERO, UNDEF)?;

    let tol = ZONE_TOL_3D / 10.0; // gwc: need a real tolerance here - this one is just made up.

    let degen_point = s.is_degenerate_point(k, ZONE_TOL_3D / 10.0, None)?;
    let mut degen_curve = false;
    let mut internal_pole = false;
    let mut degen_row = false;

    if !degen_point {
        degen_curve = s.is_degenerate_curve(k, EFF_ZERO_DEG, None, ZONE_TOL_3D / 10.0)?;
        if !degen_curve {
            /*  2 */
            // Surfaces may not have internal poles caused by sets of coincident CPts
            internal_pole = has_internal_pole(k, s, &part, tol)?;
            rtn &= r.report(B_SPLINE_SURFACE_TYPE, 2, 0, !internal_pole, tol, UNDEF)?;

            if !internal_pole {
                /*  3 */
                // Surface has an internal degenerate row or column of control points
                degen_row = has_degenerate_control_point_row(&part, tol)?;
                rtn &= r.report(B_SPLINE_SURFACE_TYPE, 3, 0, !degen_row, tol, UNDEF)?;
            }

            /*  4 */
            // (repeated end control point rows only WARN: not run, see the module docs)
        }
    }

    /*  5 */
    // when surface is not degenerate - check for Planar Control Net that doubles back on itself
    if !degen_point && !degen_curve && !internal_pole && !degen_row {
        let non_monotonic = net_doubles_back(k, s, &part, tol)?;
        rtn &= r.report(B_SPLINE_SURFACE_TYPE, 5, 0, !non_monotonic, UNDEF, UNDEF)?;
    }

    Ok(rtn)
}

/// The question of `SmBSplineSurface` test #5, asked of a surface the test runs on (its net
/// neither one point nor one curve, without internal pole or degenerate row): whether its
/// control net `part` doubles back on itself, a row or column turning back by more than 170
/// degrees between neighbouring steps, where knots inserted into an open net do not certify
/// it monotone after all ([`certify_monotone_net`]) and the surface is not proved to lie over
/// a plane without folding ([`certify_over_plane`]).
fn net_doubles_back(k: &Kernel, s: &Surface, part: &BSplineSurface, tol: f64) -> Result<bool> {
    let uv_domain = s.natural_uv_domain_with_nurb(k)?;
    let (closed_row, _) = s.is_closed(k, &uv_domain, SurfParamType::U, Some(tol), false)?;
    let (closed_col, _) = s.is_closed(k, &uv_domain, SurfParamType::V, Some(tol), false)?;
    let net = part.control_point_net()?;

    // (bClosedRow is passed as the grid's bClosedCol and bClosedCol as its
    // bClosedRow, as upstream)
    // a step within the rounding of the two control points it is between is no step;
    // upstream's monotonicity pass skips a step only below an absolute SM_EFF_ZERO,
    // which one ulp of a coordinate is above past about 8192 mm from the origin, so
    // it reads a collapsed pole row carrying one ulp of noise as a zigzag that
    // reverses at every point (WR-737, #2560)
    // a net closed within `tol` ends where it starts: the step between the two is the gap the
    // closure allows, not a step of the net
    let non_monotonic = grid_non_monotonic(
        &net.points,
        net.v_count,
        closed_row,
        closed_col,
        Zero::Rounding,
        Poles::of(&net, tol)?,
        tol,
    )?;
    Ok(non_monotonic
        && (closed_row || closed_col || !certify_monotone_net(part, &net)?)
        && !certify_over_plane(part, &net)?)
}

/// (not upstream) Whether `s` fails `SmBSplineSurface` test #5 as [`Surface::assert_valid`]
/// runs it: its control net doubles back on itself ([`net_doubles_back`]), as the net of a
/// wall swept round a bend tighter than its profile does. A surface the test is not run on
/// (its net one point or one curve, with an internal pole or a degenerate row: tests #2 and
/// #3 speak for those) never fails it.
///
/// # Errors
///
/// Those of the NURB's making, the degeneracy tests and [`net_doubles_back`].
pub(crate) fn fails_net_fold_test(k: &Kernel, s: &Surface) -> Result<bool> {
    let Some(part) = make_nurb(k, s)? else {
        return Ok(false);
    };
    // A net whose rows and columns, each taken as closed, never turn back passes: closing a
    // line only adds turns to compare (its last step against the closing one, and that against
    // its first), and the test's readings of a seam gap and of a pole only pass more lines, so
    // the test's own scan finds none either. Most nets end here, without the degeneracy and
    // closure evaluations below.
    let net = part.control_point_net()?;
    if !grid_has_non_monotonic_points_to_rounding(&net.points, net.v_count, true, true)? {
        return Ok(false);
    }
    let tol = ZONE_TOL_3D / 10.0;
    if s.is_degenerate_point(k, tol, None)? || s.is_degenerate_curve(k, EFF_ZERO_DEG, None, tol)? {
        return Ok(false);
    }
    if has_internal_pole(k, s, &part, tol)? || has_degenerate_control_point_row(&part, tol)? {
        return Ok(false);
    }
    net_doubles_back(k, s, &part, tol)
}

/// With positive weights a control line whose successive points advance along
/// its chord has a monotone projection. Require a margin for the Euclidean
/// conversion, the two differences and their dot product.
fn advancing_control_lines(net: &ControlPointNet, interior: bool) -> Result<bool> {
    let (nu, nv) = (net.u_count, net.v_count);
    if nv == 0 {
        return Err(invalid("control line stride is zero"));
    }
    if nu < 2 || nv < 2 {
        return Ok(false);
    }
    let advances = |start: usize, stride: usize, count: usize| {
        let point = |i: usize| net.points.get(i.checked_mul(stride)?.checked_add(start)?);
        let Some((&a, &b)) = point(0).zip(point(count - 1)) else {
            return false;
        };
        let chord = b - a;
        let length = chord.length();
        let line = || (0..count).map_while(point);
        let mut previous_step = None;
        line().zip(line().skip(1)).all(|(&p, &q)| {
            let step = q - p;
            // Every step that passes the projection bound exceeds its rounding.
            // Keep test #5's turns on the original interior lines.
            if interior
                && previous_step
                    .replace(step)
                    .is_some_and(|last| turns_back(step, last))
            {
                return false;
            }
            step.dot(chord)
                > step_within_rounding(p, q) * length
                    + step.length() * step_within_rounding(a, b)
                    + gamma(5) * step.length() * length
        })
    };
    let skip = usize::from(interior);
    Ok((skip..nu - skip).all(|u| {
        u.checked_mul(nv)
            .is_some_and(|start| advances(start, 1, nv))
    }) && (skip..nv - skip).all(|v| advances(v, nv, nu)))
}

/// Whether the surface of `net` is proved to project one to one onto a plane, so that it is
/// regular everywhere and does not cross itself, however sharply its net turns out of that
/// plane (a steep bump on a flat outline turns a control line by nearly 180 degrees at its
/// top).
///
/// The plane's normal `d` is the net's vector area. A polynomial B-spline's derivative in u
/// is a combination, with coefficients not below zero, of the differences of control points
/// successive in u, and likewise in v. So where `(a x b) . d > 0` for every difference `a`
/// in u and every difference `b` in v (seen along `d`), the same holds for every mean of the
/// derivatives over the domain: the normal never turns across the plane, and no two
/// parameter points project to the same point. `false` is no proof of a fold: a knot that
/// lets the surface jump, differences spread over half a turn or more, or weights too far
/// apart for the bound below are not decided here.
///
/// A rational net whose weights are all `w (1 + e_ij)`, `|e_ij| <= D`, is held to the same
/// condition with each difference widened by `2 D R`, `R` the diagonal of the net's box. With
/// `B_ij` the basis functions, `'` the derivative in u and `S` the surface's point,
///
/// `S' (1 + sum B_ij e_ij) = sum B'_ij (1 + e_ij) (P_ij - S) = T' + E`,
///
/// where, `sum B'_ij` being 0, `T' = sum B'_ij P_ij` is the polynomial surface's derivative
/// and `E = sum B'_ij e_ij (P_ij - S)`. Write `T' = sum c_k a_k`, `a_k` the net's differences
/// in u weighted by the v basis and `c_k >= 0` from the lower degree basis in u. Each
/// `B'_i` is `c_i - c_(i+1)`, so `sum |B'_i| <= 2 C`, `C = sum c_k`; and `S` lies among the
/// control points, weights above 0, so `|P_ij - S| <= R`. Hence `|E| <= 2 D R C`, and
/// `S' (1 + sum B_ij e_ij) / C` is a mean of `a_k + E / C`: differences each moved by at
/// most `2 D R`. The factor on `S'` is above 0 and turns nothing, and likewise in v. `R`
/// and the differences come from control points relative to each other, so a surface far
/// from the origin is not refused for that.
fn certify_over_plane(part: &BSplineSurface, net: &ControlPointNet) -> Result<bool> {
    // the least sine of the angle between the two directions that counts as a turn
    const MIN_SINE: f64 = 1e-9;
    let (nu, nv) = (net.u_count, net.v_count);
    if nu < 2 || nv < 2 || net.weights.iter().any(|w| !w.is_finite() || *w <= 0.0) {
        return Ok(false);
    }
    for direction in [SurfParamType::U, SurfParamType::V] {
        let (_, multiplicities) = part.knots(direction, None)?;
        let degree = part.degree(direction);
        let inner = multiplicities.len().saturating_sub(2);
        if multiplicities
            .iter()
            .skip(1)
            .take(inner)
            .any(|&m| m > degree)
        {
            return Ok(false);
        }
    }
    let at = |u: usize, v: usize| net.points.get(u.checked_mul(nv)?.checked_add(v)?).copied();
    let mut area = Vec3::new(0.0, 0.0, 0.0);
    for u in 1..nu {
        for v in 1..nv {
            let (Some(p00), Some(p01), Some(p10), Some(p11)) =
                (at(u - 1, v - 1), at(u - 1, v), at(u, v - 1), at(u, v))
            else {
                return Ok(false);
            };
            area += (p11 - p00).cross(p01 - p10);
        }
    }
    let length = area.length();
    if !(length.is_finite() && length > 0.0) {
        return Ok(false);
    }
    let d = area * (1.0 / length);
    // `D` about the middle of the weights (none: a polynomial net), and `R`
    let least = net.weights.iter().copied().reduce(min2).unwrap_or(1.0);
    let most = net.weights.iter().copied().reduce(max2).unwrap_or(1.0);
    let half = 0.5 * (most - least);
    let Some(&corner) = net.points.first() else {
        return Ok(false);
    };
    let (low_corner, high_corner) = net.points.iter().fold((corner, corner), |(low, high), p| {
        (
            Point3::new(min2(low.x, p.x), min2(low.y, p.y), min2(low.z, p.z)),
            Point3::new(max2(high.x, p.x), max2(high.y, p.y), max2(high.z, p.z)),
        )
    });
    let rational =
        (1.0 + gamma(8)) * 2.0 * (half / (least + half)) * (high_corner - low_corner).length();
    // The differences seen along `d`, each with a bound on its rounding.
    let step = |p: Option<Point3>, q: Option<Point3>| {
        let (p, q) = p.zip(q)?;
        let s = q - p;
        let flat = s - d * s.dot(d);
        let error = step_within_rounding(p, q) + gamma(8) * s.length() + rational;
        (flat.length() > error).then_some((flat, error))
    };
    let along_u: Option<Vec<(Vec3, f64)>> = (1..nu)
        .flat_map(|u| (0..nv).map(move |v| (u, v)))
        .map(|(u, v)| step(at(u - 1, v), at(u, v)))
        .collect();
    let along_v: Option<Vec<(Vec3, f64)>> = (0..nu)
        .flat_map(|u| (1..nv).map(move |v| (u, v)))
        .map(|(u, v)| step(at(u, v - 1), at(u, v)))
        .collect();
    let (Some(along_u), Some(along_v)) = (along_u, along_v) else {
        return Ok(false);
    };
    let turn = |a: Vec3, b: Vec3| a.cross(b).dot(d);
    // The u differences within a quarter turn of their mean direction span a cone narrower
    // than half a turn, so its two outermost stand for all of them.
    let mean = along_u
        .iter()
        .fold(Vec3::new(0.0, 0.0, 0.0), |sum, &(a, _)| {
            sum + a * (1.0 / a.length())
        });
    let Some(&start) = along_u.first() else {
        return Ok(false);
    };
    let (mut low, mut high) = (start.0, start.0);
    // The most the direction of any one of them may be off: a short one inside the cone can be
    // less certain than the outermost, so both of those are given all of it.
    let mut spread = 0.0_f64;
    for &(a, error) in &along_u {
        spread = spread.max(error / a.length());
        if a.dot(mean) <= error * mean.length() {
            return Ok(false);
        }
        if turn(low, a) < 0.0 {
            low = a;
        }
        if turn(high, a) > 0.0 {
            high = a;
        }
    }
    Ok([low, high].iter().all(|&a| {
        along_v.iter().all(|&(b, eb)| {
            let (la, lb) = (a.length(), b.length());
            turn(a, b) > spread * la * lb + eb * la + MIN_SINE * la * lb
        })
    }))
}

/// Knot insertion preserves the surface and its parameterization. A high-degree
/// control polygon may zigzag although the curve it controls is strictly monotone.
/// Only accept the second representation when every open control line advances
/// strictly along its chord and passes the original turns test.
fn certify_monotone_net(part: &BSplineSurface, original: &ControlPointNet) -> Result<bool> {
    const MAX_POINTS: usize = 32_768;
    // Only exterior control lines are boundary curves of a clamped patch.
    // A reversal in an interior control line retains the original rejection.
    if original.points.len() > MAX_POINTS
        || original.weights.iter().any(|w| !w.is_finite() || *w <= 0.0)
        || !advancing_control_lines(original, true)?
    {
        return Ok(false);
    }
    for direction in [SurfParamType::U, SurfParamType::V] {
        let (_, multiplicities) = part.knots(direction, None)?;
        let end = Some(part.degree(direction) + 1);
        if multiplicities.first().copied() != end || multiplicities.last().copied() != end {
            return Ok(false);
        }
    }
    let mut refined = part.clone();
    for (direction, transverse) in [
        (SurfParamType::V, SurfParamType::U),
        (SurfParamType::U, SurfParamType::V),
    ] {
        let degree = refined.degree(direction);
        if degree < 3 {
            continue;
        }
        for _ in 0..3 {
            let (knots, _) = refined.knots(direction, None)?;
            let along = refined.number_control_points(direction);
            let across = refined.number_control_points(transverse);
            let extra = knots.len().saturating_sub(1).saturating_mul(degree);
            if along.saturating_add(extra).saturating_mul(across) > MAX_POINTS {
                break;
            }
            let mut insert = Vec::new();
            for pair in knots.windows(2) {
                let &[lo, hi] = pair else { continue };
                let mid = lo + (hi - lo) * 0.5;
                if lo < mid && mid < hi {
                    insert.extend(std::iter::repeat_n(mid, degree));
                }
            }
            if insert.is_empty() {
                break;
            }
            if !insert_refinement_knots(&mut refined, direction, &insert)? {
                return Ok(false);
            }
            let net = refined.control_point_net()?;
            if net.weights.iter().any(|w| !w.is_finite() || *w <= 0.0) {
                return Ok(false);
            }
            if advancing_control_lines(&net, false)?
                && !grid_has_non_monotonic_points_to_rounding(
                    &net.points,
                    net.v_count,
                    false,
                    false,
                )?
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// A parameter on or outside a knot endpoint refuses this refinement. Other
/// insertion failures retain their operation and cause.
fn insert_refinement_knots(
    surface: &mut BSplineSurface,
    direction: SurfParamType,
    knots: &[f64],
) -> Result<bool> {
    match surface.insert_knots(direction, knots) {
        Ok(()) => Ok(true),
        Err(e)
            if matches!(
                e.root_cause().nurbs_failure(),
                Some(NurbsFailure::Parameter)
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// `SmBSplineSurface::HasKnotMultiplicityGreaterThanDegree`
/// (`sm_HasKnotMultiplicityGreaterThanDegree`): an end knot of multiplicity above
/// `degree + 1` or an interior knot above `degree`, in u or v. `false` without NURB.
///
/// # Errors
///
/// Those of the knot queries.
pub fn has_knot_multiplicity_greater_than_degree(b: &BSplineSurface) -> Result<bool> {
    // no work - no BSplineSurface representation
    if b.gw_nurb().is_none() {
        return Ok(false);
    }
    for dir in [SurfParamType::U, SurfParamType::V] {
        let deg = b.degree(dir);
        let (_, mults) = b.knots(dir, None)?;
        let last = mults.len().wrapping_sub(1);
        for (ii, &m) in mults.iter().enumerate() {
            if ii == 0 || ii == last {
                if m > deg + 1 {
                    return Ok(true);
                }
            } else if m > deg {
                return Ok(true);
            }
        }
    }

    // all done
    Ok(false)
}

/// The Euclidean control point `Pw[i][j]` of `net` (`v_count` points per row).
fn net_point(points: &[Point3], v_count: usize, i: i64, j: i64) -> Result<Point3> {
    points
        .get(net_index(v_count, i, j)?)
        .copied()
        .ok_or_else(|| invalid("control point index past the net"))
}

/// The index of control point `(i, j)` in a net stored row by row, `v_count` per row.
fn net_index(v_count: usize, i: i64, j: i64) -> Result<usize> {
    let (Ok(i), Ok(j)) = (usize::try_from(i), usize::try_from(j)) else {
        return Err(invalid("control point index before the net"));
    };
    if j >= v_count {
        return Err(invalid("control point index past the net"));
    }
    i.checked_mul(v_count)
        .and_then(|x| x.checked_add(j))
        .ok_or_else(|| invalid("control point index past the net"))
}

fn count(v: usize) -> Result<i64> {
    i64::try_from(v).map_err(|_| invalid("count out of range"))
}

/// `SmBSplineSurface::HasInternalPole`: some interior knot line has a patch boundary
/// span whose control points all lie within `tol` (`<= 0`: `SM_ZONE_TOL_3D`) of one
/// reference point. Coincident active control points prove that the iso span
/// collapses; no singularity query away from the knot is needed. `false` without NURB.
///
/// At each interior knot it tests the rows whose basis functions are nonzero at the
/// knot, starting at the row through the knot, where upstream moves one row further for
/// each repeated copy of the knot (WR-505; tangency-labs/smlib#41). A knot repeated more
/// than degree + 1 times is skipped. At a full break (multiplicity degree + 1) it tests
/// both rows there, the left piece's end row and the right piece's start row: a span of
/// either whose points coincide is a pole, with no singularity check (#17028, WR-788).
///
/// # Errors
///
/// Those of the knot and control-net queries; [`SolidError::InvalidInput`]
/// where upstream's index arithmetic leaves the control net.
pub fn has_internal_pole(_k: &Kernel, _s: &Surface, b: &BSplineSurface, tol: f64) -> Result<bool> {
    // init return
    let mut rtn = false;

    // no work - no BSplineSurface representation
    if b.gw_nurb().is_none() {
        return Ok(false);
    }

    // locals
    let degree_u = count(b.degree(SurfParamType::U))?;
    let degree_v = count(b.degree(SurfParamType::V))?;
    let (unique_u, mults_u) = b.knots(SurfParamType::U, None)?;
    let (unique_v, mults_v) = b.knots(SurfParamType::V, None)?;
    let net = b.control_point_net()?;
    let pt = |i: i64, j: i64| net_point(&net.points, net.v_count, i, j);
    let mult = |m: &[usize], i: usize| -> Result<i64> {
        count(
            *m.get(i)
                .ok_or_else(|| invalid("missing knot multiplicity"))?,
        )
    };

    // pick tolerance
    let tolerance = if tol > 0.0 { tol } else { ZONE_TOL_3D };

    // first walk U Knot vector looking for poles in the V direction along the u = UMin patch boundary
    let mut knt_cnt_u = mult(&mults_u, 0)?;
    let mut ii = 1;
    while ii + 1 < unique_u.len() && !rtn {
        knt_cnt_u += mult(&mults_u, ii)?;

        // one additional basis function becomes zero for each multiplicity at sMults[ii]
        let row_cnt_u = degree_u - (mult(&mults_u, ii)? - 1);
        // Not upstream (WR-505): a knot repeated more than degree + 1 times leaves no row to
        // compare (the coincidence loop below would not run and the knot would be taken
        // for a pole untested), so it is skipped; test 1 reports its multiplicity. Upstream's
        // row index leaves the net there.
        if row_cnt_u < 0 {
            ii += 1;
            continue;
        }
        // Not upstream (WR-505; tangency-labs/smlib#41): the row through the knot, where
        // upstream's `kntCntU - rowCntU - 1` moves one row further for each repeated copy
        let cp_index_u = knt_cnt_u - 1 - degree_u;

        // Not upstream (#17028): at a full break (multiplicity degree + 1) the patch loop
        // below would compare nothing. The knot has two rows, the left piece's end row
        // `cp_index_u - 1` and the right piece's start row `cp_index_u`; a pole is a span
        // of either row whose degree_v + 1 points coincide (that piece's iso line at the
        // knot is then one point over the span)
        if row_cnt_u == 0 {
            for row in [cp_index_u - 1, cp_index_u] {
                let mut knt_cnt_v = 0;
                let mut jj = 0;
                while jj + 1 < unique_v.len() && !rtn {
                    knt_cnt_v += mult(&mults_v, jj)?;
                    let cp_index_v = (knt_cnt_v - 1) - degree_v;
                    let p = pt(row, cp_index_v)?;
                    let mut collapsed = true;
                    let mut ll = degree_v;
                    while ll > 0 && collapsed {
                        collapsed &= p.closer_than(tolerance, pt(row, cp_index_v + ll)?);
                        ll -= 1;
                    }
                    rtn |= collapsed;
                    jj += 1;
                }
            }
            ii += 1;
            continue;
        }

        // for every V direction knot span - seek patch arrays of coincident control points
        let mut knt_cnt_v = 0;
        let mut jj = 0;
        while jj + 1 < unique_v.len() && !rtn {
            knt_cnt_v += mult(&mults_v, jj)?;

            let cp_index_v = (knt_cnt_v - 1) - degree_v;

            let p = pt(cp_index_u, cp_index_v)?;

            let mut test = true;

            // for every UDir neighbor ControlPoint - check for coincidence
            // Not upstream (#17056 review): every row's first point (ll == 0) is compared
            // too, except the reference point itself; upstream stops at ll == 1 in each row,
            // so a row whose first point differs still passed
            let mut kk = row_cnt_u - 1;
            while kk >= 0 && test {
                let mut ll = degree_v;
                let last = i64::from(kk == 0);
                while ll >= last && test {
                    // check neighbor ControlPoint for Coincidence
                    let next = pt(cp_index_u + kk, cp_index_v + ll)?;
                    test &= p.closer_than(tolerance, next);
                    ll -= 1;
                }
                kk -= 1;
            }

            // remember when patch is degenerate
            rtn |= test;
            jj += 1;
        }
        ii += 1;
    }

    // second walk V Knot vector looking for poles in the U direction along the v = VMin patch boundary
    let mut knt_cnt_v = mult(&mults_v, 0)?;
    let mut ii = 1;
    while ii + 1 < unique_v.len() && !rtn {
        knt_cnt_v += mult(&mults_v, ii)?;

        let row_cnt_v = degree_v - (mult(&mults_v, ii)? - 1);
        // as the U walk: a knot repeated more than degree + 1 times is skipped (WR-505)
        if row_cnt_v < 0 {
            ii += 1;
            continue;
        }
        // as the U walk: the row through the knot (WR-505)
        let cp_index_v = knt_cnt_v - 1 - degree_v;

        // as the U walk (#17028): at a full break, a span of the left piece's end column or
        // the right piece's start column whose degree_u + 1 points coincide
        if row_cnt_v == 0 {
            for col in [cp_index_v - 1, cp_index_v] {
                let mut knt_cnt_u = 0;
                let mut jj = 0;
                while jj + 1 < unique_u.len() && !rtn {
                    knt_cnt_u += mult(&mults_u, jj)?;
                    let cp_index_u = (knt_cnt_u - 1) - degree_u;
                    let p = pt(cp_index_u, col)?;
                    let mut collapsed = true;
                    let mut ll = degree_u;
                    while ll > 0 && collapsed {
                        collapsed &= p.closer_than(tolerance, pt(cp_index_u + ll, col)?);
                        ll -= 1;
                    }
                    rtn |= collapsed;
                    jj += 1;
                }
            }
            ii += 1;
            continue;
        }

        // for every U direction knot span - seek patch arrays of coincident control points
        let mut knt_cnt_u = 0;
        let mut jj = 0;
        while jj + 1 < unique_u.len() && !rtn {
            knt_cnt_u += mult(&mults_u, jj)?;

            let cp_index_u = (knt_cnt_u - 1) - degree_u;

            let p = pt(cp_index_u, cp_index_v)?;

            let mut test = true;

            // for every VDir neighbor ControlPoint - check for coincidence
            // Not upstream (#17056 review): as the U walk, every column's first point too
            let mut kk = row_cnt_v - 1;
            while kk >= 0 && test {
                let mut ll = degree_u;
                let last = i64::from(kk == 0);
                while ll >= last && test {
                    // check neighbor ControlPoint for Coincidence
                    let next = pt(cp_index_u + ll, cp_index_v + kk)?;
                    test &= p.closer_than(tolerance, next);
                    ll -= 1;
                }
                kk -= 1;
            }

            // remember when patch is degenerate
            rtn |= test;
            jj += 1;
        }
        ii += 1;
    }

    // all done
    Ok(rtn)
}

/// `SmBSplineSurface::HasDegenerateControlPointRow`: some interior row (or column) of
/// control points has a box whose longest side is within `tol` (`<= 0`:
/// `SM_ZONE_TOL_3D`), and the surface has a point iso line there. `false` without NURB.
///
/// The box's size, not [`Extent3d::max_dimension`] (its largest absolute coordinate),
/// so the verdict does not depend on where the row sits (#33735 entry 128).
///
/// Not upstream: a collapsed row is degenerate only when the surface collapses with it,
/// that is when every row of the support of the iso line at some interior knot is
/// collapsed (for a knot of multiplicity `m` the `degree + 1 - m` rows whose basis
/// functions are not zero there; one row at a knot of multiplicity `degree`). A
/// collapsed row elsewhere only steers the surface: the middle row of a quadratic loft
/// through three concentric circles, the larger two at the ends, sits on the axis
/// (`2 C(1/2) - (C(0) + C(1)) / 2`, the waist circle's double less the mean of the end
/// ones) while every section is a circle of radius at least the waist's; a horn
/// torus's tube meets its axis with its tangent row there, as does a pipe whose bend
/// radius equals its profile's, and a Duffy pole chart of a surface with `S_u = S_v`
/// at the pole. Upstream's check, measuring the box's largest coordinate, never saw
/// these rows away from the origin. A run of `degree` collapsed rows across a simple
/// knot collapses the iso line there, and is still degenerate.
///
/// Not upstream: with weights, collapsed support lines alone do not make the iso line a
/// point. At a knot `t*` across the lines, the iso line is the rational B-spline curve
/// with control points `C_k = sum_l N_l w_(k,l) P_(k,l) / sum_l N_l w_(k,l)` and weights
/// `sum_l N_l w_(k,l)`, `l` over the support's lines, `N_l` their basis values at `t*`,
/// `P_(k,l)` and `w_(k,l)` the `k`-th point of line `l` and its weight. With positive
/// weights the curve is a point exactly when its control points coincide, so the
/// support makes the iso line a point when the box of the `C_k` has no side longer
/// than the tolerance. The test is conservative: the box of the control points bounds
/// the curve's coordinate spans, not its arc length, and a point needs the whole box
/// within the tolerance. The combination is taken on the offsets `P_(k,l) - P_ref` from
/// a point of the support (its first line's first point), so that its rounding, and the
/// verdict, do not depend on where the surface sits; and the box must be within the
/// tolerance with a margin for that rounding, `(5 + 8 degree) EPSILON M`, `M` the largest
/// coordinate of the support's points (derived where it is computed), so that a point
/// verdict is certified: where the margin alone reaches the tolerance (`M` past about
/// `1e8` for a cubic at the check's `1e-6`) the surface is not called degenerate. The
/// margin is on this box only: the box test of each collapsed line stays as upstream's.
/// Without weights (all 1) the `C_k` of collapsed lines always
/// coincide; with them, lines collapsed onto different points give a curve between
/// them wherever the weights' ratio changes along it, and the surface is regular there.
///
/// Not upstream: every interior row and every interior column is read. Upstream's loops
/// run `while (... && bDegen)`, the flag carried from one line to the next and from the
/// rows to the columns, so its scan stops at the first line that is not collapsed: it
/// reads row 1 only (column 1 only when there is no interior row), and a pinch further
/// on, or across the columns, is never seen (#34157).
///
/// # Errors
///
/// Those of the control net query.
pub fn has_degenerate_control_point_row(b: &BSplineSurface, tol: f64) -> Result<bool> {
    let Some(nurb) = b.gw_nurb() else {
        return Ok(false);
    };

    let tolerance = if tol > 0.0 { tol } else { ZONE_TOL_3D };

    let net = b.control_point_net()?;
    let pt = |i: i64, j: i64| net_point(&net.points, net.v_count, i, j);
    let i_n = count(net.u_count)? - 1; // max 1st index in PW
    let i_m = count(net.v_count)? - 1; // max 2nd index in PW
    let degree_u = count(b.degree(SurfParamType::U))?;
    let degree_v = count(b.degree(SurfParamType::V))?;

    // whether the control points `(i, j)` for `k` in `0..=last` (`at(k)` gives the
    // index pair) all lie in a box no side of which is longer than the tolerance
    let collapsed = |last: i64, at: &dyn Fn(i64) -> (i64, i64)| -> Result<bool> {
        let (i, j) = at(0);
        let mut row_box = Extent3d::new();
        row_box.add_point(pt(i, j)?);
        for k in 1..=last {
            let (i, j) = at(k);
            row_box.add_point(pt(i, j)?);
            if row_box.size().max_dimension() > tolerance {
                return Ok(false);
            }
        }
        Ok(true)
    };
    let row = |ii: i64| collapsed(i_m, &|jj| (ii, jj));
    let column = |jj: i64| collapsed(i_n, &|ii| (ii, jj));

    // the weight of control point `(i, j)`: 1 in a non-rational net, and for a
    // non-rational point of a rational one (whose weight the net holds as 0)
    let weight = |i: i64, j: i64| -> Result<f64> {
        if net.weights.is_empty() {
            return Ok(1.0);
        }
        let w = *net
            .weights
            .get(net_index(net.v_count, i, j)?)
            .ok_or_else(|| invalid("control point index past the net"))?;
        Ok(if w == 0.0 { 1.0 } else { w })
    };
    // whether the iso line supported by the collapsed lines from `lo` on, with basis
    // values `n` at its knot, is one point: the box of its control points `C_k` (point
    // `k` in `0..=last` of line `l` at `at(l, k)`) has no side longer than the tolerance;
    // weights that are not positive leave the collapsed lines to decide, as without them;
    // the `C_k` are taken as offsets from the first point of line `lo`, so that their
    // rounding does not grow with the distance from the origin
    let one_point = |lo: i64,
                     n: &[f64],
                     degree: i64,
                     last: i64,
                     at: &dyn Fn(i64, i64) -> (i64, i64)|
     -> Result<bool> {
        let (i, j) = at(lo, 0);
        let reference = pt(i, j)?;
        let mut largest = 0.0_f64; // the support's largest coordinate, `M`
        let mut iso = Extent3d::new();
        for k in 0..=last {
            let (mut x, mut y, mut z, mut total) = (0.0, 0.0, 0.0, 0.0);
            for (l, &n_l) in (lo..).zip(n) {
                let (i, j) = at(l, k);
                let p = pt(i, j)?;
                largest = largest.max(p.x.abs()).max(p.y.abs()).max(p.z.abs());
                let nw = n_l * weight(i, j)?;
                x += nw * (p.x - reference.x);
                y += nw * (p.y - reference.y);
                z += nw * (p.z - reference.z);
                total += nw;
            }
            if total.is_nan() || total <= 0.0 {
                return Ok(true);
            }
            iso.add_point(Point3::new(x / total, y / total, z / total));
            if iso.size().max_dimension() > tolerance {
                return Ok(false);
            }
        }
        // the rounding of the C_k, in units of u = EPSILON / 2 times M (every
        // coordinate within M, every offset within 2M, and the convex combination
        // C_k too): each Euclidean point carries u (its division by the weight), so an
        // offset 2u, plus u of its own 2M: 4; the products and the sums of the L lines
        // (L <= degree) 2u(L + 1) on the numerator and as much again through the
        // denominator and the division: 4L + 4; the basis values' relative error
        // (degree levels of a product, a quotient and a sum each, 3 degree u) moves a
        // convex combination of offsets at most 4M apart by 12 degree; the box's
        // difference of two values within 2M, 2. Together at most 10 + 16 degree,
        // that is (5 + 8 degree) EPSILON M. A box within the tolerance only after
        // that margin is a certified point; where the margin alone reaches the
        // tolerance no collapse can be certified.
        let factor = u16::try_from(degree).map_or(f64::INFINITY, |d| 5.0 + 8.0 * f64::from(d));
        let margin = factor * f64::EPSILON * largest;
        Ok(iso.size().max_dimension() + margin <= tolerance)
    };
    let rows_point = |lo: i64, n: &[f64]| one_point(lo, n, degree_u, i_m, &|l, k| (l, k));
    let columns_point = |lo: i64, n: &[f64]| one_point(lo, n, degree_v, i_n, &|l, k| (k, l));
    let (_, mults_u) = b.knots(SurfParamType::U, None)?;
    let (_, mults_v) = b.knots(SurfParamType::V, None)?;
    // every interior row, then every interior column (upstream stops at the first line
    // that is not collapsed, so it reads row 1 only)
    for ii in 1..i_n {
        if row(ii)?
            && iso_line_collapses(
                ii,
                i_n,
                degree_u,
                nurb.u_knots(),
                &mults_u,
                &row,
                &rows_point,
            )?
        {
            return Ok(true);
        }
    }
    for jj in 1..i_m {
        if column(jj)?
            && iso_line_collapses(
                jj,
                i_m,
                degree_v,
                nurb.v_knots(),
                &mults_v,
                &column,
                &columns_point,
            )?
        {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Whether the collapsed control line `at` (of `0..=last`, `line(l)` telling whether line
/// `l` is collapsed) makes an iso line of the surface a point: an interior knot of
/// multiplicity `m` whose first index is `k` (of the knot vector `knots`, `mults` the
/// multiplicities of its values, degree `degree`) has the lines `k + m - 1 - degree ..= k - 1`
/// as the support of its iso line (the lines whose basis functions are not zero there; past `m = degree`,
/// line `k - 1` on one side and line `k + m - 1 - degree` on the other), and that iso line
/// is a point when every line of a support holding `at` is collapsed and, for a support of
/// more than one line, `one_point(lo, n)` says the iso line is one point (`n` the basis
/// values of lines `lo..=hi` at the knot).
fn iso_line_collapses(
    at: i64,
    last: i64,
    degree: i64,
    knots: &[f64],
    mults: &[usize],
    line: &dyn Fn(i64) -> Result<bool>,
    one_point: &dyn Fn(i64, &[f64]) -> Result<bool>,
) -> Result<bool> {
    let mut c = 0;
    for (i, &m) in mults.iter().enumerate() {
        let m = count(m)?;
        c += m;
        if i == 0 || i + 1 == mults.len() {
            continue;
        }
        let k = c - m;
        let (lo, hi) = (k + m - 1 - degree, k - 1);
        let supports = if lo <= hi {
            [(lo, hi), (lo, hi)]
        } else {
            [(hi, hi), (lo, lo)]
        };
        for (lo, hi) in supports {
            if lo < 0 || hi > last || at < lo || at > hi {
                continue;
            }
            let mut all = true;
            for l in lo..=hi {
                all &= line(l)?;
            }
            if all && (lo == hi || one_point(lo, &support_basis(knots, degree, k, lo, hi)?)?) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The basis values of degree `degree` of lines `lo..=hi` at knot index `k` of `knots`
/// (the support of the iso line there, more than one line, so the knot's multiplicity is
/// below the degree and its basis continuous).
fn support_basis(knots: &[f64], degree: i64, k: i64, lo: i64, hi: i64) -> Result<Vec<f64>> {
    let u = *usize::try_from(k)
        .ok()
        .and_then(|k| knots.get(k))
        .ok_or_else(|| invalid("knot index past the knots"))?;
    let p = usize::try_from(degree).map_err(|_| invalid("negative degree"))?;
    let basis = KnotVector::from_slice(knots)?.basis_eval(p, u, Side::Left)?;
    let first = count(basis.span)? - degree;
    Ok((lo..=hi)
        .map(|l| {
            usize::try_from(l - first)
                .ok()
                .and_then(|i| basis.values.get(i))
                .copied()
                .unwrap_or(0.0)
        })
        .collect())
}

/// `SmPointGrid(sPoints, lRowSize, dTol3d, bClosedCol, bClosedRow, ...)` followed by
/// `HasNonMonotonicPoints` (`SetUpMonotonic`): whether a row or column of the grid of
/// `points` (`row_size` per row) turns back by more than 170 degrees between
/// neighbouring differences (coincident pairs skipped). As upstream, a failing column
/// clears the row flag.
///
/// Closed rows and columns compare the final difference with the closing difference
/// as well (#2683); upstream omits that last turn.
///
/// A pair counts as coincident below an absolute `SM_EFF_ZERO`, as upstream. Test #5 of
/// `AssertValid` takes [`grid_has_non_monotonic_points_to_rounding`] instead, which counts
/// a step within the rounding of the two points it is between; this entry point is left
/// for the curved Setback fill's net certificate (#2366), whose own criterion is #2243's
/// question.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a zero row size (upstream divides by zero) or
/// an index past the points (a partial last row).
pub fn grid_has_non_monotonic_points(
    points: &[Point3],
    row_size: usize,
    closed_col: bool,
    closed_row: bool,
) -> Result<bool> {
    grid_non_monotonic(
        points,
        row_size,
        closed_col,
        closed_row,
        Zero::Absolute,
        Poles::default(),
        0.0,
    )
}

/// [`grid_has_non_monotonic_points`] taking a step for no step when it is within the
/// rounding of the two control points it is between ([`step_within_rounding`]), instead
/// of upstream's absolute `SM_EFF_ZERO`, and keeping the last step that had a direction
/// as the one the next is compared against. This is what `AssertValid` test #5 asks, so
/// it is solidcore's result for a B-spline surface; the difference from
/// `SmPointGrid::SetUpMonotonic` is recorded in `WR-737`.
///
/// A direction is what the pass reads off a step, and a step shorter than the rounding of
/// its own endpoints has none: the two points are one point as far as the numbers can
/// say. Upstream tests an absolute `SM_EFF_ZERO` instead, and one ulp of a coordinate is
/// above 1e-12 past about 8192 mm from the origin, so a collapsed or repeated row that
/// carries one-ulp noise there reads as a zigzag reversing at every point, where the whole
/// row is one point to rounding (WR-737, #2560). A width fixed in millimetres is not the
/// criterion either: a net whose steps really are that short would hide a reversal behind
/// it. The bound grows with the coordinates instead, and stays exact at any distance from
/// the origin.
///
/// Upstream replaces the last difference with the skipped one, which costs nothing at an
/// absolute `SM_EFF_ZERO` but here would make the step after a passed-over one be passed
/// over too, so a reversal across a step of rounding would go unseen. A step within
/// rounding carries no direction, so it is passed over instead and the last one that had a
/// direction is kept (#2560).
/// For a closed line this includes the comparison between the last and first steps
/// carrying a direction, across any coincident steps at the seam (#2683).
///
/// # Errors
///
/// Those of [`grid_has_non_monotonic_points`].
pub fn grid_has_non_monotonic_points_to_rounding(
    points: &[Point3],
    row_size: usize,
    closed_col: bool,
    closed_row: bool,
) -> Result<bool> {
    grid_non_monotonic(
        points,
        row_size,
        closed_col,
        closed_row,
        Zero::Rounding,
        Poles::default(),
        0.0,
    )
}

/// A bound on the rounding of the step from `p0` to `p1`, both Euclidean control points of
/// a net: within it the step is no step.
///
/// The bound is the one the pole classifier of the layer split certifies, `eval::collapse`
/// (`crates/solidcore/src/eval/collapse.rs`); both use the shared `u` and `gamma_k` from
/// [`crate::nurbs::math`]:
/// `Hom::euclid` returns each Euclidean point `P = x / w` with a bound
/// `e = (sqrt(3) ex + |P| ew) / (|w| - ew) + 2 u |P|` on its rounding, from the error
/// `(ex, ew)` of the homogeneous point it comes from, and a step is zero when
/// `|P1 - P0| <= e0 + e1 + gamma_3 (|P0| + |P1|)`, the last term covering the subtraction.
/// A net read off a surface (`GetControlPointNet`) divides the stored homogeneous points,
/// which are exact as stored, so `ex = ew = 0` and `e = 2 u |P|` per point: the
/// homogeneous half of `Hom::euclid` has nothing to contribute here. The weight is
/// in the bound through `|P| = |x| / |w|`, which a bound on the coordinates alone misses
/// (a sphere's pole rows carry `w = sqrt(2) / 2`).
fn step_within_rounding(p0: Point3, p1: Point3) -> f64 {
    let (l0, l1) = (p0.length(), p1.length());
    2.0 * UNIT * (l0 + l1) + gamma(3) * (l0 + l1)
}

/// How the monotonicity pass recognises a step too short to carry a direction, and what
/// becomes of it.
#[derive(Clone, Copy)]
enum Zero {
    /// Upstream: shorter than an absolute `SM_EFF_ZERO`, and carried forward as the
    /// difference the next step is compared against.
    Absolute,
    /// Within the rounding of the two points it is between
    /// ([`step_within_rounding`]), and passed over, so that the last step that had a
    /// direction stays the one the next is compared against.
    Rounding,
}

impl Zero {
    /// Whether the `step` from `p0` to `p1` is too short to carry a direction.
    fn is_zero(self, step: Vec3, p0: Point3, p1: Point3) -> bool {
        match self {
            Zero::Absolute => step.length_squared() < EFF_ZERO_SQ,
            Zero::Rounding => step.length() <= step_within_rounding(p0, p1),
        }
    }

    /// Whether such a step becomes the difference the next step is compared against.
    fn carries_forward(self) -> bool {
        matches!(self, Zero::Absolute)
    }
}

/// The end rows and columns of a net that are poles: every control point within a tolerance
/// of the others. The surface is one point along such a line, so its steps are the noise of
/// whatever made the net and carry no direction, however they compare with the rounding of
/// their own points ([`Zero::Rounding`]): the corner patch of a shell, 3000 mm from the
/// origin, has a pole whose five points alternate by 7.3e-12, sixteen units in the last
/// place (tangency-labs/solidcraft#32234). An interior line within the tolerance is no
/// pole; tests #2 and #3 speak for it, at the same tolerance and by the same box.
///
/// The surface along the line lies in the hull of its control points only where their weights
/// are positive. With a zero or negative weight a line of close points can carry a long curve,
/// so a line with such a weight, or one that is not finite, is no pole.
#[derive(Clone, Copy, Default)]
struct Poles {
    /// The first and the last row.
    rows: [bool; 2],
    /// The first and the last column.
    cols: [bool; 2],
}

impl Poles {
    /// The poles of `net`: its end lines whose points lie in a box no side of which is
    /// longer than `tol` and whose weights are finite and positive.
    fn of(net: &ControlPointNet, tol: f64) -> Result<Self> {
        let (rows, cols) = (net.u_count, net.v_count);
        if rows == 0 || cols == 0 {
            return Ok(Self::default());
        }
        let pole = |start: usize, step: usize, len: usize| -> Result<bool> {
            let mut line = Extent3d::new();
            for l in 0..len {
                let at = start + l * step;
                // (a non-rational net has no weights)
                if net
                    .weights
                    .get(at)
                    .is_some_and(|w| !w.is_finite() || *w <= 0.0)
                {
                    return Ok(false);
                }
                let p = net.points.get(at);
                line.add_point(*p.ok_or_else(|| invalid("point grid index past the points"))?);
            }
            Ok(line.size().max_dimension() <= tol)
        };
        Ok(Self {
            rows: [pole(0, 1, cols)?, pole((rows - 1) * cols, 1, cols)?],
            cols: [pole(0, cols, rows)?, pole(cols - 1, cols, rows)?],
        })
    }

    /// Whether row `i` of `count` is a pole.
    const fn row(self, i: usize, count: usize) -> bool {
        (self.rows[0] && i == 0) || (self.rows[1] && i + 1 == count)
    }

    /// Whether column `j` of `count` is a pole.
    const fn col(self, j: usize, count: usize) -> bool {
        (self.cols[0] && j == 0) || (self.cols[1] && j + 1 == count)
    }
}

/// Test #5's turn between two successive differences that carry a direction.
fn turns_back(v1: Vec3, v0: Vec3) -> bool {
    let ang_rad = v1.angle_between(v0).unwrap_or(0.0); // out: 0 to Pi
    rad_to_deg(ang_rad) > 170.0
}

/// Whether a closed line turns back at its seam, `last` being its last step and `first` its
/// first, over a closing step `gap` that is only the line's closure (`None` where the closing
/// step has no direction or is a step of the line, `first` then being that step). The turn
/// between the two has to be a reversal, and one read through the gap as well: two turns that
/// share a sharp corner at the seam between them pass with the gap as a step, and passing over
/// it must not refuse them.
fn seam_turns_back(first: Vec3, last: Vec3, gap: Option<Vec3>) -> bool {
    turns_back(first, last) && gap.is_none_or(|gap| turns_back(gap, last) || turns_back(first, gap))
}

/// [`grid_has_non_monotonic_points`] over a way of recognising a step that carries no
/// direction (`zero`), passing over such a step instead of making it the last difference
/// where `zero` says so, and over the steps along the net's `poles`.
///
/// The step of a closed line from its last point to its first carries no direction where it
/// is `seam_gap` or shorter: the tolerance the line was found closed within, 0 for none. A
/// section whose end misses its start by a rounding error closes with a step of that error,
/// which points any way, and read as a direction it refuses a sound loft. The turn between the
/// steps on either side of the seam is still compared ([`seam_turns_back`]), so a `seam_gap`
/// only ever passes more lines than 0 does.
fn grid_non_monotonic(
    points: &[Point3],
    row_size: usize,
    closed_col: bool,
    closed_row: bool,
    zero: Zero,
    poles: Poles,
    seam_gap: f64,
) -> Result<bool> {
    if row_size == 0 {
        return Err(invalid("point grid row size is zero"));
    }
    let at = |i: usize| -> Result<Point3> {
        points
            .get(i)
            .copied()
            .ok_or_else(|| invalid("point grid index past the points"))
    };
    let size = points.len();
    let col_cnt = row_size;
    let row_cnt = size / row_size;
    let monotonic_col = true;
    let mut monotonic_row = true;

    // First the rows (constant i, varying j)
    let mut idx = 0;
    let mut ii = 0;
    while ii < row_cnt && monotonic_row {
        if poles.row(ii, row_cnt) {
            idx += row_size;
            ii += 1;
            continue;
        }
        // pick iteration bounds for closed and open cases
        let (mut j0, mut j1) = if closed_row {
            (idx + row_size - 1, idx)
        } else {
            (idx, idx + 1)
        };

        // get first point pair difference
        let mut vec0 = at(j1)? - at(j0)?;
        let mut zero0 = zero.is_zero(vec0, at(j0)?, at(j1)?);
        let gap = (closed_row && !zero0 && vec0.length() <= seam_gap).then_some(vec0);
        zero0 |= gap.is_some();
        let mut first_direction = (!zero0).then_some(vec0);

        // next row start
        idx += row_size;

        // for every pair of points in this row
        j1 += 1;
        j0 = j1 - 1;
        while j1 < idx {
            let vec1 = at(j1)? - at(j0)?;
            let zero1 = zero.is_zero(vec1, at(j0)?, at(j1)?);

            // skip coincident control points
            if zero0 || zero1 {
                // A directionless closing step must not prevent the rounding walk
                // from closing against the first real direction it encounters.
                if !zero.carries_forward() && !zero1 && first_direction.is_none() {
                    first_direction = Some(vec1);
                }
                // a step that carries no direction does not become the difference the
                // next step is compared against unless `zero` carries it forward
                // (upstream does, and a reversal across it goes unseen); until a step
                // with a direction has been seen there is nothing to keep
                if zero.carries_forward() || zero0 {
                    vec0 = vec1;
                    zero0 = zero1;
                }
                j1 += 1;
                j0 = j1 - 1;
                continue;
            }

            // look for change in direction
            if turns_back(vec1, vec0) {
                monotonic_row = false;
                break;
            }

            vec0 = vec1;
            zero0 = zero1;
            j1 += 1;
            j0 = j1 - 1;
        }
        if closed_row
            && !zero0
            && first_direction.is_some_and(|first| seam_turns_back(first, vec0, gap))
        {
            monotonic_row = false;
        }
        ii += 1;
    }

    // for every col
    let mut idx = 0;
    let mut jj = 0;
    while jj < col_cnt && monotonic_col {
        if poles.col(jj, col_cnt) {
            idx += 1;
            jj += 1;
            continue;
        }
        // pick iteration bounds for closed and open cases
        let (mut i0, mut i1) = if closed_col {
            ((idx + size).wrapping_sub(row_size), idx)
        } else {
            (idx, idx + row_size)
        };

        // get first point pair difference
        let mut vec0 = at(i1)? - at(i0)?;
        let mut zero0 = zero.is_zero(vec0, at(i0)?, at(i1)?);
        let gap = (closed_col && !zero0 && vec0.length() <= seam_gap).then_some(vec0);
        zero0 |= gap.is_some();
        let mut first_direction = (!zero0).then_some(vec0);

        // next col start
        idx += 1;

        // for every pair of points in this col
        i1 += row_size;
        i0 = i1 - row_size;
        while i1 < size {
            let vec1 = at(i1)? - at(i0)?;
            let zero1 = zero.is_zero(vec1, at(i0)?, at(i1)?);

            // skip coincident control points (as in the row pass above)
            if zero0 || zero1 {
                if !zero.carries_forward() && !zero1 && first_direction.is_none() {
                    first_direction = Some(vec1);
                }
                if zero.carries_forward() || zero0 {
                    vec0 = vec1;
                    zero0 = zero1;
                }
                i1 += row_size;
                i0 = i1 - row_size;
                continue;
            }

            // look for change in direction
            if turns_back(vec1, vec0) {
                // (upstream marks the row flag here)
                monotonic_row = false;
                break;
            }

            vec0 = vec1;
            zero0 = zero1;
            i1 += row_size;
            i0 = i1 - row_size;
        }
        if closed_col
            && !zero0
            && first_direction.is_some_and(|first| seam_turns_back(first, vec0, gap))
        {
            monotonic_row = false;
        }
        jj += 1;
    }

    // HasNonMonotonicPoints
    Ok(!(monotonic_col && monotonic_row))
}

/// The `SmBSplineCurve` part of a curve derived from it, with its NURB
/// (`GetOrCreateGwNurbPointer`; a failed make is ignored).
fn curve_b_spline<'a>(k: &Kernel, c: &'a Curve) -> Result<Cow<'a, BSplineCurve>> {
    Ok(match c.kind() {
        CurveKind::BSpline(b) => Cow::Borrowed(b),
        CurveKind::Line(l) => l.base_with_nurb()?,
        CurveKind::Ellipse(e) => {
            if e.base().gw_nurb().is_some() {
                Cow::Borrowed(e.base())
            } else {
                let mut e = e.clone();
                ignore_status(e.make_nurb(k))?;
                Cow::Owned(e.base().clone())
            }
        }
        CurveKind::Hyperbola(h) => {
            if h.base().gw_nurb().is_some() {
                Cow::Borrowed(h.base())
            } else {
                let mut h = h.clone();
                ignore_status(h.make_nurb(None))?;
                Cow::Owned(h.base().clone())
            }
        }
        CurveKind::Parabola(p) => {
            if p.base().gw_nurb().is_some() {
                Cow::Borrowed(p.base())
            } else {
                let mut p = p.clone();
                ignore_status(p.make_nurb(None))?;
                Cow::Owned(p.base().clone())
            }
        }
        _ => return Err(invalid("curve is not an SmBSplineCurve")),
    })
}

/// `GetSTEPInterval` of a curve derived from `SmBSplineCurve`.
fn curve_step_interval(c: &Curve) -> Result<Extent1d> {
    crate::surface::surf_of_revolution::p1::gen_step_interval(c)
}

/// `SmBSplineSurface::HasSameParameterization(eAnalyticDirection, eNurbDirection,
/// cpOtherCurve)` of the curve with STEP interval `curve_anal` and unique knots and
/// multiplicities `curve_knots`.
fn has_same_parameterization(
    k: &Kernel,
    s: &Surface,
    analytic_dir: SurfParamType,
    nurb_dir: SurfParamType,
    curve_anal: Extent1d,
    curve_knots: &(Vec<f64>, Vec<usize>),
) -> Result<bool> {
    // surface and Curve analytic parameterization locals
    let step = s.step_uv_domain();
    let surface_anal = if analytic_dir == SurfParamType::U {
        step.u_interval()
    } else {
        step.v_interval()
    };

    // surface and curve Nurb parameterization locals
    let (surface_knots, surface_mults) = s.knots_with_nurb(k, nurb_dir, None)?;
    let (curve_knots, curve_mults) = curve_knots;

    // The surface and genCurve analytic domains must be compatible
    let tol = EFF_ZERO * (1.0 + max2(surface_anal.max_dimension(), curve_anal.max_dimension()));
    let mut rtn = surface_anal.is_contained_by(&curve_anal, tol)
        && curve_anal.is_contained_by(&surface_anal, tol);

    // The surface and genCurve knot vectors must be the same
    if surface_knots.len() != curve_knots.len() {
        rtn = false;
    }

    // for every knot and multiplicity
    let mut ii = 0;
    while ii < surface_knots.len() && rtn {
        let (Some(&sk), Some(&ck), Some(&sm), Some(&cm)) = (
            surface_knots.get(ii),
            curve_knots.get(ii),
            surface_mults.get(ii),
            curve_mults.get(ii),
        ) else {
            return Err(invalid("knot and multiplicity counts differ"));
        };
        let mut test = are_same(sk, ck);
        rtn &= test;
        test &= sm == cm;
        rtn &= test;
        ii += 1;
    }

    // all done
    Ok(rtn)
}

/// [`has_same_parameterization`] of a curve derived from `SmBSplineCurve`.
fn has_same_parameterization_curve(
    k: &Kernel,
    s: &Surface,
    analytic_dir: SurfParamType,
    nurb_dir: SurfParamType,
    curve: &Curve,
) -> Result<bool> {
    let anal = curve_step_interval(curve)?;
    let knots = curve_b_spline(k, curve)?.knots(None)?;
    has_same_parameterization(k, s, analytic_dir, nurb_dir, anal, &knots)
}

// ---- SmAxis2Placement ---------------------------------------------------------------

/// `SmAxis2Placement::AssertValid` (`SM_LEVEL_0`): orthogonal unit x and y axes,
/// reported about `key` into `list`.
///
/// # Errors
///
/// Those of [`AssertReport::new`].
pub fn axis2_placement_assert_valid(
    p: &Axis2Placement,
    list: Option<&mut AssertArray>,
    key: ObjectKey,
) -> Result<bool> {
    let mut r = Reporter {
        list,
        key,
        level: 0,
        class_string: "SmAxis2Placement",
        face: None,
    };
    placement_assert_valid(p, &mut r)
}

fn placement_assert_valid(p: &Axis2Placement, r: &mut Reporter<'_>) -> Result<bool> {
    const CLASS: i64 = AXIS2_PLACEMENT_TYPE;
    const NAME: &str = "SmAxis2Placement";
    let x = p.x_axis();
    let y = p.y_axis();
    let mut rtn = true;

    // m_vXAxis and m_vYAxis are orthogonal
    let d0 = x.dot(y).abs();
    rtn &= r.report_as(CLASS, CLASS, NAME, 0, 0, d0 < EFF_ZERO, EFF_ZERO, d0)?;

    // m_vXAxis is a unit vector
    let d1 = (x.dot(x) - 1.0).abs();
    rtn &= r.report_as(CLASS, CLASS, NAME, 1, 0, d1 < EFF_ZERO, EFF_ZERO, d1)?;

    // m_vYAxis is a unit vector (the value is not made absolute, as upstream)
    let d2 = y.dot(y) - 1.0;
    rtn &= r.report_as(CLASS, CLASS, NAME, 2, 0, d2.abs() < EFF_ZERO, EFF_ZERO, d2)?;

    Ok(rtn)
}

// ---- SmPlane ------------------------------------------------------------------------

fn plane_of(s: &Surface) -> Result<&Plane> {
    match s.kind() {
        SurfaceKind::Plane(p) => Ok(p),
        _ => Err(invalid("not a plane")),
    }
}

/// Certified O(1), zero-allocation validity proof for a clean `Plane` that already carries
/// its 2×2 clamped degree-(1,1) non-rational NURB (`p.base().gw_nurb().is_some()`).
///
/// Returns `Ok(true)` only when every test of `SmSurface::AssertValid`,
/// `SmBSplineSurface::AssertValid`, `SmAxis2Placement::AssertValid`, and
/// `SmPlane::AssertValid` is mathematically guaranteed to pass without mutation; otherwise
/// returns `Ok(false)` so the caller runs the full validator verbatim.
fn clean_plane_with_nurb_valid(k: &Kernel, s: &Surface, p: &Plane) -> Result<bool> {
    let Some(nurb) = p.base().gw_nurb() else {
        return Ok(false);
    };
    // SmSurface test 0: owner type
    let owner_ok = s.owner().is_none_or(|o| {
        matches!(
            o.type_code,
            FACE_TYPE
                | OFFSET_SURFACE_TYPE
                | CRV_ON_SURF_TYPE
                | TANGENT_FIELD_TYPE
                | SRF_IN_VOLUME_TYPE
        )
    });
    if !owner_ok {
        return Ok(false);
    }

    // SmAxis2Placement tests 0..=2: finite orthonormal x/y axes
    let pos = p.position();
    let origin = pos.origin();
    let x = pos.x_axis();
    let y = pos.y_axis();
    let finite_bounded = |v: Vec3| {
        v.x.is_finite()
            && v.y.is_finite()
            && v.z.is_finite()
            && v.x.abs() < 1.0e140
            && v.y.abs() < 1.0e140
            && v.z.abs() < 1.0e140
    };
    if !finite_bounded(origin) || !finite_bounded(x) || !finite_bounded(y) {
        return Ok(false);
    }
    if x.dot(y).abs() >= EFF_ZERO
        || (x.dot(x) - 1.0).abs() >= EFF_ZERO
        || (y.dot(y) - 1.0).abs() >= EFF_ZERO
    {
        return Ok(false);
    }

    // SmPlane tests 0, 1, 3, 4: positive finite analytic domain and UV scales
    let anal = p.step_uv_domain();
    let scale = p.uv_scale();
    let anal_u_len = anal.x_length();
    let anal_v_len = anal.y_length();
    if !(anal.u_min().is_finite()
        && anal.u_max().is_finite()
        && anal.v_min().is_finite()
        && anal.v_max().is_finite()
        && anal_u_len.is_finite()
        && anal_v_len.is_finite()
        && anal_u_len > EFF_ZERO
        && anal_v_len > EFF_ZERO
        && scale.x.is_finite()
        && scale.y.is_finite()
        && scale.x > EFF_ZERO
        && scale.y > EFF_ZERO)
    {
        return Ok(false);
    }

    // Single-span clamped degree-(1,1) 2×2 non-rational NURB ->
    //   * SmBSplineSurface test 0 (has NURB), test 1 (knot mult <= deg+1, no interior knots),
    //     test 2 (no interior knots -> no internal pole), test 3 (2×2 -> no interior row/col),
    //     test 5 (2×2 open net -> 1 step per line -> strictly monotone) all pass.
    //   * SmSurface test 4 (no interior knots -> C_inf >= G1) passes.
    if nurb.p() != 1 || nurb.q() != 1 || nurb.n() != 1 || nurb.m() != 1 {
        return Ok(false);
    }
    let u_knots = nurb.u_knots();
    let v_knots = nurb.v_knots();
    let (&[u0, u0b, u1a, u1], &[v0, v0b, v1a, v1]) = (u_knots, v_knots) else {
        return Ok(false);
    };
    if !(u0.is_finite()
        && u1.is_finite()
        && v0.is_finite()
        && v1.is_finite()
        && u0 == u0b
        && u1a == u1
        && u0 < u1
        && v0 == v0b
        && v1a == v1
        && v0 < v1)
    {
        return Ok(false);
    }

    // SmPlane test 2: natural NURB domain matches analytic domain within EFF_ZERO
    let natural = Extent2d::from_bounds(u0, v0, u1, v1);
    if !natural.are_equal(&anal, EFF_ZERO) {
        return Ok(false);
    }

    // All 4 control points: non-rational, finite, bounded, matching analytic corners within
    // scaled_zero (SmPlane test 5 checks (u0,v0) and (u1,v1); checking all 4 also certifies
    // exact rectangle geometry for SmSurface tests 1, 2, 3, 5, 6 and closure in test 5/6).
    let (Ok(c00), Ok(c01), Ok(c10), Ok(c11)) = (
        nurb.cpt(0, 0),
        nurb.cpt(0, 1),
        nurb.cpt(1, 0),
        nurb.cpt(1, 1),
    ) else {
        return Ok(false);
    };
    let mut max_coord = 0.0_f64;
    let corners = [
        (Point2::new(u0, v0), c00),
        (Point2::new(u0, v1), c01),
        (Point2::new(u1, v0), c10),
        (Point2::new(u1, v1), c11),
    ];
    for (uv, cp) in corners {
        if cp.w != crate::nurbs::math::NOW {
            return Ok(false);
        }
        let nurb_pt = Point3::new(cp.x, cp.y, cp.z);
        if !finite_bounded(nurb_pt) {
            return Ok(false);
        }
        let anal_pt = p.evaluate_point(uv);
        if !finite_bounded(anal_pt) {
            return Ok(false);
        }
        let scaled_zero = EFF_ZERO * (1.0 + anal_pt.max_dimension());
        if !anal_pt.closer_than(scaled_zero, nurb_pt) {
            return Ok(false);
        }
        max_coord = max_coord
            .max(nurb_pt.max_dimension())
            .max(anal_pt.max_dimension());
    }

    // Conservative tolerance floor covering SmSurface tests 1, 2, 3, 5, 6 and
    // SmBSplineSurface closure/degeneracy queries: every side must strictly exceed 100× it.
    let face_z = s.face_zone_tol_3d()?.unwrap_or(0.0);
    let a_tol = surface_approx_tol(k, s)?;
    let z_sys = zone_tol_3d(k, SmallTopoType::NormalSize);
    let x_tol = xsect_tol_3d_from_zones(k, z_sys, z_sys);
    if !(face_z.is_finite()
        && face_z >= 0.0
        && a_tol.is_finite()
        && z_sys.is_finite()
        && x_tol.is_finite())
    {
        return Ok(false);
    }
    let safe_tol = EFF_ZERO_DEG
        .max(ZONE_TOL_3D)
        .max(z_sys)
        .max(x_tol)
        .max(face_z)
        .max(a_tol);
    let min_side = 100.0 * (safe_tol + EFF_ZERO * (1.0 + max_coord));
    let u_len_3d = anal_u_len * scale.x;
    let v_len_3d = anal_v_len * scale.y;
    if !(u_len_3d.is_finite() && v_len_3d.is_finite() && u_len_3d > min_side && v_len_3d > min_side)
    {
        return Ok(false);
    }
    let p00 = Point3::new(c00.x, c00.y, c00.z);
    let p01 = Point3::new(c01.x, c01.y, c01.z);
    let p10 = Point3::new(c10.x, c10.y, c10.z);
    let p11 = Point3::new(c11.x, c11.y, c11.z);
    if p00.distance(p10) <= min_side
        || p01.distance(p11) <= min_side
        || p00.distance(p01) <= min_side
        || p10.distance(p11) <= min_side
    {
        return Ok(false);
    }
    Ok(true)
}

/// `SmPlane::AssertValid`.
fn plane_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    let p = plane_of(s)?;
    if k.memoize_curve_caches && r.bases() && clean_plane_with_nurb_valid(k, s, p)? {
        k.check_cancelled("surface::surface::assert_valid")?;
        if let Some(l) = r.list.as_deref_mut() {
            l.set_last_add(false);
        }
        return Ok(true);
    }

    let mut rtn = true;

    rtn &= if r.bases() {
        b_spline_surface_assert_valid(k, s, r)?
    } else {
        true
    };

    rtn &= placement_assert_valid(p.position(), r)?;

    let anal = p.step_uv_domain();
    rtn &= r.report(
        PLANE_TYPE,
        0,
        0,
        anal.x_length() > EFF_ZERO,
        EFF_ZERO,
        anal.x_length(),
    )?;
    rtn &= r.report(
        PLANE_TYPE,
        1,
        0,
        anal.y_length() > EFF_ZERO,
        EFF_ZERO,
        anal.y_length(),
    )?;

    if p.base().gw_nurb().is_some() {
        let natural = s.natural_uv_domain_with_nurb(k)?;

        rtn &= r.report(
            PLANE_TYPE,
            2,
            0,
            natural.are_equal(&anal, EFF_ZERO),
            EFF_ZERO,
            UNDEF,
        )?;

        for uv in [
            Point2::new(natural.u_min(), natural.v_min()),
            Point2::new(natural.u_max(), natural.v_max()),
        ] {
            let anal_pt = s.evaluate_point(k, uv)?;
            let nurb_pt = p.base().evaluate_point(uv)?;
            // Not upstream (solidcraft#32209): both points are sums from the plane's origin, so a
            // point near zero on a plane whose origin is far from it carries the rounding of
            // those sums, more than its own size shows.
            let origin = p.position().origin();
            let size = origin.max_dimension() + anal_pt.distance(origin);
            let scaled_zero = contact_reach(EFF_ZERO * (1.0 + anal_pt.max_dimension()), size);
            rtn &= r.report(
                PLANE_TYPE,
                5,
                0,
                anal_pt.closer_than(scaled_zero, nurb_pt),
                scaled_zero,
                anal_pt.distance(nurb_pt),
            )?;
        }
    }

    let scale = p.uv_scale();
    rtn &= r.report(PLANE_TYPE, 3, 0, scale.x > EFF_ZERO, EFF_ZERO, scale.x)?;
    rtn &= r.report(PLANE_TYPE, 4, 0, scale.y > EFF_ZERO, EFF_ZERO, scale.y)?;

    Ok(rtn)
}

// ---- SmSurfOfRevolution and derived classes --------------------------------------------

/// The `SmSurfOfRevolution` part of a cone, cylinder, sphere, torus or surface of
/// revolution, as it is now.
fn rev_of(s: &Surface) -> Result<&SurfOfRevolution> {
    match s.kind() {
        SurfaceKind::Cone(c) => Ok(c.rev()),
        SurfaceKind::Sphere(sp) => Ok(sp.base()),
        SurfaceKind::Torus(t) => Ok(t.base()),
        SurfaceKind::SurfOfRevolution(sr) => Ok(sr),
        _ => Err(invalid("not a surface of revolution")),
    }
}

/// The tolerance on a cone generator's line scale against `1/cos(half angle)`, the half
/// angle in radians. The cone keeps its half angle in degrees, so `1/cos` of it carries the
/// angle's own rounding: a few ulps of the angle, times `d(1/cos)/d(angle) = sin/cos^2`.
/// That is far below the relative `EFF_ZERO` until the cone is nearly flat (half angle near
/// 90 degrees, where cos is tiny), and then it is the larger term.
fn generator_scale_tolerance(line_scale: f64, half_angle: f64) -> f64 {
    let angle_rounding = 4.0 * f64::EPSILON * half_angle.abs();
    let conditioning = det::sin(half_angle).abs() / (det::cos(half_angle) * det::cos(half_angle));
    (1.0 + line_scale) * EFF_ZERO + conditioning * angle_rounding
}

fn cone_of(s: &Surface) -> Result<&Cone> {
    match s.kind() {
        SurfaceKind::Cone(c) => Ok(c),
        _ => Err(invalid("not a cone")),
    }
}

fn sphere_of(s: &Surface) -> Result<&Sphere> {
    match s.kind() {
        SurfaceKind::Sphere(sp) => Ok(sp),
        _ => Err(invalid("not a sphere")),
    }
}

fn torus_of(s: &Surface) -> Result<&Torus> {
    match s.kind() {
        SurfaceKind::Torus(t) => Ok(t),
        _ => Err(invalid("not a torus")),
    }
}

/// `GetInsideOut` of a curve derived from `SmBSplineCurve` ([`Curve::inside_out_bit`]).
fn curve_inside_out(c: &Curve) -> bool {
    c.inside_out_bit()
}

/// `GetInsideOut` of the surface (cone, sphere and torus have the bit).
fn surface_inside_out(s: &Surface) -> bool {
    match s.kind() {
        SurfaceKind::Cone(c) => c.inside_out(),
        SurfaceKind::Sphere(sp) => sp.inside_out(),
        SurfaceKind::Torus(t) => t.inside_out(),
        _ => false,
    }
}

/// `CreateGeneratorFromAngle(crContext, 0.0, pGenCurve)` followed by
/// `HasSameParameterization(SM_SP_V, m_bSwapUV ? SM_SP_U : SM_SP_V, pGenCurve)`.
fn generator_has_same_parameterization(k: &Kernel, s: &Surface) -> Result<bool> {
    let rev = rev_of(s)?;
    let gen = rev.create_generator_from_angle(k, 0.0)?;
    let nurb_dir = if rev.swap_uv() {
        SurfParamType::U
    } else {
        SurfParamType::V
    };
    has_same_parameterization_curve(k, s, SurfParamType::V, nurb_dir, &gen)
}

/// Number of sample points along the generator curve checked against the NURBS form.
const REV_GEN_SAMPLE_COUNT: usize = 4;

/// Samples a surface of revolution's generator curve at [`REV_GEN_SAMPLE_COUNT`]
/// evenly spaced parameters, rotated to `anal_min_x` (degrees), together with the
/// spatial scale spanned by those samples: the largest of their coordinate magnitudes,
/// their bounding-box diagonal, and their distance from the revolution axis.
///
/// Using this full generator scale keeps the NURBS compatibility tolerances invariant
/// when one end of a long or wide surface happens to sit near the origin.
fn revolution_generator_samples(
    k: &Kernel,
    rev: &SurfOfRevolution,
    gen: &Curve,
    anal_min_x: f64,
) -> Result<([Point3; REV_GEN_SAMPLE_COUNT], f64)> {
    let ivl = gen.natural_interval();
    let cos = det::cos(anal_min_x * PI / 180.0);
    let sin = det::sin(anal_min_x * PI / 180.0);
    let pos = rev.position();
    let o = pos.origin();
    let x = pos.x_axis();
    let y = pos.y_axis();
    let z = pos.z_axis();
    let gen_b = curve_b_spline(k, gen)?;

    let mut points = [Point3::new(0.0, 0.0, 0.0); REV_GEN_SAMPLE_COUNT];
    let mut min = Point3::new(0.0, 0.0, 0.0);
    let mut max = Point3::new(0.0, 0.0, 0.0);
    let mut coord = 0.0_f64;
    let mut max_radius = 0.0_f64;
    let mut all_finite = true;

    for (ii, slot) in points.iter_mut().enumerate() {
        let param = if ii == 0 {
            0.0
        } else if ii == REV_GEN_SAMPLE_COUNT - 1 {
            1.0
        } else {
            ii as f64 / (REV_GEN_SAMPLE_COUNT - 1) as f64
        };
        let raw = gen_b.evaluate_point(ivl.evaluate(param))?;
        let (d_r, _) = line_point_distance(o, z, raw);
        // the generator turned about the axis from where it lies, as the evaluation turns it
        // (not upstream, which takes it to lie along the placement's X axis)
        let (along_x, along_y) = ((raw - o).dot(x), (raw - o).dot(y));
        let p = raw - (along_x * x + along_y * y)
            + (along_x * (cos * x + sin * y) + along_y * (cos * y - sin * x));
        *slot = p;
        if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() && d_r.is_finite() {
            if ii == 0 {
                min = p;
                max = p;
            } else {
                min.x = min2(min.x, p.x);
                min.y = min2(min.y, p.y);
                min.z = min2(min.z, p.z);
                max.x = max2(max.x, p.x);
                max.y = max2(max.y, p.y);
                max.z = max2(max.z, p.z);
            }
            coord = max2(coord, p.max_dimension());
            max_radius = max2(max_radius, d_r.abs());
        } else {
            all_finite = false;
        }
    }

    let scale = if all_finite {
        max2(max2(coord, (max - min).length()), max_radius)
    } else {
        0.0
    };
    Ok((points, scale))
}

/// `SmSurfOfRevolution::AssertValid`.
#[allow(clippy::too_many_lines)]
fn surf_of_revolution_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    const CLASS: i64 = SURF_OF_REVOLUTION_TYPE;
    let mut rtn = true;
    let mut gen_samples: Option<([Point3; REV_GEN_SAMPLE_COUNT], f64)> = None;

    if has_nurb(s) {
        rtn &= if r.bases() {
            b_spline_surface_assert_valid(k, s, r)?
        } else {
            true
        };
    }

    /*  0 */
    // m_pGenCurve shares the same context (one kernel: always)
    rtn &= r.report(CLASS, 0, 0, true, UNDEF, UNDEF)?;

    /*  1 */
    // m_vPolarConverter shares the same context (one kernel: always)
    rtn &= r.report(CLASS, 1, 0, true, UNDEF, UNDEF)?;

    let rev = rev_of(s)?;
    let anal = rev.step_uv_domain();
    if let Some(gen) = rev.gen_curve() {
        /* 11 */
        // GenCurve and Surface InsideOut bit values must match
        rtn &= r.report(
            CLASS,
            11,
            0,
            curve_inside_out(gen) == surface_inside_out(s),
            UNDEF,
            UNDEF,
        )?;

        if has_nurb(s) {
            /*  2 */
            // GenCurve Anal and NURB intervals must match appropriate Surface Domain Intervals
            let nurb_dir = if rev.swap_uv() {
                SurfParamType::U
            } else {
                SurfParamType::V
            };
            let same = has_same_parameterization_curve(k, s, SurfParamType::V, nurb_dir, gen)?;
            rtn &= r.report(CLASS, 2, 0, same, EFF_ZERO, UNDEF)?;

            /*  3 */
            // compare a GenCurve near midPoint evaluation
            if rtn && rev.polar_converter().is_polar_conversion_possible() {
                let gen_scale = if let Some((_, scale)) = gen_samples {
                    scale
                } else {
                    let sampled = revolution_generator_samples(k, rev, gen, anal.min().x)?;
                    let scale = sampled.1;
                    gen_samples = Some(sampled);
                    scale
                };
                let step_uv = anal.evaluate(0.0, 0.4567);
                let nurb_uv = s.convert_uv_from_step_to_nurbs(k, step_uv)?;
                let step_point = s.evaluate_step_point(k, step_uv)?;
                let nurb_point = s.evaluate_point(k, nurb_uv)?;
                let scaled_zero = EFF_ZERO * (1.0 + max2(step_point.max_dimension(), gen_scale));
                rtn &= r.report(
                    CLASS,
                    3,
                    0,
                    step_point.closer_than(scaled_zero, nurb_point),
                    scaled_zero,
                    step_point.distance(nurb_point),
                )?;
            }
        }
    }

    let rev = rev_of(s)?;
    let scaled_ang_zero = EFF_ZERO * 100.0 * 360.0;
    let sweep_ivl_deg = anal.u_interval();
    let sweep_min_deg = sweep_ivl_deg.min();
    let sweep_max_deg = sweep_ivl_deg.max();
    let polar = rev.polar_converter();
    let ang_count = polar.angles.len();

    if rtn && polar.is_polar_conversion_possible() {
        let first_ang_deg = *polar
            .angles
            .first()
            .ok_or_else(|| invalid("empty polar angle table"))?;
        let last_ang_deg = *polar
            .angles
            .last()
            .ok_or_else(|| invalid("empty polar angle table"))?;

        /*  4 */
        // lAngCount must be greater than one
        rtn &= r.report(CLASS, 4, 0, ang_count > 1, UNDEF, UNDEF)?;

        /*  5 */
        // First polar angle is start SweepInterval bounds
        rtn &= r.report(
            CLASS,
            5,
            0,
            are_same_to_tol(first_ang_deg, sweep_min_deg, scaled_ang_zero)
                || are_same_to_tol(first_ang_deg, sweep_max_deg, scaled_ang_zero),
            scaled_ang_zero,
            max2(
                (first_ang_deg - sweep_min_deg).abs(),
                (first_ang_deg - sweep_max_deg).abs(),
            ),
        )?;

        /*  6 */
        // Last polar angle must equal end SweepInterval bounds
        rtn &= r.report(
            CLASS,
            6,
            0,
            are_same_to_tol(last_ang_deg, sweep_min_deg, scaled_ang_zero)
                || are_same_to_tol(last_ang_deg, sweep_max_deg, scaled_ang_zero),
            scaled_ang_zero,
            max2(
                (last_ang_deg - sweep_min_deg).abs(),
                (last_ang_deg - sweep_max_deg).abs(),
            ),
        )?;
    }

    if let Some(polar_curve) = rev.polar_curve() {
        /* 12 */
        // PolarCurve InsideOut bit values must be FALSE
        rtn &= r.report(CLASS, 12, 0, !polar_curve.inside_out(), UNDEF, UNDEF)?;

        if has_nurb(s) {
            /*  7 */
            // PolarCurve Anal and NURB intervals must match appropriate Surface Domain Intervals
            let nurb_dir = if rev.swap_uv() {
                SurfParamType::V
            } else {
                SurfParamType::U
            };
            let polar_b = if polar_curve.base().gw_nurb().is_some() {
                Cow::Borrowed(polar_curve.base())
            } else {
                let mut e = polar_curve.clone();
                ignore_status(e.make_nurb(k))?;
                Cow::Owned(e.base().clone())
            };
            let knots = polar_b.knots(None)?;
            let same = has_same_parameterization(
                k,
                s,
                SurfParamType::U,
                nurb_dir,
                polar_curve.step_interval(),
                &knots,
            )?;
            rtn &= r.report(CLASS, 7, 0, same, EFF_ZERO, UNDEF)?;

            /*  8 */
            // compare a Sweep near midPoint evaluation
            if rtn && rev.polar_converter().is_polar_conversion_possible() {
                let gen_scale = if let Some((_, scale)) = gen_samples {
                    scale
                } else if let Some(gen) = rev.gen_curve() {
                    let sampled = revolution_generator_samples(k, rev, gen, anal.min().x)?;
                    let scale = sampled.1;
                    gen_samples = Some(sampled);
                    scale
                } else {
                    0.0
                };
                let step_uv = anal.evaluate(0.4567, 0.7654);
                let nurb_uv = s.convert_uv_from_step_to_nurbs(k, step_uv)?;
                let step_point = s.evaluate_step_point(k, step_uv)?;
                let nurb_point = s.evaluate_point(k, nurb_uv)?;
                let scaled_zero =
                    EFF_ZERO * 10.0 * (1.0 + max2(step_point.max_dimension(), gen_scale));
                let dist = step_point.distance(nurb_point);
                rtn &= r.report(CLASS, 8, 0, dist < scaled_zero, scaled_zero, dist)?;
            }
        }
    }

    // SurfaceNurb/GenCurveNurb compatibility
    let rev = rev_of(s)?;
    if let (true, Some(gen)) = (has_nurb(s), rev.gen_curve()) {
        let part = b_spline_part(s).ok_or_else(|| invalid("not an SmBSplineSurface"))?;
        let uv_domain = s.natural_uv_domain_with_nurb(k)?;
        let swap_uv = rev.swap_uv();
        let (crv_points, gen_scale) = if let Some(sampled) = gen_samples {
            sampled
        } else {
            revolution_generator_samples(k, rev, gen, anal.min().x)?
        };
        let scaled_zero = EFF_ZERO * 100.0 * (1.0 + gen_scale);

        for (ii, &crv_point) in crv_points.iter().enumerate() {
            let param = if ii == 0 {
                0.0
            } else if ii == REV_GEN_SAMPLE_COUNT - 1 {
                1.0
            } else {
                ii as f64 / (REV_GEN_SAMPLE_COUNT - 1) as f64
            };
            let surf_u0 = part.evaluate_point(uv_domain.evaluate(0.0, param))?;
            let surf_v0 = part.evaluate_point(uv_domain.evaluate(param, 0.0))?;
            let dist_u0 = (crv_point - surf_u0).length();
            let dist_v0 = (crv_point - surf_v0).length();

            if swap_uv {
                /*  9 */
                // A GenCurve eval does not map to Surface eval within dScaledZero
                rtn &= r.report(CLASS, 9, 0, dist_v0 < scaled_zero, scaled_zero, dist_v0)?;
            } else {
                /* 10 */
                // A GenCurve eval does not map to Surface eval within dScaledZero
                rtn &= r.report(CLASS, 10, 0, dist_u0 < scaled_zero, scaled_zero, dist_u0)?;
            }
        }
    }

    /* 13 */
    // Analytic U Direction Domain too large (reported as 13, its label; upstream reports
    // it as test 2, WR-538)
    let ivl_u = anal.u_interval();
    rtn &= r.report(
        CLASS,
        13,
        0,
        ivl_u.length() <= 360.0 + EFF_ZERO_DEG,
        EFF_ZERO_DEG,
        ivl_u.length() - 360.0,
    )?;

    /* 14 */
    // Bad GenCurve Owner (upstream dereferences the generator)
    let rev = rev_of(s)?;
    let gen = rev
        .gen_curve()
        .ok_or_else(|| invalid("surface of revolution without generator"))?;
    let owner_ok = gen.owner().is_none_or(|o| o.key.0 == r.key.0);
    rtn &= r.report(CLASS, 14, 0, owner_ok, UNDEF, UNDEF)?;

    /* 15 */
    // Bad GenCurve length degenerates SurfOfRevolution to an approximate circular curve
    let degenerate = is_degenerate_curve(k, Some(gen), &gen.natural_interval(), None)?;
    rtn &= r.report(CLASS, 15, 0, !degenerate, UNDEF, UNDEF)?;

    // SM_ASSERT_REMOVE_CASCADING_REPORT(15, SmSurface, 5, this)
    if let Some(l) = r.list.as_deref_mut() {
        let key = Some(r.key);
        if l.find_report(key, 15, CLASS, key, None).is_some() {
            while let Some(i) = l.find_report(key, 5, SURFACE_TYPE, key, None) {
                l.remove_at(i);
            }
        }
    }

    Ok(rtn)
}

/// `ANALYTIC_TOL_SCALE` (`SmConfig.h`).
const ANALYTIC_TOL_SCALE: f64 = 100.0;

fn extrusion_of(s: &Surface) -> Result<&SurfOfExtrusion> {
    match s.kind() {
        SurfaceKind::SurfOfExtrusion(e) => Ok(e),
        _ => Err(invalid("not an SmSurfOfExtrusion")),
    }
}

/// `SmVector3d::AngleBetween` with its status ignored: the angle it writes, `0` when
/// a vector has zero length.
fn angle_or_zero(a: Vec3, b: Vec3) -> f64 {
    a.angle_between(b).unwrap_or(0.0)
}

/// Whether `angle_rad` is within `SM_EFF_ZERO_RAD` of `0` or `PI`, and its distance to
/// the nearer one (`smos_Min(smos_Fabs(a), smos_Fabs(a - SM_PI))`).
fn parallel_angle(angle_rad: f64) -> (bool, f64) {
    (
        is_zero_to_tol(angle_rad, EFF_ZERO_RAD) || is_zero_to_tol(angle_rad - PI, EFF_ZERO_RAD),
        min2(angle_rad.abs(), (angle_rad - PI).abs()),
    )
}

/// `GlobalPropertyAnalysis(SM_CP_PARALLEL_TO_VECTOR)` of the generator over its
/// natural interval with the extrusion vector: whether it found no solution. The
/// status is ignored, as upstream: a failed analysis leaves `sSolutions` empty (it is
/// reset on entry, and the failing check, `AngleBetween` of a zero-length extrusion
/// vector in `SmCurvePropertyGS::LocalSolve`, runs before a solution is kept), so it
/// counts as none found. [`SolidError::Unported`] still propagates.
fn no_tangent_along(k: &Kernel, gen: &Curve, extrusion_vec: Vec3, tol: f64) -> Result<bool> {
    let vectors = [extrusion_vec];
    let opts = PropertyAnalysisOptions::<OperandObject> {
        property_value: Some(0.0),
        opt_vectors: &vectors,
        want_comb: false,
        handle: None,
    };
    match gen.global_property_analysis(
        k,
        &gen.natural_interval(),
        CurvePropertyType::ParallelToVector,
        tol,
        &opts,
    ) {
        Ok(found) => Ok(found.solutions.is_empty()),
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        Err(_) => Ok(true),
    }
}

/// The angle (degrees) by which the STEP angle `step_deg` of a circle or ellipse may come
/// back changed from its NURB parameter; `0` for every other generator, whose conversion goes
/// through no point. Not upstream.
///
/// The way back reads the angle from the NURB's point, whose coordinates are rounded at their
/// own size, however small the arc is. An error `e` of the point turns the angle by up to
/// `e / r` radians, `r` the smaller radius (`d theta = (x dy - y dx) / r^2`). `e` is the
/// coordinate-aware zero `SM_EFF_ZERO (1 + |p|)`, within which the conversion itself takes two
/// points for one ([`crate::curve::ellipse::PolarConversion::convert_to_nurbs_parameter`]).
fn arc_angle_rounding(gen: Option<&Curve>, step_deg: f64) -> f64 {
    let Some(CurveKind::Ellipse(arc)) = gen.map(Curve::kind) else {
        return 0.0;
    };
    let radius = min2(arc.radius_x.abs(), arc.radius_y.abs());
    if radius > 0.0 {
        EFF_ZERO * (1.0 + arc.step_point(step_deg).max_dimension()) / radius * 180.0 / PI
    } else {
        0.0
    }
}

/// `SmSurfOfExtrusion::AssertValid`.
#[allow(clippy::too_many_lines)]
fn surf_of_extrusion_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    const CLASS: i64 = SURF_OF_EXTRUSION_TYPE;
    let mut rtn = true;

    // call the base class AssertValid
    if has_nurb(s) {
        rtn &= if r.bases() {
            b_spline_surface_assert_valid(k, s, r)?
        } else {
            true
        };
    }

    let ext = extrusion_of(s)?;
    let extrusion_vec = ext.extrusion_vector();
    let anal = ext.step_uv_domain();

    // 0. m_vExtrusionVec is initialized and nonZero length
    rtn &= r.report(CLASS, 0, 0, !extrusion_vec.is_undef(), UNDEF, UNDEF)?;
    let length = extrusion_vec.length();
    rtn &= r.report(CLASS, 1, 0, length > EFF_ZERO, EFF_ZERO, length)?;

    // 1. AnalUVDomain Check - it has a nonZero area
    rtn &= r.report(
        CLASS,
        2,
        0,
        anal.x_length() > EFF_ZERO,
        EFF_ZERO,
        anal.x_length(),
    )?;
    rtn &= r.report(
        CLASS,
        3,
        0,
        anal.y_length() > EFF_ZERO,
        EFF_ZERO,
        anal.y_length(),
    )?;

    // 2. Domain consistency
    if let Some(gen) = ext.gen_curve() {
        /* 24 */
        // GenCurve InsideOut bit (if it has one) must be FALSE
        rtn &= r.report(CLASS, 24, 0, !curve_inside_out(gen), UNDEF, UNDEF)?;

        if has_nurb(s) {
            /* 25 */
            // GenCurve must have same parameterization as Surface in GenCurve direction
            let nurb_dir = if ext.swap_uv() {
                SurfParamType::V
            } else {
                SurfParamType::U
            };
            let same = has_same_parameterization_curve(k, s, SurfParamType::U, nurb_dir, gen)?;
            rtn &= r.report(CLASS, 25, 0, same, EFF_ZERO, UNDEF)?;
        }

        /* 26 */
        // GenCurve owner must be this SmSurfOfExtrusion object
        let owner_ok = gen.owner().is_none_or(|o| o.key.0 == r.key.0);
        rtn &= r.report(CLASS, 26, 0, owner_ok, UNDEF, UNDEF)?;

        /* 27 */
        // GenCurve context must be this SmSurfOfExtrusion context (one kernel: always)
        rtn &= r.report(CLASS, 27, 0, true, UNDEF, UNDEF)?;
    }

    // check that STEP and Nurb representations are the same
    let tol_u = EFF_ZERO * (1.0 + anal.u_interval().length());
    let tol_v = EFF_ZERO * (1.0 + anal.v_interval().length());

    if has_nurb(s) {
        const COUNT: usize = 3;
        for ii in 0..=COUNT {
            for jj in 0..=COUNT {
                // check UV conversions
                let step_uv = anal.evaluate(ii as f64 / COUNT as f64, jj as f64 / COUNT as f64);
                let nurb_uv = s.convert_uv_from_step_to_nurbs(k, step_uv)?;
                let test_step_uv = s.convert_uv_from_nurbs_to_step(k, nurb_uv)?;

                let turn_tol = tol_u + arc_angle_rounding(extrusion_of(s)?.gen_curve(), step_uv.x);
                let good_u = is_zero_to_tol(step_uv.x - test_step_uv.x, turn_tol);
                let good_v = is_zero_to_tol(step_uv.y - test_step_uv.y, tol_v);
                if !good_u || !good_v {
                    rtn &= r.report(CLASS, 5, 0, good_u, turn_tol, step_uv.x - test_step_uv.x)?;
                    rtn &= r.report(CLASS, 5, 0, good_v, tol_v, step_uv.y - test_step_uv.y)?;
                }

                // check equivalent evaluations
                let step_point = s.evaluate_step_point(k, step_uv)?;
                let nurb_point = s.evaluate_point(k, nurb_uv)?;
                let dist = step_point.distance(nurb_point);
                rtn &= r.report(
                    CLASS,
                    6,
                    0,
                    is_zero_to_tol(dist, EFF_ZERO_SQRT),
                    EFF_ZERO_SQRT,
                    dist,
                )?;
            }
        }
    }

    // (upstream dereferences the generator from here on)
    let ext = extrusion_of(s)?;
    let gen = ext
        .gen_curve()
        .ok_or_else(|| invalid("surface of extrusion without generator"))?;

    // 3. check that m_vAnalUVDomain->UInterval is defined by the genCurve analytic interval
    let gen_step = curve_step_interval(gen)?;
    rtn &= r.report(
        CLASS,
        7,
        0,
        anal.u_interval().are_equal(&gen_step, tol_u),
        tol_u,
        UNDEF,
    )?;

    // 4. check that m_vOrigin is a point on m_pGenCurve
    let gen_ivl = gen.natural_interval();
    let origin = ext.origin();
    // Not upstream (WR-511, #1508; tangency-labs/smlib#31): a coordinate-aware zero, where
    // upstream's unscaled SM_EFF_ZERO misses an origin on the curve at coordinates of ~10
    let origin_tol = EFF_ZERO * (1.0 + origin.max_dimension());
    let solutions = gen.global_point_solve(
        k,
        &gen_ivl,
        SolverOperation::Intersect,
        origin,
        origin_tol,
        SolutionRequested::All,
        &GlobalPointSolveOptions::<OperandObject>::default(),
    )?;
    rtn &= r.report(CLASS, 8, 0, !solutions.is_empty(), UNDEF, UNDEF)?;

    // 5. Check cached m_vCurvePoint/m_vCurveVec information
    let pnt = gen.evaluate_point(k, gen_ivl.evaluate(0.45678))?;
    let tol =
        ANALYTIC_TOL_SCALE * EFF_ZERO * (1.0 + ext.origin().max_dimension() + pnt.max_dimension());

    let lin = gen.is_linear(k, tol, false)?;
    let planar = gen.is_planar(k, tol)?;
    let curve_point = ext.curve_point();
    let curve_vec = ext.curve_vec();
    if lin.linear {
        // m_vCurvePoint = Point on line, m_vCurveVec = Line Tangent
        let (dist, _) = line_point_distance(lin.line_point, lin.line_tangent, curve_point);
        let (parallel, off) = parallel_angle(angle_or_zero(lin.line_tangent, curve_vec));
        // Not upstream (WR-511, #34632): coordinate-aware zero matching Test #8 above,
        // where upstream's unscaled EFF_ZERO (1e-12) is under 1 ULP at 30 m coordinates.
        let point_tol = EFF_ZERO
            * (1.0
                + curve_point
                    .max_dimension()
                    .max(lin.line_point.max_dimension()));
        rtn &= r.report(
            CLASS,
            11,
            0,
            is_zero_to_tol(dist, point_tol),
            EFF_ZERO,
            dist,
        )?;
        rtn &= r.report(CLASS, 12, 0, parallel, EFF_ZERO_RAD, off)?;
    } else if planar.is_planar {
        // m_vCurvePoint = Point on Plane, m_vCurveVec = Plane Normal
        let dist = plane_point_distance(planar.point, planar.normal, curve_point)
            .map_err(|_| invalid("plane distance not computed (uninitialised upstream)"))?;
        let (parallel, off) = parallel_angle(angle_or_zero(planar.normal, curve_vec));
        // Not upstream: the coordinate-aware zero of test 8. A moved surface's point and the
        // plane found again from its moved generator are each rounded at their coordinates.
        let plane_tol =
            EFF_ZERO * (1.0 + max2(curve_point.max_dimension(), planar.point.max_dimension()));
        rtn &= r.report(
            CLASS,
            9,
            0,
            is_zero_to_tol(dist, plane_tol),
            plane_tol,
            dist,
        )?;
        rtn &= r.report(CLASS, 10, 0, parallel, EFF_ZERO_RAD, off)?;
    }

    // 6. check that every surface point is unique (no generator tangent along the sweep)
    match ext.orientation() {
        CurveOrientType::Linear => {
            let (parallel, off) = parallel_angle(angle_or_zero(lin.line_tangent, extrusion_vec));
            // geometry description check
            rtn &= r.report(
                CLASS,
                13,
                0,
                lin.linear && planar.is_planar,
                EFF_ZERO,
                UNDEF,
            )?;
            // unique sweep check
            rtn &= r.report(CLASS, 14, 0, !parallel, EFF_ZERO_RAD, off)?;
        }
        CurveOrientType::Perpendicular => {
            let (parallel, off) = parallel_angle(angle_or_zero(extrusion_vec, planar.normal));
            rtn &= r.report(
                CLASS,
                15,
                0,
                !lin.linear && planar.is_planar,
                EFF_ZERO,
                UNDEF,
            )?;
            // orthogonal sweep check
            rtn &= r.report(CLASS, 16, 0, parallel, EFF_ZERO_RAD, off)?;
        }
        CurveOrientType::Independent => {
            let off = angle_or_zero(extrusion_vec, planar.normal) - PI / 2.0;
            rtn &= r.report(
                CLASS,
                17,
                0,
                !lin.linear && planar.is_planar,
                EFF_ZERO,
                UNDEF,
            )?;
            // nonPlanar sweep check
            let nonplanar = !is_zero_to_tol(off, EFF_ZERO_RAD);
            rtn &= r.report(CLASS, 18, 0, nonplanar, EFF_ZERO_RAD, off)?;
        }
        CurveOrientType::Coplanar => {
            let off = angle_or_zero(extrusion_vec, planar.normal) - PI / 2.0;
            rtn &= r.report(
                CLASS,
                19,
                0,
                !lin.linear && planar.is_planar,
                EFF_ZERO,
                UNDEF,
            )?;
            // CoPlanar check
            rtn &= r.report(
                CLASS,
                20,
                0,
                is_zero_to_tol(off, EFF_ZERO_RAD),
                EFF_ZERO_RAD,
                off,
            )?;
            // look for points of tangency on GenCurve with the extrusion Vec direction
            let none = no_tangent_along(k, gen, extrusion_vec, tol)?;
            rtn &= r.report(CLASS, 21, 0, none, UNDEF, UNDEF)?;
        }
        CurveOrientType::NotPlanar => {
            rtn &= r.report(
                CLASS,
                22,
                0,
                !lin.linear && !planar.is_planar,
                EFF_ZERO,
                UNDEF,
            )?;
            // look for points of tangency on GenCurve with the extrusion Vec direction
            let none = no_tangent_along(k, gen, extrusion_vec, tol)?;
            rtn &= r.report(CLASS, 23, 0, none, UNDEF, UNDEF)?;
        }
        CurveOrientType::Undefined => {}
    }

    Ok(rtn)
}

/// `SmCone::AssertValid`.
fn cone_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    const CLASS: i64 = CONE_TYPE;
    let mut rtn = true;

    rtn &= if r.bases() {
        surf_of_revolution_assert_valid(k, s, r)?
    } else {
        true
    };

    let cone = cone_of(s)?;
    let top_radius = cone.top_radius();
    let bot_radius = cone.bot_radius();
    rtn &= r.report(
        CLASS,
        0,
        0,
        top_radius >= -EFF_ZERO && bot_radius >= -EFF_ZERO,
        EFF_ZERO,
        min2(top_radius, bot_radius),
    )?;

    let pos = cone.rev().position();
    let cone_orig = pos.origin();
    let cone_z = pos.z_axis();

    let same = generator_has_same_parameterization(k, s)?;
    rtn &= r.report(CLASS, 1, 0, same, EFF_ZERO, UNDEF)?;

    let cone = cone_of(s)?;
    let line = match cone.rev().gen_curve().map(Curve::kind) {
        Some(CurveKind::Line(l)) => Some(l),
        _ => None,
    };
    rtn &= r.report(CLASS, 4, 0, line.is_some(), UNDEF, UNDEF)?;
    if let Some(line) = line {
        let line_scale = line.line_scale();
        let half_angle = cone.semi_angle_deg() * (PI / 180.0);
        let cone_scale = 1.0 / det::cos(half_angle);
        let tol = generator_scale_tolerance(line_scale, half_angle);
        // A tolerance at least as large as the scale it checks means the stored angle no
        // longer fixes even the magnitude of `1/cos` (it may have rounded to 90 degrees), so
        // the comparison would accept any line scale: refuse instead.
        rtn &= r.report(
            CLASS,
            5,
            0,
            tol < cone_scale && are_same_to_tol(line_scale, cone_scale, tol),
            tol,
            line_scale - cone_scale,
        )?;
    }

    let anal_ivl_v = cone.rev().step_uv_domain().v_interval();
    let apex = cone.apex(k)?;
    rtn &= r.report(
        CLASS,
        6,
        0,
        apex.is_cylinder
            || !anal_ivl_v.contains_value(apex.param, EFF_ZERO)
            || anal_ivl_v.is_value_on_boundary(apex.param, EFF_ZERO).0,
        EFF_ZERO,
        UNDEF,
    )?;

    let nurb_uv = s.natural_uv_domain_with_nurb(k)?.evaluate(0.45678, 0.45678);
    let flags = EvaluateFlags {
        u_side: Side::Left,
        v_side: Side::Left,
        only_upper_half: true,
        non_zero_tangents: true,
    };
    let d = s.evaluate(k, nurb_uv, 1, 1, flags)?;
    let at = |i: usize, j: usize| -> Result<Vec3> {
        d.first()
            .and_then(|_| d.get(i))
            .and_then(|row| row.get(j))
            .copied()
            .ok_or_else(|| invalid("missing derivative"))
    };
    let d0 = at(0, 0)?;
    let sweep_dir = if cone_of(s)?.rev().swap_uv() {
        at(0, 1)?
    } else {
        at(1, 0)?
    };
    let on_axis = cone_orig + (d0 - cone_orig).dot(cone_z) * cone_z;
    let sweep_z = (d0 - on_axis).cross(sweep_dir);
    rtn &= r.report(
        CLASS,
        3,
        0,
        sweep_z.dot(cone_z) > 0.0,
        0.0,
        sweep_z.dot(cone_z),
    )?;

    Ok(rtn)
}

/// `SmCylinder::AssertValid`.
fn cylinder_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    const CLASS: i64 = CYLINDER_TYPE;
    let mut rtn = true;

    rtn &= if r.bases() {
        cone_assert_valid(k, s, r)?
    } else {
        true
    };

    let cone = cone_of(s)?;
    let semi = cone.semi_angle_deg();
    rtn &= r.report(CLASS, 0, 0, is_zero(semi), EFF_ZERO, semi)?;

    let ivl_u = cone.rev().step_uv_domain().u_interval();
    rtn &= r.report(
        CLASS,
        1,
        0,
        ivl_u.length() <= 360.0 + EFF_ZERO_DEG,
        EFF_ZERO_DEG,
        ivl_u.length() - 360.0,
    )?;
    rtn &= r.report(
        CLASS,
        2,
        0,
        ivl_u.max() <= 360.0 + EFF_ZERO_DEG,
        EFF_ZERO_DEG,
        ivl_u.max() - 360.0,
    )?;
    rtn &= r.report(
        CLASS,
        2,
        0,
        ivl_u.min() >= -360.0 - EFF_ZERO_DEG,
        EFF_ZERO_DEG,
        ivl_u.min() + 360.0,
    )?;

    Ok(rtn)
}

/// `SmSphere::AssertValid`.
fn sphere_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    const CLASS: i64 = SPHERE_TYPE;
    let mut rtn = true;

    rtn &= if r.bases() {
        surf_of_revolution_assert_valid(k, s, r)?
    } else {
        true
    };

    /*  0 */
    // must have a positive radius
    let radius = sphere_of(s)?.radius();
    rtn &= r.report(CLASS, 0, 0, radius > 0.0, 0.0, radius)?;

    /*  1 */
    // GenCurve AnalInterval must equal Surface->AnalUVDomain->GetVInterval
    let same = generator_has_same_parameterization(k, s)?;
    rtn &= r.report(CLASS, 1, 0, same, EFF_ZERO, UNDEF)?;

    /*  2 */
    // Analytic U Direction Domain too large: spheres can't overlap themselves
    let anal = sphere_of(s)?.base().step_uv_domain();
    let ivl_u = anal.u_interval();
    // (bIvlTooBig == FALSE)
    let fits = ivl_u.length() <= 360.0 + EFF_ZERO_DEG;
    rtn &= r.report(CLASS, 2, 0, fits, EFF_ZERO_DEG, ivl_u.length() - 360.0)?;

    /*  3 */
    // Analytic V Direction Domain too large: limited to IvlLength <= 180 degrees
    let ivl_v = anal.v_interval();
    // (bIvlTooBig == FALSE)
    let fits = ivl_v.length() <= 180.0 + EFF_ZERO_DEG;
    rtn &= r.report(CLASS, 3, 0, fits, EFF_ZERO_DEG, ivl_v.length() - 180.0)?;

    /*  4 */
    // Analytic V Direction Domain places v=-90 pole within domain interior
    let c0 = ivl_v.contains_periodic_value(-90.0, 360.0, EFF_ZERO_DEG);
    rtn &= r.report(
        CLASS,
        4,
        0,
        !c0.contained
            || is_zero_to_tol(c0.dist_to_min, EFF_ZERO_DEG)
            || is_zero_to_tol(c0.dist_to_max, EFF_ZERO_DEG),
        EFF_ZERO_DEG,
        max2(c0.dist_to_min, c0.dist_to_max),
    )?;

    /*  5 */
    // Analytic V Direction Domain places v=+90 pole within domain interior
    let c1 = ivl_v.contains_periodic_value(90.0, 360.0, EFF_ZERO_DEG);
    rtn &= r.report(
        CLASS,
        5,
        0,
        !c1.contained
            || is_zero_to_tol(c1.dist_to_min, EFF_ZERO_DEG)
            || is_zero_to_tol(c1.dist_to_max, EFF_ZERO_DEG),
        EFF_ZERO_DEG,
        max2(c1.dist_to_min, c1.dist_to_max),
    )?;

    Ok(rtn)
}

/// `SmTorus::AssertValid` (the U and V tests read U and V and report as 3 and 4, their
/// labels, where pinned upstream reads the U interval twice and reports them as 2 and 3,
/// WR-538. A spindle torus reports test 5 for an apex inside the V interval, WR-539,
/// where upstream clears the result with no report and tests the U interval against an
/// `acos` range).
fn torus_assert_valid(k: &Kernel, s: &Surface, r: &mut Reporter<'_>) -> Result<bool> {
    const CLASS: i64 = TORUS_TYPE;
    let mut rtn = true;

    rtn &= if r.bases() {
        surf_of_revolution_assert_valid(k, s, r)?
    } else {
        true
    };

    let t = torus_of(s)?;
    let major = t.major_radius();
    let minor = t.minor_radius();
    rtn &= r.report(CLASS, 0, 0, major > 0.0, 0.0, major)?;
    rtn &= r.report(CLASS, 1, 0, minor > 0.0, 0.0, minor)?;

    let anal = t.base().step_uv_domain();
    if major < minor {
        /*  5 */
        // Not upstream (WR-539, the fork's tangency-labs/smlib@daba678): a spindle
        // torus's minor circles cross the axis where R + r cos(V) = 0, at the apexes
        // V = +-(90 + asin(R/r)) degrees; like a sphere's poles (its tests 4 and 5),
        // an apex may bound the V domain but not lie inside it.
        let apex_deg = 90.0 + sm_asin(major / minor) * 180.0 / PI;
        let apex_ivl_v = anal.v_interval();
        for apex in [apex_deg, -apex_deg] {
            let c = apex_ivl_v.contains_periodic_value(apex, 360.0, EFF_ZERO_DEG);
            // (test 5 is the fork's: labelled from the extended table, so the
            // class's `SM_GetAssertLabelList` table stays upstream's)
            let class_string = r.class_string;
            rtn &= r.report_from(
                TORUS_WITH_SPINDLE_APEX,
                CLASS,
                CLASS,
                class_string,
                5,
                0,
                !c.contained
                    || is_zero_to_tol(c.dist_to_min, EFF_ZERO_DEG)
                    || is_zero_to_tol(c.dist_to_max, EFF_ZERO_DEG),
                EFF_ZERO_DEG,
                min2(c.dist_to_min, c.dist_to_max),
            )?;
        }
    }

    let same = generator_has_same_parameterization(k, s)?;
    rtn &= r.report(CLASS, 2, 0, same, EFF_ZERO, UNDEF)?;

    // Not upstream (WR-538, the fork's tangency-labs/smlib@0cd9d08, #482): the U and V
    // tests report as 3 and 4 (their labels), and the V test reads the V interval
    // (upstream reads the U interval again)
    let ivl_u = anal.u_interval();
    rtn &= r.report(
        CLASS,
        3,
        0,
        ivl_u.length() <= 360.0 + EFF_ZERO_DEG,
        EFF_ZERO_DEG,
        ivl_u.length() - 360.0,
    )?;

    let ivl_v = anal.v_interval();
    rtn &= r.report(
        CLASS,
        4,
        0,
        ivl_v.length() <= 360.0 + EFF_ZERO_DEG,
        EFF_ZERO_DEG,
        ivl_v.length() - 360.0,
    )?;

    Ok(rtn)
}

#[cfg(test)]
#[path = "assert_valid_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "assert_valid__curve_bounded_tests.rs"]
mod curve_bounded_tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
