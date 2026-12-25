//! The implicit offset surface `SmOffsetSurface`: a base surface moved a signed distance
//! along its unit normal, `Offset(uv) = Base(uv) + d * N(uv)`, evaluated from the base
//! surface's derivatives (up to third order), with step-off extrapolation at poles and
//! an optional extension of a B-spline base for parameters outside its domain.
//!
//! Upstream: `source/SMLib/src/SmOffsetSurface.cpp`, `source/SMLib/inc/SmOffsetSurface.h`.
//!
//! | Rust                                                  | Upstream                                         |
//! |-------------------------------------------------------|--------------------------------------------------|
//! | [`OffsetSurface`], [`OffsetSurface::new`]             | `SmOffsetSurface`, `SmOffsetSurface(d, rSurface, bOwnsSurface, lSingularities)`, `~SmOffsetSurface` (`Drop`) |
//! | [`OffsetSurface::copy`]                               | `Copy`                                           |
//! | [`OffsetSurface::approx_eq`]                          | `operator==`                                     |
//! | [`OffsetSurface::calculate_bounding_box`]             | `CalculateBoundingBox`                           |
//! | `extend_surface` (private)                            | `sm_ExtendSurface` (static)                      |
//! | `extend_as_itself` (private)                          | the fork's `sm_ExtendAsItself` (static; WR-633, WR-650) |
//! | `rot_turn`, `arc_spans`, `turn_about`, `radial` (private) | the fork's `sm_GetRotTurn`, `sm_ArcSpans`, `sm_TurnAbout`, `sm_Radial` (WR-650) |
//! | [`OffsetSurface::continues_as_itself`], [`OffsetSurface::continue_as_itself`] | the fork's `ContinuesAsItself`, `ContinueAsItself` (tangency-labs/smlib@db4a655) |
//! | `generator_is_circle`, `extends_as_itself` (private) | the fork's `sm_GeneratorIsCircle` (tangency-labs/smlib@43fd6b6), the `bAsItself` test of `sm_ExtendSurface` |
//! | [`OffsetSurface::knots`]                              | `GetKnots`                                       |
//! | [`OffsetSurface::evaluate_normal`], [`OffsetSurface::evaluate_normal_extending`] | `EvaluateNormal` |
//! | [`OffsetSurface::evaluate_point`], [`OffsetSurface::evaluate_point_extending`] | `EvaluatePoint`    |
//! | [`OffsetSurface::evaluate`], [`OffsetSurface::evaluate_extending`] | `Evaluate`                     |
//! | [`OffsetSurface::evaluate_simple`], [`OffsetSurface::evaluate_simple_extending`] | `EvaluateSimple` |
//! | `plain_or_simple` (private)                           | `EvaluatePlainOrSimple`                          |
//! | `find_nonsingular_stepoff` (private)                  | `sm_FindNonsingularStepoff` (static)             |
//! | [`OffsetSurface::natural_uv_domain`]                  | `GetNaturalUVDomain`                             |
//! | [`OffsetSurface::reverse`], [`OffsetSurface::split_at`], [`OffsetSurface::step_inversion`] (and `_extending`), [`OffsetSurface::swap_uv`], [`OffsetSurface::transform`], [`OffsetSurface::trim_with_domain`] | `Reverse`, `SplitAt`, `STEPInversion`, `SwapUV`, `Transform`, `TrimWithDomain` |
//! | [`OffsetSurface::create_offset_surface`]              | `CreateOffsetSurface`                            |
//! | [`OffsetSurface::read_from_db`]                       | `ReadFromDB`                                     |
//! | [`OffsetSurface::write_to_db`]                        | `WriteToDB`                                      |
//! | [`OffsetSurface::is_kind_of`], [`OffsetSurface::type_code`], [`OffsetSurface::type_string`], [`OffsetSurface::class_string`] | `IsKindOf`, `GetType`, `GetTypeString`, `GetClassString` (`SM_COMMON`) |
//! | [`OffsetSurface::offset_distance`], [`OffsetSurface::base_surface`], [`OffsetSurface::extended_base_surface`], [`OffsetSurface::max_analytic_domain`], [`OffsetSurface::degree`] | `GetOffsetDistance`, `GetBaseSurface`, `GetExtendedBaseSurface`, `GetMaxAnalyticDomain`, `GetDegree` |
//! | [`OffsetSurface::set_offset_distance`], [`OffsetSurface::set_allow_extension`], [`OffsetSurface::set_context`] | `SetOffsetDistance`, `SetAllowExtension`, `SetContext` |
//! | [`SS_UNKNOWN`], [`MAX_DERIVS`]                        | `SM_SS_UNKNOWN` (`SmTypes.h`), `MAX_DERIVS` (local of `EvaluatePlainOrSimple`) |
//! | [`MAX_STEPOFF_DEPTH`]                                 | no counterpart (recursion bound)                 |
//! | [`BASE_OWNER`]                                        | the owner `m_pSurface->SetOwner(this)` gives an owned base |
//! | [`OffsetSurface::with_evaluator`], [`OffsetEval`]     | the offset as an `SmSurface` for inherited bodies (`Evaluate1stDerivatives`, `ComputeInwardVector`, ...) |
//!
//! Deviations:
//! - **Base surfaces.** `m_pSurface` and `m_pExtendedSurface` are owned boxes; a base
//!   upstream shares (`bOwnsSurface == FALSE`) is a copy here, and `m_bOwnsSurface` is
//!   kept as a flag because `Transform`, `SwapUV` and `TrimWithDomain` fail without it.
//!   An owning offset sets its base's owner to [`BASE_OWNER`] wherever upstream calls
//!   `m_pSurface->SetOwner(this)` (the constructor, `Copy`, the copy constructor and
//!   `ReadFromDB`); the extended surface has none. Upstream reads that owner: the
//!   point solver's loose tolerance (`LocalPointSolve_1`: `GetZoneTol3d(GetOwner())`
//!   when there is one) and every `GetFace()` walk (zone and approximation tolerances of
//!   the base, its expanded boxes). The base, held by value, cannot walk up, so the
//!   offset hands down the face its own owner chain reaches ([`Surface::set_owner`]
//!   keeps it in step) and [`Surface::face`] of the base returns it. A non-owned base
//!   keeps its caller's owner, as upstream's shared base does. The `SetBaseSurface` setter, the
//!   unused copy constructor, `CreateMirrorSurface`, `GetMemoryUsed`, `WriteToDB`,
//!   `Draw`, `DrawUV` and `Dump` are not ported (unused upstream); `AssertValid` is
//!   ported with the other surface checks (`surface::surface::assert_valid`).
//! - **Context.** Every surface has a context here, so the clamp-instead-of-extend
//!   branch for `GetContext() == NULL` is never taken; `SetContext` has nothing to set.
//!   The constructor and every member that constructs an offset ([`OffsetSurface::copy`],
//!   [`OffsetSurface::split_at`],
//!   [`OffsetSurface::create_offset_surface`], [`OffsetSurface::read_from_db`]) take the
//!   kernel for the base's `GetSingularities`.
//! - **Extension cache.** Upstream's `const` evaluators (`EvaluatePoint`, `Evaluate`,
//!   `EvaluateSimple`, `EvaluateNormal` through the base body, and `STEPInversion` through
//!   `EvaluatePoint`) build an extended
//!   base surface when extension is allowed (only the fillet standard solver allows
//!   it) and the point lies outside the domain, and store it in `m_pExtendedSurface`
//!   through a `const` cast. The `&self` evaluators keep it too, in a pending slot (a
//!   `Cell`-like slot) that supersedes the stored extension until a `&mut self` method folds it
//!   in: later evaluations, `GetNaturalUVDomain` and `GetKnots` see it as upstream (a
//!   point solve on the offset that leaves the base domain sees the extended natural
//!   domain from then on). The `*_extending` (`&mut self`) evaluators store it at once.
//!   [`OffsetSurface::step_inversion_extending`] also stores the one an offset base's
//!   inversion makes (its `EvaluatePoint`), as upstream's base offset does.
//!   [`OffsetSurface::with_evaluator`] runs an inherited `SmSurface` body on the
//!   offset (as [`OffsetEval`]) and stores an extension its evaluations make; the
//!   bodies [`OffsetEval`] runs on a copy keep the copy's new extension. A copy
//!   (`Clone`, [`OffsetSurface::copy`]) takes the current extension.
//!   [`OffsetSurface::trim_with_domain`] uses the storing evaluator. The `SM_NO_PRE_EDIT`,
//!   `SM_NO_COPY` and `SM_NO_SPLIT` notifications are the object layer's.
//! - **Extension from the base.** `sm_ExtendSurface` always extends the base, never the
//!   current extension, on every side that can grow at once, by the base domain's size
//!   times the least power of two that reaches the point and never less than the current
//!   extension (`extend_from_base`, WR-458): one point gives one extension whatever was
//!   evaluated first. Upstream extends the surface in use by G1R to one domain size past
//!   the point. A cylinder, cone, sphere, torus or surface of revolution of a circle's arc
//!   continues as itself (`extend_as_itself`, WR-633), round its axis no further than
//!   closing the turn (WR-650), where upstream's G1R extension leaves the surface at once.
//! - **Evaluation output.** `Evaluate` / `EvaluateSimple` return `D[i][j]` (`i` times in
//!   `u`, `j` in `v`) built from upstream's flat array, whose untouched entries hold
//!   [`Vec3::UNDEF`] (the default `SmVector3d`). With `bOnlyUpperHalf` and different `u`
//!   and `v` orders upstream writes some derivatives into other entries' slots (kept)
//!   or past the end of the caller's array (undefined; [`SolidError::InvalidInput`]
//!   here). Never-assigned locals that upstream reads in those cases (`Cv`, `Nv`, ...)
//!   are [`Vec3::UNDEF`], as the default `SmVector3d`.
//! - **Third-derivative corrections.** `Cuuv` and `Cuvv` use coefficients `1` and `-1`
//!   for `Buuv x Buv` and `Buvv x Buv`, not upstream's `3.0`; `Duvv` and `Dvvv`
//!   add `Buvv` and `Bvvv`, not `Buuv` (WR-160, WR-161; PR #1914). These corrections
//!   are unconditional. The arithmetic for orders 0..2 and `Duuu` is unchanged;
//!   regression tests retain pre-fix bits at four samples.
//! - **Sides.** `EvaluatePlainOrSimple` evaluates the base from its default side for
//!   every offset distance but zero, whatever side it is asked for, as upstream: at a
//!   knot across which the base is only `C0` (and at the joint of an extended base) the
//!   offset answers with the derivatives of the span past the knot. Not upstream:
//!   [`OffsetSurface::evaluate_on_sides`] evaluates the base on the sides asked for; the
//!   curve drop uses it at a `C0` knot line of its surface
//!   (`intersect::surface_drop_lib::knot_lines`). `Evaluate` itself is left as upstream's:
//!   answering on the sides asked for everywhere moves the offsets that are evaluated on
//!   the joint of an extended base.
//! - **Other upstream bugs kept.** `WR-162` (the upper-half, unequal-order second-
//!   derivative slot write) is still unfixed. `SplitAt` with an extended
//!   surface splits the base surface a second time for the extended halves;
//!   `STEPInversion` retries on the extended surface with the tolerance not widened by
//!   the offset.
//! - **Recursion.** The pole step-off of `EvaluatePlainOrSimple` evaluates itself at
//!   the step-off points; its depth is bounded by [`MAX_STEPOFF_DEPTH`] (upstream
//!   fixtures reach depth 1). Construction and restoration bound nested surface
//!   wrappers to [`MAX_SURFACE_NESTING`] (32, versus at most 3 in fixtures), including
//!   STEP/bounded wrappers and extended bases, before any recursive geometry query.
//!   Database dispatch also enforces the reader's nesting limit.
//! - **Database.** `ReadFromDB` always makes a new surface (the fill-an-existing-object
//!   mode is not used by `SmSurface::ReadFromDB`). An ASCII flag the stream cannot
//!   extract (uninitialised upstream) reads as `0`.
//! - **`GetSingularities`.** The constructor and `ReadFromDB` call it through an
//!   `SmSurface` reference, so a base that is itself an offset runs the `SmSurface` body
//!   too: `SmOffsetSurface::GetSingularities()` (no arguments, returning the stored
//!   flags) hides the virtual rather than overriding it.
//! - **Normal past the domain.** Not upstream: where the base extends as itself, and at a
//!   clamped base pole where the #13610 limit applies, `EvaluateNormal` answers with the
//!   base's (or its extension's) normal instead of differentiating the offset.

use crate::math::det;
use core::f64::consts::PI;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::curve::curve::Curve;
use crate::error::surface::SurfaceFailure;
use crate::error::{ignored, Failure, Result, SolidError, SM_ERR_NULL_POINTER};
use crate::geom::attribute::ObjectKey;
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::{Extent2d, SS_UMAX, SS_UMIN, SS_VMAX, SS_VMIN};
use crate::geom::extent3d::Extent3d;
use crate::geom::object::ObjectRef;
use crate::geom::polar_box::{PolarBox, PolarBoxState};
use crate::geom::pseudo_box::PseudoBox;
use crate::geom::tol::{are_same, is_zero};
use crate::geom::vector2d::{Point2, Vec2};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::{min3, EFF_ZERO, EFF_ZERO_SQ, EFF_ZERO_SQRT};
use crate::nurbs::b_spline_curve::KnotType;
use crate::nurbs::b_spline_surface::{
    BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData, LocationType, SurfParamType,
};
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
use crate::nurbs::knots::Side;
use crate::nurbs::srf_adv::p1::{eval_pt_derivs_unbounded, UnboundedExtension};
use crate::nurbs::srf_adv::p3::ExtendContinuity;
use crate::surface::surf_of_revolution::SurfOfRevolution;
use crate::surface::surface::p1::SurfaceBoxes;
use crate::surface::surface::p2::{
    check_geometry_nesting, is_kind_of as surface_is_kind_of, NestedGeometry, SurfaceEvaluate,
    B_SPLINE_SURFACE_TYPE, MAX_GEOMETRY_NESTING, OFFSET_SURFACE_TYPE,
};
use crate::surface::surface::p7::base_evaluate_normal;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::topology::database_io::{DatabaseReader, DatabaseWriter, FileType, InputStream};
use crate::topology::geometry_write::write_surface_at;

const OP: &str = "surface::offset_surface::OffsetSurface";
const OP_NEW: &str = "surface::offset_surface::OffsetSurface::new";
const OP_EVAL: &str = "surface::offset_surface::OffsetSurface::evaluate";
const OP_POINT: &str = "surface::offset_surface::OffsetSurface::evaluate_point";
const OP_EXTEND: &str = "surface::offset_surface::extend_surface";
const OP_STEPOFF: &str = "surface::offset_surface::find_nonsingular_stepoff";
const OP_EDIT: &str = "surface::offset_surface::OffsetSurface::edit";
const OP_INV: &str = "surface::offset_surface::OffsetSurface::step_inversion";
const OP_READ: &str = "surface::offset_surface::OffsetSurface::read_from_db";

/// `SM_SS_UNKNOWN`: the surface's singularities are not yet tested (the constructor
/// then asks the base surface).
pub const SS_UNKNOWN: u32 = 16;

/// `MAX_DERIVS`: the highest total derivative order an offset evaluation computes.
pub const MAX_DERIVS: usize = 3;

/// The largest depth of the pole step-off recursion of `EvaluatePlainOrSimple` (each
/// level evaluates the offset at two step-off points); past it the evaluation fails
/// with [`SolidError::InvalidInput`]. Upstream fixtures reach depth 1.
pub const MAX_STEPOFF_DEPTH: usize = 32;

/// The sides `EvaluatePlainOrSimple` evaluates the base on for an offset distance other
/// than zero, whatever sides it is asked for (upstream's; see the module notes).
const DEFAULT_BASE_SIDES: [Side; 2] = [Side::Left, Side::Left];

/// The size of upstream's local derivative matrices (`(2*MAX_DERIVS+1)^2`).
const MAT_LEN: usize = (2 * MAX_DERIVS + 1) * (2 * MAX_DERIVS + 1);

/// The implicit offset of a base surface by a signed distance along its unit normal
/// (`SmOffsetSurface`); a positive distance goes to the side of the natural normal.
///
/// When extension is allowed, points outside the base domain are evaluated on a
/// B-spline base extended to contain them (`m_pExtendedSurface`); otherwise they are
/// clamped to the domain.
#[derive(Debug)]
pub struct OffsetSurface {
    /// `m_dOffsetDistance`. Interior-mutable ([`F64Cell`]) so that a copy of a fillet solver's offset
    /// surface (the surface a fillet trace intersects) can follow the distance the
    /// solver sets on its own, as upstream's intersector and solver share one object
    /// ([`OffsetSurface::set_offset_distance`] takes `&self`).
    offset_distance: F64Cell,
    /// `m_bAllowExtension`.
    allow_extension: bool,
    /// `m_bOwnsSurface`.
    owns_surface: bool,
    /// `m_pSurface`: the base surface.
    surface: Box<Surface>,
    /// `m_pExtendedSurface`: the base extended for evaluation outside its domain.
    extended_surface: Option<Box<Surface>>,
    /// An extension a `&self` evaluator made: upstream stores it in `m_pExtendedSurface`
    /// at once through a `const` cast (`SmOffsetSurface.cpp:710-713`, `:1064-1068`), so
    /// it supersedes `extended_surface` until a `&mut self` method folds it in.
    pending_extension: PendingExtension,
    /// `m_bIsPeriodicOnU` (an `SmBoolean`: values read from a file are kept as read).
    is_periodic_on_u: i32,
    /// `m_bIsPeriodicOnV`.
    is_periodic_on_v: i32,
    /// `m_lSingularities`: `SS_NONE` or an or of `SS_UMIN`, `SS_VMIN`, `SS_UMAX`,
    /// `SS_VMAX`.
    singularities: u32,
}

/// A field-wise copy (the Rust `Clone`, also standing for the same object in a
/// temporary): [`Surface`]'s `Clone` resets an owner, so the base's owner state (owned
/// by this offset or kept from its caller) is copied explicitly.
impl Clone for OffsetSurface {
    fn clone(&self) -> Self {
        Self {
            offset_distance: F64Cell::new(self.offset_distance.get()),
            allow_extension: self.allow_extension,
            owns_surface: self.owns_surface,
            surface: Box::new(self.surface.clone_keeping_owner()),
            extended_surface: self
                .with_current_extension(|e| e.map(|e| Box::new(e.clone_keeping_owner()))),
            pending_extension: PendingExtension::default(),
            is_periodic_on_u: self.is_periodic_on_u,
            is_periodic_on_v: self.is_periodic_on_v,
            singularities: self.singularities,
        }
    }
}

/// An `f64` with `Cell`'s `get`/`set` through `&self`, stored as its bits in an
/// [`AtomicU64`] (relaxed) so that the surface stays `Sync`: a B-rep's edge arenas,
/// which hold surfaces through their curves, are shared between a B-rep and its
/// classification snapshot through an `Arc`, and the B-rep must stay `Send`. The bits
/// round-trip exactly.
#[derive(Debug)]
struct F64Cell(AtomicU64);

impl F64Cell {
    fn new(v: f64) -> Self {
        Self(AtomicU64::new(v.to_bits()))
    }

    fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::Relaxed))
    }

    fn set(&self, v: f64) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// The extension an [`OffsetSurface`]'s `&self` evaluators made (upstream's `const`
/// evaluators write `m_pExtendedSurface`). A `Cell`-like slot (`take`/`set` through
/// `&self`) over a [`Mutex`] so that the surface stays `Sync` (see [`F64Cell`]); no lock
/// is held while geometry runs, and a poisoned lock is recovered (its value is a whole
/// `Option` either way).
#[derive(Default)]
struct PendingExtension(Mutex<Option<Box<Surface>>>);

impl PendingExtension {
    fn take(&self) -> Option<Box<Surface>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn set(&self, e: Option<Box<Surface>>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = e;
    }

    fn get_mut(&mut self) -> &mut Option<Box<Surface>> {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

impl core::fmt::Debug for PendingExtension {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let e = self.take();
        let r = f.debug_tuple("PendingExtension").field(&e).finish();
        self.set(e);
        r
    }
}

/// The owner an owning offset gives its base (`m_pSurface->SetOwner(this)`): an
/// `SmOffsetSurface`. Rust objects have no address identity; every owning offset uses
/// this key (only the type and the face reached through it are read upstream).
pub const BASE_OWNER: ObjectRef = ObjectRef {
    type_code: OFFSET_SURFACE_TYPE,
    key: ObjectKey(0),
};

impl From<OffsetSurface> for Surface {
    fn from(s: OffsetSurface) -> Self {
        Self::new(SurfaceKind::OffsetSurface(s))
    }
}

/// The extended base surface during one evaluation: the stored `m_pExtendedSurface`
/// until an evaluation through `&self` made a new one (`made`, the pending extension).
struct Extension<'a> {
    stored: Option<&'a Surface>,
    made: Option<Box<Surface>>,
}

impl Extension<'_> {
    /// `m_pExtendedSurface` as the evaluation sees it now.
    fn current(&self) -> Option<&Surface> {
        self.made.as_deref().or(self.stored)
    }
}

/// `SmBoolean` from `bool`.
const fn sm_bool(b: bool) -> i32 {
    if b {
        1
    } else {
        0
    }
}

/// `D[i][j]` of an evaluation matrix.
fn at(m: &[Vec<Vec3>], i: usize, j: usize) -> Result<Vec3> {
    m.get(i)
        .and_then(|r| r.get(j))
        .copied()
        .ok_or_else(|| SolidError::invalid_input(OP_EVAL, "evaluation matrix too small"))
}

/// `aDerivatives[idx] = v`; past the end of the caller's array is undefined upstream.
fn put(out: &mut [Vec3], idx: usize, v: Vec3) -> Result<()> {
    let slot = out.get_mut(idx).ok_or_else(|| {
        SolidError::invalid_input(
            OP_EVAL,
            "upstream writes past the end of the derivative array (bOnlyUpperHalf with unequal u and v orders)",
        )
    })?;
    *slot = v;
    Ok(())
}

/// `aDerivatives[idx]`.
fn get(out: &[Vec3], idx: usize) -> Result<Vec3> {
    out.get(idx).copied().ok_or_else(|| {
        SolidError::invalid_input(
            OP_EVAL,
            "upstream reads past the end of the derivative array",
        )
    })
}

/// The simple evaluation of an offset at a point of a collapsed boundary of its base (a
/// pole), as the limit from inside the domain (#13610).
///
/// Along a collapsed boundary `u = u0` the base's `Bv` vanishes, so the normal's numerator
/// `N = Bu x Bv` vanishes on the whole line and `N = (u - u0) G` with
/// `G^(i,j) = N^(i+1,j) / (i + 1)` there (Taylor in `u`; for a collapsed `v = v0` the roles
/// swap). Inside the domain the unit normal is `sign * G / |G|` (`sign` is -1 at the upper
/// end, where `u - u0 < 0`), which has a limit at the boundary: `G` in place of `N` in
/// every formula of the regular path. `N`'s derivatives are those of the product
/// (Leibniz), from the base's derivatives up to the order `hod + 2`.
///
/// Returns `false`, writing nothing, and the existing path runs: where the base cannot give
/// the order `hod + 2`; where `|Bu x Bv|` is not negligible against `G` over the inward
/// `span` (the point is regular and keeps the normal of its actual tangents); where
/// `|G| < tol` (no limit normal), as main's limit declines; and where `uv` is `gap` off the
/// boundary and the limit's normal would move the offset point by more than `tol`.
#[allow(clippy::too_many_arguments)]
fn collapsed_boundary_limit(
    k: &Kernel,
    surface: &Surface,
    uv: Point2,
    hod: usize,
    [hu, hv]: [usize; 2],
    [base_u_side, base_v_side]: [Side; 2],
    only_upper_half: bool,
    (across_u, sign): (bool, f64),
    span: f64,
    gap: f64,
    tol: f64,
    offset_distance: f64,
    out: &mut [Vec3],
) -> Result<bool> {
    const BINOMIAL: [[f64; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [1.0, 1.0, 0.0, 0.0],
        [1.0, 2.0, 1.0, 0.0],
        [1.0, 3.0, 3.0, 1.0],
    ];
    let defect = |why: &'static str| -> SolidError {
        Failure::new(OP_EVAL, SurfaceFailure::Defect { why }).into_error()
    };
    // off the boundary, the check below needs the normal's derivative across it (order 3)
    let order = if gap > 0.0 { (hod + 2).max(3) } else { hod + 2 };
    let m = match surface.evaluate_simple(
        k,
        uv,
        order,
        order,
        EvaluateFlags {
            u_side: base_u_side,
            v_side: base_v_side,
            only_upper_half: true,
            non_zero_tangents: false,
        },
    ) {
        Ok(m) => m,
        Err(e)
            if matches!(
                e.surface_failure(),
                Some(SurfaceFailure::DerivativeOrderTooHigh { .. })
            ) || (order > 3 && e.kind() == crate::error::ErrorKind::InvalidInput) =>
        {
            // SrfInVolume, also under CurveBounded or Step, reports its order cap 3 as
            // invalid input; each order up to 3 already succeeded at this point
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    let d = |i: usize, j: usize| at(&m, i, j);
    let binomial = |n: usize, r: usize| -> Result<f64> {
        BINOMIAL
            .get(n)
            .and_then(|row| row.get(r))
            .copied()
            .ok_or_else(|| defect("a binomial past order 3, though hod + 2 <= MAX_DERIVATIVE"))
    };
    // N^(i,j) of N = Bu x Bv
    let numerator = |i: usize, j: usize| -> Result<Vec3> {
        let mut sum = Vec3::new(0.0, 0.0, 0.0);
        for a in 0..=i {
            for b in 0..=j {
                let term = d(1 + a, b)?.cross(d(i - a, 1 + j - b)?);
                sum += (binomial(i, a)? * binomial(j, b)?) * term;
            }
        }
        Ok(sum)
    };
    // G^(i,j), oriented as the normal inside the domain
    let g = |i: usize, j: usize| -> Result<Vec3> {
        let (ni, nj, over) = if across_u {
            (i + 1, j, i + 1)
        } else {
            (i, j + 1, j + 1)
        };
        let over = match over {
            1 => 1.0,
            2 => 2.0,
            3 => 3.0,
            _ => return Err(defect("a limit derivative past order 2 was asked for")),
        };
        Ok((sign / over) * numerator(ni, nj)?)
    };

    let cond_uv = (only_upper_half && hod >= 2) || (!only_upper_half && hu >= 1 && hv >= 1);

    let c = g(0, 0)?;
    let m_len = c.length();
    if d(1, 0)?.cross(d(0, 1)?).length() > 10.0 * EFF_ZERO * m_len * (1.0 + span) {
        return Ok(false);
    }
    if m_len < tol {
        // No limit normal either (a higher-order degenerate pole): the existing path runs.
        return Ok(false);
    }
    let n = c / m_len;
    if gap > 0.0 {
        // Beside the boundary the limit's normal is off by about its derivative across the
        // boundary times `gap`. Next to a steep pole that moves the offset point off the
        // surface: the existing path runs there.
        let turn = if across_u { g(1, 0)? } else { g(0, 1)? };
        let error = offset_distance.abs() * ((turn - n.dot(turn) * n) / m_len).length() * gap;
        if error.is_nan() || error > tol {
            return Ok(false);
        }
    }
    put(out, 0, d(0, 0)? + offset_distance * n)?;

    let zero = Vec3::new(0.0, 0.0, 0.0);
    let (mut cu, mut cv) = (zero, zero);
    let (mut mu, mut mv) = (0.0, 0.0);
    let (mut nu, mut nv, mut nuu, mut nuv, mut nvv) = (zero, zero, zero, zero, zero);
    if hod >= 1 {
        cu = g(1, 0)?;
        mu = n.dot(cu);
        nu = (cu - mu * n) / m_len;
        cv = g(0, 1)?;
        mv = n.dot(cv);
        nv = (cv - mv * n) / m_len;
    }
    if hu >= 1 {
        put(out, hv + 1, d(1, 0)? + offset_distance * nu)?;
    }
    if hv >= 1 {
        put(out, 1, d(0, 1)? + offset_distance * nv)?;
    }
    if hod >= 2 {
        let cuu = g(2, 0)?;
        let muu = (cu.dot(cu) + c.dot(cuu) - mu * mu) / m_len;
        nuu = (cuu - 2.0 * mu * nu - muu * n) / m_len;
        let cuv = g(1, 1)?;
        let muv = (cu.dot(cv) + c.dot(cuv) - mu * mv) / m_len;
        nuv = (cuv - mu * nv - mv * nu - muv * n) / m_len;
        let cvv = g(0, 2)?;
        let mvv = (cv.dot(cv) + c.dot(cvv) - mv * mv) / m_len;
        nvv = (cvv - 2.0 * mv * nv - mvv * n) / m_len;
    }
    if hu >= 2 {
        put(out, 2 * (hv + 1), d(2, 0)? + offset_distance * nuu)?;
    }
    if cond_uv {
        put(out, hv + 2, d(1, 1)? + offset_distance * nuv)?;
    }
    if hv >= 2 {
        put(out, 2, d(0, 2)? + offset_distance * nvv)?;
    }
    Ok(true)
}

/// The gate of [`collapsed_boundary_limit`] (#13610): `uv` on a boundary of `domain` that
/// the base's own record verifies as collapsed, with the base's derivatives `d` (up to
/// order `hod + 1`) showing it a pole. Returns whether the limit was taken and written
/// to `out`; `false` where the existing path runs.
#[allow(clippy::too_many_arguments)]
fn collapsed_pole_limit(
    k: &Kernel,
    surface: &Surface,
    domain: &Extent2d,
    uv: Point2,
    hod: usize,
    [hu, hv]: [usize; 2],
    base_sides: [Side; 2],
    only_upper_half: bool,
    d: &dyn Fn(usize, usize) -> Result<Vec3>,
    tol: f64,
    offset_distance: f64,
    out: &mut [Vec3],
) -> Result<bool> {
    let mut on = 0;
    if domain.x_length() > 0.0 {
        let u_tol = 10.0 * EFF_ZERO * (1.0 + domain.x_length());
        on |= domain.point_boundaries(uv, u_tol) & (SS_UMIN | SS_UMAX);
    }
    if domain.y_length() > 0.0 {
        let v_tol = 10.0 * EFF_ZERO * (1.0 + domain.y_length());
        on |= domain.point_boundaries(uv, v_tol) & (SS_VMIN | SS_VMAX);
    }
    if on == 0
        || hod + 2 > crate::nurbs::math::MAX_DERIVATIVE
        || d(1, 0)?.cross(d(0, 1)?).length() >= tol
    {
        return Ok(false);
    }
    let mut constant_along_v = true;
    let mut constant_along_u = true;
    for order in 1..=hod + 1 {
        constant_along_v &= d(0, order)?.length() < tol;
        constant_along_u &= d(order, 0)?.length() < tol;
    }
    let u_side = match on & (SS_UMIN | SS_UMAX) {
        SS_UMIN if constant_along_v => Some((SS_UMIN, 1.0)),
        SS_UMAX if constant_along_v => Some((SS_UMAX, -1.0)),
        _ => None,
    };
    let v_side = match on & (SS_VMIN | SS_VMAX) {
        SS_VMIN if constant_along_u => Some((SS_VMIN, 1.0)),
        SS_VMAX if constant_along_u => Some((SS_VMAX, -1.0)),
        _ => None,
    };
    let across = match (u_side, v_side) {
        (Some((bit, sign)), None) => Some((bit, (true, sign))),
        (None, Some((bit, sign))) => Some((bit, (false, sign))),
        _ => None,
    };
    // (#28776) and, where the base reads a net, the net proves that side one point
    // ([`net_collapses`]): a short boundary that does not collapse is recorded as collapsed
    // too, and keeps the normal of its actual tangents
    let side_of = |bit| {
        use crate::offset::construction::sheets::PoleSide;
        match bit {
            SS_UMIN => PoleSide::U0,
            SS_UMAX => PoleSide::U1,
            SS_VMIN => PoleSide::V0,
            _ => PoleSide::V1,
        }
    };
    let across = match across {
        Some((bit, across))
            if ignored(base_singularities(k, surface))?.is_some_and(|s| s & bit != 0)
                && net_collapses(k, surface, domain, side_of(bit))? != Some(false) =>
        {
            Some(across)
        }
        _ => None,
    };
    let Some(across) = across else {
        return Ok(false);
    };
    let (span, inward) = if across.0 {
        (domain.x_length(), uv.x)
    } else {
        (domain.y_length(), uv.y)
    };
    let side = match (across.0, across.1 > 0.0) {
        (true, true) => domain.u_min(),
        (true, false) => domain.u_max(),
        (false, true) => domain.v_min(),
        (false, false) => domain.v_max(),
    };
    collapsed_boundary_limit(
        k,
        surface,
        uv,
        hod,
        [hu, hv],
        base_sides,
        only_upper_half,
        across,
        span,
        (inward - side).abs(),
        tol,
        offset_distance,
        out,
    )
}

/// `lHighestOffsetDeriv`: the highest total order an evaluation asks for (`None` on
/// overflow, which upstream wraps).
fn highest_offset_deriv(hu: usize, hv: usize, only_upper_half: bool) -> Option<usize> {
    if only_upper_half {
        Some(if hu > hv { hu } else { hv })
    } else {
        hu.checked_add(hv)
    }
}

/// `SM_CAST_PTR(SmBSplineSurface, surface)`: the B-spline kinds (planes, surfaces of
/// revolution, cones, spheres and tori are `SmBSplineSurface`s).
fn is_b_spline_kind(surface: &Surface) -> bool {
    matches!(
        surface.kind(),
        SurfaceKind::BSpline(_)
            | SurfaceKind::Plane(_)
            | SurfaceKind::SurfOfRevolution(_)
            | SurfaceKind::SurfOfExtrusion(_)
            | SurfaceKind::Cone(_)
            | SurfaceKind::Sphere(_)
            | SurfaceKind::Torus(_)
            | SurfaceKind::ProceduralBlend(_)
            | SurfaceKind::BallPatch(_)
    )
}

/// `rSurface.GetSingularities()` of a base surface through `SmSurface&`: the virtual
/// with default arguments, whose only body is `SmSurface`'s (also for an offset base;
/// see the module deviations).
fn base_singularities(k: &Kernel, surface: &Surface) -> Result<u32> {
    Ok(surface.get_singularities(k, false, false)?.singular)
}

impl OffsetSurface {
    /// `GetTypeString()`.
    pub const TYPE_STRING: &'static str = "SmOffsetSurface_TYPE";
    /// `GetClassString()`.
    pub const CLASS_STRING: &'static str = "SmOffsetSurface";

    /// The offset of `surface` by `offset_distance` (`SmOffsetSurface(dOffsetDistance,
    /// rSurface, bOwnsSurface, lSingularities)`; upstream defaults `FALSE` and
    /// [`SS_UNKNOWN`]). The periodicity flags and singularities are copied from an
    /// offset base; otherwise the flags are the base's `IsPeriodic` over its natural
    /// domain and the singularities are `singularities`, or the base's
    /// `GetSingularities` for [`SS_UNKNOWN`].
    ///
    /// When constructing an offset of an offset surface, `offset_distance` is measured
    /// from the original surface (evaluation adds the two distances).
    ///
    /// # Errors
    ///
    /// `InvalidInput` above [`MAX_SURFACE_NESTING`] nested surface wrappers;
    /// those of [`Surface::is_periodic`] and, for [`SS_UNKNOWN`], of
    /// [`Surface::get_singularities`].
    pub fn new(
        k: &Kernel,
        offset_distance: f64,
        surface: Surface,
        owns_surface: bool,
        singularities: u32,
    ) -> Result<Self> {
        check_surface_nesting(&surface, 1, OP_NEW)?;
        let (is_periodic_on_u, is_periodic_on_v, singularities) =
            if let SurfaceKind::OffsetSurface(off) = surface.kind() {
                (
                    off.is_periodic_on_u,
                    off.is_periodic_on_v,
                    off.singularities,
                )
            } else {
                let domain = surface.natural_uv_domain_with_nurb(k)?;
                let u = sm_bool(surface.is_periodic(k, &domain, SurfParamType::U)?);
                let v = sm_bool(surface.is_periodic(k, &domain, SurfParamType::V)?);
                let s = if singularities == SS_UNKNOWN {
                    base_singularities(k, &surface)?
                } else {
                    singularities
                };
                (u, v, s)
            };
        let mut off = Self {
            offset_distance: F64Cell::new(offset_distance),
            allow_extension: false,
            owns_surface,
            surface: Box::new(surface),
            extended_surface: None,
            pending_extension: PendingExtension::default(),
            is_periodic_on_u,
            is_periodic_on_v,
            singularities,
        };
        // if( m_bOwnsSurface == TRUE) { m_pSurface->SetOwner(this) ; } (a new offset has
        // no owner, so its base reaches no face yet)
        if off.owns_surface {
            off.surface.set_surface_owner(BASE_OWNER, None);
        }
        Ok(off)
    }

    /// The base surface when this offset owns it (whose owner it then is).
    pub(crate) fn owned_base_mut(&mut self) -> Option<&mut Surface> {
        if self.owns_surface {
            Some(&mut self.surface)
        } else {
            None
        }
    }

    // ---- type queries -------------------------------------------------------------------

    /// `GetType()`.
    #[must_use]
    pub const fn type_code(&self) -> i64 {
        OFFSET_SURFACE_TYPE
    }

    /// `GetTypeString()`.
    #[must_use]
    pub const fn type_string(&self) -> &'static str {
        Self::TYPE_STRING
    }

    /// `GetClassString()`.
    #[must_use]
    pub const fn class_string(&self) -> &'static str {
        Self::CLASS_STRING
    }

    /// `IsKindOf`: `SmOffsetSurface_TYPE` or a base type of `SmSurface`.
    #[must_use]
    pub const fn is_kind_of(t: i64) -> bool {
        t == OFFSET_SURFACE_TYPE || surface_is_kind_of(t)
    }

    // ---- members ------------------------------------------------------------------------

    /// `GetOffsetDistance`.
    #[must_use]
    pub fn offset_distance(&self) -> f64 {
        self.offset_distance.get()
    }

    /// `SetOffsetDistance`.
    pub fn set_offset_distance(&self, offset_distance: f64) {
        self.offset_distance.set(offset_distance);
    }

    /// `m_bAllowExtension`.
    #[must_use]
    pub const fn allow_extension(&self) -> bool {
        self.allow_extension
    }

    /// `SetAllowExtension`.
    pub fn set_allow_extension(&mut self, allow_extension: bool) {
        self.allow_extension = allow_extension;
    }

    /// `m_bOwnsSurface`.
    #[must_use]
    pub const fn owns_surface(&self) -> bool {
        self.owns_surface
    }

    /// `GetBaseSurface`.
    #[must_use]
    pub fn base_surface(&self) -> &Surface {
        &self.surface
    }

    /// The base surface, mutably: for a caller's temporary change of the shared base's
    /// state (`SmTemporaryChangeValue` on its `GetOutOfBoundsEnabled()`), which that
    /// caller restores.
    pub fn base_surface_mut(&mut self) -> &mut Surface {
        &mut self.surface
    }

    /// The stored `m_pExtendedSurface` only. **Not `GetExtendedBaseSurface`:** an
    /// extension a `&self` evaluator made since the last `&mut self` call (a plain
    /// B-spline surface, pending) is not included; use
    /// [`OffsetSurface::with_extended_base_surface`] for upstream's value. (The two
    /// nesting walks over it are unaffected: a pending extension is a leaf at the depth
    /// of the base surface they always visit.)
    #[must_use]
    pub fn extended_base_surface(&self) -> Option<&Surface> {
        self.extended_surface.as_deref()
    }

    /// `GetExtendedBaseSurface`: runs `f` on the surface upstream's
    /// `m_pExtendedSurface` holds now (the pending extension, else the stored one).
    /// `f` must not evaluate this offset (it would not see the pending extension).
    pub fn with_extended_base_surface<T>(&self, f: impl FnOnce(Option<&Surface>) -> T) -> T {
        self.with_current_extension(f)
    }

    /// Not upstream (SolidCraft #19679): the point at which [`OffsetSurface::evaluate_point`]
    /// reads its base (or the extension in its place) for `uv`: `uv` wrapped across a
    /// periodic seam, clamped to a singular side or to the domain, as that evaluation picks
    /// it. The offset point's foot is there: past a periodic seam, the base read at `uv`
    /// itself clamps to the seam where the offset wraps `uv` across it.
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::evaluate_point`]'s choice of surface (an offset nested
    /// twice, a base that must be extended and is no B-spline, the extension).
    pub fn evaluated_uv(&self, k: &Kernel, uv: Point2) -> Result<Point2> {
        self.with_extension(|ext| {
            let (base, _) = self.nested_base(OP_POINT)?;
            let (_use_ext, uv, _domain) = self.select_surface(k, ext, base, uv)?;
            Ok(uv)
        })
    }

    /// Runs `f` on the surface upstream's `m_pExtendedSurface` holds now: the pending
    /// extension, else the stored one.
    fn with_current_extension<T>(&self, f: impl FnOnce(Option<&Surface>) -> T) -> T {
        let pending = self.pending_extension.take();
        let r = f(pending.as_deref().or(self.extended_surface.as_deref()));
        self.pending_extension.set(pending);
        r
    }

    /// Runs an evaluation body with the current extension; an extension it makes
    /// becomes the pending one (upstream stores it at once, through a `const` cast).
    ///
    /// Invariant: the pending extension is taken out of its slot while `f` runs, so
    /// `f` must not call a `&self` method of this same offset (it would see only the
    /// stored extension, and an extension it made would be overwritten when this one is
    /// put back). Today's bodies (`point_with`, `evaluate_with`, `step_inversion_with`)
    /// only evaluate the base or the extension objects.
    fn with_extension<T>(&self, f: impl FnOnce(&mut Extension<'_>) -> T) -> T {
        let mut ext = Extension {
            stored: self.extended_surface.as_deref(),
            made: self.pending_extension.take(),
        };
        let r = f(&mut ext);
        self.pending_extension.set(ext.made);
        r
    }

    /// Stores a pending extension in `m_pExtendedSurface`.
    fn fold_pending_extension(&mut self) {
        if let Some(m) = self.pending_extension.get_mut().take() {
            self.extended_surface = Some(m);
        }
    }

    /// Takes the current extension (pending, else stored) of `other`, another copy of
    /// the same upstream object, when it covers a different domain than this one's
    /// current extension (`other` having none leaves this one's): the copies stand for
    /// one `SmOffsetSurface`, whose `m_pExtendedSurface` the last extension made sets.
    /// The extension is copied into the pending slot.
    pub fn follow_extension_of(&self, other: &Self) {
        // (kernel-free; an extension is made from the offset's NURB, never lazy)
        let theirs = other.with_current_extension(|e| e.map(Surface::natural_uv_domain_if_built));
        if theirs.is_none() {
            return;
        }
        // (kernel-free: a lazy analytic answers its NURB-less base's empty domain)
        let mine = self.with_current_extension(|e| e.map(Surface::natural_uv_domain_if_built));
        if theirs != mine {
            let copy =
                other.with_current_extension(|e| e.map(|e| Box::new(e.clone_keeping_owner())));
            self.pending_extension.set(copy);
        }
    }

    /// Takes over an extension `other` (a copy of this offset that ran an inherited
    /// `SmSurface` body) made since it was copied: upstream runs that body on this
    /// object, whose `m_pExtendedSurface` it sets.
    pub fn keep_extension_made_by(&self, other: &Self) {
        if let Some(m) = other.pending_extension.take() {
            self.pending_extension.set(Some(m));
        }
    }

    /// Takes over the current extension of `other`, a copy of this offset (a copy
    /// takes the current extension) that was evaluated in its place, pending or stored:
    /// upstream evaluates this object, whose `m_pExtendedSurface` then holds it.
    pub fn take_extension_of(&mut self, other: &Self) {
        let current =
            other.with_current_extension(|e| e.map(|e| Box::new(e.clone_keeping_owner())));
        *self.pending_extension.get_mut() = None;
        self.extended_surface = current;
    }

    /// `m_bIsPeriodicOnU` and `m_bIsPeriodicOnV` (`SmBoolean` values).
    #[must_use]
    pub const fn is_periodic(&self) -> [i32; 2] {
        [self.is_periodic_on_u, self.is_periodic_on_v]
    }

    /// `m_lSingularities` (`GetSingularities()` of the offset class).
    #[must_use]
    pub const fn singularities(&self) -> u32 {
        self.singularities
    }

    /// Not upstream (check-once): the content digest of what this offset reads besides its
    /// base: the distance, whether it may extend its base, its periodicity and singularities,
    /// and the extension it holds now (pending, else stored; an evaluation past the base's
    /// domain reads it), through `extension` ([`Surface`]'s content or evaluation digest). The
    /// caller writes the base. Whether it owns its base says who frees it, not what it is.
    pub(crate) fn content_head(
        &self,
        d: &mut crate::geom::content::Digest,
        extension: impl FnOnce(&Surface, &mut crate::geom::content::Digest) -> Option<()>,
    ) -> Option<()> {
        let Self {
            offset_distance,
            allow_extension,
            owns_surface: _,
            surface: _,
            extended_surface: _,
            pending_extension: _,
            is_periodic_on_u,
            is_periodic_on_v,
            singularities,
        } = self;
        d.tag(0x000F_F5E7);
        d.f64(offset_distance.get());
        d.bool(*allow_extension);
        d.hashed(is_periodic_on_u);
        d.hashed(is_periodic_on_v);
        d.hashed(singularities);
        self.with_current_extension(|e| {
            d.bool(e.is_some());
            e.map_or(Some(()), |e| extension(e, d))
        })
    }

    /// `GetMaxAnalyticDomain`: the base surface's.
    ///
    /// # Errors
    ///
    /// Those of the base surface's [`Surface::max_analytic_domain`].
    pub fn max_analytic_domain(&self, k: &Kernel) -> Result<Extent2d> {
        self.surface.max_analytic_domain(k)
    }

    /// `GetDegree`: always 3.
    #[must_use]
    pub const fn degree(&self) -> usize {
        3
    }

    /// `SetContext`: nothing to set (the kernel is passed to the calls that need it).
    pub const fn set_context(&mut self) {}

    /// `GetNaturalUVDomain`: the extended surface's domain when there is one, else the
    /// base surface's.
    #[must_use]
    pub fn natural_uv_domain(&self) -> Extent2d {
        self.with_current_extension(|e| domain_with(&self.surface, e))
    }

    /// [`OffsetSurface::natural_uv_domain`] as upstream's `GetNaturalUVDomain`, whose
    /// base and extended surfaces make a missing NURB (`GetOrCreateGwNurbPointer`): the
    /// domains are read with [`Surface::natural_uv_domain_with_nurb`], so a lazy
    /// analytic base answers the domain of the NURB it makes, not the NURB-less base's
    /// empty one.
    ///
    /// # Errors
    ///
    /// Those of [`Surface::natural_uv_domain_with_nurb`].
    pub fn natural_uv_domain_with_nurb(&self, k: &Kernel) -> Result<Extent2d> {
        self.with_current_extension(|e| match e {
            Some(e) => e.natural_uv_domain_with_nurb(k),
            None => self.surface.natural_uv_domain_with_nurb(k),
        })
    }

    /// `GetKnots`: those of the extended surface when there is one, else those of the
    /// base surface.
    ///
    /// # Errors
    ///
    /// Those of [`Surface::knots`].
    pub fn knots(
        &self,
        param: SurfParamType,
        ivl: Option<&Extent1d>,
    ) -> Result<(Vec<f64>, Vec<usize>)> {
        self.with_current_extension(|e| match e {
            Some(e) => e.knots(param, ivl),
            None => self.surface.knots(param, ivl),
        })
    }

    // ---- copies and comparison ------------------------------------------------------------

    /// A deep copy (`Copy`): an owned base is copied (`Copy`) and owned by the new
    /// offset, a shared base stays shared; the new offset is made by the constructor
    /// (default singularities), then takes the extension flag and a copy of the
    /// extended surface.
    ///
    /// # Errors
    ///
    /// Those of the base surface's [`Surface::copy`] and of [`OffsetSurface::new`].
    pub fn copy(&self, k: &Kernel) -> Result<Self> {
        let mut sur = if self.owns_surface {
            // when BaseSurface is owned
            let new_sur = self.surface.copy(k)?;
            let mut s = Self::new(k, self.offset_distance.get(), new_sur, false, SS_UNKNOWN)?;
            s.owns_surface = true;
            // pNewSur->SetOwner(pSur)
            s.surface.set_surface_owner(BASE_OWNER, None);
            s
        } else {
            // when BaseSurface is not owned (shared upstream: the same base surface)
            // (the same object upstream: its owner is unchanged)
            let shared = self.surface.clone_for_evaluation_depth(1)?;
            let mut s = Self::new(k, self.offset_distance.get(), shared, false, SS_UNKNOWN)?;
            s.owns_surface = false;
            s
        };

        sur.allow_extension = self.allow_extension;

        // Copy ExtendedSurface
        if let Some(e) = self.with_current_extension(|e| e.map(|e| e.copy(k)).transpose())? {
            sur.extended_surface = Some(Box::new(e));
        }
        Ok(sur)
    }

    /// `CreateMirrorSurface`: an offset of the mirrored base (owned by the new offset)
    /// and of the mirrored extension, if any. The distance changes sign, as the mirror
    /// reverses the base's orientation.
    ///
    /// # Errors
    ///
    /// Those of the base's and the extension's [`Surface::create_mirror_surface`] and of
    /// [`OffsetSurface::new`].
    pub fn create_mirror_surface(&self, k: &Kernel, mirror_plane: &Axis2Placement) -> Result<Self> {
        let mirror = self.surface.create_mirror_surface(k, mirror_plane)?;
        let mut off = Self::new(k, self.offset_distance.get(), mirror, true, SS_UNKNOWN)?;
        off.allow_extension = self.allow_extension;
        if let Some(e) = self.with_current_extension(|e| {
            e.map(|e| e.create_mirror_surface(k, mirror_plane))
                .transpose()
        })? {
            off.extended_surface = Some(Box::new(e));
        }
        // This needs to be done because mirror reverses orientation of the surface.
        off.offset_distance.set(-self.offset_distance.get());
        Ok(off)
    }

    /// `operator==`: an offset surface (`SmSurface::operator==`) with the same distance
    /// (to the scaled zero), equal base surfaces, and the same periodicity flags and
    /// singularities.
    ///
    /// # Errors
    ///
    /// Those of the base surfaces' [`Surface::approx_eq`].
    pub fn approx_eq(&self, k: &Kernel, other: &Surface) -> Result<bool> {
        // first check the base
        let SurfaceKind::OffsetSurface(o) = other.kind() else {
            return Ok(false);
        };
        // low work
        if ptr::eq(self, o) {
            return Ok(true);
        }

        // check equivalence of these objects
        if !is_zero(self.offset_distance.get() - o.offset_distance.get()) {
            return Ok(false);
        }
        let (a, b): (&Surface, &Surface) = (&self.surface, &o.surface);
        if !(ptr::eq(a, b) || a.approx_eq(k, b)?) {
            return Ok(false);
        }
        Ok(self.is_periodic_on_u == o.is_periodic_on_u
            && self.is_periodic_on_v == o.is_periodic_on_v
            && self.singularities == o.singularities)
    }

    // ---- new surfaces ---------------------------------------------------------------------

    /// The fork's `SmOffsetSurface::ContinuesAsItself` (tangency-labs/smlib@db4a655):
    /// whether `surface` continues as itself past its domain ([`Self::continue_as_itself`]):
    /// a cylinder, cone, sphere or torus.
    #[must_use]
    pub fn continues_as_itself(surface: &Surface) -> bool {
        matches!(
            surface.kind(),
            SurfaceKind::Cone(_) | SurfaceKind::Sphere(_) | SurfaceKind::Torus(_)
        )
    }

    /// The fork's `SmOffsetSurface::ContinueAsItself` (tangency-labs/smlib@db4a655):
    /// `surface` ([`Self::continues_as_itself`]) continued as itself over at least `lo` to
    /// `hi`, as the fillet's offset surfaces continue their bases (`sm_ExtendAsItself`):
    /// each end span's rational arc or straight line carried on, the same surface at the
    /// same parameters over its own domain, its analytic kind given back
    /// (`CopyAndAddAnalytics`). Round its axis it reaches no further than closing the
    /// turn: asked for more, it closes it. Within its own domain the result is a copy.
    ///
    /// # Errors
    ///
    /// `SM_ERR` for a surface that does not continue as itself; those of the copy, the
    /// turn and the extension.
    pub fn continue_as_itself(
        k: &Kernel,
        surface: &Surface,
        lo: Point2,
        hi: Point2,
    ) -> Result<Surface> {
        if !Self::continues_as_itself(surface) {
            return Err(SolidError::surface(
                OP_EXTEND,
                SurfaceFailure::DoesNotContinueAsItself,
            ));
        }
        let domain = surface.natural_uv_domain_with_nurb(k)?;
        if domain.contains_point(lo, 0.0) && domain.contains_point(hi, 0.0) {
            return surface.copy(k);
        }
        let turn = rot_turn(revolution_of(k, surface)?.0)?;
        let mut lo = Point2::new(
            smos_min(lo.x, domain.min().x),
            smos_min(lo.y, domain.min().y),
        );
        let mut hi = Point2::new(
            smos_max(hi.x, domain.max().x),
            smos_max(hi.y, domain.max().y),
        );
        let (rot_lo, rot_hi) = if turn.rot == 0 {
            (&mut lo.x, &mut hi.x)
        } else {
            (&mut lo.y, &mut hi.y)
        };
        let close = *rot_hi - *rot_lo >= turn.hi - turn.lo;
        if close {
            *rot_lo = turn.lo;
            *rot_hi = turn.hi;
        }
        // a distance to the continuation needs no orientation: its generator carries on
        // past the axis (`oriented` false)
        let extended = extend_as_itself(k, surface, lo, hi, close, false)?;
        extended.copy_and_add_analytics(k)
    }

    /// `surface` ([`Self::continues_as_itself`]) continued as itself round its axis until it
    /// closes its turn, and along its generator over at least `over`
    /// ([`Self::continue_as_itself`]); `None` for one that closes it already.
    ///
    /// # Errors
    ///
    /// As [`Self::continue_as_itself`].
    pub fn closed_round_its_axis(
        k: &Kernel,
        surface: &Surface,
        over: &Extent2d,
    ) -> Result<Option<Surface>> {
        if !Self::continues_as_itself(surface) {
            return Err(SolidError::surface(
                OP_EXTEND,
                SurfaceFailure::DoesNotContinueAsItself,
            ));
        }
        let rev = revolution_of(k, surface)?.0;
        if rev.end_angle_deg() - rev.start_angle_deg() >= 360.0 - EFF_ZERO_SQRT {
            return Ok(None);
        }
        let turn = rot_turn(rev)?;
        let (mut lo, mut hi) = (over.min(), over.max());
        if turn.rot == 0 {
            (lo.x, hi.x) = (turn.lo, turn.hi);
        } else {
            (lo.y, hi.y) = (turn.lo, turn.hi);
        }
        Self::continue_as_itself(k, surface, lo, hi).map(Some)
    }

    /// Exact evaluation copy (no knot fix-up) that takes the current extension, pending
    /// or stored, as main's copy does; the caller validates the complete geometry graph
    /// first.
    pub(crate) fn clone_exact_bounded(&self) -> Self {
        let surface = Box::new(self.surface.clone_exact_bounded());
        let extended_surface =
            self.with_current_extension(|e| e.map(|e| Box::new(e.clone_exact_bounded())));
        Self {
            offset_distance: F64Cell::new(self.offset_distance.get()),
            allow_extension: self.allow_extension,
            owns_surface: self.owns_surface,
            surface,
            extended_surface,
            pending_extension: PendingExtension::default(),
            is_periodic_on_u: self.is_periodic_on_u,
            is_periodic_on_v: self.is_periodic_on_v,
            singularities: self.singularities,
        }
    }

    /// The base surface and the stored extension, mutable, for
    /// [`Surface::detach_nurb_cells`] (a pending extension is not reached: an exact
    /// copy has folded it into the stored one).
    pub(crate) fn nested_surfaces_mut(&mut self) -> Vec<&mut Surface> {
        let mut v = vec![self.surface.as_mut()];
        if let Some(e) = self.extended_surface.as_deref_mut() {
            v.push(e);
        }
        v
    }

    /// A copy for evaluation: the members as they are, the base and extended
    /// surfaces copied exactly (no knot fix-up), `depth` the wrapper nesting
    /// already walked.
    pub(crate) fn clone_for_evaluation(&self, depth: usize) -> Result<Self> {
        let surface = Box::new(self.surface.clone_for_evaluation_depth(depth)?);
        let extended_surface = self.with_current_extension(|e| {
            e.map(|e| e.clone_for_evaluation_depth(depth).map(Box::new))
                .transpose()
        })?;
        Ok(Self {
            offset_distance: F64Cell::new(self.offset_distance.get()),
            allow_extension: self.allow_extension,
            owns_surface: self.owns_surface,
            surface,
            extended_surface,
            pending_extension: PendingExtension::default(),
            is_periodic_on_u: self.is_periodic_on_u,
            is_periodic_on_v: self.is_periodic_on_v,
            singularities: self.singularities,
        })
    }

    /// The offset of this surface by `signed_offset_distance` more
    /// (`CreateOffsetSurface`; the approximation tolerance is not used): a copy of the
    /// base surface when the compound distance is below `SM_EFF_ZERO`, else an offset
    /// of a copy of the base by the compound distance.
    ///
    /// # Errors
    ///
    /// Those of the base surface's [`Surface::copy`] and of [`OffsetSurface::new`].
    pub fn create_offset_surface(
        &self,
        k: &Kernel,
        signed_offset_distance: f64,
    ) -> Result<Surface> {
        let surf_copy = self.surface.copy(k)?;
        let compound_dist = signed_offset_distance + self.offset_distance.get();
        if compound_dist.abs() < EFF_ZERO {
            return Ok(surf_copy);
        }
        Ok(Surface::from(Self::new(
            k,
            compound_dist,
            surf_copy,
            true,
            SS_UNKNOWN,
        )?))
    }

    /// The two halves of the offset split at `param` in `surf_param`'s direction
    /// (`SplitAt`): offsets (owning, default singularities, the extension flag copied)
    /// of the base surface's halves. With an extended surface the halves get the base
    /// surface's halves again as their extended surfaces (as upstream).
    ///
    /// # Errors
    ///
    /// Those of the base surface's [`Surface::split_at`] and of [`OffsetSurface::new`].
    pub fn split_at(
        &self,
        k: &Kernel,
        param: f64,
        surf_param: SurfParamType,
    ) -> Result<(Surface, Surface)> {
        let (sur_left, sur_right) = self.surface.split_at(k, param, surf_param)?;

        let mut left_off = Self::new(k, self.offset_distance.get(), sur_left, true, SS_UNKNOWN)?;
        left_off.allow_extension = self.allow_extension;

        let mut right_off = Self::new(k, self.offset_distance.get(), sur_right, true, SS_UNKNOWN)?;
        right_off.allow_extension = self.allow_extension;

        if self.with_current_extension(|e| e.is_some()) {
            // (upstream splits m_pSurface, not m_pExtendedSurface)
            let (ext_left, ext_right) = self.surface.split_at(k, param, surf_param)?;
            left_off.extended_surface = Some(Box::new(ext_left));
            right_off.extended_surface = Some(Box::new(ext_right));
        }

        Ok((Surface::from(left_off), Surface::from(right_off)))
    }

    // ---- bounding boxes ---------------------------------------------------------------------

    /// The boxes of the offset over `uv_domain` (`CalculateBoundingBox`; `want` selects
    /// the normal, pseudo and polar boxes). A domain not contained in the base domain
    /// (to `SM_EFF_ZERO`) runs the base-class body on `this` (the surface holding this
    /// offset). Otherwise the base surface's three boxes are computed and, for a bounded
    /// polar box, every corner of the base's normal and pseudo boxes is moved by the
    /// offset distance along each boundary vector of its polar box; an unbounded polar
    /// box expands the base boxes by the distance. The polar box is the base's.
    ///
    /// # Errors
    ///
    /// Those of the base surface's [`Surface::calculate_bounding_box`] and of
    /// [`Surface::base_calculate_bounding_box`] (an owned base reaches this offset's face
    /// through its owner, so a face-owned B-spline-kind base's box is expanded by the
    /// face tolerance passed down to it, [`Surface::owner_zone_tol_3d`], as upstream asks
    /// that face; without it, `SmFace::GetTolerance`'s [`SolidError::Unported`]).
    pub fn calculate_bounding_box(
        &self,
        k: &Kernel,
        this: &Surface,
        uv_domain: &Extent2d,
        want: [bool; 3],
        expand_pos_boxes_by_zone_tol_3d: bool,
    ) -> Result<SurfaceBoxes> {
        self.calculate_bounding_box_with(
            k,
            this,
            uv_domain,
            want,
            expand_pos_boxes_by_zone_tol_3d,
            |base| {
                base.calculate_bounding_box(
                    k,
                    uv_domain,
                    [true, true, true],
                    expand_pos_boxes_by_zone_tol_3d,
                )
            },
        )
    }

    /// [`OffsetSurface::calculate_bounding_box`] with the base surface's three boxes over
    /// `uv_domain` from `base_boxes` (upstream's `m_pSurface->CalculateBoundingBox(..,
    /// pOptPseudoBasisGuess, pOptPolarBasisGuess, ..)`: a caller holding basis guesses
    /// forwards them there). Outside the base's natural domain the `SmSurface` body runs,
    /// which does not use the guesses.
    pub(crate) fn calculate_bounding_box_with(
        &self,
        k: &Kernel,
        this: &Surface,
        uv_domain: &Extent2d,
        want: [bool; 3],
        expand_pos_boxes_by_zone_tol_3d: bool,
        base_boxes: impl FnOnce(&Surface) -> Result<SurfaceBoxes>,
    ) -> Result<SurfaceBoxes> {
        if !uv_domain.is_contained_by(&self.surface.natural_uv_domain_with_nurb(k)?, EFF_ZERO) {
            return this.base_calculate_bounding_box(k, want, expand_pos_boxes_by_zone_tol_3d);
        }

        // init outputs
        let mut normal_box = want[0].then(|| {
            let mut b = Extent3d::new();
            b.init();
            b
        });
        let mut pseudo_box = want[1].then(|| {
            let mut b = PseudoBox::new();
            b.init(); // init intervals - leave basis vectors alone
            b
        });
        let mut polar_box = want[2].then(|| {
            let mut b = PolarBox::new();
            b.reset();
            b
        });

        // bound the base surface (pass the call along to the base surface)
        let base = base_boxes(&self.surface)?;
        let missing = || SolidError::invalid_input(OP, "base surface box not computed");
        let base_normal = base.normal_box.ok_or_else(missing)?;
        let base_pseudo = base.pseudo_box.ok_or_else(missing)?;
        let base_polar = base.polar_box.ok_or_else(missing)?;

        // set the polar box
        if let Some(p) = polar_box.as_mut() {
            p.assign(&base_polar);
        }

        // set the pseudo box basis (status ignored upstream; fork 4803d6d passes it on)
        if let Some(p) = pseudo_box.as_mut() {
            let [b0, b1, b2] = *base_pseudo.basis();
            p.set_basis(b0, b1, b2)?;
        }

        match base_polar.state() {
            PolarBoxState::PointWithBasis
            | PolarBoxState::SinglePoint
            | PolarBoxState::Arc
            | PolarBoxState::Region => {
                // offset the bounding boxes
                let vectors = base_polar.boundary_vectors()?;
                let pseudo_corners = base_pseudo.corners();
                for (crn, corner) in (0u32..8).zip(pseudo_corners) {
                    if let Some(nb) = normal_box.as_mut() {
                        let point_base = base_normal.evaluate(
                            f64::from((crn / 4) % 2),
                            f64::from((crn / 2) % 2),
                            f64::from(crn % 2),
                        );
                        for v in &vectors {
                            nb.add_point(point_base + self.offset_distance.get() * *v);
                        }
                    }
                    if let Some(pb) = pseudo_box.as_mut() {
                        for v in &vectors {
                            pb.add_point(corner + self.offset_distance.get() * *v);
                        }
                    }
                }
            }
            PolarBoxState::Unbounded | PolarBoxState::Uninitialized => {
                // offset the bounding boxes in all directions
                if let Some(nb) = normal_box.as_mut() {
                    *nb = base_normal;
                    nb.expand_absolute(self.offset_distance.get().abs());
                }
                if let Some(pb) = pseudo_box.as_mut() {
                    *pb = base_pseudo;
                    pb.expand_absolute(self.offset_distance.get().abs());
                }
            }
        }

        Ok(SurfaceBoxes {
            normal_box,
            pseudo_box,
            polar_box,
        })
    }

    // ---- evaluation -------------------------------------------------------------------------

    /// The point at `uv` (`EvaluatePoint`): the base point moved along the unit normal
    /// (the cross product of the first derivatives, or the base's `EvaluateNormal` when
    /// that is below `SM_EFF_ZERO`). A nested offset base adds its distance and
    /// evaluates its own base. Outside the base domain the extended surface is used;
    /// still outside, the point is clamped, or the base is extended when extension is
    /// allowed (kept for this call only, see [`OffsetSurface::evaluate_point_extending`]).
    ///
    /// # Errors
    ///
    /// `SM_ERR` for an offset nested twice; `SM_ERR_NULL_POINTER` when a non-B-spline
    /// base must be extended; those of the extension and the base evaluations; the
    /// zero-vector error of `Unitize`.
    pub fn evaluate_point(&self, k: &Kernel, uv: Point2) -> Result<Point3> {
        self.with_extension(|ext| self.point_with(k, ext, uv))
    }

    /// The base surface's point at `uv`, extended past its domain as the offset is, with no
    /// offset applied; an extension made serves this call only, as
    /// [`OffsetSurface::evaluate_point`] evaluates.
    ///
    /// # Errors
    ///
    /// Those of the base surface's evaluation and of its extension.
    pub fn base_point_extending_for_call(&self, k: &Kernel, uv: Point2) -> Result<Point3> {
        // a base that is itself an offset is evaluated as itself, with the offset it carries
        if matches!(self.surface.kind(), SurfaceKind::OffsetSurface(_)) {
            return self.surface.evaluate_point(k, uv);
        }
        self.with_extension(|ext| {
            let (surface, uv) = self.surface_in_use(k, ext, &self.surface, uv)?;
            surface.evaluate_point(k, uv)
        })
    }

    /// [`OffsetSurface::evaluate_point`], storing an extension it makes in
    /// `m_pExtendedSurface` (upstream's `const` cast).
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::evaluate_point`].
    pub fn evaluate_point_extending(&mut self, k: &Kernel, uv: Point2) -> Result<Point3> {
        let r = self.evaluate_point(k, uv);
        self.fold_pending_extension();
        r
    }

    /// Not upstream: the signed offset distance from [`OffsetSurface::base_surface`] along
    /// `base_normal` (its unit normal at the evaluated UV point), without adding the offset to
    /// the base point and subtracting it back.
    ///
    /// Far from the origin, `(offset.evaluate_point(uv) - base.evaluate_point(uv)).dot(n)`
    /// rounds `base + d * norm` to the ULP of the base point's coordinates before subtracting
    /// `base` back off. Evaluating only the unit offset direction `norm` (the same normal
    /// [`OffsetSurface::evaluate_point`] steps along) and projecting `offset_distance * norm`
    /// onto `base_normal` keeps full `f64` precision at any distance from the origin.
    ///
    /// # Errors
    ///
    /// Same as [`OffsetSurface::evaluate_point`].
    pub fn signed_offset_along(&self, k: &Kernel, uv: Point2, base_normal: Vec3) -> Result<f64> {
        self.with_extension(|ext| self.signed_offset_along_with(k, ext, uv, base_normal))
    }

    /// [`OffsetSurface::signed_offset_along`], storing any extension it makes in
    /// `m_pExtendedSurface`.
    ///
    /// # Errors
    ///
    /// Same as [`OffsetSurface::signed_offset_along`].
    pub fn signed_offset_along_extending(
        &mut self,
        k: &Kernel,
        uv: Point2,
        base_normal: Vec3,
    ) -> Result<f64> {
        let r = self.signed_offset_along(k, uv, base_normal);
        self.fold_pending_extension();
        r
    }

    /// The point and partial derivatives at `uv` (`Evaluate`): `D[i][j]` is the
    /// derivative `i` times in `u` and `j` times in `v`, at most [`MAX_DERIVS`] in total
    /// (in the larger of the two directions with `flags.only_upper_half`). Exact
    /// tangents (`flags.non_zero_tangents == false`) evaluate as
    /// [`OffsetSurface::evaluate_simple`].
    ///
    /// # Errors
    ///
    /// `SM_ERR` for more than [`MAX_DERIVS`] derivatives, an offset nested twice, or a
    /// vanishing normal; [`SolidError::InvalidInput`] where upstream writes past the
    /// derivative array or the pole step-off recursion exceeds [`MAX_STEPOFF_DEPTH`];
    /// those of the base evaluations and of the extension.
    pub fn evaluate(
        &self,
        k: &Kernel,
        uv: Point2,
        highest_u_deriv: usize,
        highest_v_deriv: usize,
        flags: EvaluateFlags,
    ) -> Result<Vec<Vec<Vec3>>> {
        self.with_extension(|ext| {
            self.evaluate_with(
                k,
                ext,
                !flags.non_zero_tangents,
                uv,
                highest_u_deriv,
                highest_v_deriv,
                flags,
                DEFAULT_BASE_SIDES,
            )
        })
    }

    /// Not upstream: [`OffsetSurface::evaluate`] with the base evaluated on the sides
    /// asked for (`flags.u_side`, `flags.v_side`). [`OffsetSurface::evaluate`] evaluates
    /// the base from its default side for every offset distance but zero, as upstream
    /// (the module notes), so at a knot across which the base is only `C0` it answers
    /// with the derivatives of the span past the knot whatever side is asked; this
    /// answers with those of the side asked. The two agree wherever the base is smooth.
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::evaluate`].
    pub fn evaluate_on_sides(
        &self,
        k: &Kernel,
        uv: Point2,
        highest_u_deriv: usize,
        highest_v_deriv: usize,
        flags: EvaluateFlags,
    ) -> Result<Vec<Vec<Vec3>>> {
        self.with_extension(|ext| {
            self.evaluate_with(
                k,
                ext,
                !flags.non_zero_tangents,
                uv,
                highest_u_deriv,
                highest_v_deriv,
                flags,
                [flags.u_side, flags.v_side],
            )
        })
    }

    /// [`OffsetSurface::evaluate`], storing an extension it makes.
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::evaluate`].
    pub fn evaluate_extending(
        &mut self,
        k: &Kernel,
        uv: Point2,
        highest_u_deriv: usize,
        highest_v_deriv: usize,
        flags: EvaluateFlags,
    ) -> Result<Vec<Vec<Vec3>>> {
        let r = self.evaluate(k, uv, highest_u_deriv, highest_v_deriv, flags);
        self.fold_pending_extension();
        r
    }

    /// The point and partial derivatives at `uv` without zero-tangent corrections
    /// (`EvaluateSimple`; `flags.non_zero_tangents` is not used).
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::evaluate`].
    pub fn evaluate_simple(
        &self,
        k: &Kernel,
        uv: Point2,
        highest_u_deriv: usize,
        highest_v_deriv: usize,
        flags: EvaluateFlags,
    ) -> Result<Vec<Vec<Vec3>>> {
        self.with_extension(|ext| {
            self.evaluate_with(
                k,
                ext,
                true,
                uv,
                highest_u_deriv,
                highest_v_deriv,
                flags,
                DEFAULT_BASE_SIDES,
            )
        })
    }

    /// [`OffsetSurface::evaluate_simple`], storing an extension it makes.
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::evaluate`].
    pub fn evaluate_simple_extending(
        &mut self,
        k: &Kernel,
        uv: Point2,
        highest_u_deriv: usize,
        highest_v_deriv: usize,
        flags: EvaluateFlags,
    ) -> Result<Vec<Vec<Vec3>>> {
        let r = self.evaluate_simple(k, uv, highest_u_deriv, highest_v_deriv, flags);
        self.fold_pending_extension();
        r
    }

    /// The unit normal at `uv` (`EvaluateNormal`): the base surface's inside its
    /// domain, else the `SmSurface::EvaluateNormal` body on the offset (whose
    /// evaluations may extend the base). Not upstream's: past the domain, an extension
    /// that is the base carried on ([`Self::as_itself_normal`]), and a clamped pole where
    /// the #13610 limit applies ([`Self::clamped_pole_normal`]: the base's normal at the
    /// clamped point), answer before that body.
    ///
    /// # Errors
    ///
    /// Those of the base surface's [`Surface::evaluate_normal`] and of
    /// [`base_evaluate_normal`].
    pub fn evaluate_normal(
        &self,
        k: &Kernel,
        uv: Point2,
        u_side: Side,
        v_side: Side,
    ) -> Result<Vec3> {
        // see if domainPoint is within BaseSurface domain
        let domain = self.surface.natural_uv_domain_with_nurb(k)?;
        if domain.contains_point(uv, 0.0) {
            self.surface.evaluate_normal(k, uv, u_side, v_side)
        } else if let Some(n) =
            self.with_extension(|ext| self.as_itself_normal(k, ext, uv, u_side, v_side))?
        {
            Ok(n)
        } else if let Some(n) =
            self.with_extension(|ext| self.clamped_pole_normal(k, ext, uv, u_side, v_side))
        {
            Ok(n)
        } else {
            // pass the call along to base virtual function which calls Evaluate
            let eval = OffsetEval::new(self);
            base_evaluate_normal(k, &eval, uv, u_side, v_side)
        }
    }

    /// Not the fork's: past the base's domain, the normal of a base that extends as
    /// itself ([`extends_as_itself`]) is its extension's, as inside the domain it is the
    /// base's: the extension is the same surface carried on. The generic body
    /// differentiates the offset, which fails where the base's normal turns fast: at
    /// the pole an extension stops at ([`extend_as_itself`], `oriented`), where every
    /// point past it is evaluated, it gave the reversed normal. `None` where the base
    /// does not extend as itself or the point is not on an extension, and where the offset
    /// grows no extension or nests offsets deeper than [`Self::nested_base`] takes (no base
    /// that extends as itself: the generic body answers there, as it did).
    fn as_itself_normal(
        &self,
        k: &Kernel,
        ext: &mut Extension<'_>,
        uv: Point2,
        u_side: Side,
        v_side: Side,
    ) -> Result<Option<Vec3>> {
        if !self.allow_extension {
            return Ok(None);
        }
        // an offset of an offset of an offset has no base to extend: the generic body answers it
        if let SurfaceKind::OffsetSurface(off) = self.surface.kind() {
            if matches!(off.surface.kind(), SurfaceKind::OffsetSurface(_)) {
                return Ok(None);
            }
        }
        let (base, _) = self.nested_base(OP_EVAL)?;
        if !extends_as_itself(k, base) {
            return Ok(None);
        }
        let (use_ext, uv, _) = self.select_surface(k, ext, base, uv)?;
        match ext.current() {
            Some(e) if use_ext => e.evaluate_normal(k, uv, u_side, v_side).map(Some),
            _ => Ok(None),
        }
    }

    /// Not upstream's: past the base's domain, at a base pole the offset's evaluation clamps
    /// to and takes the #13610 limit at, the normal is the base's at the clamped point. The
    /// generic body differentiates the offset there, which is not degenerate with the exact
    /// limit, and reads the normal from the wrong pairing of its derivatives (reversed on a
    /// `u` side, off by `d * (n_uv . n) / |B_uv|` on a general pole). `None` where no limit
    /// applies, where an extension is in use, for a zero offset, and where any of its
    /// evaluations fails (the generic body answers, or reports, as before, also past nested
    /// offsets the nested base refuses).
    fn clamped_pole_normal(
        &self,
        k: &Kernel,
        ext: &mut Extension<'_>,
        uv: Point2,
        u_side: Side,
        v_side: Side,
    ) -> Option<Vec3> {
        const HOD: usize = 2;
        let Ok((base, offset_distance)) = self.nested_base(OP_EVAL) else {
            return None;
        };
        let Ok((use_ext, uv, domain)) = self.select_surface(k, ext, base, uv) else {
            return None;
        };
        if use_ext || offset_distance == 0.0 {
            return None;
        }
        // an error of the probe below is the generic body's to report, as before
        let Ok(m) = base.evaluate_simple(
            k,
            uv,
            HOD + 1,
            HOD + 1,
            EvaluateFlags {
                u_side: DEFAULT_BASE_SIDES[0],
                v_side: DEFAULT_BASE_SIDES[1],
                only_upper_half: true,
                non_zero_tangents: false,
            },
        ) else {
            return None;
        };
        let d = |i: usize, j: usize| -> Result<Vec3> {
            if i + j > HOD + 1 {
                return Err(Failure::new(
                    OP_EVAL,
                    SurfaceFailure::Defect {
                        why: "a base derivative past the order evaluated was asked for",
                    },
                )
                .into_error());
            }
            at(&m, i, j)
        };
        let Ok(b) = d(0, 0) else {
            return None;
        };
        let tol = 10.0 * EFF_ZERO * (1.0 + b.max_dimension());
        let mut scratch = [Vec3::UNDEF; MAT_LEN];
        let limit = collapsed_pole_limit(
            k,
            base,
            &domain,
            uv,
            HOD,
            [HOD, HOD],
            DEFAULT_BASE_SIDES,
            true,
            &d,
            tol,
            offset_distance,
            &mut scratch,
        );
        if !matches!(limit, Ok(true)) {
            return None;
        }
        self.surface.evaluate_normal(k, uv, u_side, v_side).ok()
    }

    /// [`OffsetSurface::evaluate_normal`], storing an extension its evaluations make.
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::evaluate_normal`].
    pub fn evaluate_normal_extending(
        &mut self,
        k: &Kernel,
        uv: Point2,
        u_side: Side,
        v_side: Side,
    ) -> Result<Vec3> {
        let domain = self.surface.natural_uv_domain_with_nurb(k)?;
        if domain.contains_point(uv, 0.0) {
            return self.surface.evaluate_normal(k, uv, u_side, v_side);
        }
        let own = self.with_extension(|ext| self.as_itself_normal(k, ext, uv, u_side, v_side));
        self.fold_pending_extension();
        if let Some(n) = own? {
            return Ok(n);
        }
        let pole = self.with_extension(|ext| self.clamped_pole_normal(k, ext, uv, u_side, v_side));
        self.fold_pending_extension();
        if let Some(n) = pole {
            return Ok(n);
        }
        self.with_evaluator(|eval| base_evaluate_normal(k, eval, uv, u_side, v_side))
    }

    /// Runs `f` on the offset seen as a generic surface ([`OffsetEval`]), as upstream
    /// runs an inherited `SmSurface` body (`Evaluate1stDerivatives`,
    /// `ComputeInwardVector`, ...) whose virtual calls reach the offset's evaluators.
    /// An extension those evaluations make is stored in `m_pExtendedSurface`, as by
    /// the `*_extending` evaluators.
    pub fn with_evaluator<T>(&mut self, f: impl FnOnce(&OffsetEval<'_>) -> T) -> T {
        let r = f(&OffsetEval::new(self));
        self.fold_pending_extension();
        r
    }

    /// The base surface (or a nested offset's base) and the total distance
    /// (upstream's nested-offset check of `EvaluatePoint` / `EvaluatePlainOrSimple`).
    fn nested_base(&self, operation: &'static str) -> Result<(&Surface, f64)> {
        let mut surface: &Surface = &self.surface;
        let mut offset_distance = self.offset_distance.get();

        // when base surface is also an offset surface
        if let SurfaceKind::OffsetSurface(off) = surface.kind() {
            // use the nested surface and combine offsets
            surface = &off.surface;
            if matches!(surface.kind(), SurfaceKind::OffsetSurface(_)) {
                // Should not be nesting offset surfaces
                return Err(SolidError::surface(
                    operation,
                    SurfaceFailure::OffsetNestedTooDeep,
                ));
            }
            offset_distance += off.offset_distance.get();
        }
        Ok((surface, offset_distance))
    }

    /// Upstream's choice of the surface to evaluate at `uv` (shared by `EvaluatePoint`
    /// and `EvaluatePlainOrSimple`): the base; outside its domain the extended surface;
    /// still outside, the point clamped to that domain, or the surface extended when
    /// extension is allowed. Returns whether the extended surface is used, the point
    /// to evaluate and the domain upstream holds in `sDomain` (that of the surface
    /// before any new extension).
    fn select_surface(
        &self,
        k: &Kernel,
        ext: &mut Extension<'_>,
        base: &Surface,
        uv: Point2,
    ) -> Result<(bool, Point2, Extent2d)> {
        let mut uv = uv;
        let mut use_ext = false;

        // when evalPoint is outside of BaseSurface domain - use ExtendedSurface if possible
        let mut domain = base.natural_uv_domain_with_nurb(k)?;
        if !domain.contains_point(uv, 0.0) {
            if let Some(e) = ext.current() {
                // replace base surface with extended surface
                use_ext = true;
                domain = e.natural_uv_domain_with_nurb(k)?;
            }
        }

        // when evalPoint is still outside of BaseSurface domain - extend or clamp
        if !domain.contains_point(uv, 0.0) {
            if self.allow_extension {
                // extend the base surface so that it contains given sUV. Not upstream
                // (WR-458): always the base, however the extension was made before; the
                // current extension only sets a lower bound, so one point gives one
                // extension whatever was evaluated first. Upstream extends the current
                // extension when there is one.
                // (kernel-free: an extension is a B-spline made from its NURB, never lazy)
                let current = ext.current().map(Surface::natural_uv_domain_if_built);
                let extended = extend_surface(
                    k,
                    base,
                    &mut uv,
                    self.is_periodic_on_u != 0,
                    self.is_periodic_on_v != 0,
                    self.singularities,
                    current,
                )?;

                // when BaseSurface was extended - store and use the extension
                if let Some(e) = extended {
                    ext.made = Some(Box::new(e));
                    use_ext = true;
                }
            } else {
                // clamp UVPoint to domain
                uv = domain.clamp_point(uv);
            }
        }
        Ok((use_ext, uv, domain))
    }

    /// The body of [`OffsetSurface::evaluate_point`] with the extension of the call.
    /// The surface `uv` is evaluated on, with `uv` on it: the base or its extension, as
    /// [`OffsetSurface::select_surface`] picks it.
    fn surface_in_use<'s>(
        &self,
        k: &Kernel,
        ext: &'s mut Extension<'_>,
        base: &'s Surface,
        uv: Point2,
    ) -> Result<(&'s Surface, Point2)> {
        let (use_ext, uv, _domain) = self.select_surface(k, ext, base, uv)?;
        let surface = if use_ext {
            ext.current().ok_or_else(|| {
                Failure::new(
                    OP_POINT,
                    SurfaceFailure::Defect {
                        why: "the extended surface in use is missing, though select_surface says it is in use only when there is one or it has just made one",
                    },
                )
                .with_status(SM_ERR_NULL_POINTER)
                .into_error()
            })?
        } else {
            base
        };
        Ok((surface, uv))
    }

    fn point_with(&self, k: &Kernel, ext: &mut Extension<'_>, uv: Point2) -> Result<Point3> {
        let (base, offset_distance) = self.nested_base(OP_POINT)?;
        let (surface, uv) = self.surface_in_use(k, ext, base, uv)?;

        // Optimization for zero offset distance
        if offset_distance == 0.0 {
            return surface.evaluate_point(k, uv);
        }

        // Evaluate the BaseSurface (either m_pBaseSurface or m_pExtendedSurface as needed)
        let (pnt, du, dv) = surface.evaluate_1st_derivatives(k, uv, true, true)?;
        let mut norm = du.cross(dv);
        if norm.length_squared() < EFF_ZERO_SQ {
            norm = surface.evaluate_normal(k, uv, Side::Left, Side::Left)?;
        }
        let norm = norm.unitize()?;

        // compute and return the point
        Ok(pnt + offset_distance * norm)
    }

    fn signed_offset_along_with(
        &self,
        k: &Kernel,
        ext: &mut Extension<'_>,
        uv: Point2,
        base_normal: Vec3,
    ) -> Result<f64> {
        let (base, _) = self.nested_base(OP_POINT)?;
        let step = self.offset_distance.get();
        if step == 0.0 {
            return Ok(0.0);
        }
        let (surface, uv) = self.surface_in_use(k, ext, base, uv)?;
        let (_, du, dv) = surface.evaluate_1st_derivatives(k, uv, true, true)?;
        let mut norm = du.cross(dv);
        if norm.length_squared() < EFF_ZERO_SQ {
            norm = surface.evaluate_normal(k, uv, Side::Left, Side::Left)?;
        }
        let norm = norm.unitize()?;
        let dot = norm.dot(base_normal);
        if dot.abs() >= 1.0 - EFF_ZERO_SQRT {
            Ok(if dot < 0.0 { -step } else { step })
        } else {
            Ok(step * dot)
        }
    }

    /// The derivative matrix `D[i][j]` of `EvaluatePlainOrSimple` with the extension of
    /// the call.
    fn evaluate_with(
        &self,
        k: &Kernel,
        ext: &mut Extension<'_>,
        do_eval_simple: bool,
        uv: Point2,
        hu: usize,
        hv: usize,
        flags: EvaluateFlags,
        base_sides: [Side; 2],
    ) -> Result<Vec<Vec<Vec3>>> {
        // (checked before the array is sized, once: the step-off recursion passes it on)
        let hod = match highest_offset_deriv(hu, hv, flags.only_upper_half) {
            Some(d) if d <= MAX_DERIVS => d,
            _ => {
                return Err(SolidError::surface(
                    OP_EVAL,
                    SurfaceFailure::DerivativeOrderTooHigh { max: MAX_DERIVS },
                ))
            }
        };
        let mut out = vec![Vec3::UNDEF; (hu + 1) * (hv + 1)];
        self.plain_or_simple(
            k,
            ext,
            0,
            hod,
            do_eval_simple,
            uv,
            [hu, hv],
            [flags.u_side, flags.v_side],
            base_sides,
            flags.only_upper_half,
            &mut out,
        )?;
        Ok(out.chunks(hv + 1).map(<[Vec3]>::to_vec).collect())
    }

    /// `EvaluatePlainOrSimple`: writes upstream's flat derivative array
    /// (`out[i * (hv + 1) + j]`). `depth` counts the pole step-off recursion; `hod` is the
    /// highest derivative order of `[hu, hv]`, which `evaluate_with` checked is at most
    /// [`MAX_DERIVS`].
    fn plain_or_simple(
        &self,
        k: &Kernel,
        ext: &mut Extension<'_>,
        depth: usize,
        hod: usize,
        do_eval_simple: bool,
        cr_uv: Point2,
        [hu, hv]: [usize; 2],
        [u_side, v_side]: [Side; 2],
        [base_u_side, base_v_side]: [Side; 2],
        only_upper_half: bool,
        out: &mut [Vec3],
    ) -> Result<()> {
        // locals
        let hb = hod + 1;

        // when base surface is also an offset surface
        let (base, offset_distance) = self.nested_base(OP_EVAL)?;
        let (use_ext, uv, domain) = self.select_surface(k, ext, base, cr_uv)?;
        let surface = if use_ext {
            ext.current().ok_or_else(|| {
                Failure::new(
                    OP_EVAL,
                    SurfaceFailure::Defect {
                        why: "the extended surface in use is missing, though select_surface says it is in use only when there is one or it has just made one",
                    },
                )
                .with_status(SM_ERR_NULL_POINTER)
                .into_error()
            })?
        } else {
            base
        };

        // Optimization for zero offset distance
        if offset_distance == 0.0 {
            let flags = EvaluateFlags {
                u_side,
                v_side,
                only_upper_half,
                non_zero_tangents: true,
            };
            let m = if do_eval_simple {
                surface.evaluate_simple(k, uv, hu, hv, flags)?
            } else {
                // True: adjust to non-zero first derivatives
                surface.evaluate(k, uv, hu, hv, flags)?
            };
            for (i, row) in m.iter().enumerate().take(hu + 1) {
                for (j, v) in row.iter().enumerate().take(hv + 1) {
                    put(out, i * (hv + 1) + j, *v)?;
                }
            }
            return Ok(());
        }

        // evaluate the base surface one derivative higher than the offset
        // (on `base_sides`: upstream's default side, or the sides asked for through
        // `evaluate_on_sides`)
        let m = surface.evaluate_simple(
            k,
            uv,
            hb,
            hb,
            EvaluateFlags {
                u_side: base_u_side,
                v_side: base_v_side,
                only_upper_half: true,
                non_zero_tangents: false,
            },
        )?;
        // the base derivative `i` times in u and `j` times in v (NULL upstream above hb)
        let d = |i: usize, j: usize| -> Result<Vec3> {
            if i + j > hb {
                return Err(Failure::new(
                    OP_EVAL,
                    SurfaceFailure::Defect {
                        why: "a base derivative past the order evaluated was asked for, though each is asked only under the condition on hu, hv that puts its order within hod + 1",
                    },
                )
                .with_status(SM_ERR_NULL_POINTER)
                .into_error());
            }
            at(&m, i, j)
        };
        let b = d(0, 0)?;
        let mut bv = d(0, 1)?;
        let mut bu = d(1, 0)?;

        // Tolerance on zero derivatives
        let tol = 10.0 * EFF_ZERO * (1.0 + b.max_dimension());
        let bu_len = bu.length();
        let bv_len = bv.length();

        // the conditions of the mixed derivative outputs
        let cond_uv = (only_upper_half && hod >= 2) || (!only_upper_half && hu >= 1 && hv >= 1);
        let cond_uuv = (only_upper_half && hod >= 3) || (!only_upper_half && hu >= 2 && hv >= 1);
        let cond_uvv = (only_upper_half && hod >= 3) || (!only_upper_half && hu >= 1 && hv >= 2);

        // Exact order-1 L'Hôpital limit ([`order_one_pole_limit`]) at a smooth collapsed boundary
        // pole where:
        // 1. the actual tangents' cross product is below upstream's degeneracy threshold
        //    (`|bu x bv| < tol`) with exactly one of them short;
        // 2. `uv` lies on a boundary of the evaluated domain, which gives the inward parameter
        //    sign `s` (+1 at min, -1 at max);
        // 3. (#28776) the base's net proves that boundary one point
        //    (`sheets::collapsed_on_side`), so a short boundary that does not collapse keeps
        //    the normal of its actual tangents;
        // 4. the first-order cross limit `N1` does not vanish; and
        // 5. (#28777 review) the point's own tangents give no normal: `bu x bv` is zero, or
        //    negligible beside `N1` (`<= 10 * EFF_ZERO * |N1| * inward_span`, the domain's length
        //    across the boundary, `|N1| >= tol`), as the collapse test's tolerance, relative to
        //    the coordinates, also passes a boundary that is merely very short, whose normal is
        //    then that of its actual tangents; and
        // 6. (#13610) `uv` is on the boundary, or `gap` off it where the limit's normal moves
        //    the offset point by no more than `tol` (`|d| |n_across| gap <= tol`), so a point
        //    beside a steep pole keeps its own normal.
        // (#28777 review) The limits hold whether the normal turns along the boundary or not
        // (a cone's apex, a fan whose leaving tangents leave a plane): its derivative along the
        // boundary is the exact `n'`, zero only where the normal is constant there. A pole of
        // higher order (`N1 = 0`) stays on upstream's path. A Simple evaluation past first order,
        // or one this limit declines, takes #13610's limit below ([`collapsed_pole_limit`]),
        // under the same proof that the boundary is one point.
        // Without this, falling through to `evaluate_1st_derivatives` on a smooth pole replaces
        // `m_len = |bu x bv|` with an arbitrary ~tol step-off norm and amplifies floating-point
        // noise in `cu`/`cv` into ~1e-5 garbage tangents, hiding the offset surface's pole from
        // `get_singularities` and `is_singularity`. For non-Simple evaluation (`!do_eval_simple`,
        // e.g. `IsoCurve` approximation during `lift_curve` or `local_point_solve`), upstream's
        // linear extrapolation `2 P(h) - P(2 h)` from `h ~ 5e-4` introduces a systematic
        // `-h^2 O''(0)` position error (tens of micrometres at a curved ellipsoid pole),
        // breaking seam-loop closure and pushing Newton solvers off the pole; the exact limit
        // point and the exact derivative across the boundary (where it does not vanish) avoid
        // that bias, as does the derivative along the collapsed boundary (`d n'`, or its exact
        // limit direction where that is shorter than the threshold), while the 2nd/3rd
        // derivatives keep the step-off's extrapolation (see the step-off below).
        let n0_len = bu.cross(bv).length();
        // (not upstream, #28776) the limit is taken for a plain evaluation too, below: there
        // the step-off's extrapolation gives the point only to the step's second order, and a
        // smooth pole's row of offset points then fails to close a face's loop at the pole
        // (#28777 review) a Simple evaluation to first order in each parameter takes the limits,
        // the mixed derivative `O_uv` included ([`PoleLimit::collapsed_direction`])
        let simple_pole = do_eval_simple && hu <= 1 && hv <= 1;
        let pole = if (!do_eval_simple || simple_pole)
            && ((bu_len < tol) ^ (bv_len < tol))
            && n0_len < tol
        {
            let eval_domain = if use_ext {
                surface.natural_uv_domain_with_nurb(k)?
            } else {
                domain
            };
            let limit = order_one_pole_limit(
                k,
                surface,
                uv,
                &eval_domain,
                [bu, bv],
                n0_len,
                [base_u_side, base_v_side],
                tol,
                offset_distance,
            );
            if do_eval_simple {
                limit?
            } else {
                ignored(limit)?.flatten()
            }
        } else {
            None
        };
        // main's gate keeps main's use of the limit: a Simple evaluation to first order without
        // the mixed derivative, and a plain one whose offset tangents there are long enough and
        // keep the limit normal's side; otherwise the paths below, as on main
        let pole = pole.filter(|pole| {
            !pole.main_gate || {
                if do_eval_simple {
                    hod <= 1 && !cond_uv
                } else {
                    main_gate_plain_ok(pole, [bu, bv], [hu, hv], offset_distance, tol)
                }
            }
        });
        if simple_pole {
            if let Some(pole) = &pole {
                put(out, 0, b + offset_distance * pole.n)?;
                if cond_uv {
                    // `O_uv = B_uv + d N_uv`, the limit direction over its sign `s`
                    let m4 = surface.evaluate_simple(
                        k,
                        uv,
                        4,
                        4,
                        EvaluateFlags {
                            u_side: base_u_side,
                            v_side: base_v_side,
                            only_upper_half: true,
                            non_zero_tangents: false,
                        },
                    )?;
                    let o_uv = pole.s * pole.collapsed_direction(&m4, offset_distance)?;
                    put(out, hv + 2, o_uv)?;
                }
                if pole.u_degen {
                    if hu >= 1 {
                        put(out, hv + 1, offset_distance * pole.collapsed_dn)?;
                    }
                    if hv >= 1 {
                        put(out, 1, bv + offset_distance * pole.regular_dn(bv)?)?;
                    }
                } else {
                    if hv >= 1 {
                        put(out, 1, offset_distance * pole.collapsed_dn)?;
                    }
                    if hu >= 1 {
                        put(out, hv + 1, bu + offset_distance * pole.regular_dn(bu)?)?;
                    }
                }
                return Ok(());
            }
        }
        // (#28776, #30453) a plain evaluation's nonzero derivative along a smooth pole, taken
        // before the step-off below, which borrows the extension the base is read from: the
        // exact one, `d n'`, where it is no shorter than the step-off's threshold (#28777
        // review), else upstream's nonzero length along the exact limit direction
        let along = match &pole {
            // main's gate: main's direction `s B_uv` at that length
            Some(pole)
                if !do_eval_simple
                    && pole.main_gate
                    && (if pole.u_degen { hu >= 1 } else { hv >= 1 }) =>
            {
                Some((pole.s * at(&pole.m3, 1, 1)?).unitize()? * (tol * 1.1))
            }
            Some(pole) if pole.main_gate => None,
            Some(pole)
                if !do_eval_simple
                    && (offset_distance * pole.collapsed_dn).length() >= tol
                    && (if pole.u_degen { hu >= 1 } else { hv >= 1 }) =>
            {
                Some(offset_distance * pole.collapsed_dn)
            }
            Some(pole) if !do_eval_simple && (if pole.u_degen { hu >= 1 } else { hv >= 1 }) => {
                let m4 = ignored(surface.evaluate_simple(
                    k,
                    uv,
                    4,
                    4,
                    EvaluateFlags {
                        u_side: base_u_side,
                        v_side: base_v_side,
                        only_upper_half: true,
                        non_zero_tangents: false,
                    },
                ))?;
                match m4 {
                    Some(m4) => {
                        let dir = pole.collapsed_direction(&m4, offset_distance)?;
                        if dir.length() >= tol {
                            Some(dir.unitize()? * (tol * 1.1))
                        } else {
                            None
                        }
                    }
                    None => None,
                }
            }
            _ => None,
        };
        // (#28777 review) a plain evaluation to first order that the limits answer whole, each
        // derivative asked for no shorter than the step-off's threshold, needs no step-off: its
        // extrapolation would only be replaced, and where the base stays short beside the pole
        // too (its tangent along the pole within `tol` over the step-off's reach) it finds no
        // step at all
        if let Some(pole) = &pole {
            if !do_eval_simple && hod <= 1 {
                let (regular, wants_across, wants_along) = if pole.u_degen {
                    (bv, hv >= 1, hu >= 1)
                } else {
                    (bu, hu >= 1, hv >= 1)
                };
                let across = if wants_across {
                    let t = regular + offset_distance * pole.regular_dn(regular)?;
                    (t.length() >= tol).then_some(t)
                } else {
                    None
                };
                if (!wants_across || across.is_some()) && (!wants_along || along.is_some()) {
                    put(out, 0, b + offset_distance * pole.n)?;
                    let (across_at, along_at) = if pole.u_degen {
                        (1, hv + 1)
                    } else {
                        (hv + 1, 1)
                    };
                    if let Some(t) = across {
                        put(out, across_at, t)?;
                    }
                    if let Some(t) = along.filter(|_| wants_along) {
                        put(out, along_at, t)?;
                    }
                    return Ok(());
                }
            }
        }
        // only use approx values at poles when not doing a Simple evaluation
        if !do_eval_simple && (bu_len < tol || bv_len < tol) {
            if depth >= MAX_STEPOFF_DEPTH {
                return Err(SolidError::invalid_input(
                    OP_EVAL,
                    "pole step-off recursion deeper than MAX_STEPOFF_DEPTH",
                ));
            }
            let param_step =
                find_nonsingular_stepoff(k, surface, cr_uv, &domain, bu_len, bv_len, tol)?;

            // evaluate at the two step-off points
            let mut mat1 = [Vec3::UNDEF; MAT_LEN];
            let mut mat2 = [Vec3::UNDEF; MAT_LEN];
            let step_uv = cr_uv + param_step;
            self.plain_or_simple(
                k,
                ext,
                depth + 1,
                hod,
                do_eval_simple,
                step_uv,
                [hu, hv],
                [u_side, v_side],
                [base_u_side, base_v_side],
                only_upper_half,
                &mut mat1,
            )?;
            let step_uv = cr_uv + 2.0 * param_step;
            self.plain_or_simple(
                k,
                ext,
                depth + 1,
                hod,
                do_eval_simple,
                step_uv,
                [hu, hv],
                [u_side, v_side],
                [base_u_side, base_v_side],
                only_upper_half,
                &mut mat2,
            )?;

            // linear extrapolation back to the pole
            let extrapolate = |idx: usize| -> Result<Vec3> {
                let v1 = get(&mat1, idx)?;
                let v2 = get(&mat2, idx)?;
                Ok(2.0 * v1 - v2)
            };
            // a first derivative: never return a zero one when not doing a Simple evaluation
            let extrapolate_tangent = |idx: usize| -> Result<Vec3> {
                let mut v1 = get(&mat1, idx)?;
                let mut v2 = get(&mat2, idx)?;
                let mut v0 = 2.0 * v1 - v2;
                if !do_eval_simple && v0.length() < tol {
                    v1 = v1.unitize()?;
                    v2 = v2.unitize()?;
                    v0 = 2.0 * v1 - v2;
                    v0 = v0.unitize_or_z();
                    v0 *= tol * 1.1;
                }
                Ok(v0)
            };

            put(out, 0, extrapolate(0)?)?;
            if hu >= 1 {
                let idx = hv + 1;
                put(out, idx, extrapolate_tangent(idx)?)?;
            }
            if hv >= 1 {
                put(out, 1, extrapolate_tangent(1)?)?;
            }
            if hu >= 2 {
                let idx = 2 * (hv + 1);
                put(out, idx, extrapolate(idx)?)?;
            }
            if cond_uv {
                let idx = hv + 2;
                put(out, idx, extrapolate(idx)?)?;
            }
            if hv >= 2 {
                put(out, 2, extrapolate(2)?)?;
            }
            if hu >= 3 {
                let idx = 3 * (hv + 1);
                put(out, idx, extrapolate(idx)?)?;
            }
            if cond_uuv {
                let idx = 2 * (hv + 1) + 1;
                put(out, idx, extrapolate(idx)?)?;
            }
            if cond_uvv {
                let idx = (hv + 1) + 2;
                put(out, idx, extrapolate(idx)?)?;
            }
            if hv >= 3 {
                put(out, 3, extrapolate(3)?)?;
            }
            // (not upstream, #28776) at a verified smooth pole the point and the derivative
            // across the boundary are the exact limits, not the step-off's extrapolations. The
            // derivative along the collapsed boundary is `d n'` (zero where the normal is constant
            // along it), and a plain evaluation never returns one shorter than the threshold: it is
            // `d n'` where that is long enough (#28777 review), else upstream's nonzero length
            // along the exact limit direction `s O_uv` ([`PoleLimit::collapsed_direction`]), not the step-off's
            // extrapolation, whose first-order terms cancel and leave a second-order direction
            // of either sign (#30453). Either derivative keeps the step-off's where the exact
            // one vanishes (an offset by the radius of curvature there, through its centre):
            // it is taken only where it meets the step-off's nonzero threshold.
            if let Some(pole) = &pole {
                put(out, 0, b + offset_distance * pole.n)?;
                let across = |regular: Vec3| -> Result<Option<Vec3>> {
                    let t = regular + offset_distance * pole.regular_dn(regular)?;
                    Ok((t.length() >= tol).then_some(t))
                };
                if pole.u_degen && hv >= 1 {
                    if let Some(t) = across(bv)? {
                        put(out, 1, t)?;
                    }
                }
                if !pole.u_degen && hu >= 1 {
                    if let Some(t) = across(bu)? {
                        put(out, hv + 1, t)?;
                    }
                }
                if let Some(t) = along {
                    put(out, if pole.u_degen { hv + 1 } else { 1 }, t)?;
                }
            }
            return Ok(());
        }

        // A simple evaluation on a collapsed boundary of the base (a pole) takes the limit
        // from inside the domain (#13610). The collapsed side is read from the base's
        // derivatives and must be in the base's own record, as for main's limit above:
        // the offset's record is not refreshed by `reverse` or `swap_uv`. Orders past
        // MAX_DERIVATIVE, or a point where both or neither side qualifies, keep the path
        // below.
        if do_eval_simple
            && !use_ext
            && collapsed_pole_limit(
                k,
                surface,
                &domain,
                uv,
                hod,
                [hu, hv],
                [base_u_side, base_v_side],
                only_upper_half,
                &d,
                tol,
                offset_distance,
                out,
            )?
        {
            return Ok(());
        }

        // the base normal's numerator N = Bu x Bv
        let mut n = bu.cross(bv);
        let mut l = n.length();
        // (not upstream, #28776) a short numerator is only degenerate where it vanishes: one
        // the base's net proves nonzero ([`proved_base_normal`]) is the regular normal's,
        // where the base's repaired tangents would take a pole's limit (a short boundary
        // that does not collapse, its normal flipped)
        let (proved, proved_partials) = match (l < tol)
            .then(|| {
                proved_base_normal(
                    k,
                    surface,
                    uv,
                    [base_u_side, base_v_side],
                    b,
                    offset_distance,
                    tol,
                    hb,
                )
            })
            .transpose()?
            .flatten()
        {
            Some((c, partials)) => (Some(c), Some(partials)),
            None => (None, None),
        };
        // (#28776) where the net proved the normal, the normal's derivatives are made from the
        // partials it proved it with: the evaluated ones carry the coordinates' rounding, as
        // large as the short numerator's derivatives beside a steep pole (#13610)
        let d = |i: usize, j: usize| -> Result<Vec3> {
            match &proved_partials {
                Some(partials) if i + j >= 1 && i + j <= hb => at(partials, i, j),
                _ => d(i, j),
            }
        };
        if let Some(c) = proved {
            n = c;
            l = c.length();
            bu = d(1, 0)?;
            bv = d(0, 1)?;
        } else if l < tol {
            if let Some((_pnt, du, dv)) =
                ignored(surface.evaluate_1st_derivatives(k, uv, true, true))?
            {
                n = du.cross(dv);
                l = n.length();
                if !do_eval_simple {
                    bu = du;
                    bv = dv;
                }
            }
        }

        // any Normal or a 1st deriv vec is zero: replace the zero one
        if !do_eval_simple {
            let bu_length = bu.length();
            let bv_length = bv.length();
            // (#28776) a proved normal stays; only a short tangent is replaced
            let lt = if proved.is_some() {
                bu_length.min(bv_length)
            } else {
                min3(l, bu_length, bv_length)
            };
            if lt < tol {
                let norm = surface.evaluate_normal(k, uv, u_side, v_side)?;
                n = norm;
                l = n.length(); // L will be 1.0, EvaluateNormal returns a normalized vector
                if bu_length < bv_length {
                    let mut du = bv.cross(n).unitize_or_z();
                    du *= tol * 1.1; // Make it big enough: no other info on magnitude.
                    bu = du;
                } else {
                    let mut dv = n.cross(bu).unitize_or_z();
                    dv *= tol * 1.1;
                    bv = dv;
                }
            }
        }

        // Leave this tol at SM_EFF_ZERO: that's where output becomes invalid.
        if l < EFF_ZERO && proved.is_none() {
            return Err(SolidError::surface(OP_EVAL, SurfaceFailure::NoNormal));
        }

        // never-assigned upstream locals are default SmVector3d values (UNDEF)
        let undef = Vec3::UNDEF;
        let (mut cu, mut cv, mut cuu, mut cuv, mut cvv) = (undef, undef, undef, undef, undef);
        let (mut mu, mut mv, mut muu, mut muv, mut mvv) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let (mut nu, mut nv, mut nuu, mut nuv, mut nvv) = (undef, undef, undef, undef, undef);

        let c = n;
        let m_len = c.length();
        let n = c / m_len;
        put(out, 0, b + offset_distance * n)?;

        if hu >= 1 {
            cu = d(2, 0)?.cross(bv) + bu.cross(d(1, 1)?);
            mu = n.dot(cu);
            nu = (cu - mu * n) / m_len;
            put(out, hv + 1, bu + offset_distance * nu)?;
        }
        if hv >= 1 {
            cv = d(1, 1)?.cross(bv) + bu.cross(d(0, 2)?);
            mv = n.dot(cv);
            nv = (cv - mv * n) / m_len;
            put(out, 1, bv + offset_distance * nv)?;
        }
        // Near a verified collapsed boundary pole (within `EFF_ZERO_SQRT` of a singular
        // boundary), `m_len = |Bu x Bv|` vanishes linearly while `|Cu|` or `|Cv|` stays O(1),
        // so dividing by `m_len^2` in 2nd/3rd derivatives of the unit normal suffers
        // catastrophic O(eps / d^2) cancellation (corrupting e.g. `O_uv` in `is_singularity`).
        // Keep the accurate point and 1st derivatives above, linearly extrapolate the higher
        // derivatives from a nonsingular step-off, and still fall through to the common
        // non-zero tangent repair below.
        let mut higher_done = false;
        if !do_eval_simple && depth == 0 && (hu >= 2 || hv >= 2 || cond_uv) {
            let eval_domain = if use_ext {
                surface.natural_uv_domain_with_nurb(k)?
            } else {
                domain
            };
            let near_side = if bu_len < bv_len && eval_domain.y_length() > 0.0 {
                let v_near = EFF_ZERO_SQRT * eval_domain.y_length();
                if (uv.y - eval_domain.v_min()).abs() <= v_near {
                    Some(SS_VMIN)
                } else if (eval_domain.v_max() - uv.y).abs() <= v_near {
                    Some(SS_VMAX)
                } else {
                    None
                }
            } else if bv_len < bu_len && eval_domain.x_length() > 0.0 {
                let u_near = EFF_ZERO_SQRT * eval_domain.x_length();
                if (uv.x - eval_domain.u_min()).abs() <= u_near {
                    Some(SS_UMIN)
                } else if (eval_domain.u_max() - uv.x).abs() <= u_near {
                    Some(SS_UMAX)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(side_bit) = near_side {
                let cu_len = if hu >= 1 {
                    cu.length()
                } else {
                    (d(2, 0)?.cross(bv) + bu.cross(d(1, 1)?)).length()
                };
                let cv_len = if hv >= 1 {
                    cv.length()
                } else {
                    (d(1, 1)?.cross(bv) + bu.cross(d(0, 2)?)).length()
                };
                let c_scale =
                    (cu_len * eval_domain.x_length()).max(cv_len * eval_domain.y_length());
                if m_len < EFF_ZERO_SQRT * c_scale
                    && ignored(base_singularities(k, surface))?
                        .is_some_and(|sing| (sing & side_bit) != 0)
                {
                    if let Some(param_step) = ignored(find_nonsingular_stepoff(
                        k, surface, cr_uv, &domain, bu_len, bv_len, tol,
                    ))? {
                        let mut mat1 = [Vec3::UNDEF; MAT_LEN];
                        let mut mat2 = [Vec3::UNDEF; MAT_LEN];
                        self.plain_or_simple(
                            k,
                            ext,
                            depth + 1,
                            hod,
                            do_eval_simple,
                            cr_uv + param_step,
                            [hu, hv],
                            [u_side, v_side],
                            [base_u_side, base_v_side],
                            only_upper_half,
                            &mut mat1,
                        )?;
                        self.plain_or_simple(
                            k,
                            ext,
                            depth + 1,
                            hod,
                            do_eval_simple,
                            cr_uv + 2.0 * param_step,
                            [hu, hv],
                            [u_side, v_side],
                            [base_u_side, base_v_side],
                            only_upper_half,
                            &mut mat2,
                        )?;
                        let extrapolate = |idx: usize| -> Result<Vec3> {
                            let v1 = get(&mat1, idx)?;
                            let v2 = get(&mat2, idx)?;
                            Ok(2.0 * v1 - v2)
                        };
                        if hu >= 2 {
                            let idx = 2 * (hv + 1);
                            put(out, idx, extrapolate(idx)?)?;
                        }
                        if cond_uv {
                            let idx = hv + 2;
                            put(out, idx, extrapolate(idx)?)?;
                        }
                        if hv >= 2 {
                            put(out, 2, extrapolate(2)?)?;
                        }
                        if hu >= 3 {
                            let idx = 3 * (hv + 1);
                            put(out, idx, extrapolate(idx)?)?;
                        }
                        if cond_uuv {
                            let idx = 2 * (hv + 1) + 1;
                            put(out, idx, extrapolate(idx)?)?;
                        }
                        if cond_uvv {
                            let idx = (hv + 1) + 2;
                            put(out, idx, extrapolate(idx)?)?;
                        }
                        if hv >= 3 {
                            put(out, 3, extrapolate(3)?)?;
                        }
                        higher_done = true;
                    }
                }
            }
        }
        if !higher_done {
            if hu >= 2 {
                cuu = d(3, 0)?.cross(bv) + (2.0 * d(2, 0)?).cross(d(1, 1)?) + bu.cross(d(2, 1)?);
                muu = (cu.dot(cu) + c.dot(cuu) - mu * mu) / m_len;
                nuu = (cuu - 2.0 * mu * nu - muu * n) / m_len;
                put(out, 2 * (hv + 1), d(2, 0)? + offset_distance * nuu)?;
            }
            if cond_uv {
                // (Buv x Buv vanishes)
                cuv = d(2, 1)?.cross(bv) + d(2, 0)?.cross(d(0, 2)?) + bu.cross(d(1, 2)?);
                muv = (cu.dot(cv) + c.dot(cuv) - mu * mv) / m_len;
                nuv = (cuv - mu * nv - mv * nu - muv * n) / m_len;
                put(out, hv + 2, d(1, 1)? + offset_distance * nuv)?;
            }
            if hv >= 2 {
                cvv = d(1, 2)?.cross(bv) + (2.0 * d(1, 1)?).cross(d(0, 2)?) + bu.cross(d(0, 3)?);
                mvv = (cv.dot(cv) + c.dot(cvv) - mv * mv) / m_len;
                nvv = (cvv - 2.0 * mv * nv - mvv * n) / m_len;
                put(out, 2, d(0, 2)? + offset_distance * nvv)?;
            }
            if hu >= 3 {
                let cuuu = d(4, 0)?.cross(bv)
                    + (3.0 * d(3, 0)?).cross(d(1, 1)?)
                    + (3.0 * d(2, 0)?).cross(d(2, 1)?)
                    + bu.cross(d(3, 1)?);
                let muuu = (3.0 * cu.dot(cuu) + c.dot(cuuu) - 3.0 * mu * muu) / m_len;
                let nuuu = (cuuu - 3.0 * mu * nuu - 3.0 * muu * nu - muuu * n) / m_len;
                put(out, 3 * (hv + 1), d(3, 0)? + offset_distance * nuuu)?;
            }
            if cond_uuv {
                let cuuv = d(3, 1)?.cross(bv)
                    + d(3, 0)?.cross(d(0, 2)?)
                    + d(2, 1)?.cross(d(1, 1)?)
                    + (2.0 * d(2, 0)?).cross(d(1, 2)?)
                    + bu.cross(d(2, 2)?);
                let muuv =
                    (cuu.dot(cv) + 2.0 * cu.dot(cuv) + c.dot(cuuv) - muu * mv - 2.0 * mu * muv)
                        / m_len;
                let nuuv =
                    (cuuv - mv * nuu - 2.0 * muv * nu - 2.0 * mu * nuv - muu * nv - muuv * n)
                        / m_len;
                put(out, 2 * (hv + 1) + 1, d(2, 1)? + offset_distance * nuuv)?;
            }
            if cond_uvv {
                let cuvv = d(2, 2)?.cross(bv)
                    + (2.0 * d(2, 1)?).cross(d(0, 2)?)
                    + (-1.0 * d(1, 2)?).cross(d(1, 1)?)
                    + d(2, 0)?.cross(d(0, 3)?)
                    + bu.cross(d(1, 3)?);
                let muvv =
                    (cvv.dot(cu) + 2.0 * cv.dot(cuv) + c.dot(cuvv) - mvv * mu - 2.0 * mv * muv)
                        / m_len;
                let nuvv =
                    (cuvv - mu * nvv - 2.0 * muv * nv - 2.0 * mv * nuv - mvv * nu - muvv * n)
                        / m_len;
                put(out, (hv + 1) + 2, d(1, 2)? + offset_distance * nuvv)?;
            }
            if hv >= 3 {
                let cvvv = d(1, 3)?.cross(bv)
                    + (3.0 * d(1, 2)?).cross(d(0, 2)?)
                    + (3.0 * d(1, 1)?).cross(d(0, 3)?)
                    + bu.cross(d(0, 4)?);
                let mvvv = (3.0 * cv.dot(cvv) + c.dot(cvvv) - 3.0 * mv * mvv) / m_len;
                let nvvv = (cvvv - 3.0 * mv * nvv - 3.0 * mvv * nv - mvvv * n) / m_len;
                put(out, 3, d(0, 3)? + offset_distance * nvvv)?;
            }
        }

        if !do_eval_simple {
            let surface = if use_ext {
                ext.current().ok_or_else(|| {
                    Failure::new(
                        OP_EVAL,
                        SurfaceFailure::Defect {
                            why: "the extended surface in use is missing, though select_surface says it is in use only when there is one or it has just made one",
                        },
                    )
                    .with_status(SM_ERR_NULL_POINTER)
                    .into_error()
                })?
            } else {
                base
            };
            // replace zero first derivatives by short base tangents
            let tolerance = EFF_ZERO * (1.0 + get(out, 0)?.max_dimension());
            if hu > 0 && get(out, hv + 1)?.length_squared() < tolerance * tolerance {
                if let Some((_pnt, du, _dv)) =
                    ignored(surface.evaluate_1st_derivatives(k, uv, true, true))?
                {
                    if du.length_squared() > tolerance * tolerance {
                        let du = du.unitize_or_z();
                        put(out, hv + 1, du * tolerance * 1.1)?;
                    }
                }
            }
            if hv > 0 && get(out, 1)?.length_squared() < tolerance * tolerance {
                if let Some((_pnt, _du, dv)) =
                    ignored(surface.evaluate_1st_derivatives(k, uv, true, true))?
                {
                    if dv.length_squared() > tolerance * tolerance {
                        let dv = dv.unitize_or_z();
                        put(out, 1, dv * tolerance * 1.1)?;
                    }
                }
            }
        }
        let _ = (cuv, mvv, nvv, muv, nuv);
        Ok(())
    }

    // ---- inversion and edits ---------------------------------------------------------------

    /// The parameter of `point_on_surf` in `anal_domain` and its location
    /// (`STEPInversion`): the base surface's inversion with the tolerance widened by the
    /// offset distance, retried on the extended surface (unwidened tolerance) when it
    /// fails or finds the point exterior; a result whose offset point (`EvaluatePoint`,
    /// which may extend the base for this call only, see
    /// [`OffsetSurface::step_inversion_extending`]) is farther than `tol_3d` from
    /// `point_on_surf` fails.
    ///
    /// # Errors
    ///
    /// `SM_ERR` for a result off the offset; those of the inversions and of
    /// [`OffsetSurface::evaluate_point`].
    pub fn step_inversion(
        &self,
        k: &Kernel,
        anal_domain: &Extent2d,
        point_on_surf: Point3,
        tol_3d: f64,
        uv_guess: Option<Point2>,
    ) -> Result<(Point2, LocationType)> {
        let offset_tol = tol_3d + self.offset_distance.get().abs();
        let base = self
            .surface
            .step_inversion(k, anal_domain, point_on_surf, offset_tol, uv_guess);
        self.with_extension(|ext| {
            self.step_inversion_with(ext, base, k, anal_domain, point_on_surf, tol_3d, uv_guess)
        })
    }

    /// [`OffsetSurface::step_inversion`], storing an extension its `EvaluatePoint` makes,
    /// and, for an offset base, the one the base's inversion makes (upstream's `const`
    /// evaluators store it in the base offset).
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::step_inversion`].
    pub fn step_inversion_extending(
        &mut self,
        k: &Kernel,
        anal_domain: &Extent2d,
        point_on_surf: Point3,
        tol_3d: f64,
        uv_guess: Option<Point2>,
    ) -> Result<(Point2, LocationType)> {
        let offset_tol = tol_3d + self.offset_distance.get().abs();
        let base = match self.surface.kind_mut() {
            SurfaceKind::OffsetSurface(inner) => {
                inner.step_inversion_extending(k, anal_domain, point_on_surf, offset_tol, uv_guess)
            }
            _ => self
                .surface
                .step_inversion(k, anal_domain, point_on_surf, offset_tol, uv_guess),
        };
        let r = self.with_extension(|ext| {
            self.step_inversion_with(ext, base, k, anal_domain, point_on_surf, tol_3d, uv_guess)
        });
        self.fold_pending_extension();
        r
    }

    /// The body of [`OffsetSurface::step_inversion`] after the base surface's
    /// inversion (`base`), with the extension of the call.
    fn step_inversion_with(
        &self,
        ext: &mut Extension<'_>,
        base: Result<(Point2, LocationType)>,
        k: &Kernel,
        anal_domain: &Extent2d,
        point_on_surf: Point3,
        tol_3d: f64,
        uv_guess: Option<Point2>,
    ) -> Result<(Point2, LocationType)> {
        let mut result = base;
        let retry = match &result {
            Ok((_, location)) => *location == LocationType::Exterior,
            Err(e) if e.is_unported_or_cancelled() => return result,
            Err(_) => true,
        };
        if retry {
            if let Some(e) = ext.current() {
                result = e.step_inversion(k, anal_domain, point_on_surf, tol_3d, uv_guess);
            }
        }
        let (uv, location) = result?;
        let pt = self.point_with(k, ext, uv)?;
        if pt.distance(point_on_surf) > tol_3d {
            return Err(SolidError::surface(
                OP_INV,
                SurfaceFailure::InvertedPointOffOffset,
            ));
        }
        Ok((uv, location))
    }

    /// Reverses the base surface (and the extended surface) in `param`'s direction
    /// (`Reverse`).
    ///
    /// # Errors
    ///
    /// Those of [`Surface::reverse`].
    pub fn reverse(&mut self, k: &Kernel, param: SurfParamType) -> Result<()> {
        self.fold_pending_extension();
        self.surface.reverse(k, param)?;
        if let Some(e) = self.extended_surface.as_deref_mut() {
            e.reverse(k, param)?;
        }
        Ok(())
    }

    /// Swaps `u` and `v` of the extended and the owned base surface, negating the
    /// distance once (`SwapUV`). With an extension present, the base's swap keeps the
    /// extension's one negation, where upstream negates again and leaves the offset on
    /// the wrong side of its base (WR-164).
    ///
    /// # Errors
    ///
    /// `SM_ERR` when the base surface is not owned (after the extended surface was
    /// swapped); those of [`Surface::swap_uv`].
    pub fn swap_uv(&mut self, k: &Kernel) -> Result<()> {
        self.swap_uv_notifying(k, &mut |_, _, _| Ok(()))
    }

    /// [`OffsetSurface::swap_uv`] with the extended and base surfaces' edit
    /// notifications sent through `notify` ([`Surface::swap_uv_notifying`]); the offset
    /// surface notifies nothing itself, as upstream.
    ///
    /// # Errors
    ///
    /// Those of [`OffsetSurface::swap_uv`] and of `notify`.
    pub(crate) fn swap_uv_notifying(
        &mut self,
        k: &Kernel,
        notify: &mut crate::surface::surface::p2::SurfaceEditNotify<'_>,
    ) -> Result<()> {
        self.fold_pending_extension();
        let mut swapped_extension = false;
        if let Some(e) = self.extended_surface.as_deref_mut() {
            e.swap_uv_notifying(k, notify)?;
            self.offset_distance.set(-self.offset_distance.get());
            swapped_extension = true;
        }
        if self.owns_surface {
            self.surface.swap_uv_notifying(k, notify)?;
            // WR-164: the extension's swap already negated the distance (the normal
            // flipped); negating again for the base leaves it on the wrong side.
            if !swapped_extension {
                self.offset_distance.set(-self.offset_distance.get());
            }
        } else {
            // Can not swap UV if I do not own the surface
            return Err(SolidError::surface(
                OP_EDIT,
                SurfaceFailure::BaseSurfaceNotOwned,
            ));
        }
        Ok(())
    }

    /// Scales (optionally, uniform only: the distance scales too) then rotates and
    /// moves the extended and the owned base surface (`Transform`); the identity changes
    /// nothing.
    ///
    /// # Errors
    ///
    /// `SM_ERR` for a non-uniform scale, or when the base surface is not owned (after
    /// the distance and the extended surface were changed); those of
    /// [`Surface::transform`].
    pub fn transform(
        &mut self,
        k: &Kernel,
        rotate_n_move: &Axis2Placement,
        scale: Option<Vec3>,
    ) -> Result<()> {
        self.transform_at_depth(k, rotate_n_move, scale, 0)
    }

    pub(crate) fn transform_at_depth(
        &mut self,
        k: &Kernel,
        rotate_n_move: &Axis2Placement,
        scale: Option<Vec3>,
        depth: usize,
    ) -> Result<()> {
        self.fold_pending_extension();
        let identity_scale = Vec3::new(1.0, 1.0, 1.0);
        if rotate_n_move.is_identity(EFF_ZERO) && scale.is_none_or(|s| s.approx_eq(identity_scale))
        {
            return Ok(());
        }
        if let Some(s) = scale {
            if are_same(s.x, s.y) && are_same(s.x, s.z) {
                // (upstream: x * distance; the product is the same either way round)
                self.offset_distance.set(self.offset_distance.get() * s.x);
            } else {
                // OffsetSurface NonUniform scaling not supported
                return Err(SolidError::surface(
                    OP_EDIT,
                    SurfaceFailure::ScaleNotUniform,
                ));
            }
        }
        if let Some(e) = self.extended_surface.as_deref_mut() {
            e.transform_at_depth(k, rotate_n_move, scale, depth + 1)?;
        }
        if self.owns_surface {
            self.surface
                .transform_at_depth(k, rotate_n_move, scale, depth + 1)?;
        } else {
            // Can not transform if I do not own the surface
            return Err(SolidError::surface(
                OP_EDIT,
                SurfaceFailure::BaseSurfaceNotOwned,
            ));
        }
        Ok(())
    }

    /// Trims to `trim_domain` (`TrimWithDomain`): corners outside the base domain are
    /// evaluated first (which may extend and store the extended surface); the extended
    /// surface is trimmed, and the owned base surface when the domain does not grow.
    /// `trim_domain` may be snapped by the trims.
    ///
    /// # Errors
    ///
    /// `SM_ERR` when the base surface is not owned (after the other edits); those of
    /// the evaluations and of [`Surface::trim_with_domain`].
    pub fn trim_with_domain(&mut self, k: &Kernel, trim_domain: &mut Extent2d) -> Result<()> {
        self.fold_pending_extension();
        let base_domain = self.surface.natural_uv_domain_with_nurb(k)?;
        let mut gets_bigger = false;
        if !base_domain.contains_point(trim_domain.min(), 0.0) {
            self.evaluate_point_extending(k, trim_domain.min())?;
            gets_bigger = true;
        }
        if !base_domain.contains_point(trim_domain.max(), 0.0) {
            self.evaluate_point_extending(k, trim_domain.max())?;
            gets_bigger = true;
        }
        if let Some(e) = self.extended_surface.as_deref_mut() {
            e.trim_with_domain(k, trim_domain)?;
        }
        if self.owns_surface && !gets_bigger {
            self.surface.trim_with_domain(k, trim_domain)?;
        }
        if !self.owns_surface {
            return Err(SolidError::surface(
                OP_EDIT,
                SurfaceFailure::BaseSurfaceNotOwned,
            ));
        }
        Ok(())
    }

    // ---- database ---------------------------------------------------------------------------

    /// Reads an offset surface written by `WriteToDB` (`ReadFromDB`): the distance, the
    /// extension and periodicity flags, whether an extended surface follows, then the
    /// base (and extended) surface records. The new offset owns its base; its
    /// singularities are the base's `GetSingularities` (not stored in the file).
    ///
    /// # Errors
    ///
    /// Those of the reader and of [`Surface::read_from_db`]; `InvalidInput` for an
    /// unreadable type header (undefined upstream) or nesting too deep; those of
    /// [`Surface::get_singularities`].
    pub fn read_from_db(k: &Kernel, db: &mut DatabaseReader, version: u64) -> Result<Self> {
        db.enter_nested(OP_READ)?;
        let result = read_body(k, db, version);
        db.leave_nested();
        result
    }

    /// `WriteToDB`: writes the offset distance, the extension and periodicity flags
    /// and whether there is an extended surface, then the base surface and the
    /// extended surface (if any), each with its type header. `depth` is this
    /// surface's nesting depth (see [`write_surface_at`]).
    ///
    /// # Errors
    ///
    /// Those of [`write_surface_at`] for the base and extended surfaces.
    pub fn write_to_db(&self, db: &mut DatabaseWriter, version: u64, depth: usize) -> Result<()> {
        let ascii = db.file_type() == FileType::Ascii;
        let distance = self.offset_distance.get();
        let allow = i32::from(self.allow_extension);
        self.with_current_extension(|extended| {
            let has_extended = i32::from(extended.is_some());
            if ascii {
                db.out_f64(distance);
                db.out_str(" SmOffsetSurface Offset Distance \n");
                db.out_i64(allow.into());
                db.out_str(" SmOffsetSurface Allow Extension \n");
                db.out_i64(self.is_periodic_on_u.into());
                db.out_str(" SmOffsetSurface PeriodicOnU \n");
                db.out_i64(self.is_periodic_on_v.into());
                db.out_str(" SmOffsetSurface PeriodicOnV \n");
                db.out_i64(has_extended.into());
                db.out_str(" SmOffsetSurface HasExtendedSurface \n");
            } else {
                db.write_double(distance);
                db.write_boolean(allow);
                db.write_boolean(self.is_periodic_on_u);
                db.write_boolean(self.is_periodic_on_v);
                db.write_boolean(has_extended);
            }

            if ascii {
                db.out_str(" OffsetSurface->BaseSurface \n");
            }
            db.write_type(self.surface.type_code(), None);
            write_surface_at(&self.surface, db, version, depth + 1)?;
            if let Some(e) = extended {
                if ascii {
                    db.out_str(" OffsetSurface->ExtendedSurface \n");
                }
                db.write_type(e.type_code(), None);
                write_surface_at(e, db, version, depth + 1)?;
            } else if ascii {
                db.out_str("Has No OffsetSurface->ExtendedSurface \n");
            }
            Ok(())
        })
    }
}

/// Maximum wrapper depth accepted by offset construction and restoration.
///
/// Bounds recursive domain queries, edits, cloning and destruction on wasm32. The
/// crate-wide [`MAX_GEOMETRY_NESTING`], counted across curves, surfaces and volumes;
/// equal to the database reader's bound
/// ([`MAX_READ_NESTING`](crate::topology::database_io::MAX_READ_NESTING)).
pub const MAX_SURFACE_NESTING: usize = MAX_GEOMETRY_NESTING;

/// Check `surface` (at `depth`) and everything it owns, without recursion.
fn check_surface_nesting(surface: &Surface, depth: usize, op: &'static str) -> Result<()> {
    check_geometry_nesting(NestedGeometry::Surface(surface), depth, op)
}

/// `GetNaturalUVDomain` of an offset over `base` with `extended`.
fn domain_with(base: &Surface, extended: Option<&Surface>) -> Extent2d {
    // (kernel-free: OffsetSurface::natural_uv_domain_with_nurb is the lazy-safe form)
    extended.map_or_else(
        || base.natural_uv_domain_if_built(),
        Surface::natural_uv_domain_if_built,
    )
}

/// An ASCII `SmBoolean`: `0` when the extraction fails.
fn ascii_bool(db: &mut DatabaseReader) -> i32 {
    let v = db
        .in_stream_mut()
        .and_then(InputStream::extract_int)
        .unwrap_or(0);
    db.go_to_next_line();
    v
}

/// A surface type header (`ReadType`).
fn read_surface_type(db: &mut DatabaseReader) -> Result<i64> {
    db.read_type(false)?
        .type_code
        .ok_or_else(|| SolidError::invalid_input(OP_READ, "surface type not read"))
}

/// The body of [`OffsetSurface::read_from_db`].
fn read_body(k: &Kernel, db: &mut DatabaseReader, version: u64) -> Result<OffsetSurface> {
    let ascii = db.file_type() == FileType::Ascii;

    // read the members
    let (offset_distance, allow_extension, is_periodic_on_u, is_periodic_on_v, has_extended) =
        if ascii {
            let d = db
                .in_stream_mut()
                .and_then(InputStream::extract_double)
                .unwrap_or(0.0);
            db.go_to_next_line();
            let allow = ascii_bool(db);
            let pu = ascii_bool(db);
            let pv = ascii_bool(db);
            let has_ext = ascii_bool(db);
            (d, allow, pu, pv, has_ext)
        } else {
            let d = db.read_double()?;
            let allow = db.read_boolean()?;
            let pu = db.read_boolean()?;
            let pv = db.read_boolean()?;
            let has_ext = db.read_boolean()?;
            (d, allow, pu, pv, has_ext)
        };

    // base surface
    if ascii {
        db.go_to_next_line();
    }
    let base_type = read_surface_type(db)?;
    let base_surface = Surface::read_from_db(k, base_type, db, version)?;

    // extended surface
    if ascii {
        db.go_to_next_line();
    }
    let extended_surface = if has_extended != 0 {
        let extended_type = read_surface_type(db)?;
        Some(Box::new(Surface::read_from_db(
            k,
            extended_type,
            db,
            version,
        )?))
    } else {
        None
    };

    check_surface_nesting(&base_surface, 1, OP_READ)?;
    if let Some(extended) = extended_surface.as_deref() {
        check_surface_nesting(extended, 1, OP_READ)?;
    }
    // pOffsetSurface->m_pSurface->SetOwner(pOffsetSurface) (before the singularities)
    let mut base_surface = base_surface;
    base_surface.set_surface_owner(BASE_OWNER, None);
    // regen here - this data is not persistent
    let singularities = base_singularities(k, &base_surface)?;

    Ok(OffsetSurface {
        offset_distance: F64Cell::new(offset_distance),
        allow_extension: allow_extension != 0,
        owns_surface: true,
        surface: Box::new(base_surface),
        extended_surface,
        pending_extension: PendingExtension::default(),
        is_periodic_on_u,
        is_periodic_on_v,
        singularities,
    })
}

// ---- sm_ExtendSurface ------------------------------------------------------------------------

/// The NURB of a B-spline kind surface (`GetOrCreateGwNurbPointer`, which calls the
/// virtual `MakeNurb` when it is missing): the B-spline's (a plain B-spline cannot make
/// one), the plane's (made on a copy when missing), the surface of revolution's (also
/// of a cone, cylinder, sphere or torus) and the surface of extrusion's. A lazy
/// analytic's missing NURB is made with the kernel's tolerances and kept on the surface
/// ([`Surface::kind_with_nurb`], as its evaluations make it); a make that leaves none
/// (a failing `MakeNurb`, whose status upstream ignores) is `SM_ERR_NULL_POINTER`.
fn nurb_of(k: &Kernel, surface: &Surface) -> Result<crate::nurbs::srf_basic::Surface> {
    let missing = || SolidError::surface(OP_EXTEND, SurfaceFailure::NoNurb);
    match surface.kind_with_nurb(k)? {
        SurfaceKind::BSpline(b) => b.gw_nurb().cloned().ok_or_else(missing),
        SurfaceKind::Plane(p) => p.base_with_nurb()?.gw_nurb().cloned().ok_or_else(missing),
        SurfaceKind::SurfOfRevolution(s) => s.base().gw_nurb().cloned().ok_or_else(missing),
        SurfaceKind::SurfOfExtrusion(s) => s.base().gw_nurb().cloned().ok_or_else(missing),
        SurfaceKind::Cone(s) => s.rev().base().gw_nurb().cloned().ok_or_else(missing),
        SurfaceKind::Sphere(s) => s.base().base().gw_nurb().cloned().ok_or_else(missing),
        SurfaceKind::Torus(s) => s.base().base().gw_nurb().cloned().ok_or_else(missing),
        // (the fork's SmProceduralBlend: its net's NURB)
        SurfaceKind::ProceduralBlend(pb) => pb.net().gw_nurb().cloned().ok_or_else(missing),
        // (the fork's SmBallPatch is an SmBSplineSurface too: its net)
        SurfaceKind::BallPatch(pb) => pb.net().gw_nurb().cloned().ok_or_else(missing),
        _ => Err(missing()),
    }
}

/// One NLib G1R extension of `surface` reaching `uv` (the fork's `sm_ExtendToward`).
///
/// A first evaluation that fails once it has stored the copy to extend is evaluated
/// again on that copy, as upstream's `sm_ExtendSurface` does with its second
/// `N_SrfEvalPtDerivsUnbounded` call: the closedness test of a base with a degenerate
/// side (a cone's apex row) fails its derivative angle there after storing the closed
/// directions, and the second call extends the stored copy (#18921).
fn extend_toward(k: &Kernel, surface: &Surface, uv: Point2) -> Result<Surface> {
    let sur = nurb_of(k, surface)?;
    let mut esur: Option<UnboundedExtension> = None;
    let mut made = eval_pt_derivs_unbounded(&sur, uv.x, uv.y, 0, ExtendContinuity::G1R, &mut esur);
    if let Err(e) = &made {
        if !e.is_unported_or_cancelled() && esur.is_some() {
            made = eval_pt_derivs_unbounded(&sur, uv.x, uv.y, 0, ExtendContinuity::G1R, &mut esur);
        }
    }
    match made {
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(e) => {
            return Err(
                Failure::new(OP_EXTEND, SurfaceFailure::ExtensionTowardFailed)
                    .caused_by(e)
                    .into_error(),
            )
        }
        Ok(_) => {}
    }
    let ext = esur.ok_or_else(|| {
        SolidError::invalid_input(
            OP_EXTEND,
            "no extension made (upstream reads an empty NURB)",
        )
    })?;
    Ok(Surface::from(BSplineSurface::from_gw_nurb(&ext.surface)))
}

/// `smos_Min(a, b)`: `a < b ? a : b`.
fn smos_min(a: f64, b: f64) -> f64 {
    if a < b {
        a
    } else {
        b
    }
}

/// `smos_Max(a, b)`: `a > b ? a : b`.
fn smos_max(a: f64, b: f64) -> f64 {
    if a > b {
        a
    } else {
        b
    }
}

/// `a > b` (false for a `NaN` operand), as the fork's `!(a > b)` tests read it.
fn gt(a: f64, b: f64) -> bool {
    a.partial_cmp(&b) == Some(core::cmp::Ordering::Greater)
}

/// `a <= b` (false for a `NaN` operand).
fn le(a: f64, b: f64) -> bool {
    matches!(
        a.partial_cmp(&b),
        Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal)
    )
}

/// A control point and its weight (the fork's `sm_CPt`).
#[derive(Debug, Clone, Copy)]
pub(super) struct WeightedPoint {
    pub(super) p: Point3,
    pub(super) w: f64,
}

/// `x` turned by `t` (radians) about the line through `o` along unit `a` (the fork's
/// `sm_TurnAbout`).
fn turn_about(x: Point3, o: Point3, a: Vec3, t: f64) -> Point3 {
    let v = x - o;
    o + v * det::cos(t) + a.cross(v) * det::sin(t) + a * (a.dot(v) * (1.0 - det::cos(t)))
}

/// The control points of `n` spans of `angle` (a quarter turn at most) carrying on, about
/// the line through `o` along unit `a`, the circle that ends at `e`: middle, end, middle,
/// end, ... (the fork's `sm_ArcSpans`; the rational quadratic arc, its middle point where
/// the end tangents meet at weight `cos(angle / 2)` times the end's).
pub(super) fn arc_spans(
    e: WeightedPoint,
    o: Point3,
    a: Vec3,
    n: usize,
    angle: f64,
) -> Vec<WeightedPoint> {
    let c = det::cos(0.5 * angle);
    let foot = o + a * a.dot(e.p - o);
    let mut out = Vec::new();
    for k in 1..=n {
        let mid = turn_about(e.p, o, a, (k as f64 - 0.5) * angle);
        out.push(WeightedPoint {
            p: foot + (mid - foot) * (1.0 / c),
            w: e.w * c,
        });
        out.push(WeightedPoint {
            p: turn_about(e.p, o, a, k as f64 * angle),
            w: e.w,
        });
    }
    out
}

/// The radial part of `x` about the line through `o` along unit `z` (the fork's
/// `sm_Radial`).
fn radial(x: Point3, o: Point3, z: Vec3) -> Vec3 {
    let v = x - o;
    v - z * z.dot(v)
}

/// How a cylinder's, cone's, sphere's or torus's NURB is carried on round its axis (the
/// fork's `sm_RotTurn`, tangency-labs/smlib@b298cc2).
#[derive(Debug, Clone, Copy, Default)]
struct RotTurn {
    /// The NURB direction round the axis: 0 = u, 1 = v.
    rot: usize,
    /// Each extension span's angle, radians: a quarter turn at most.
    angle: f64,
    /// Each extension span's parameter length (the base domain's per radian).
    span: f64,
    /// The spans on either side that close the turn.
    close: usize,
    /// The closed turn's parameters: `close` spans past either end of the base.
    lo: f64,
    /// See [`RotTurn::lo`].
    hi: f64,
    /// The base domain's parameters round the axis, from which the extension's spans count.
    min: f64,
    /// See [`RotTurn::min`].
    max: f64,
}

impl RotTurn {
    /// Whether the extension that reaches `lo` and `hi` round the axis, in whole spans
    /// ([`as_itself_spans`]) from the base's ends, reaches round the turn: as many spans as
    /// close it on both sides together, an extension as wide as the turn or wider. Counted
    /// on the spans themselves, not on `lo` and `hi`: a partial turn's spans past one end
    /// overshoot it, and spans that together go round the turn would otherwise build an
    /// extension that covers part of it twice (an 80 deg arc asked for 180 deg: 430 deg).
    fn closed_by(&self, lo: f64, hi: f64) -> bool {
        let below = spans_past(self.span, self.min, lo, -1.0);
        let above = spans_past(self.span, self.max, hi, 1.0);
        below.saturating_add(above) >= self.close.saturating_mul(2)
    }
}

/// How the generator of a surface [`extend_as_itself`] continues is carried on.
#[derive(Debug, Clone, Copy)]
enum Generator {
    /// A cone's or cylinder's: a line.
    Line,
    /// A sphere's: a circle about the axis's origin.
    Sphere,
    /// A torus's: a circle about the tube's centre, `major` from the axis.
    Torus {
        /// The torus's major radius.
        major: f64,
    },
    /// A surface of revolution's whose generator is an arc of one circle
    /// ([`generator_is_circle`], the fork's tangency-labs/smlib@43fd6b6): about `centre`,
    /// the arc `angle` radians.
    Circle {
        /// The circle's centre, in the first column's meridian plane.
        centre: Point3,
        /// The arc's angle, radians.
        angle: f64,
    },
}

/// The defect of [`revolution_of`] on a surface that is not one it reads: every caller asks
/// it only of a surface that continues as itself ([`OffsetSurface::continues_as_itself`]
/// or [`extends_as_itself`]), each of which it reads.
const fn not_as_itself() -> SurfaceFailure {
    SurfaceFailure::Defect {
        why: "the surface is not a cylinder, cone, sphere or torus, nor a surface of revolution whose generator is a circle, though every caller checked it continues as itself, which only those do",
    }
}

/// The surface of revolution of a cylinder, cone, sphere or torus (its NURB made), or of a
/// surface of revolution whose generator is a circle ([`generator_is_circle`]), and how
/// its generator continues.
fn revolution_of<'a>(
    k: &Kernel,
    surface: &'a Surface,
) -> Result<(&'a SurfOfRevolution, Generator)> {
    match surface.kind_with_nurb(k)? {
        SurfaceKind::Cone(c) => Ok((c.rev(), Generator::Line)),
        SurfaceKind::Sphere(s) => Ok((s.base(), Generator::Sphere)),
        SurfaceKind::Torus(t) => Ok((
            t.base(),
            Generator::Torus {
                major: t.major_radius(),
            },
        )),
        SurfaceKind::SurfOfRevolution(r) => match generator_is_circle(r) {
            Some((centre, angle)) => Ok((r, Generator::Circle { centre, angle })),
            None => Err(SolidError::surface(OP_EXTEND, not_as_itself())),
        },
        _ => Err(SolidError::surface(OP_EXTEND, not_as_itself())),
    }
}

/// Whether `sm_ExtendSurface` extends `surface` as itself (`extend_as_itself`, its
/// `bAsItself`): a cylinder, cone, sphere or torus, or (the fork's tangency-labs/smlib@43fd6b6) a surface of revolution whose
/// generator is an arc of one circle. A NURB that cannot be made is not one.
pub(crate) fn extends_as_itself(k: &Kernel, surface: &Surface) -> bool {
    match surface.kind() {
        SurfaceKind::Cone(_) | SurfaceKind::Sphere(_) | SurfaceKind::Torus(_) => true,
        SurfaceKind::SurfOfRevolution(_) => match surface.kind_with_nurb(k) {
            Ok(SurfaceKind::SurfOfRevolution(r)) => generator_is_circle(r).is_some(),
            _ => false,
        },
        _ => false,
    }
}

/// One parameter direction of [`closed_turn`]: its interval, and whether it wraps there.
pub(crate) type ClosedDirection = (Extent1d, bool);

/// The parameters a surface whose offset continues as itself ([`extends_as_itself`])
/// holds each of its points at once, in `(u, v)`: each direction's interval and whether it
/// wraps there.
/// - Round the axis, the closed turn ([`RotTurn`]): past it the extension wraps like a
///   periodic direction (WR-650).
/// - Along a generator that is an arc of a circle (a torus's, or a revolved circle's), the
///   circle closed the same way: half the gap past either end, in the quarter-turn spans the
///   extension continues it by. The extension carries those spans on without end, so a
///   parameter past the closure names a point the closed circle already holds; that
///   direction is bounded there, not wrapped (its spans past the base are quarter turns, the
///   base's need not be). A line, a sphere's generator (ending in its poles) and a whole
///   circle keep their direction as it is (`None`).
///
/// `None` for a surface whose offset does not continue as itself.
///
/// # Errors
///
/// Those of reading the surface of revolution and its turn.
pub fn closed_turn(k: &Kernel, surface: &Surface) -> Result<Option<[Option<ClosedDirection>; 2]>> {
    if !extends_as_itself(k, surface) {
        return Ok(None);
    }
    let (rev, generator) = revolution_of(k, surface)?;
    let turn = rot_turn(rev)?;
    let mut out = [None, None];
    if let Some(slot) = out.get_mut(turn.rot) {
        *slot = Some((Extent1d::from_min_max(turn.lo, turn.hi), true));
    }
    let gen_angle = match generator {
        Generator::Circle { angle, .. } => Some(angle),
        Generator::Torus { .. } => Some(rev.step_uv_domain().size().y * (PI / 180.0)),
        Generator::Line | Generator::Sphere => None,
    };
    let domain = rev.base().natural_uv_domain();
    let gen_dir = 1 - turn.rot;
    let gen_ivl = if gen_dir == 0 {
        domain.u_interval()
    } else {
        domain.v_interval()
    };
    if let Some(angle) = gen_angle {
        let length = gen_ivl.max() - gen_ivl.min();
        if gt(angle, 0.0) && gt(2.0 * PI, angle) && gt(length, 0.0) {
            let half_gap = (2.0 * PI - angle) * 0.5 * (length / angle);
            if let Some(slot) = out.get_mut(gen_dir) {
                *slot = Some((
                    Extent1d::from_min_max(gen_ivl.min() - half_gap, gen_ivl.max() + half_gap),
                    false,
                ));
            }
        }
    }
    Ok(Some(out))
}

/// The fork's `sm_GeneratorIsCircle` (tangency-labs/smlib@43fd6b6): whether a surface of
/// revolution's generator is an arc of one circle, and if so that circle's centre (in the
/// first column's meridian plane) and the arc's angle. A circle's NURB spans are rational
/// quadratic arcs: per span (interior knots of multiplicity 2), end points `P0`, `P2` and
/// middle `P1` where the end tangents meet, `|P0 P1| = |P1 P2|`, and the middle weight over
/// the ends' geometric mean the cosine of half the span's angle, which is also half the
/// turn at `P1`. Every span on one circle: one centre and radius. (A round's cross section
/// revolved round a boss's axis, the surface SMLib's concave round of an arc is.)
pub(crate) fn generator_is_circle(rev: &SurfOfRevolution) -> Option<(Point3, f64)> {
    let turn = rot_turn(rev).ok()?;
    let l_gen = 1 - turn.rot;
    let e_gen = if l_gen == 0 {
        SurfParamType::U
    } else {
        SurfParamType::V
    };
    let b = rev.base();
    if b.degree(e_gen) != 2 {
        return None;
    }
    let net = b.control_point_net().ok()?;
    let (num_u, num_v) = (net.u_count, net.v_count);
    if net.points.len() != num_u * num_v
        || (!net.weights.is_empty() && net.weights.len() != net.points.len())
    {
        return None;
    }
    let (knots, mults) = b.knots(e_gen, None).ok()?;
    if knots.len() < 2 {
        return None;
    }
    for m in mults.iter().take(mults.len().saturating_sub(1)).skip(1) {
        if *m != 2 {
            return None;
        }
    }
    let spans = knots.len() - 1;
    let num = if l_gen == 0 { num_u } else { num_v };
    if num != 2 * spans + 1 {
        return None;
    }
    // the first column along the generator
    let at = |g: usize| -> Option<WeightedPoint> {
        let (i, j) = if l_gen == 0 { (g, 0) } else { (0, g) };
        let idx = i * num_v + j;
        let p = net.points.get(idx).copied()?;
        let w = if net.weights.is_empty() {
            1.0
        } else {
            net.weights.get(idx).copied()?
        };
        Some(WeightedPoint { p, w })
    };
    let mut centre = Point3::default();
    let mut angle = 0.0;
    let mut radius = 0.0;
    for sp in 0..spans {
        let (a, m, b) = (at(2 * sp)?, at(2 * sp + 1)?, at(2 * sp + 2)?);
        let la = (m.p - a.p).length();
        let lb = (b.p - m.p).length();
        let tol = 1.0e-9 * (1.0 + la + lb);
        if !gt(a.w, 0.0) || !gt(b.w, 0.0) || !gt(m.w, 0.0) || !gt(la, tol) || (la - lb).abs() > tol
        {
            return None;
        }
        let cos = m.w / (a.w * b.w).sqrt();
        if !gt(cos, 0.0) || !gt(1.0, cos) {
            return None;
        }
        let ta = (m.p - a.p).unitize().ok()?;
        let tb = (b.p - m.p).unitize().ok()?;
        // half the turn of the tangent at P1 is half the span's angle
        let d = ta.dot(tb);
        let d = if 1.0 < d { 1.0 } else { d };
        let d = if -1.0 > d { -1.0 } else { d };
        let half = 0.5 * det::acos(d);
        if (det::cos(half) - cos).abs() > 1.0e-9 {
            return None;
        }
        // the centre: from P0 square to its tangent, toward P2, a radius |P0 P1| / tan(half) away
        let inward = ((b.p - a.p) - ta * ta.dot(b.p - a.p)).unitize().ok()?;
        let r = la / det::tan(half);
        let c = a.p + inward * r;
        if sp == 0 {
            centre = c;
            radius = r;
        } else if c.distance(centre) > 1.0e-9 * (1.0 + radius)
            || (r - radius).abs() > 1.0e-9 * (1.0 + radius)
        {
            return None;
        }
        angle += 2.0 * half;
    }
    if angle > 0.0 {
        Some((centre, angle))
    } else {
        None
    }
}

/// The fork's `sm_GetRotTurn` (tangency-labs/smlib@b298cc2): the gap that closes the turn
/// split in two, one half past either end, each half into equal spans of a quarter turn
/// at most, each span the base domain's parameter length per radian.
///
/// # Errors
///
/// `SM_ERR` for an arc outside `(0, 360]` degrees or a rotation interval of no length.
fn rot_turn(rev: &SurfOfRevolution) -> Result<RotTurn> {
    // GetRotateParamExtent
    let domain = rev.base().natural_uv_domain();
    let (ivl, rot) = if rev.swap_uv() {
        (domain.v_interval(), 1)
    } else {
        (domain.u_interval(), 0)
    };
    let arc = (rev.end_angle_deg() - rev.start_angle_deg()) * (PI / 180.0);
    let length = ivl.max() - ivl.min();
    if !gt(arc, 0.0) || !le(arc, 2.0 * PI) || !gt(length, 0.0) {
        return Err(SolidError::surface(
            OP_EXTEND,
            SurfaceFailure::RevolutionArcOutOfRange,
        ));
    }
    let half_gap = PI - 0.5 * arc;
    let close = (half_gap / (0.5 * PI)).ceil() as usize;
    let angle = if close > 0 {
        half_gap / close as f64
    } else {
        0.5 * PI
    };
    let span = length / arc * angle;
    Ok(RotTurn {
        rot,
        angle,
        span,
        close,
        lo: ivl.min() + -(close as f64 * span),
        hi: ivl.max() + (close as f64 * span),
        min: ivl.min(),
        max: ivl.max(),
    })
}

/// One NURB direction of [`extend_as_itself`]: its degree, distinct knots and their
/// multiplicities.
struct AsItselfDir {
    deg: usize,
    knots: Vec<f64>,
    mults: Vec<usize>,
}

impl AsItselfDir {
    /// The first knot (`NaN` for none; [`extend_as_itself`] checks there are two).
    fn front(&self) -> f64 {
        self.knots.first().copied().unwrap_or(f64::NAN)
    }

    /// The last knot (`NaN` for none).
    fn back(&self) -> f64 {
        self.knots.last().copied().unwrap_or(f64::NAN)
    }

    /// The knot `i` (`NaN` past the end).
    fn at(&self, i: usize) -> f64 {
        self.knots.get(i).copied().unwrap_or(f64::NAN)
    }

    /// The knots appended at one end, outward: the end becomes a knot of the degree's
    /// multiplicity, each new span ends at one, the last at one more (the fork's `Join`).
    fn join(&mut self, high: bool, new: &[f64]) {
        if new.is_empty() {
            return;
        }
        let deg = self.deg;
        if high {
            if let Some(m) = self.mults.last_mut() {
                *m = deg;
            }
            for &t in new {
                self.knots.push(t);
                self.mults.push(deg);
            }
            if let Some(m) = self.mults.last_mut() {
                *m = deg + 1;
            }
        } else {
            if let Some(m) = self.mults.first_mut() {
                *m = deg;
            }
            for &t in new {
                self.knots.insert(0, t);
                self.mults.insert(0, deg);
            }
            if let Some(m) = self.mults.first_mut() {
                *m = deg + 1;
            }
        }
    }
}

/// The most spans [`extend_as_itself`] adds at one end of a direction (the fork's bound).
const AS_ITSELF_MAX_SPANS: usize = 4096;

/// The spans of parameter length `span` from parameter `from` to past `goal` (outward,
/// `sign`), their knots appended to `knots`: at least one where the goal lies past `from`
/// (the fork's `Spans`).
fn as_itself_spans(span: f64, from: f64, goal: f64, sign: f64, knots: &mut Vec<f64>) -> Result<()> {
    if !gt(span, 0.0) {
        return Err(SolidError::surface(
            OP_EXTEND,
            SurfaceFailure::ExtensionSpanNotPositive,
        ));
    }
    let n = spans_past(span, from, goal, sign);
    if n > AS_ITSELF_MAX_SPANS {
        return Err(SolidError::surface(
            OP_EXTEND,
            SurfaceFailure::ExtensionSpansPastBound,
        ));
    }
    for k in 1..=n {
        knots.push(from + sign * (k as f64 * span));
    }
    Ok(())
}

/// How many spans of parameter length `span` [`as_itself_spans`] takes from `from` to past
/// `goal` (outward, `sign`): `(ULONG)ceil(...)`, saturating (none for a goal that is not
/// past `from`, `usize::MAX` far out, so a reach past the bound fails there).
fn spans_past(span: f64, from: f64, goal: f64, sign: f64) -> usize {
    ((goal - from) * sign / span).ceil() as usize
}

/// The point `i` of row `r` of the net `g` (`SM_ERR` past its end; never reached).
fn net_at(g: &[Vec<WeightedPoint>], r: usize, i: usize) -> Result<WeightedPoint> {
    g.get(r).and_then(|row| row.get(i)).copied().ok_or_else(|| {
        SolidError::surface(
            OP_EXTEND,
            SurfaceFailure::Defect {
                why: "a net point past the end of the net was asked for, though every row and column read is below the counts the net was checked or grown to",
            },
        )
    })
}

/// Not the fork's: the angle (radians) from `end` along its generator circle (about
/// `centre`, turning about unit `axis` outward) to where the circle first meets the
/// revolution's axis (through `o` along unit `z`), the meridian half-plane being the one
/// unit `m` (radial, square to `z`) points into: `None` where it never does (a torus's
/// tube clear of the axis), `0` for an end on the axis already. The circle's distance into
/// the half-plane `s(t) = A + B cos t + C sin t` is zero at `t = phi +- acos(-A / R)`.
fn angle_to_axis(end: Point3, centre: Point3, axis: Vec3, o: Point3, m: Vec3) -> Option<f64> {
    let e0 = end - centre;
    let a = (centre - o).dot(m);
    let b = e0.dot(m);
    let c = axis.cross(e0).dot(m);
    if !gt(a + b, 0.0) {
        return Some(0.0);
    }
    let r = (b * b + c * c).sqrt();
    // a touch (`-A / R` at -1, a double root) is no crossing: the circle stays on its side
    if !gt(r, 0.0) || -a / r <= -1.0 || -a / r > 1.0 {
        return None;
    }
    let phi = det::atan2(c, b);
    let alpha = det::acos(-a / r);
    let turn = 2.0 * PI;
    let first = (phi + alpha)
        .rem_euclid(turn)
        .min((phi - alpha).rem_euclid(turn));
    Some(first)
}

/// Not the fork's: where the extension of a circular generator stops, `t` (radians,
/// [`angle_to_axis`]) from its end: the quarter-turn spans that end short of the axis,
/// then one span to the axis itself; the spans' count and the stop's angle (`0`, no span,
/// for an axis within a hair of the end).
fn axis_stop(t: f64) -> (usize, f64) {
    let n = (t / (0.5 * PI) - 1.0e-9).ceil();
    if n >= 1.0 {
        (n as usize, t)
    } else {
        (0, 0.0)
    }
}

/// The fork's `sm_ExtendAsItself` (WR-633 and WR-650;
/// tangency-labs/smlib@de0a6b8 as rebuilt by @93db777 and @b298cc2): the NURB of a
/// cylinder, cone, sphere or torus extended as itself so that its domain reaches `lo` and
/// `hi`, built directly from the surface it is tagged as. Its spans are kept, and new
/// spans are joined at its ends by a knot of full multiplicity, so over its own domain it
/// is the same surface at the same parameters.
///
/// Round the axis every row of control points is a circle about it, carried on by rational
/// quadratic arc spans ([`arc_spans`]) of [`RotTurn::angle`] and [`RotTurn::span`]; with
/// `close_turn` it reaches exactly the turn's closure ([`RotTurn::lo`], [`RotTurn::hi`]),
/// `lo` and `hi` aside. A torus's or sphere's generator is a circle too (about the tube's
/// centre, the sphere's centre), carried on in quarter turns in the rotation's first
/// column and taken to every other column by that column's turn and scale about the axis;
/// a cone's or cylinder's generator (degree 1) carries its last span's homogeneous control
/// points on, the same line. `oriented` (not the fork's; an offset's extension, which
/// needs its normal) stops a generator circle where it meets the axis, a sphere's pole
/// ([`angle_to_axis`]): past it the surface folds back over itself.
///
/// # Errors
///
/// `SM_ERR` for a surface that is not a cylinder, cone, sphere or torus (nor a surface
/// of revolution whose generator is a circle, [`generator_is_circle`]), a net or knot
/// vector of an unexpected shape or degree, a degenerate axis or circle, a non-positive
/// weight, or more than [`AS_ITSELF_MAX_SPANS`] spans at one end; those of the NURB
/// queries and of [`BSplineSurface::create_canonical`].
fn extend_as_itself(
    k: &Kernel,
    surface: &Surface,
    lo: Point2,
    hi: Point2,
    close_turn: bool,
    oriented: bool,
) -> Result<Surface> {
    let fail = |cause: SurfaceFailure| SolidError::surface(OP_EXTEND, cause);
    // a named cause that keeps the refusing routine's error as its cause
    let fail_from = |cause: SurfaceFailure, e: SolidError| {
        Failure::new(OP_EXTEND, cause).caused_by(e).into_error()
    };
    let shape = || fail(SurfaceFailure::AsItselfNetUnexpected);
    let defect = |why: &'static str| fail(SurfaceFailure::Defect { why });
    let (rev, generator) = revolution_of(k, surface)?;
    let gen_circle = !matches!(generator, Generator::Line);
    let turn = rot_turn(rev)?;
    let l_rot = turn.rot;
    let b = rev.base();

    // The net as g[r][i]: r along the rotation, i along the generator.
    let net = b.control_point_net()?;
    let (num_u, num_v) = (net.u_count, net.v_count);
    if num_u < 2
        || num_v < 2
        || net.points.len() != num_u * num_v
        || (!net.weights.is_empty() && net.weights.len() != net.points.len())
    {
        return Err(shape());
    }
    let (num_rot, num_gen) = if l_rot == 0 {
        (num_u, num_v)
    } else {
        (num_v, num_u)
    };
    let mut g: Vec<Vec<WeightedPoint>> = Vec::new();
    for r in 0..num_rot {
        let mut row = Vec::new();
        for i in 0..num_gen {
            let at = if l_rot == 0 {
                r * num_v + i
            } else {
                i * num_v + r
            };
            let p = net.points.get(at).copied().ok_or_else(|| {
                defect("a control point index is past the net's points, though it is below num_u * num_v, which the net's points were checked to number")
            })?;
            let w = if net.weights.is_empty() {
                1.0
            } else {
                net.weights.get(at).copied().ok_or_else(|| {
                    defect("a control point index is past the net's weights, though the net was checked to hold a weight per point")
                })?
            };
            row.push(WeightedPoint { p, w });
        }
        g.push(row);
    }
    let (knots_u, mults_u) = b.knots(SurfParamType::U, None)?;
    let (knots_v, mults_v) = b.knots(SurfParamType::V, None)?;
    let mut dir_u = AsItselfDir {
        deg: b.degree(SurfParamType::U),
        knots: knots_u,
        mults: mults_u,
    };
    let mut dir_v = AsItselfDir {
        deg: b.degree(SurfParamType::V),
        knots: knots_v,
        mults: mults_v,
    };
    for d in [&dir_u, &dir_v] {
        if d.knots.len() < 2
            || d.mults.first() != Some(&(d.deg + 1))
            || d.mults.last() != Some(&(d.deg + 1))
        {
            return Err(shape());
        }
    }
    let (rot, gen) = if l_rot == 0 {
        (&mut dir_u, &mut dir_v)
    } else {
        (&mut dir_v, &mut dir_u)
    };
    // Circles are rational quadratics; a cone's generator is a line.
    if rot.deg != 2 || gen.deg != if gen_circle { 2 } else { 1 } {
        return Err(shape());
    }

    let o = rev.position().origin();
    let z = rev
        .position()
        .z_axis()
        .unitize()
        .map_err(|e| fail_from(SurfaceFailure::RevolutionAxisDegenerate, e))?;
    let deg_to_rad = PI / 180.0;
    // the fork's tangency-labs/smlib@43fd6b6: a revolved circle's arc is its generator's
    let gen_angle = match generator {
        Generator::Circle { angle, .. } => angle,
        _ => rev.step_uv_domain().size().y * deg_to_rad,
    };
    let (rot_lo, rot_hi, gen_lo, gen_hi) = if l_rot == 0 {
        (lo.x, hi.x, lo.y, hi.y)
    } else {
        (lo.y, hi.y, lo.x, hi.x)
    };
    // the base domain's
    let gen_length = gen.back() - gen.front();
    // an oriented extension's meridian half-plane: that of the first column's point
    // farthest from the axis (none for a column on the axis)
    let far = g
        .first()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .fold(Vec3::ZERO, |a, c| {
            let r = radial(c.p, o, z);
            if r.length() > a.length() {
                r
            } else {
                a
            }
        });
    let meridian = far.unitize().ok().filter(|_| oriented);

    // The generator first, in the rotation's first column, then carried to every column.
    for high in [false, true] {
        let from = if high { gen.back() } else { gen.front() };
        let goal = if high { gen_hi } else { gen_lo };
        let sign = if high { 1.0 } else { -1.0 };
        if !gt((goal - from) * sign, 0.0) {
            continue;
        }
        let lg = g.first().map_or(0, Vec::len);
        let (i_end, i_in) = if high {
            (lg.saturating_sub(1), lg.saturating_sub(2))
        } else {
            (0, 1)
        };
        let mut new_knots = Vec::new();
        let mut new: Vec<Vec<WeightedPoint>> = Vec::new(); // per column, outward
        if gen_circle {
            if !gt(gen_angle, 0.0) {
                return Err(fail(SurfaceFailure::RevolutionArcOutOfRange));
            }
            as_itself_spans(
                gen_length / gen_angle * (0.5 * PI),
                from,
                goal,
                sign,
                &mut new_knots,
            )?;
            // The generator's circle: about the sphere's centre, or the torus's tube
            // centre in the first column's meridian plane.
            let end = net_at(&g, 0, i_end)?;
            let mut centre = o;
            let out = radial(end.p, o, z);
            match generator {
                Generator::Torus { major } => {
                    let out = out
                        .unitize()
                        .map_err(|e| fail_from(SurfaceFailure::PointOnAxis, e))?;
                    centre = o + out * major;
                }
                // the fork's tangency-labs/smlib@43fd6b6: about the revolved circle's centre
                Generator::Circle { centre: c, .. } => centre = c,
                Generator::Line | Generator::Sphere => {}
            }
            // turning outward: from the inner control point through the end
            let inner = net_at(&g, 0, i_in)?;
            let axis = (end.p - centre)
                .cross(end.p - inner.p)
                .unitize()
                .map_err(|e| fail_from(SurfaceFailure::GeneratorCircleUndefined, e))?;
            let mut first = arc_spans(end, centre, axis, new_knots.len(), 0.5 * PI);
            // Not the fork's: an oriented extension stops where the circle meets the axis
            // (a sphere's pole). Carried on past it the circle comes back down the far
            // meridian, the surface folded back over itself with its normal reversed, so
            // an offset there lies on the wrong side (r 5 offset 2 past the pole: r 3).
            // Its quarter turns short of the axis are kept, the span that reaches the axis
            // ends there, and the side ends there as a pole of a whole sphere does.
            let stop = meridian.and_then(|m| angle_to_axis(end.p, centre, axis, o, m));
            if let Some(t) = stop {
                let (n_axis, t_axis) = axis_stop(t);
                if new_knots.len() >= n_axis {
                    new_knots.truncate(n_axis);
                    first = arc_spans(end, centre, axis, n_axis.saturating_sub(1), 0.5 * PI);
                    if n_axis > 0 {
                        let last = first.last().copied().unwrap_or(end);
                        let rest = t_axis - (n_axis - 1) as f64 * (0.5 * PI);
                        first.extend(arc_spans(last, centre, axis, 1, rest));
                        if let Some(knot) = new_knots.last_mut() {
                            *knot = from + sign * (t_axis * (gen_length / gen_angle));
                        }
                    }
                }
            }
            if new_knots.is_empty() {
                continue;
            }
            // Every other column is the first turned about the axis and scaled from it:
            // read off the generator point farthest from the axis.
            let (mut i_ref, mut d_ref) = (0, -1.0);
            for i in 0..lg {
                let r = radial(net_at(&g, 0, i)?.p, o, z).length();
                if r > d_ref {
                    d_ref = r;
                    i_ref = i;
                }
            }
            let ref0 = net_at(&g, 0, i_ref)?;
            if !gt(d_ref, 0.0) {
                return Err(fail(SurfaceFailure::PointOnAxis));
            }
            if !gt(ref0.w, 0.0) {
                return Err(fail(SurfaceFailure::AsItselfWeightNotPositive));
            }
            let rho0 = radial(ref0.p, o, z);
            new.push(first);
            for r in 1..g.len() {
                let at = net_at(&g, r, i_ref)?;
                let rho = radial(at.p, o, z);
                let scale = rho.length() / d_ref;
                let angle = det::atan2(rho0.cross(rho).dot(z), rho0.dot(rho));
                let dw = at.w / ref0.w;
                let column = new
                    .first()
                    .ok_or_else(|| {
                        defect("the first column's extension is missing, though it was pushed just before the other columns are made from it")
                    })?
                    .iter()
                    .map(|c| {
                        let sr = radial(c.p, o, z);
                        let along = c.p - sr;
                        WeightedPoint {
                            p: turn_about(along + sr * scale, along, z, angle),
                            w: c.w * dw,
                        }
                    })
                    .collect();
                new.push(column);
            }
        } else {
            // a line: the last span's homogeneous control points carried on to the goal
            let last = if high {
                gen.back() - gen.at(gen.knots.len().saturating_sub(2))
            } else {
                gen.at(1) - gen.front()
            };
            if !gt(last, 0.0) {
                return Err(shape());
            }
            let f = (goal - from) * sign / last;
            new_knots.push(goal);
            for r in 0..g.len() {
                let (a, b) = (net_at(&g, r, i_end)?, net_at(&g, r, i_in)?);
                let w = a.w + (a.w - b.w) * f;
                if !gt(w, 0.0) {
                    return Err(fail(SurfaceFailure::AsItselfWeightNotPositive));
                }
                new.push(vec![WeightedPoint {
                    p: (a.p * a.w + (a.p * a.w - b.p * b.w) * f) * (1.0 / w),
                    w,
                }]);
            }
        }
        for (row, add) in g.iter_mut().zip(new) {
            if high {
                row.extend(add);
            } else {
                row.splice(0..0, add.into_iter().rev());
            }
        }
        gen.join(high, &new_knots);
    }

    // Round the axis: every row a circle about it.
    for high in [false, true] {
        let from = if high { rot.back() } else { rot.front() };
        let goal = if high { rot_hi } else { rot_lo };
        let sign = if high { 1.0 } else { -1.0 };
        if !gt((goal - from) * sign, 0.0) {
            continue;
        }
        let mut new_knots = Vec::new();
        if close_turn {
            // the turn's closure, exactly `rot_turn`'s `lo` and `hi`
            for k in 1..=turn.close {
                new_knots.push(from + sign * (k as f64 * turn.span));
            }
        } else {
            as_itself_spans(turn.span, from, goal, sign, &mut new_knots)?;
        }
        if new_knots.is_empty() {
            continue;
        }
        let lr = g.len();
        let (r_end, r_in) = if high {
            (lr.saturating_sub(1), lr.saturating_sub(2))
        } else {
            (0, 1)
        };
        let end_row = g.get(r_end).cloned().ok_or_else(|| {
            defect("the net's end row is missing, though the net was checked to have at least two rows round the axis and only grows")
        })?;
        // turning outward, read off the row farthest from the axis
        let (mut i_ref, mut d_ref) = (0, -1.0);
        for (i, c) in end_row.iter().enumerate() {
            let r = radial(c.p, o, z).length();
            if r > d_ref {
                d_ref = r;
                i_ref = i;
            }
        }
        let at_end = net_at(&g, r_end, i_ref)?.p;
        let at_in = net_at(&g, r_in, i_ref)?.p;
        let sense = (at_end - o).cross(at_end - at_in).dot(z);
        if !gt(d_ref, 0.0) {
            return Err(fail(SurfaceFailure::PointOnAxis));
        }
        if sense == 0.0 {
            return Err(fail(SurfaceFailure::RotationSenseUndefined));
        }
        let axis = if sense > 0.0 { z } else { -z };
        let mut new: Vec<Vec<WeightedPoint>> = vec![Vec::new(); 2 * new_knots.len()];
        for c in &end_row {
            let spans = arc_spans(*c, o, axis, new_knots.len(), turn.angle);
            for (row, p) in new.iter_mut().zip(spans) {
                row.push(p);
            }
        }
        if high {
            g.extend(new);
        } else {
            g.splice(0..0, new.into_iter().rev());
        }
        rot.join(high, &new_knots);
    }

    // The extended net, i along u and j along v.
    let (new_u, new_v) = if l_rot == 0 {
        (g.len(), g.first().map_or(0, Vec::len))
    } else {
        (g.first().map_or(0, Vec::len), g.len())
    };
    let mut points = Vec::new();
    let mut weights = Vec::new();
    for i in 0..new_u {
        for j in 0..new_v {
            let c = if l_rot == 0 {
                net_at(&g, i, j)?
            } else {
                net_at(&g, j, i)?
            };
            points.push(c.p);
            weights.push(c.w);
        }
    }
    let extended = BSplineSurface::create_canonical(&CanonicalSurfaceData {
        u_degree: dir_u.deg,
        v_degree: dir_v.deg,
        control_points: &points,
        form: BSplineSurfaceForm::Unspecified,
        u_multiplicities: &dir_u.mults,
        v_multiplicities: &dir_v.mults,
        u_knots: &dir_u.knots,
        v_knots: &dir_v.knots,
        knot_type: KnotType::Unspecified,
        weights: Some(&weights),
        uv_domain: None,
    })?;
    Ok(Surface::from(extended))
}

/// Not upstream: the extension of an offset's base (WR-458, #419; the fork's
/// tangency-labs/smlib@2d7c7ed): `base` is extended on every side that can grow at once,
/// each by the base domain's size times the least power of two that reaches `uv`, and
/// never less than the `current` extension's domain, so one point always gives one
/// extension whatever was evaluated first. `Ok(None)` when `have` already contains `uv`.
///
/// A surface that continues as itself ([`extends_as_itself`]; WR-633 and WR-650, the
/// fork's tangency-labs/smlib@b298cc2): a cylinder's, cone's, sphere's or torus's extension reaches round its axis no further
/// than closing the turn ([`RotTurn`]); once the extension reaches it, that direction is
/// periodic and `uv` is wrapped to the closed turn, as a periodic surface's. Along a
/// generator circle that meets the axis (a sphere's) it stops there, and `uv` is clamped
/// to it as to a singular side.
fn extend_from_base(
    k: &Kernel,
    base: &Surface,
    uv_out: &mut Point2,
    current: Option<Extent2d>,
    periodic: [bool; 2],
    singularities: u32,
) -> Result<Option<Surface>> {
    let domain = base.natural_uv_domain_with_nurb(k)?;
    let size = domain.size();

    // Not upstream (WR-633; the fork's tangency-labs/smlib@de0a6b8): a cylinder, cone, sphere or torus continues as itself
    // (`sm_ExtendAsItself`): its NURB spans are rational arcs and straight lines, whose
    // polynomials carried on stay on the surface. A tangent extension (G1R) leaves it at once.
    // So does (the fork's tangency-labs/smlib@43fd6b6) a surface of revolution whose
    // generator is a circle (a round's cross section revolved, as SMLib's concave round of an
    // arc is): its generator carried on as its own circle.
    let as_itself = extends_as_itself(k, base);
    // WR-650 (the fork's tangency-labs/smlib@b298cc2): round the axis such a surface is a
    // circle, and its extension reaches no further than closing the turn (half the gap past
    // either end, `sm_RotTurn`); from there on that direction is periodic, its parameters
    // wrapped to the closed turn like a periodic surface's. Carried on past it, a 294 deg
    // arc grown a domain either way covered its turn two and a half times over.
    let mut turn = RotTurn::default();
    let mut can_close = false;
    if as_itself {
        turn = rot_turn(revolution_of(k, base)?.0)?;
        let periodic_rot = if turn.rot == 0 {
            periodic[0]
        } else {
            periodic[1]
        };
        let singular = if turn.rot == 0 {
            SS_UMIN | SS_UMAX
        } else {
            SS_VMIN | SS_VMAX
        };
        can_close = !periodic_rot && (singularities & singular) == 0;
    }
    let turn_ivl = Extent1d::from_min_max(turn.lo, turn.hi);
    let rot_of = |p: &Point2| if turn.rot == 0 { p.x } else { p.y };
    let set_rot = |p: &mut Point2, v: f64| {
        if turn.rot == 0 {
            p.x = v;
        } else {
            p.y = v;
        }
    };
    // an extension from `lo` to `hi` round the axis that would reach round the turn
    let closes = |lo: f64, hi: f64| can_close && hi - lo >= turn.hi - turn.lo;

    // if PeriodicWrap or Singularity clamping inserted point into domain - all done
    let have = current.unwrap_or(domain);
    if closes(rot_of(&have.min()), rot_of(&have.max())) {
        set_rot(uv_out, turn_ivl.periodic_wrap(rot_of(uv_out)));
    }
    let uv = *uv_out;
    if domain.contains_point(uv, 0.0) || have.contains_point(uv, 0.0) {
        return Ok(None);
    }
    // the least power of two sizes that takes the end `end` (towards `dir`) past `target`
    let reach = |end: f64, size: f64, target: f64, dir: f64| {
        let mut k = 1.0;
        while k < 1.0e6 && (end + dir * k * size - target) * dir < 0.0 {
            k *= 2.0;
        }
        end + dir * k * size
    };
    let (dmin, dmax) = (domain.min(), domain.max());
    let (mut lo, mut hi) = (have.min(), have.max());
    if !periodic[0] && (singularities & SS_UMIN) == 0 {
        lo.x = lo.x.min(reach(dmin.x, size.x, uv.x, -1.0));
    }
    if !periodic[0] && (singularities & SS_UMAX) == 0 {
        hi.x = hi.x.max(reach(dmax.x, size.x, uv.x, 1.0));
    }
    if !periodic[1] && (singularities & SS_VMIN) == 0 {
        lo.y = lo.y.min(reach(dmin.y, size.y, uv.y, -1.0));
    }
    if !periodic[1] && (singularities & SS_VMAX) == 0 {
        hi.y = hi.y.max(reach(dmax.y, size.y, uv.y, 1.0));
    }
    if as_itself {
        // reaching round the turn: to its closure, and the point wrapped to it (counted on
        // the spans the extension would take, `RotTurn::closed_by`)
        let close = can_close && turn.closed_by(rot_of(&lo), rot_of(&hi));
        if close {
            set_rot(&mut lo, turn.lo);
            set_rot(&mut hi, turn.hi);
            set_rot(uv_out, turn_ivl.periodic_wrap(rot_of(&uv)));
        }
        let extended = extend_as_itself(k, base, lo, hi, close, true)?;
        // Not the fork's: along a generator circle that meets the axis (a sphere's pole)
        // the extension stops there (`extend_as_itself`, `oriented`), and the point is
        // clamped to its domain as to a singular side: its end knot, bit for bit
        let ext = extended.natural_uv_domain_with_nurb(k)?;
        if turn.rot == 0 {
            uv_out.y = uv_out.y.max(ext.min().y).min(ext.max().y);
        } else {
            uv_out.x = uv_out.x.max(ext.min().x).min(ext.max().x);
        }
        return Ok(Some(extended));
    }
    // toward the low corner from the base, then the result toward the high corner (a side
    // that does not grow keeps its middle coordinate)
    let mid = domain.mid();
    let low_uv = Point2::new(
        if lo.x < dmin.x { lo.x } else { mid.x },
        if lo.y < dmin.y { lo.y } else { mid.y },
    );
    let high_uv = Point2::new(
        if hi.x > dmax.x { hi.x } else { mid.x },
        if hi.y > dmax.y { hi.y } else { mid.y },
    );
    let low = if domain.contains_point(low_uv, 0.0) {
        None
    } else {
        Some(extend_toward(k, base, low_uv)?)
    };
    let from = low.as_ref().unwrap_or(base);
    if from
        .natural_uv_domain_with_nurb(k)?
        .contains_point(high_uv, 0.0)
    {
        return Ok(low);
    }
    Ok(Some(extend_toward(k, from, high_uv)?))
}

/// `sm_ExtendSurface`: makes `uv` lie in the domain of `surface` by wrapping it in
/// periodic directions and clamping it at singular sides; if it is still outside,
/// returns the extension of [`extend_from_base`] (never less than `current`, the current
/// extension's domain), `None` otherwise. `uv` is updated in place.
///
/// # Errors
///
/// `SM_ERR_NULL_POINTER` for a surface that is not a B-spline kind (upstream's `NER`
/// in the caller); those of [`extend_from_base`].
fn extend_surface(
    k: &Kernel,
    surface: &Surface,
    uv: &mut Point2,
    is_periodic_on_u: bool,
    is_periodic_on_v: bool,
    singularities: u32,
    current: Option<Extent2d>,
) -> Result<Option<Surface>> {
    // SM_CAST_PTR(SmBSplineSurface, pSurface); NER(pOriginal) (in the caller)
    if !is_b_spline_kind(surface) {
        return Err(SolidError::surface(
            OP_EXTEND,
            SurfaceFailure::SurfaceNotBSplineKind,
        ));
    }

    // locals
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    let ivl_u = domain.u_interval();
    let ivl_v = domain.v_interval();

    // when periodic - wrap UV coordinates into the domain
    if is_periodic_on_u {
        uv.x = ivl_u.periodic_wrap(uv.x);
    }
    if is_periodic_on_v {
        uv.y = ivl_v.periodic_wrap(uv.y);
    }

    // when singular - clamp UV coordinates to the singular sides
    if (singularities & SS_UMIN) != 0 && uv.x < ivl_u.min() {
        uv.x = ivl_u.min();
    }
    if (singularities & SS_VMIN) != 0 && uv.y < ivl_v.min() {
        uv.y = ivl_v.min();
    }
    if (singularities & SS_UMAX) != 0 && uv.x > ivl_u.max() {
        uv.x = ivl_u.max();
    }
    if (singularities & SS_VMAX) != 0 && uv.y > ivl_v.max() {
        uv.y = ivl_v.max();
    }

    // when point is in domain - no extension needed
    if domain.contains_point(*uv, 0.0) {
        return Ok(None);
    }
    if !surface.is_kind_of(B_SPLINE_SURFACE_TYPE)? {
        return Err(SolidError::surface(
            OP_EXTEND,
            SurfaceFailure::Defect {
                why: "the surface is not a B-spline surface, though it is of a B-spline kind, each of which is one (is_kind_of reaches its B-spline base)",
            },
        ));
    }

    // Not upstream (WR-458): the base extended by `extend_from_base`, never less than the
    // current extension's domain. Upstream extends the surface it is given (the current
    // extension when there is one) by G1R to a point one domain size past `uv`, so the
    // extension depended on which points were evaluated first.
    let periodic = [is_periodic_on_u, is_periodic_on_v];
    extend_from_base(k, surface, uv, current, periodic, singularities)
}

/// The limit of the base's unit normal at a verified order-1 pole ([`order_one_pole_limit`]),
/// with what the offset's derivatives there are made from.
struct PoleLimit {
    /// The limit unit normal `s N1 / |N1|`, `N1` the first-order cross limit.
    n: Vec3,
    /// `|N1|`.
    n1_len: f64,
    /// The inward parameter sign: +1 at the boundary's minimum, -1 at its maximum.
    s: f64,
    /// Whether u is the collapsed direction (the pole a boundary of constant v).
    u_degen: bool,
    /// The normal's derivative along the collapsed boundary, `s P(N1_t) / |N1|`: zero only where
    /// the normal is constant along it, computed, not assumed.
    collapsed_dn: Vec3,
    /// The base's derivatives there, to third order (upper half).
    m3: Vec<Vec<Vec3>>,
    /// Whether main's gate took the limit ([`order_one_pole_limit`]: a boundary the net does
    /// not prove one point), so the evaluation uses it only as main did.
    main_gate: bool,
}

impl PoleLimit {
    /// The limit direction `s O_uv` of the offset's derivative along the collapsed boundary,
    /// from the base's derivatives `m4` there to fourth order (upper half): the offset's
    /// derivative along the pole is `t O_uv + O(t^2)` at the parameter `t` inward of it (sign
    /// `s`), `O_uv = B_uv + d N_uv`. Where u collapses, the normal near the pole is
    /// `n(u) + t n_v(u) + O(t^2)` ([`Self::regular_dn`]: `n_v = (s / 2) P(N2) / |N1|`, `P` the
    /// part square to `n`, `N1 = B_uv x B_v`, `N2 = B_uvv x B_v + 2 B_uv x B_vv`), so `N_uv =
    /// d n_v / du`: `(s / 2) (P(N2_u) - n' (n . N2) - n (n' . N2)) / |N1| - n_v s (n . N1_u) /
    /// |N1|`, `n'` the normal's derivative along the boundary ([`PoleLimit::collapsed_dn`],
    /// #28777 review), with `N1_u = B_uuv x B_v`
    /// and `N2_u = B_uuvv x B_v + 2 B_uuv x B_vv + B_uv x B_uvv`. Where v collapses, the same with
    /// the roles swapped: `N1 = B_u x B_uv`, `N2 = B_u x B_uuv + 2 B_uu x B_uv`,
    /// `N1_v = B_u x B_uvv`, `N2_v = B_u x B_uuvv + B_uuv x B_uv + 2 B_uu x B_uvv`.
    ///
    /// # Errors
    ///
    /// A derivative missing from `m4` or `self.m3`.
    fn collapsed_direction(&self, m4: &[Vec<Vec3>], d: f64) -> Result<Vec3> {
        let buv = at(m4, 1, 1)?;
        let buuvv = at(m4, 2, 2)?;
        let (regular, n1_t, n2_t) = if self.u_degen {
            let bv = at(m4, 0, 1)?;
            let bvv = at(m4, 0, 2)?;
            let buuv = at(m4, 2, 1)?;
            let buvv = at(m4, 1, 2)?;
            (
                bv,
                buuv.cross(bv),
                buuvv.cross(bv) + 2.0 * buuv.cross(bvv) + buv.cross(buvv),
            )
        } else {
            let bu = at(m4, 1, 0)?;
            let buu = at(m4, 2, 0)?;
            let buuv = at(m4, 2, 1)?;
            let buvv = at(m4, 1, 2)?;
            (
                bu,
                bu.cross(buvv),
                bu.cross(buuvv) + buuv.cross(buv) + 2.0 * buu.cross(buvv),
            )
        };
        let dn = self.regular_dn(regular)?;
        let (n, dn_t) = (self.n, self.collapsed_dn);
        let n2 = self.second_cross(regular)?;
        let p_n2_t = n2_t - n.dot(n2_t) * n - dn_t * n.dot(n2) - n * dn_t.dot(n2);
        let n_uv =
            (0.5 * self.s) * p_n2_t / self.n1_len - dn * (self.s * n.dot(n1_t) / self.n1_len);
        Ok(self.s * (buv + d * n_uv))
    }

    /// The limit normal's derivative across the collapsed boundary, the regular direction,
    /// from its tangent `regular` there (`bv` where u collapses, `bu` where v does): the
    /// second-order term of the cross limit, its part square to the normal.
    ///
    /// # Errors
    ///
    /// Those of reading the derivatives.
    fn regular_dn(&self, regular: Vec3) -> Result<Vec3> {
        let n2 = self.second_cross(regular)?;
        Ok((0.5 * self.s) * (n2 - self.n.dot(n2) * self.n) / self.n1_len)
    }

    /// The second-order term `N2` of the cross limit, from the tangent `regular` across the
    /// boundary: `B_uvv x B_v + 2 B_uv x B_vv` where u collapses, `B_u x B_uuv + 2 B_uu x
    /// B_uv` where v does.
    ///
    /// # Errors
    ///
    /// Those of reading the derivatives.
    fn second_cross(&self, regular: Vec3) -> Result<Vec3> {
        Ok(if self.u_degen {
            let bvv = at(&self.m3, 0, 2)?;
            let buvv = at(&self.m3, 1, 2)?;
            let buv = at(&self.m3, 1, 1)?;
            buvv.cross(regular) + 2.0 * buv.cross(bvv)
        } else {
            let buu = at(&self.m3, 2, 0)?;
            let buuv = at(&self.m3, 2, 1)?;
            let buv = at(&self.m3, 1, 1)?;
            regular.cross(buuv) + 2.0 * buu.cross(buv)
        })
    }
}

/// The net of `surface` where its evaluations read that net ([`as_b_spline`]), the one surface
/// a proof on the net speaks for: a B-spline's, an analytic surface's and a ball patch's always;
/// a procedural blend's only where the net answers ([`ProceduralBlend::net_answers`]: inside a
/// [`NetScope`] that asks for at least the net's bound), its definition elsewhere, of which the
/// net is only within that bound. `None` for the others, and where the net is not read.
///
/// [`as_b_spline`]: crate::blend::fillet_section::station::as_b_spline
/// [`ProceduralBlend::net_answers`]: crate::surface::procedural_blend::ProceduralBlend::net_answers
/// [`NetScope`]: crate::surface::procedural_blend::NetScope
///
/// # Errors
///
/// Those `ignored` passes on (unported work, a cancel) from the NURBS form.
fn evaluated_net<'a>(
    k: &Kernel,
    surface: &'a Surface,
) -> Result<Option<std::borrow::Cow<'a, BSplineSurface>>> {
    use crate::blend::fillet_section::station::as_b_spline;
    if let SurfaceKind::ProceduralBlend(pb) = surface.kind() {
        if !pb.net_answers(k) {
            return Ok(None);
        }
    }
    Ok(ignored(as_b_spline(k, surface))?.flatten())
}

/// (#28776) The base's normal numerator `S_u x S_v` at `uv`, on the spans `sides` picks (the
/// ones the base's partials were read on), where its net proves it nonzero ([`proved_normal`],
/// the partials enclosed about the point `about`): the base is then regular there and its normal
/// that numerator's direction, however short. With it, the base's partials there to the total
/// order `order` from the same enclosures (`m[i][j]`, `i + j <= order`, `m[0][0]` the point less
/// `about`): the normal's derivatives are made from these, whose rounding is the net's size about
/// the point, not the coordinates' (beside a steep pole the coordinates' rounding of `S_u` alone
/// is as large as the short numerator's derivative). `None` where the base's evaluations do not
/// read a net ([`evaluated_net`]) or the proof fails (a pole, or a numerator below the rounding,
/// or one whose direction is not proved to `tol` once displaced by `offset_distance`).
///
/// [`proved_normal`]: crate::offset::construction::sheets::proved_normal
///
/// # Errors
///
/// Those `ignored` passes on (unported work, a cancel) from the NURBS form.
#[allow(clippy::too_many_arguments)]
fn proved_base_normal(
    k: &Kernel,
    surface: &Surface,
    uv: Point2,
    sides: [Side; 2],
    about: Vec3,
    offset_distance: f64,
    tol: f64,
    order: usize,
) -> Result<Option<(Vec3, Vec<Vec<Vec3>>)>> {
    use crate::offset::construction::sheets::proved_normal;
    let Some(base) = evaluated_net(k, surface)? else {
        return Ok(None);
    };
    let Some(net) = base.gw_nurb() else {
        return Ok(None);
    };
    Ok(proved_normal(
        net,
        uv.x,
        uv.y,
        sides,
        about,
        offset_distance,
        tol,
        order,
    ))
}

/// The exact order-1 L'Hôpital limit of the base's unit normal at `uv`, a point of a
/// collapsed boundary of `surface` (`bu` or `bv` shorter than `tol`), where the boundary is
/// one order-1 pole: (#28776) the evidence is the base's own net ([`collapsed_on_side`]: the
/// boundary's control points coincide to rounding, so the boundary is one point and every
/// derivative along it vanishes), not a tolerance on the derivatives (a short boundary that
/// does not collapse passes those, its normal then flipped), and (#28777 review) the cross
/// product `n0_len = |bu x bv|` there must be zero, or negligible beside `|N1|` over the
/// domain's span across the boundary (`n0_len <= 10 EFF_ZERO |N1| span`, `|N1| >= tol`), as the
/// collapse test's tolerance, relative to the coordinates, also passes a boundary that is merely
/// very short. The limit is `s N1 / |N1|`, `N1` the first-order cross limit, which must not
/// vanish (a pole of higher order is `None`); it
/// may turn along the boundary (#28777 review: its derivative there is the exact `n'`, not a
/// zero a constant normal would give, so no proof that it is constant is asked, and the test
/// is linear in the boundary's patches). `None` where any condition fails or where an
/// evaluation it needs fails.
///
/// [`collapsed_on_side`]: crate::offset::construction::sheets::collapsed_on_side
///
/// # Errors
///
/// Those `ignored` passes on (unported work, a cancel) from the NURBS form, the pole test and
/// the base's evaluation.
fn order_one_pole_limit(
    k: &Kernel,
    surface: &Surface,
    uv: Point2,
    eval_domain: &Extent2d,
    [bu, bv]: [Vec3; 2],
    n0_len: f64,
    [base_u_side, base_v_side]: [Side; 2],
    tol: f64,
    offset_distance: f64,
) -> Result<Option<PoleLimit>> {
    use crate::offset::construction::sheets::PoleSide;
    let u_degen = bu.length() < tol;
    let u_tol = 10.0 * EFF_ZERO * (1.0 + eval_domain.x_length());
    let v_tol = 10.0 * EFF_ZERO * (1.0 + eval_domain.y_length());
    let boundary = if u_degen {
        let (lo, hi) = (eval_domain.v_min(), eval_domain.v_max());
        if eval_domain.y_length() > 0.0 && (uv.y - lo).abs() <= v_tol {
            Some((
                PoleSide::V0,
                1.0_f64,
                eval_domain.y_length(),
                (uv.y - lo).abs(),
            ))
        } else if eval_domain.y_length() > 0.0 && (uv.y - hi).abs() <= v_tol {
            Some((
                PoleSide::V1,
                -1.0_f64,
                eval_domain.y_length(),
                (uv.y - hi).abs(),
            ))
        } else {
            None
        }
    } else {
        let (lo, hi) = (eval_domain.u_min(), eval_domain.u_max());
        if eval_domain.x_length() > 0.0 && (uv.x - lo).abs() <= u_tol {
            Some((
                PoleSide::U0,
                1.0_f64,
                eval_domain.x_length(),
                (uv.x - lo).abs(),
            ))
        } else if eval_domain.x_length() > 0.0 && (uv.x - hi).abs() <= u_tol {
            Some((
                PoleSide::U1,
                -1.0_f64,
                eval_domain.x_length(),
                (uv.x - hi).abs(),
            ))
        } else {
            None
        }
    };
    let Some((side, s, inward_span, gap)) = boundary else {
        return Ok(None);
    };
    // Where the net does not prove the boundary one point (a boundary collapsed only to its
    // spline's fit, `|S_v| ~ 1e-10` against `|S_u| ~ 1` at the pinched end of a chamfer, or a
    // base read from no net), main's gate still decides, whole: the base's record has that side
    // collapsed, the second derivative along it vanishes, the point's own normal is negligible
    // beside the limit's and the limit normal is constant along the boundary (T-7758 builds
    // on it). Only a boundary the net proves one point takes the wider limit below.
    let main_gate = if net_collapses(k, surface, eval_domain, side)? == Some(true) {
        false
    } else {
        let bit = match side {
            PoleSide::U0 => SS_UMIN,
            PoleSide::U1 => SS_UMAX,
            PoleSide::V0 => SS_VMIN,
            PoleSide::V1 => SS_VMAX,
        };
        if ignored(base_singularities(k, surface))?.is_none_or(|sing| sing & bit == 0) {
            return Ok(None);
        }
        true
    };
    let Some(m3) = ignored(surface.evaluate_simple(
        k,
        uv,
        3,
        3,
        EvaluateFlags {
            u_side: base_u_side,
            v_side: base_v_side,
            only_upper_half: true,
            non_zero_tangents: false,
        },
    ))?
    else {
        return Ok(None);
    };
    // (#28777 review) the limit is taken where the point's own tangents give no normal: their
    // cross product is zero, or negligible beside the first-order cross limit over the span
    // across the boundary (`|N0| <= 10 EFF_ZERO |N1| span`), that limit no shorter than the
    // tolerance, upstream's two conditions. A boundary that is merely very short passes the
    // collapse test, yet its normal is that of its actual tangents, and the limit may point the
    // other way. Where `N0` is zero the limit is the only normal, however short `N1`
    let second_zero = !main_gate
        || (if u_degen {
            at(&m3, 2, 0)?
        } else {
            at(&m3, 0, 2)?
        })
        .length()
            < tol;
    let collapsed_span = if u_degen {
        eval_domain.x_length()
    } else {
        eval_domain.y_length()
    };
    let Some(pole) = PoleLimit::of(m3, [bu, bv], u_degen, s)?.filter(|pole| {
        let negligible =
            pole.n1_len >= tol && n0_len <= 10.0 * EFF_ZERO * pole.n1_len * inward_span;
        if main_gate {
            second_zero
                && negligible
                && pole.collapsed_dn.length() * collapsed_span <= 10.0 * EFF_ZERO
        } else {
            n0_len == 0.0 || negligible
        }
    }) else {
        return Ok(None);
    };
    // (#28776) under main's gate, a base whose net proves its normal there nonzero and opposed
    // to the limit is regular at the point (a short boundary that does not collapse): it keeps
    // its own normal, which the limit would flip
    let pole = if main_gate {
        let about = at(&pole.m3, 0, 0)?;
        let proved = proved_base_normal(
            k,
            surface,
            uv,
            [base_u_side, base_v_side],
            about,
            offset_distance,
            tol,
            1,
        )?;
        if proved.is_some_and(|(c, _)| c.dot(pole.n) <= 0.0) {
            return Ok(None);
        }
        PoleLimit {
            main_gate: true,
            ..pole
        }
    } else {
        pole
    };
    // (#13610) beside the boundary, `gap` off it, the limit's normal is off by about its
    // derivative across the boundary times `gap`: next to a steep pole that moves the offset
    // point off the surface by more than `tol`, and the point keeps its own normal, as
    // [`collapsed_boundary_limit`] decides
    if gap > 0.0 {
        let across = pole.regular_dn(if u_degen { bv } else { bu })?;
        let error = offset_distance.abs() * across.length() * gap;
        if error.is_nan() || error > tol {
            return Ok(None);
        }
    }
    Ok(Some(pole))
}

/// Main's test of a plain evaluation at a pole its gate passed ([`PoleLimit::main_gate`]): the
/// offset's tangent across the boundary, `regular + d n_across`, is no shorter than `tol` (where
/// a derivative is asked for), and
/// where the derivative along the boundary is asked for, `B_uv` is not zero and its inward
/// direction with that tangent keeps the limit normal's side; otherwise main stepped off.
fn main_gate_plain_ok(
    pole: &PoleLimit,
    [bu, bv]: [Vec3; 2],
    [hu, hv]: [usize; 2],
    d: f64,
    tol: f64,
) -> bool {
    let Ok(buv) = at(&pole.m3, 1, 1) else {
        return false;
    };
    let regular = if pole.u_degen { bv } else { bu };
    let Ok(dn) = pole.regular_dn(regular) else {
        return false;
    };
    let across = regular + d * dn;
    let sbuv = pole.s * buv;
    let (wants_along, side) = if pole.u_degen {
        (hu >= 1, sbuv.cross(across).dot(pole.n))
    } else {
        (hv >= 1, across.cross(sbuv).dot(pole.n))
    };
    (hu + hv == 0 || across.length() >= tol)
        && (!wants_along || (buv.length() > EFF_ZERO && side > 0.0))
}

/// (#28776) Whether the base's own net proves its boundary `side` of `domain` one point
/// ([`collapsed_on_side`]: the boundary's control points coincide to rounding, so every
/// derivative along it vanishes), not a tolerance on its derivatives, which a short boundary
/// that does not collapse passes too. `None` where the base's evaluations read no net
/// ([`evaluated_net`]).
///
/// [`collapsed_on_side`]: crate::offset::construction::sheets::collapsed_on_side
///
/// # Errors
///
/// Those `ignored` passes on (unported work, a cancel) from the NURBS form and the test.
fn net_collapses(
    k: &Kernel,
    surface: &Surface,
    domain: &Extent2d,
    side: crate::offset::construction::sheets::PoleSide,
) -> Result<Option<bool>> {
    use crate::offset::construction::sheets::collapsed_on_side;
    let Some(base) = evaluated_net(k, surface)? else {
        return Ok(None);
    };
    let Some(net) = base.gw_nurb() else {
        return Ok(None);
    };
    let uv_box = [
        domain.u_min(),
        domain.u_max(),
        domain.v_min(),
        domain.v_max(),
    ];
    Ok(Some(
        ignored(collapsed_on_side(k, net, uv_box, side))?
            .flatten()
            .is_some(),
    ))
}

impl PoleLimit {
    /// The limit at a collapsed boundary whose base derivatives there are `m3` (to third order,
    /// upper half) and `[bu, bv]`, u collapsing where `u_degen`, `s` the inward parameter sign:
    /// `None` where the first-order cross limit `N1` vanishes (a pole of higher order).
    ///
    /// # Errors
    ///
    /// A derivative missing from `m3`.
    fn of(m3: Vec<Vec<Vec3>>, [bu, bv]: [Vec3; 2], u_degen: bool, s: f64) -> Result<Option<Self>> {
        let buv = at(&m3, 1, 1)?;
        let n1 = if u_degen {
            buv.cross(bv)
        } else {
            bu.cross(buv)
        };
        let n1_len = n1.length();
        if !(n1_len > 0.0 && n1_len.is_finite()) {
            return Ok(None);
        }
        let n = (s * n1) / n1_len;
        // (#28777 review) the limit normal's derivative along the boundary, exact: `n = s N1 /
        // |N1|` there, so `n_t = s P(N1_t) / |N1|` (`P` the part square to `n`), with `N1_u =
        // B_uuv x B_v` where u collapses (`B_uv x B_uv` vanishes) and `N1_v = B_u x B_uvv` where v
        // does. It vanishes where the normal is constant along the boundary, and is never
        // assumed to
        let n1_t = if u_degen {
            at(&m3, 2, 1)?.cross(bv)
        } else {
            bu.cross(at(&m3, 1, 2)?)
        };
        let collapsed_dn = s * (n1_t - n.dot(n1_t) * n) / n1_len;
        Ok(Some(Self {
            n,
            n1_len,
            s,
            u_degen,
            collapsed_dn,
            m3,
            main_gate: false,
        }))
    }
}

/// `sm_FindNonsingularStepoff`: at a pole of `surface` (a first derivative shorter than
/// `tol`), the parameter step towards the domain middle (first along the
/// non-degenerate direction, then along the degenerate one; `0.001`, `0.01`, `0.1` of
/// the way) at which that derivative is longer than `tol`.
///
/// # Errors
///
/// `SM_ERR` when no step works; those of the base `EvaluateSimple`.
fn find_nonsingular_stepoff(
    k: &Kernel,
    surface: &Surface,
    uv: Point2,
    domain: &Extent2d,
    bu_len: f64,
    bv_len: f64,
    tol: f64,
) -> Result<Vec2> {
    let u_is_degen = bu_len < bv_len;
    let mid_param = domain.mid();
    let flags = EvaluateFlags {
        u_side: Side::Left,
        v_side: Side::Left,
        only_upper_half: true,
        non_zero_tangents: false,
    };
    // the base derivative a good step must lengthen (Su when u is degenerate)
    let long_enough = |m: &[Vec<Vec3>]| -> Result<bool> {
        Ok(if u_is_degen {
            at(m, 1, 0)?.length() > tol
        } else {
            at(m, 0, 1)?.length() > tol
        })
    };

    // Loop three times, increasing stepoff size: .001, .01, .1.
    let mut step_size = 0.001;
    while step_size < 0.2 {
        // The usual: a pole, step in the other direction.
        let mut param_step = if u_is_degen {
            Vec2::new(0.0, (mid_param.y - uv.y) * step_size)
        } else {
            Vec2::new((mid_param.x - uv.x) * step_size, 0.0)
        };
        let m = surface.evaluate_simple(k, uv + param_step, 1, 1, flags)?;
        if long_enough(&m)? {
            return Ok(param_step);
        }

        // The usual direction didn't work.  Try the other.
        param_step = if u_is_degen {
            Vec2::new((mid_param.x - uv.x) * step_size, 0.0)
        } else {
            Vec2::new(0.0, (mid_param.y - uv.y) * step_size)
        };
        let m = surface.evaluate_simple(k, uv + param_step, 1, 1, flags)?;
        if long_enough(&m)? {
            return Ok(param_step);
        }

        // Try a bigger stepoff size.
        step_size *= 10.0;
    }

    // Neither direction worked.  We can't get an offset direction.
    Err(SolidError::surface(
        OP_STEPOFF,
        SurfaceFailure::NoNonsingularStepoff,
    ))
}

// ---- the offset seen through the generic surface interface ------------------------------

/// The offset as an `SmSurface` for the base-class bodies run on it
/// (`SmSurface::EvaluateNormal` here, and the bodies passed to
/// [`OffsetSurface::with_evaluator`]): its evaluations share the extension made
/// during the call, which upstream stores in `m_pExtendedSurface` at once.
pub struct OffsetEval<'a> {
    off: &'a OffsetSurface,
}

impl<'a> OffsetEval<'a> {
    const fn new(off: &'a OffsetSurface) -> Self {
        Self { off }
    }

    /// Runs `f` on a copy of the offset (with its current extension) as a [`Surface`];
    /// an extension made on the copy is kept by the offset (upstream runs the body on
    /// the offset itself).
    fn on_snapshot<T>(&self, f: impl FnOnce(&Surface) -> T) -> T {
        let snapshot = Surface::from(self.off.clone());
        let r = f(&snapshot);
        if let SurfaceKind::OffsetSurface(o) = snapshot.kind() {
            self.off.keep_extension_made_by(o);
        }
        r
    }

    /// Runs `f` with the extension of the call, keeping a new one it makes.
    fn with_extension<T>(&self, f: impl FnOnce(&mut Extension<'_>) -> T) -> T {
        self.off.with_extension(f)
    }
}

impl SurfaceEvaluate for OffsetEval<'_> {
    fn local_point_solve_minimize(
        &self,
        k: &Kernel,
        domain: &Extent2d,
        point: Point3,
        guess: Point2,
    ) -> Result<(bool, f64, Point2)> {
        self.on_snapshot(|s| s.local_point_solve_minimize(k, domain, point, guess))
    }

    fn drop_point_minimize(
        &self,
        k: &Kernel,
        point: Point3,
        domain: &Extent2d,
        guess: Option<Point2>,
    ) -> Result<Option<(Point2, f64)>> {
        self.on_snapshot(|s| s.drop_point_minimize(k, point, domain, guess))
    }

    fn local_curve_maximize(
        &self,
        k: &Kernel,
        curve: &Curve,
        domain: &Extent2d,
        interval: &Extent1d,
        guess_uv: Point2,
        guess_t: f64,
    ) -> Result<Option<(f64, Point2)>> {
        self.on_snapshot(|s| s.local_curve_maximize(k, curve, domain, interval, guess_uv, guess_t))
    }

    fn natural_uv_domain_if_built(&self) -> Extent2d {
        self.with_extension(|ext| domain_with(&self.off.surface, ext.current()))
    }

    fn natural_uv_domain_with_nurb(&self, k: &Kernel) -> Result<Extent2d> {
        // the extension of the call, else the base (as OffsetSurface::natural_uv_domain_with_nurb)
        self.with_extension(|ext| match ext.current() {
            Some(e) => e.natural_uv_domain_with_nurb(k),
            None => self.off.surface.natural_uv_domain_with_nurb(k),
        })
    }

    fn evaluate(
        &self,
        k: &Kernel,
        uv: Point2,
        highest_u_deriv: usize,
        highest_v_deriv: usize,
        flags: EvaluateFlags,
    ) -> Result<Vec<Vec<Vec3>>> {
        self.with_extension(|ext| {
            self.off.evaluate_with(
                k,
                ext,
                !flags.non_zero_tangents,
                uv,
                highest_u_deriv,
                highest_v_deriv,
                flags,
                DEFAULT_BASE_SIDES,
            )
        })
    }

    fn evaluate_point(&self, k: &Kernel, uv: Point2) -> Result<Point3> {
        self.with_extension(|ext| self.off.point_with(k, ext, uv))
    }

    fn surface_approx_eq(&self, k: &Kernel, other: &Self) -> Result<bool> {
        self.off.approx_eq(k, &Surface::from(other.off.clone()))
    }

    fn knots(
        &self,
        k: &Kernel,
        param: SurfParamType,
        ivl: Option<&Extent1d>,
    ) -> Result<(Vec<f64>, Vec<usize>)> {
        self.with_extension(|ext| match ext.current() {
            Some(e) => e.knots_with_nurb(k, param, ivl),
            None => self.off.surface.knots_with_nurb(k, param, ivl),
        })
    }

    fn is_kind_of(&self, t: i64) -> Result<bool> {
        Ok(OffsetSurface::is_kind_of(t))
    }

    fn evaluate_normal(&self, k: &Kernel, uv: Point2, u_side: Side, v_side: Side) -> Result<Vec3> {
        // the offset's override, with this call's extension
        let domain = self.off.surface.natural_uv_domain_with_nurb(k)?;
        if domain.contains_point(uv, 0.0) {
            self.off.surface.evaluate_normal(k, uv, u_side, v_side)
        } else if let Some(n) = self
            .off
            .with_extension(|ext| self.off.clamped_pole_normal(k, ext, uv, u_side, v_side))
        {
            Ok(n)
        } else {
            base_evaluate_normal(k, self, uv, u_side, v_side)
        }
    }

    fn pole_sides(&self, k: &Kernel) -> Result<u32> {
        self.on_snapshot(|s| s.pole_sides(k))
    }
}

#[cfg(test)]
#[path = "offset_surface_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
