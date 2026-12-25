//! Error type shared by every solidcore operation.
//!
//! Upstream: `source/SMLib/inc/SmMessages.h` (`SmStatus`, `SM_SUCCESS`, `SM_ERR_*`
//! codes and the `SE`/`SER`/`NER` error-propagation macros).
//!
//! | Rust                        | Upstream                                         |
//! |-----------------------------|--------------------------------------------------|
//! | [`SolidError`]              | non-`SM_SUCCESS` `SmStatus` values               |
//! | [`SolidError::InvalidInput`]| `SM_ERR_INVALID_INPUT`                           |
//! | [`SolidError::Upstream`]    | any other `SM_ERR_*` code, carried numerically   |
//! | [`SolidError::PortInvariant`] | none: a port-side invariant or adapter failure  |
//! | [`SolidError::sm_status`]   | the `SmStatus` an error stands for, when exact    |
//! | [`SM_ERR`], [`SM_ERR_WARNING`], [`SolidError::sm_err`] | `SM_ERR`, `SM_ERR_WARNING`, `SE(SM_ERR)` |
//! | [`SM_SUCCESS`] .. [`SM_ERR_TESS_FAIL_FACE`] | every `SmStatus` number in `SmMessages.h` (the one definition; other modules re-export these) |
//! | [`SM_ERR_OFFSET_WALLS_TOUCH`], [`SM_ERR_OFFSET_EDGE_VANISHES`], [`SolidError::is_offset_edge_vanishes`] | the fork's `SmMessages.h` statuses 1042, 1043 |
//! | [`SM_TRUE`], [`SM_FALSE`], [`SM_UNSURE`] | `TRUE`, `FALSE`, `UNSURE` of an `SmBoolean` (`SmTypes.h`) |
//! | [`SM_ERR_NULL_POINTER`], [`SolidError::null_pointer`] | `SM_ERR_NULL_POINTER`, `NER(...)` on `NULL` |
//! | [`SolidError::Unported`], [`SolidError::unported`], [`SolidError::is_unported`] | (none: call into a unit not ported yet) |
//! | [`SolidError::Cancelled`], [`SolidError::cancelled`], [`SolidError::is_cancelled`] | (none: cooperative cancellation on [`crate::Kernel`]) |
//! | [`SolidError::OutOfFuel`] | (none: a work budget on [`crate::Kernel`], [`crate::kernel::CancelToken::with_fuel`]) |
//! | [`SolidError::invalid_input`] | (none: out-of-range reads / null dereferences upstream) |
//! | `ignored`, `ignore_status` (crate) | a call whose `SmStatus` upstream ignores    |
//! | `native_failure` (crate)  | a call whose failing `SmStatus` upstream handles (internal errors propagate) |
//! | `?` operator                | `SER(...)` / `NER(...)` (return on error)        |
//! | [`SolidError::Failed`], [`SolidError::new`], [`Failure`], [`Reason`] | none: a failure in solidcore's own terms (#2615) |
//! | [`ErrorKind`], [`SolidError::kind`] | none: solidcore's stable error codes (#2615) |
//! | [`offset::OffsetFailure`]   | none: the offset subsystem's refusals (#2615)    |
//! | [`boolean::BooleanFailure`] | none: the Boolean operation's failures           |
//! | [`nurbs::NurbsFailure`], [`nurbs::BSplineFailure`] | NLib error flag + `NL_ERROR.eno` (`N_ErrSet`): the `NL_*_ERR` numbers, in solidcore's terms |
//! | [`defeature::DefeatureFailure`] | none: why a defeature keeps a feature (#3218) |
//! | [`sweep::SweepFailure`]     | none: why a sweep or loft refuses, and the sweep routines' failures |
//! | [`teeth::TeethFailure`], [`teeth::Why`], [`teeth::PlanRefusal`], [`teeth::ProfileWhy`], [`teeth::SplineQuantity`], [`teeth::RequiredUnit`] | none: why numbers give no teeth, and the shaft-spline planner's refusals with the number each is about |
//! | [`threads::ThreadFailure`]  | none: why numbers give no screw thread (`crate::threads`) |
//! | [`curve::CurveFailure`]     | none: why a curve query refuses, and the curve routines' failures |
//! | [`datum::DatumFailure`]     | none: why a datum construction (a plane, line or point) refuses |
//! | [`develop::DevelopFailure`] | none: why a development (a surface laid flat, or folded back) refuses |
//! | [`query::QueryFailure`]     | none: the query routines' failures               |
//! | [`topology::TopologyFailure`] | none: the topology routines' failures          |
//! | [`surface::SurfaceFailure`] | none: the surface routines' failures             |
//! | [`blend::BlendFailure`]     | none: the blend routines' failures               |
//! | [`fill::FillFailure`]       | none: why a channel fill is refused (not upstream, #18500) |
//!
//! NLib routines (`NL_*.cpp`) report failure by returning an error flag and storing an
//! error number in the process-wide `NL_ERROR` record; solidcore returns a
//! [`SolidError::Failed`] with a [`nurbs::NurbsFailure`] reason instead.
//!
//! Every variant names the `operation` (a `&'static str`, by convention the Rust path
//! of the failing function, e.g. `"geom::vector3d::Vec3::unitize"`) so that errors surfaced to
//! callers stay actionable without a backtrace.
//!
//! # Errors in solidcore's own terms (#2615)
//!
//! solidcore has no upstream: its errors are its own. [`SolidError::Failed`] is the
//! error a converted subsystem returns. Its [`Failure`] says what failed in solidcore's
//! terms and never shows a C++ status number, type or symbol:
//!
//! - `operation`: the solidcore path of the failing stage
//!   (`"offset::offset_executive::crossing_loops::resolve_crossing_loops"`);
//! - `reason`: a typed [`Reason`] naming what failed, on which entity, with the key
//!   values (a size, a distance, a gap, a tolerance). Each subsystem's reasons are one
//!   enum in a submodule of this module ([`offset::OffsetFailure`],
//!   [`boolean::BooleanFailure`]), so the taxonomy
//!   stays in one place;
//! - `entity`: the entity the failure is about, in the caller's B-rep where there is one;
//! - `cause`: the error of the stage this failure comes from. Where a caller turns a
//!   stage's failure into a generic one, the stage's error is kept here, so the caller
//!   still sees it (#2511).
//!
//! [`SolidError::kind`] gives every error a stable solidcore [`ErrorKind`] (a number and
//! a name). Callers match on it and on the [`Reason`], never on message text or a
//! status: each reason carries everything a caller needs (the sizes, the entities, the
//! distinctions between cases). [`SolidError::is_port_failure`] tells a solidcore defect
//! or missing port from a failure of the operation on its input (#1452).
//!
//! **Converting a site.** Every failure ends up a named cause, a refusal, or the
//! area's `Defect { why }`: a failure reviewed at its site as the kernel's fault, of class
//! [`ErrorKind::StageFailed`] (127), whose `why` names the step that failed and why that is
//! the kernel's fault. The sites not there yet (phrase causes, bare statuses, and the
//! unreviewed `StageFailed`) are counted per file by test-only scans, and the counts only
//! fall. The conversion guide, with the rules a conversion keeps (first: the site's status
//! stays), is `docs/failure-codes-and-reproduction.md` §6.
//!
//! **Comparison with the pinned C++.** difftest compares each failure with the status
//! the pinned C++ reports for the same input. A failure records that status privately,
//! where it is made (the status depends on the call path, not only on the reason), and
//! [`SolidError::sm_status`] is the one hook that reads it, for difftest (and the FFI
//! side) only. It is not a public field, never part of a message, and not for callers.
//!
//! **Retiring "upstream".** The goal is no [`SolidError::Upstream`] (nor
//! `FilletRefused`) variant and no "upstream status" text in the public API. They are
//! the pre-#2615 shape: subsystems move their sites to [`SolidError::Failed`] one PR at
//! a time (offset first), and the variants go when their last site does. Then
//! `sm_status` and the status numbers here move to a comparison-only module (or to
//! difftest and the FFI), since nothing but the comparison needs them.


pub mod blend;
pub mod boolean;
pub mod curve;
pub mod datum;
pub mod defeature;
pub mod develop;
pub mod dome;
pub mod fill;
pub mod frame_member;
pub mod geom;
pub mod heal;
pub mod intersect;
pub mod mass;
pub mod nurbs;
pub mod offset;
#[cfg(test)]
mod phrase_sites;
pub mod primitive;
pub mod query;

#[cfg(test)]
mod stage_sites;
pub mod surface;
pub mod sweep;
pub mod teeth;
pub mod threads;
pub mod topology;

pub use solidcore_failure::{Bound, ErrorClass, ErrorKind, FailureCode, FitMeasure, Response};

use crate::math::Point3;
use crate::topology::{
    BrepId, EdgeId, EdgeuseId, FaceId, FaceuseId, LoopId, LoopuseId, RegionId, ShellId, VertexId,
    VertexuseId,
};

/// Shorthand for `core::result::Result<T, SolidError>`.
pub type Result<T, E = SolidError> = core::result::Result<T, E>;

/// The value of a call whose failing status upstream ignores: `Some` on success,
/// `None` on failure; unported dependencies, cooperative cancellations, and preparation
/// requests still propagate.
pub fn ignored<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e)
            if e.is_unported_or_cancelled()
                || matches!(e, SolidError::PreparationRequired { .. }) =>
        {
            Err(e)
        }
        Err(_) => Ok(None),
    }
}

/// The value of a call whose failing status upstream handles as an ordinary failure
/// (e.g. a missed ray it retries): `Some` on success, `None` on an error that may stand
/// for an upstream status. Errors with no upstream status propagate, so a port defect
/// cannot pass for that failure: [`SolidError::Unported`], [`SolidError::Cancelled`],
/// [`SolidError::PreparationRequired`], [`SolidError::PortInvariant`] (an owner, handle
/// or identity the port could not resolve) and [`SolidError::NotFound`] (a stale typed
/// id, where upstream follows a pointer).
pub fn native_failure<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_not_certified() => Err(e),
        Err(
            e @ (SolidError::Unported { .. }
            | SolidError::Cancelled { .. }
            | SolidError::OutOfFuel { .. }
            | SolidError::PreparationRequired { .. }
            | SolidError::PortInvariant { .. }
            | SolidError::FaceTrimsUnavailable { .. }
            | SolidError::NotFound { .. }),
        ) => Err(e),
        Err(_) => Ok(None),
    }
}

/// The status of a call upstream ignores: `Ok` for any result but
/// [`SolidError::Unported`], [`SolidError::Cancelled`], or
/// [`SolidError::PreparationRequired`].
pub fn ignore_status<T>(r: Result<T>) -> Result<()> {
    ignored(r).map(|_| ())
}

/// A reference to one topological entity, used as error context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntityRef {
    /// A whole B-rep.
    Brep(BrepId),
    /// A shell.
    Shell(ShellId),
    /// A face.
    Face(FaceId),
    /// A loop (face boundary).
    Loop(LoopId),
    /// An edge.
    Edge(EdgeId),
    /// A vertex.
    Vertex(VertexId),
    /// A region.
    Region(RegionId),
    /// A face use.
    Faceuse(FaceuseId),
    /// A loop use.
    Loopuse(LoopuseId),
    /// An edge use.
    Edgeuse(EdgeuseId),
    /// A vertex use.
    Vertexuse(VertexuseId),
}

impl core::fmt::Display for EntityRef {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Brep(id) => write!(f, "brep {}", id.index()),
            Self::Shell(id) => write!(f, "shell {}", id.index()),
            Self::Face(id) => write!(f, "face {}", id.index()),
            Self::Loop(id) => write!(f, "loop {}", id.index()),
            Self::Edge(id) => write!(f, "edge {}", id.index()),
            Self::Vertex(id) => write!(f, "vertex {}", id.index()),
            Self::Region(id) => write!(f, "region {}", id.index()),
            Self::Faceuse(id) => write!(f, "faceuse {}", id.index()),
            Self::Loopuse(id) => write!(f, "loopuse {}", id.index()),
            Self::Edgeuse(id) => write!(f, "edgeuse {}", id.index()),
            Self::Vertexuse(id) => write!(f, "vertexuse {}", id.index()),
        }
    }
}

/// Errors returned by solidcore operations.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum SolidError {
    /// An argument was out of range, malformed or inconsistent
    /// (upstream `SM_ERR_INVALID_INPUT`).
    #[error("{operation}: invalid input: {reason}")]
    InvalidInput {
        /// Operation that rejected the input.
        operation: &'static str,
        /// Human-readable description of what was wrong.
        reason: &'static str,
    },

    /// Mesh reduction could not certify a triangle as either zero-area or orientable.
    #[error("mesh.reduce: invalid input: numerically uncertain triangle at input index {triangle} (zero-based), vertices {vertices:?}")]
    MeshReductionTriangleUncertain {
        /// Zero-based index in the source's original triangle list.
        triangle: usize,
        /// The triangle's three source vertex indices in input order.
        vertices: [u32; 3],
    },
    /// A zero-area triangle is needed to avoid creating a boundary edge.
    #[error("mesh.reduce: invalid input: removing zero-area triangles would expose a boundary edge at input index {triangle} (zero-based), vertices {vertices:?}")]
    MeshReductionBoundarySeal {
        /// Zero-based index in the source's original triangle list.
        triangle: usize,
        /// The triangle's three source vertex indices in input order.
        vertices: [u32; 3],
    },

    /// A source triangle mesh has invalid edge uses after welding and orientation.
    #[error(
        "mesh must be closed and consistently oriented, with two triangles per edge; found {open} open edges, {nonmanifold} non-manifold edges and {inconsistent} inconsistently oriented edges; first invalid edge joins {start:?} and {end:?}"
    )]
    MeshTopology {
        /// Edges used by just one triangle.
        open: usize,
        /// Edges used by more than two triangles.
        nonmanifold: usize,
        /// Edges used twice in the same direction after orientation.
        inconsistent: usize,
        /// First invalid edge's start in source coordinates.
        start: [f64; 3],
        /// First invalid edge's end in source coordinates.
        end: [f64; 3],
    },

    /// A typed id did not refer to a live entity of the B-rep it was used with.
    #[error("{operation}: {entity} not found")]
    NotFound {
        /// Operation that looked the entity up.
        operation: &'static str,
        /// The missing entity.
        entity: EntityRef,
    },

    /// Geometry was degenerate where a non-degenerate value was required
    /// (zero-length vector, collapsed edge, singular matrix, ...).
    #[error("{operation}: degenerate geometry{}", fmt_entity(*.entity))]
    Degenerate {
        /// Operation that hit the degeneracy.
        operation: &'static str,
        /// Entity involved, when known.
        entity: Option<EntityRef>,
    },

    /// An iterative solver did not converge.
    #[error("{operation}: did not converge after {iterations} iterations")]
    NotConverged {
        /// Operation whose solver failed.
        operation: &'static str,
        /// Iterations performed before giving up.
        iterations: u32,
    },

    /// A region whose side the kernel is unsure of (`SmRegion::IsVoid`'s `UNSURE`), where
    /// the answer depends on whether it is material: refused, never read as material or
    /// void. Not upstream (upstream's `TRUE` test reads `UNSURE` as void); its
    /// [`SolidError::sm_status`] is `None`.
    #[error("{operation}: unsure whether region {} is material", .region.index())]
    UnsureRegion {
        /// Operation that needed the region's side.
        operation: &'static str,
        /// The region.
        region: RegionId,
    },

    /// The operation is not supported for this combination of inputs
    /// (e.g. a geometry type upstream does not handle).
    #[error("{operation}: unsupported: {reason}")]
    Unsupported {
        /// Operation that does not support the input.
        operation: &'static str,
        /// What is unsupported.
        reason: &'static str,
    },

    /// A face's current trims could not be implanted into its surface's cache while its
    /// B-rep is being edited (an open or inconsistent loop), so a point cannot be
    /// classified against the face as it is now. Not upstream, which classifies
    /// against the untrimmed surface then (WR-732, #2503).
    #[error("{operation}: the trims of {entity} cannot be implanted while it is edited")]
    FaceTrimsUnavailable {
        /// Operation that classified against the face.
        operation: &'static str,
        /// The face.
        entity: EntityRef,
    },

    /// An upstream `SM_ERR_*` status with no dedicated variant, kept numerically so
    /// difftests can compare it with the C++ status code.
    #[error("{operation}: upstream status {code}{}", fmt_entity(*.entity))]
    Upstream {
        /// Operation that failed.
        operation: &'static str,
        /// Upstream `SmStatus` value.
        code: i32,
        /// Entity involved, when known.
        entity: Option<EntityRef>,
    },

    /// A port-side invariant or adapter failure with no upstream `SmStatus`: an owner,
    /// handle or identity the port could not resolve where upstream follows a pointer
    /// (e.g. a B-rep cache owner that is not in the source B-rep under the caller's
    /// identities). It signals a caller error or a solidcore defect, never a status an
    /// upstream caller handles, so [`SolidError::sm_status`] is `None`. Code that
    /// treated these as [`SolidError::InvalidInput`] before the variant existed matches
    /// both, so results and difftest statuses are unchanged.
    #[error("{operation}: port invariant: {reason}")]
    PortInvariant {
        /// Operation whose invariant failed.
        operation: &'static str,
        /// What did not hold.
        reason: &'static str,
    },

    /// An operation-local read-only solve needs its mutable caller to prepare geometry.
    /// This control signal is not an unported dependency or a native status.
    #[error("{operation}: geometry preparation required")]
    PreparationRequired {
        /// The read-only operation that must be resumed after preparation.
        operation: &'static str,
    },

    /// The caller's cooperative cancellation check on [`crate::Kernel`] fired.
    ///
    /// Propagates past status-ignoring fallbacks alongside [`SolidError::Unported`], so a
    /// cancelled call never returns a partial or different geometric result.
    #[error("operation cancelled in {operation}")]
    Cancelled {
        /// Operation `path::to::fn` that observed cancellation.
        operation: &'static str,
    },

    /// The operation spent the fuel its caller gave it
    /// ([`crate::kernel::CancelToken::with_fuel`]): a deterministic budget of work units (polls
    /// of the kernel's outer loops), never of time. Propagates wherever
    /// [`SolidError::Cancelled`] does, so an operation out of fuel never returns a partial or
    /// different geometric result; a caller may run it again with more.
    #[error("{operation}: out of fuel: spent {spent} of {limit} work units")]
    OutOfFuel {
        /// Operation `path::to::fn` whose check found the fuel spent.
        operation: &'static str,
        /// The work units spent when it stopped.
        spent: u64,
        /// The work units it was given.
        limit: u64,
    },

    /// A fillet refused as too large, with the largest size that builds it (the fork's
    /// `GetFitRadius`, `GetFitEdge` and
    /// `GetFitKind`, which its capi's `smlib_blend_fit_size` reads, tangency-labs/smlib#79,
    /// WR-696). Returned in place of [`SolidError::Upstream`] with the same `code` (so
    /// [`SolidError::sm_status`] is unchanged) only when the refusal's cause has a size; a
    /// radius law has none. The fillet session's error info holds the reason and comment.
    #[error("{operation}: upstream status {code}: refused; the largest size that builds is {}", .fit.size)]
    FilletRefused {
        /// Operation that failed.
        operation: &'static str,
        /// Upstream `SmStatus` value (`SM_ERR`).
        code: i32,
        /// Entity involved, when known (the [`SolidError::Upstream`]'s).
        entity: Option<EntityRef>,
        /// Why there is no room, when the refusal names it.
        reason: Option<blend::NoRoomReason>,
        /// The largest size that builds: a radius, a factor on two offsets, or a chord
        /// width ([`crate::error::blend::FitKind`]), for the blend of `fit.edge`.
        fit: blend::FitSize<EdgeId>,
    },

    /// A failure in solidcore's own terms: the stage, what failed, the entity and the
    /// key values, and the upstream status it stands for (kept for
    /// [`SolidError::sm_status`], never shown). See [`Failure`] and the module docs.
    #[error(transparent)]
    Failed(Box<Failure>),

    /// A blend refused on one of its edges or corners, with what an application words it
    /// with ([`crate::error::blend::BlendRefusal`]): an edge with no blend, a round
    /// too small to change the part, a blend that cannot end where its edge runs on
    /// tangentially, a setback too short or too long, a corner no setback is certified to
    /// build, a chamfer's angle past the other face. `code` is the status the refusal stood for before it was typed (`SM_ERR_INVALID_INPUT` for an edge with no blend,
    /// `SM_ERR` for the others), so [`SolidError::sm_status`] is unchanged.
    #[error("{operation}: upstream status {code}: refused ({refusal:?})")]
    BlendRefused {
        /// Operation that refused.
        operation: &'static str,
        /// Upstream `SmStatus` value.
        code: i32,
        /// What was refused, and why.
        refusal: blend::BlendRefusal,
    },

    /// A round refused for the room it leaves or takes, with what the refusal found
    /// ([`crate::blend::round_room::RoundRefusal`]): rounds whose result crosses a face's
    /// boundary over itself, or a variable round along a straight edge between planes whose
    /// band does not fit its faces. Not upstream (SolidCraft's checks, made the kernel's).
    /// `code` is the status (`SM_ERR`) so [`SolidError::sm_status`] reads as an ordinary
    /// failure.
    #[error("{operation}: upstream status {code}: refused ({refusal:?})")]
    RoundRefused {
        /// Operation that refused.
        operation: &'static str,
        /// Upstream `SmStatus` value (`SM_ERR`).
        code: i32,
        /// Why, and what it found.
        refusal: crate::blend::round_room::RoundRefusal,
    },

    /// A surface extension refused (not upstream: [`crate::surface::extend`]), naming the
    /// longest distance that works when there is one.
    #[error("{operation}: extension refused ({refusal:?}){}", fmt_size(*.distance))]
    ExtendRefused {
        /// Operation that refused.
        operation: &'static str,
        /// Why.
        refusal: crate::surface::extend::ExtendRefusal,
        /// The longest distance across the side that works, when there is one.
        distance: Option<f64>,
    },

    /// A blend face's definition, read from a record, whose net it does not certify: the net is
    /// not proved within the definition's bound `eps` of S (docs/definitions-and-certificates.md
    /// §4.5), so the face is refused, never kept with a larger bound. Not upstream; its
    /// [`SolidError::sm_status`] is `None`.
    #[error("{operation}: the definition of {face} does not certify its net within {eps}")]
    DefinitionNotCertified {
        /// Operation that read the definition.
        operation: &'static str,
        /// The face.
        face: EntityRef,
        /// The bound ε the definition states.
        eps: f64,
    },

    /// The operation needs an upstream routine whose unit is not ported yet (a
    /// plan back-edge). Returned instead of panicking or faking a result; every
    /// site carries a `// UNPORTED(<unit id>): <C++ symbol>` comment so the
    /// target unit's porter can wire it up. difftest classifies a case whose Rust
    /// side returns this as *deferred* (neither pass nor fail). See `AGENTS.md`
    /// section 4a.
    #[error("unported: upstream `{upstream}` (unit {unit}) is not ported yet")]
    Unported {
        /// Upstream C++ symbol that would be called (e.g. `"SmCurve::Evaluate"`).
        upstream: &'static str,
        /// Plan unit id that will port it (e.g. `"geom.curve"`).
        unit: &'static str,
    },
}

// ---- SmStatus codes -------------------------------------------------------------------
//
// The one definition of every `SmStatus` number; other modules re-export or `use` these.
// The values are pinned against `SmMessages.h` by `tests::status_codes_match_upstream`.

/// Upstream `SmStatus` value `SM_SUCCESS` (`1000L`, `SmMessages.h`): success: the status every `SE`/`SER` macro tests against. No [`SolidError`] carries it; it is the status of a curve drop's outcome `DropOutcome::Dropped`.
pub const SM_SUCCESS: i32 = 1000;

/// Upstream `SmStatus` value `SM_ERR` (`1001L`, `SmMessages.h`): generic failure.
pub const SM_ERR: i32 = 1001;

/// Upstream `SmStatus` value `SM_ERR_OUT_OF_MEMORY` (`1002L`, `SmMessages.h`): an allocation failed (where an `SM_API` wrapper returns it for an output array that cannot grow).
pub const SM_ERR_OUT_OF_MEMORY: i32 = 1002;

/// Upstream `SmStatus` value `SM_ERR_UNKNOWN` (`1003L`, `SmMessages.h`): unknown error (`ERR_MSG`).
pub const SM_ERR_UNKNOWN: i32 = 1003;

/// Upstream `SmStatus` value `SM_ERR_FATAL` (`1004L`, `SmMessages.h`): fatal error.
pub const SM_ERR_FATAL: i32 = 1004;

/// Upstream `SmStatus` value `SM_ERR_ASSERT_FAILURE` (`1005L`, `SmMessages.h`): an assertion failed (`AE`/`AER`/`AERN`).
pub const SM_ERR_ASSERT_FAILURE: i32 = 1005;

/// Upstream `SmStatus` value `SM_ERR_NULL_POINTER` (`1006L`, `SmMessages.h`): a `NULL` pointer (`NER`).
pub const SM_ERR_NULL_POINTER: i32 = 1006;

/// Upstream `SmStatus` value `SM_ERR_INVALID_INPUT` (`1007L`, `SmMessages.h`): invalid input. Its usual mapping is [`SolidError::InvalidInput`]; it is carried by [`SolidError::Upstream`] where a function returns it as a status that callers ignore.
pub const SM_ERR_INVALID_INPUT: i32 = 1007;

/// Upstream `SmStatus` value `SM_ERR_NON_NULL_OUTPUT_POINTER` (`1008L`, `SmMessages.h`): an output pointer that should be `NULL` is not.
pub const SM_ERR_NON_NULL_OUTPUT_POINTER: i32 = 1008;

/// Upstream `SmStatus` value `SM_ERR_ASSERTVALID_FAILURE` (`1010L`, `SmMessages.h`): an `AssertValid` check failed.
pub const SM_ERR_ASSERTVALID_FAILURE: i32 = 1010;

/// Upstream `SmStatus` value `SM_ERR_OUTSIDE_OF_DOMAIN` (`1020L`, `SmMessages.h`): a parameter outside the domain.
pub const SM_ERR_OUTSIDE_OF_DOMAIN: i32 = 1020;

/// Upstream `SmStatus` value `SM_ERR_NOT_WITHIN_TOLERANCE` (`1021L`, `SmMessages.h`): a result not within tolerance.
pub const SM_ERR_NOT_WITHIN_TOLERANCE: i32 = 1021;

/// Upstream `SmStatus` value `SM_ERR_NOT_CONVERGING` (`1022L`, `SmMessages.h`): an iteration did not converge.
pub const SM_ERR_NOT_CONVERGING: i32 = 1022;

/// Upstream `SmStatus` value `SM_ERR_WARNING` (`1023L`, `SmMessages.h`): a warning (`WARN`).
pub const SM_ERR_WARNING: i32 = 1023;

/// Upstream `SmStatus` value `SM_ERR_MESSAGE` (`1024L`, `SmMessages.h`): a message (`MSG`).
pub const SM_ERR_MESSAGE: i32 = 1024;

/// Upstream `SmStatus` value `SM_ERR_AXIS_INSIDE_FACE` (`1025L`, `SmMessages.h`): a revolution axis inside the face.
pub const SM_ERR_AXIS_INSIDE_FACE: i32 = 1025;

/// Upstream `SmStatus` value `SM_ERR_LICENSE_EXPIRED` (`1026L`, `SmMessages.h`): the licence expired.
pub const SM_ERR_LICENSE_EXPIRED: i32 = 1026;

/// Upstream `SmStatus` value `SM_ERR_BAD_INTERSECTIONS` (`1027L`, `SmMessages.h`): bad intersections.
pub const SM_ERR_BAD_INTERSECTIONS: i32 = 1027;

/// Upstream `SmStatus` value `SM_ERR_BAD_COINCIDENT_VERTICES` (`1028L`, `SmMessages.h`): bad coincident vertices.
pub const SM_ERR_BAD_COINCIDENT_VERTICES: i32 = 1028;

/// Upstream `SmStatus` value `SM_ERR_BAD_SURFACE_POINT` (`1030L`, `SmMessages.h`): a bad surface point.
pub const SM_ERR_BAD_SURFACE_POINT: i32 = 1030;

/// Upstream `SmStatus` value `SM_ERR_BAD_TANGENT_DROP` (`1032L`, `SmMessages.h`): a bad tangent drop.
pub const SM_ERR_BAD_TANGENT_DROP: i32 = 1032;

/// Upstream `SmStatus` value `SM_ERR_DEGENERATE_SURFACE` (`1034L`, `SmMessages.h`): a degenerate surface.
pub const SM_ERR_DEGENERATE_SURFACE: i32 = 1034;

/// Upstream `SmStatus` value `SM_ERR_BAD_FIND_DEGEN_PARAM` (`1036L`, `SmMessages.h`): a degenerate parameter could not be found.
pub const SM_ERR_BAD_FIND_DEGEN_PARAM: i32 = 1036;

/// Upstream `SmStatus` value `SM_ERR_METHOD_FAILURE_QUITING` (`1038L`, `SmMessages.h`): a method failed; quitting.
pub const SM_ERR_METHOD_FAILURE_QUITING: i32 = 1038;

/// Upstream `SmStatus` value `SM_ERR_NOTYET_HEAL_FACE` (`1040L`, `SmMessages.h`): a face not healed yet.
pub const SM_ERR_NOTYET_HEAL_FACE: i32 = 1040;

/// Upstream `SmStatus` value `SM_ERR_TESS_FAIL_FACE` (`1041L`, `SmMessages.h`): face tessellation failed.
pub const SM_ERR_TESS_FAIL_FACE: i32 = 1041;

/// SMLib fork status `SM_ERR_OFFSET_WALLS_TOUCH` (tangency-labs/smlib a759622,
/// `SmMessages.h`; not in the pinned upstream), as carried by [`SolidError::Upstream`]:
/// an offset (a shell, a solid offset) whose walls would meet, because loops of an offset
/// face touch without crossing.
pub const SM_ERR_OFFSET_WALLS_TOUCH: i32 = 1042;

/// SMLib fork status `SM_ERR_OFFSET_EDGE_VANISHES` (tangency-labs/smlib 34318f4,
/// `SmMessages.h`; not in the pinned upstream), as carried by [`SolidError::Upstream`]:
/// an offset moves a vertex along an edge to or past the edge's other end, a change of
/// topology it does not make, so the operation is refused. Test for it with
/// [`SolidError::is_offset_edge_vanishes`].
pub const SM_ERR_OFFSET_EDGE_VANISHES: i32 = 1043;

// ---- SmBoolean values (`SmTypes.h`) ---------------------------------------------------

/// `TRUE` (`1`, `SmTypes.h`) of an `SmBoolean`, such as `SmShell::IsInnerShellOf` returns.
pub const SM_TRUE: i32 = 1;

/// `FALSE` (`0`, `SmTypes.h`) of an `SmBoolean`. Not a valid `SmStatus`.
pub const SM_FALSE: i32 = 0;

/// `UNSURE` (`2`, `SmTypes.h`) of an `SmBoolean`: undecided.
pub const SM_UNSURE: i32 = 2;

fn fmt_entity(entity: Option<EntityRef>) -> String {
    entity.map_or_else(String::new, |e| format!(" at {e}"))
}

/// An edge of the caller's body (the target an operation edits), as a failure's [`Site`]
/// names it. Built only by the mapping from an operation's own objects to the caller's
/// body (for the blend, `OfFilletObject::of_fillet_object`, the mapping the fillet session's
/// `fit_size` uses; for offsets, the executive's provenance, `OffsetExecutive::original_edge`), so an id of an intermediate body cannot be named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TargetEdge(EdgeId);

/// A face of the caller's body, as a failure's [`Site`] names it (see [`TargetEdge`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TargetFace(FaceId);

/// A vertex of the caller's body, as a failure's [`Site`] names it (see [`TargetEdge`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TargetVertex(VertexId);

impl TargetEdge {
    /// The edge `edge` of the caller's body, named by an operation that works on that body
    /// itself (a weld bead's refusal, #15129).
    #[must_use]
    pub const fn of_target(edge: EdgeId) -> Self {
        Self(edge)
    }

    /// The edge's id in the caller's body.
    #[must_use]
    pub const fn id(self) -> EdgeId {
        self.0
    }
}

impl TargetFace {
    /// The face's id in the caller's body.
    #[must_use]
    pub const fn id(self) -> FaceId {
        self.0
    }

    /// The face `face` of the caller's body, named by an operation that works on that body
    /// itself (a weld bead's refusal, #15129).
    #[must_use]
    pub const fn of_target(face: FaceId) -> Self {
        Self(face)
    }
}

impl TargetVertex {
    /// The vertex `vertex` of the caller's body, named by an operation that works on that
    /// body itself (a weld bead's refusal, #15129).
    #[must_use]
    pub const fn of_target(vertex: VertexId) -> Self {
        Self(vertex)
    }

    /// The vertex's id in the caller's body.
    #[must_use]
    pub const fn id(self) -> VertexId {
        self.0
    }
}

/// Where a failure is, on the caller's body: the edge, face and vertex it is about and a
/// point, each when known. Every area's [`Failure`] carries one. Only entities of the
/// caller's body are named (the typed ids are built only by the mapping to it); a failure on
/// an intermediate body carries a point. Lists (rounds that cross, edges that overflow) stay
/// in the cause.
///
/// Filling a site never changes an outcome: no decision of the kernel reads it.
/// [`Site::or`] and [`SolidError::or_at`] fill its empty slots on the way up and never
/// overwrite one.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct Site {
    /// The edge of the caller's body the failure is about.
    pub edge: Option<TargetEdge>,
    /// The face of the caller's body the failure is about.
    pub face: Option<TargetFace>,
    /// The vertex of the caller's body the failure is about.
    pub vertex: Option<TargetVertex>,
    /// The point where the failure is.
    pub at: Option<Point3>,
}

impl Site {
    /// A site at `edge`.
    #[must_use]
    pub fn edge(edge: TargetEdge) -> Self {
        Self {
            edge: Some(edge),
            ..Self::default()
        }
    }

    /// A site at `face`.
    #[must_use]
    pub fn face(face: TargetFace) -> Self {
        Self {
            face: Some(face),
            ..Self::default()
        }
    }

    /// A site at `vertex`.
    #[must_use]
    pub fn vertex(vertex: TargetVertex) -> Self {
        Self {
            vertex: Some(vertex),
            ..Self::default()
        }
    }

    /// A site at the point `at`.
    #[must_use]
    pub fn point(at: Point3) -> Self {
        Self {
            at: Some(at),
            ..Self::default()
        }
    }

    /// True when the site names nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edge.is_none() && self.face.is_none() && self.vertex.is_none() && self.at.is_none()
    }

    /// This site with its empty slots filled from `other`: a slot already set is kept.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        Self {
            edge: self.edge.or(other.edge),
            face: self.face.or(other.face),
            vertex: self.vertex.or(other.vertex),
            at: self.at.or(other.at),
        }
    }
}

impl core::fmt::Display for Site {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut parts = Vec::new();
        if let Some(e) = self.edge {
            parts.push(format!("edge {}", e.id().index()));
        }
        if let Some(face) = self.face {
            parts.push(format!("face {}", face.id().index()));
        }
        if let Some(v) = self.vertex {
            parts.push(format!("vertex {}", v.id().index()));
        }
        if let Some(p) = self.at {
            parts.push(format!("({}, {}, {})", p.x, p.y, p.z));
        }
        f.write_str(&parts.join(", "))
    }
}

/// The size that builds where a refusal computed one ([`solidcore_failure::Fit`]), for the
/// blend of an edge of the caller's body.
pub type Fit = solidcore_failure::Fit<TargetEdge>;

/// What to do about a failure ([`solidcore_failure::Remedy`], [`Failure::remedy`]), naming
/// the edges of the caller's body.
pub type Remedy = solidcore_failure::Remedy<TargetEdge>;

/// The part of the input to change ([`solidcore_failure::InputChange`]), naming the edges of
/// the caller's body.
pub type InputChange = solidcore_failure::InputChange<TargetEdge>;

/// Where a [`Failure`] was built in solidcore's source (`#[track_caller]`): a diagnostic, so
/// a reported defect can be traced without a debugger. It is compile-time data (file, line,
/// column), so deterministic and wasm-safe; it is not part of what failed, so two failures
/// that differ only in it are equal, and no message (nor any golden) shows it.
#[derive(Clone, Copy)]
pub struct Origin(&'static core::panic::Location<'static>);

impl Origin {
    /// The source file the failure was built in.
    #[must_use]
    pub fn file(self) -> &'static str {
        self.0.file()
    }

    /// The line it was built on.
    #[must_use]
    pub fn line(self) -> u32 {
        self.0.line()
    }
}

impl PartialEq for Origin {
    /// Always true: where a failure was built is not part of what failed.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl core::fmt::Debug for Origin {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}:{}", self.0.file(), self.0.line())
    }
}

/// A failure in solidcore's own terms, carried by [`SolidError::Failed`]: the record every
/// area returns.
///
/// Build one with [`Failure::new`] and its `at` and `caused_by` methods, then make it a
/// [`SolidError`] with [`Failure::into_error`]. Its message is
/// `"{operation}: {reason}"`, followed by the site and the fit (or that no size builds) when
/// known and `"; caused by {cause}"` when it keeps the error of the stage it comes from, then
/// `"; {what}: {retry}"` when a retry that ran after it was refused too ([`Failure::retry`]).
/// The cause is also its [`std::error::Error::source`].
///
/// Its class is [`Failure::kind`], derived from the reason, so class and cause cannot
/// disagree. It also records, privately, the status the pinned C++ reports for the same
/// failure, so that difftest and the goldens can compare the two
/// ([`SolidError::sm_status`], the comparison hook). That number is not part of the
/// failure's public fields or its message.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Failure {
    /// The solidcore path of the failing stage (e.g.
    /// `"offset::offset_executive::p2::refuse_singular_or_folding_offset"`).
    pub operation: &'static str,
    /// What failed: the cause, typed, with the numbers the check computed.
    pub reason: Reason,
    /// Where it failed, on the caller's body ([`Site`]).
    pub site: Site,
    /// The size that builds, where the check computed one: finite and positive
    /// ([`Fit::names_a_size`]). Set it with [`Failure::with_fit`] or [`Failure::set_fit`].
    pub fit: Option<Fit>,
    /// What the check sizes, where it found that no size builds (then `fit` is `None`): a
    /// weld bead's leg on a face narrower than the smallest leg the body builds, a sagitta
    /// whose bound is not above 0, a fillet corner's radius whose join rail's margin leaves
    /// none. Set by [`Failure::with_fit`] and [`Failure::set_fit`] from
    /// a fit that names no size.
    pub none_builds: Option<FitMeasure>,
    /// The error of the stage this failure comes from, kept where a caller reports a
    /// stage's failure as its own, generic one (#2511).
    pub cause: Option<SolidError>,
    /// The refusal of a retry that ran after this failure, with the phrase that names the
    /// retry (e.g. "with the seams turned clear"): shown after the failure's message so a
    /// reader sees how far the retry got (#22792). It is not a cause: no decision reads it,
    /// and the failure's reason, class and status stay this failure's own.
    pub retry: Option<(&'static str, SolidError)>,
    /// The entity a site not yet moved onto [`Failure::site`] names, untyped (its body is
    /// not known to be the caller's): read through [`SolidError::entity`], and by the
    /// decisions that read it before the record existed. [`SolidError::or_at`] never
    /// writes it, so no outcome depends on filling a site. It goes as the sites move onto
    /// [`Failure::site`].
    pub entity: Option<EntityRef>,
    /// The status the pinned C++ reports for this failure: a comparison detail, read
    /// only through [`SolidError::sm_status`]. It is recorded where the failure is made
    /// because it depends on the call path, not only on the reason (a refusal the C++
    /// passes on keeps its own status; after a generic collapse it is `SM_ERR`).
    pub(crate) status: i32,
    /// Where the failure was built ([`Origin`]).
    pub(crate) origin: Origin,
}

impl Failure {
    /// A failure of `operation` for `reason`, with the reason's entity and status, an empty
    /// site, no fit and no cause, built here ([`Failure::origin`]).
    #[must_use]
    #[track_caller]
    pub fn new(operation: &'static str, reason: impl Into<Reason>) -> Self {
        let reason = reason.into();
        Self {
            operation,
            entity: reason.entity(),
            status: reason.comparison_status(),
            reason,
            site: Site::default(),
            fit: None,
            none_builds: None,
            cause: None,
            retry: None,
            origin: Origin(core::panic::Location::caller()),
        }
    }

    /// The same failure about `entity`, untyped (a site not yet moved onto
    /// [`Failure::site`]; see [`SolidError::entity`]).
    #[must_use]
    pub fn at(mut self, entity: EntityRef) -> Self {
        self.entity = Some(entity);
        self
    }

    /// The same failure with the empty slots of its site filled from `site`: a slot
    /// already set is kept, and nothing else changes.
    #[must_use]
    pub fn or_at(mut self, site: Site) -> Self {
        self.site = self.site.or(site);
        self
    }

    /// The same failure with `fit`, the size that builds ([`Failure::set_fit`]).
    #[must_use]
    pub fn with_fit(mut self, fit: Fit) -> Self {
        self.set_fit(fit);
        self
    }

    /// Sets `fit` as the size that builds where it names a size ([`Fit::names_a_size`]).
    /// Where it names none (0, as a check that finds no size builds bounds the sizes, or a
    /// size not finite), the failure has no fit and says that no size of `fit`'s measure
    /// builds ([`Failure::none_builds`]).
    pub fn set_fit(&mut self, fit: Fit) {
        if fit.names_a_size() {
            self.fit = Some(fit);
            self.none_builds = None;
        } else {
            self.fit = None;
            self.none_builds = Some(fit.measure);
        }
    }

    /// The same failure, with `status` as the one the pinned C++ reports for it (a
    /// comparison detail, for a failure whose phrase is not a typed reason).
    #[must_use]
    pub fn with_status(mut self, status: i32) -> Self {
        self.status = status;
        self
    }

    /// The failure's stable [`ErrorKind`]: its class, a function of the cause alone. The
    /// status it is recorded with ([`SolidError::sm_status`]) does not change it.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.reason.kind()
    }

    /// What to do about this failure ([`ErrorKind::remedy`]), derived and never stored. The
    /// error that decides the failure's class decides its remedy too, with that error's own
    /// fit: the deepest classed error in the chain of its causes, as for
    /// [`SolidError::is_defect`] and [`SolidError::sized`], so a stage failure kept over a
    /// refusal has the refusal's remedy. With no classed cause it is the remedy of the
    /// failure's own kind and fit.
    #[must_use]
    pub fn remedy(&self) -> Option<Remedy> {
        let (kind, fit, none_builds) = match self.cause.as_ref().and_then(SolidError::deciding) {
            Some(cause) => (cause.kind(), cause.fit(), cause.none_builds()),
            None => (self.kind(), self.fit, self.none_builds),
        };
        match none_builds {
            Some(_) => kind.remedy_where_none_builds(),
            None => kind.remedy(fit),
        }
    }

    /// The entity a site not yet moved onto [`Failure::site`] names (see
    /// [`SolidError::entity`]).
    #[must_use]
    pub fn entity(&self) -> Option<EntityRef> {
        self.entity
    }

    /// Where in solidcore's source the failure was built (a diagnostic: never in a message).
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The same failure, keeping `cause`, the error of the stage it comes from.
    #[must_use]
    pub fn caused_by(mut self, cause: SolidError) -> Self {
        self.cause = Some(cause);
        self
    }

    /// The [`SolidError::Failed`] of this failure. (Not a `From` impl: a second
    /// `From` for [`SolidError`] would make `?` in closures ambiguous.)
    #[must_use]
    pub fn into_error(self) -> SolidError {
        SolidError::Failed(Box::new(self))
    }
}

impl core::fmt::Display for Failure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.operation, self.reason)?;
        // a reason that names no entity of its own is followed by the failure's
        let names_none = match &self.reason {
            Reason::Failed(_) | Reason::Topology(_) | Reason::Blend(_) => true,
            Reason::Offset(o) => o.replaces_upstream_status(),
            _ => false,
        };
        if let (true, Some(entity)) = (names_none, self.entity) {
            write!(f, " ({entity})")?;
        }
        if !self.site.is_empty() {
            write!(f, " at {}", self.site)?;
        }
        if let Some(fit) = self.fit {
            write!(
                f,
                "; the {} that builds is {}",
                fit.measure.name(),
                fit.size
            )?;
        } else if let Some(measure) = self.none_builds {
            // worded as when a fit of 0 said it
            write!(f, "; the {} that builds is 0", measure.name())?;
        }
        if let Some(cause) = &self.cause {
            write!(f, "; caused by {cause}")?;
        }
        if let Some((what, retry)) = &self.retry {
            write!(f, "; {what}: {retry}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Failure {
    /// The error of the stage this failure comes from ([`Failure::cause`]).
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_ref()
            .map(|c| c as &(dyn std::error::Error + 'static))
    }
}

/// What a plane section whose curves do not join into closed loops is called
/// ([`intersect::IntersectFailure::SectionNotClosed`], sited at the point where the loop stays
/// open, #25109). Tab and Slot's plate contact refuses with it; solidcore-ops reads it as its own
/// `SectionOpen`.
pub const OPEN_SECTION: &str = "a section that does not close";

/// What failed, in solidcore's terms: one variant per subsystem whose errors are
/// described, plus [`Reason::Failed`] for a stage whose failure is described by a phrase.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Reason {
    /// A stage failed, as the phrase says (e.g. "the offset could not be built"). Its
    /// status is `SM_ERR` unless the failure says otherwise; its cause, when kept, says
    /// why.
    Failed(&'static str),
    /// An offset, shell, thicken or local operation refused.
    Offset(offset::OffsetFailure),
    /// A NURBS routine failed.
    Nurbs(nurbs::NurbsFailure),
    /// A Boolean operation failed.
    Boolean(boolean::BooleanFailure),
    /// A defeature kept a feature on its base: its patch is not built (#3218).
    Defeature(defeature::DefeatureFailure),
    /// An intersection or classification failed.
    Intersect(intersect::IntersectFailure),
    /// A primitive, extrusion, revolution, skin or taper failed.
    Primitive(primitive::PrimitiveFailure),
    /// A sweep or loft refused (#3140).
    Sweep(sweep::SweepFailure),
    /// A mass-property integration or enclosure computation failed.
    Mass(mass::MassFailure),
    /// A healing or stitching step failed.
    Heal(heal::HealFailure),
    /// A geometry utility (linear algebra, transforms, boxes, solvers, tolerances,
    /// attributes) failed.
    Geom(geom::GeomFailure),
    /// A curve query refused (#3184).
    Curve(curve::CurveFailure),
    /// A datum construction refused ([`datum::DatumFailure`]).
    Datum(datum::DatumFailure),
    /// A development refused ([`develop::DevelopFailure`]).
    Develop(develop::DevelopFailure),
    /// A query failed.
    Query(query::QueryFailure),
    /// A topology routine failed.
    Topology(topology::TopologyFailure),
    /// A surface routine failed.
    Surface(surface::SurfaceFailure),
    /// A blend routine failed.
    Blend(blend::BlendFailure),
    /// A channel fill cannot be built as asked (`prism::fill`; not upstream, #18500).
    Fill(fill::FillFailure),
    /// A tooth outline, fit or shaft-spline plan refused (`solidcraft_feature_shaft_spline`).
    Teeth(teeth::TeethFailure),
    /// A screw thread, its size, class or tap drill refused (`crate::threads`).
    Threads(threads::ThreadFailure),
    /// A blend certificate's feet box runs past a support's net in a direction the
    /// support's kind does not continue (not upstream, tangency-labs/solidcraft#14284):
    /// support `support` (0 or 1) over the leader's piece `s`, the box `uv` against the net's
    /// `domain` (each `[[u_lo, u_hi], [v_lo, v_hi]]`). Nothing past the net is the face
    /// there, so the piece is refused, never assumed.
    FootPastDomainEnd {
        /// Which support.
        support: usize,
        /// The leader's piece the feet were enclosed over.
        s: [f64; 2],
        /// The feet's box on that support.
        uv: [[f64; 2]; 2],
        /// The support net's domain.
        domain: [[f64; 2]; 2],
    },
    /// An intersection edge whose end is continued to its vertex would leave its faces: the
    /// continued span, `gap` long at its end, lies up to `bound` (certified) off them,
    /// past the `tolerance` it must stay within (not upstream, #3062).
    EdgeOffItsFaces {
        /// How far the edge's end lay from its vertex.
        gap: f64,
        /// The certified bound of the continued span's distance from its faces.
        bound: f64,
        /// The tolerance it must stay within.
        tolerance: f64,
    },
}

impl Reason {
    /// The entity the reason names, if any.
    #[must_use]
    pub fn entity(&self) -> Option<EntityRef> {
        match self {
            Self::Failed(_)
            | Self::Nurbs(_)
            | Self::Defeature(_)
            | Self::Fill(_)
            | Self::Intersect(_)
            | Self::Primitive(_)
            | Self::Sweep(_)
            | Self::Mass(_)
            | Self::Heal(_)
            | Self::Geom(_)
            | Self::Curve(_)
            | Self::Datum(_)
            | Self::Develop(_)
            | Self::Query(_)
            | Self::Topology(_)
            | Self::Surface(_)
            | Self::Teeth(_)
            | Self::Threads(_)
            | Self::FootPastDomainEnd { .. }
            | Self::EdgeOffItsFaces { .. } => None,
            Self::Blend(b) => b.entity(),
            Self::Offset(o) => o.entity(),
            Self::Boolean(b) => b.entity(),
        }
    }

    /// The status the C++ reports for the reason unless the failure says otherwise (a
    /// comparison detail).
    pub(crate) fn comparison_status(&self) -> i32 {
        match self {
            Self::Failed(_) | Self::FootPastDomainEnd { .. } | Self::EdgeOffItsFaces { .. } => {
                SM_ERR
            }
            Self::Offset(o) => o.comparison_status(),
            Self::Nurbs(n) => n.comparison_status(),
            Self::Boolean(b) => b.comparison_status(),
            Self::Defeature(d) => d.comparison_status(),
            Self::Intersect(i) => i.comparison_status(),
            Self::Primitive(p) => p.comparison_status(),
            Self::Sweep(w) => w.comparison_status(),
            Self::Mass(m) => m.comparison_status(),
            Self::Heal(h) => h.comparison_status(),
            Self::Geom(g) => g.comparison_status(),
            Self::Curve(c) => c.comparison_status(),
            Self::Datum(d) => d.comparison_status(),
            Self::Develop(d) => d.comparison_status(),
            Self::Query(q) => q.comparison_status(),
            Self::Topology(t) => t.comparison_status(),
            Self::Surface(s) => s.comparison_status(),
            Self::Blend(b) => b.comparison_status(),
            Self::Fill(w) => w.comparison_status(),
            Self::Teeth(t) => t.comparison_status(),
            Self::Threads(t) => t.comparison_status(),
        }
    }

    /// The reason's stable [`ErrorKind`]: [`Failure::kind`] of every failure with this
    /// cause, whatever status it is recorded with. A [`Reason::Failed`] is
    /// [`ErrorKind::Failed`], the kind of the `SM_ERR` its one library constructor
    /// (`SolidError::failed_after`) records.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Failed(_) => ErrorKind::Failed,
            Self::FootPastDomainEnd { .. } => ErrorKind::OutsideDomain,
            Self::EdgeOffItsFaces { .. } => ErrorKind::NotWithinTolerance,
            Self::Offset(o) => o.kind(),
            Self::Nurbs(n) => n.kind(),
            Self::Boolean(b) => b.kind(),
            Self::Defeature(d) => d.kind(),
            Self::Intersect(i) => i.kind(),
            Self::Primitive(p) => p.kind(),
            Self::Sweep(w) => w.kind(),
            Self::Mass(m) => m.kind(),
            Self::Heal(h) => h.kind(),
            Self::Geom(g) => g.kind(),
            Self::Curve(c) => c.kind(),
            Self::Datum(d) => d.kind(),
            Self::Develop(d) => d.kind(),
            Self::Query(q) => q.kind(),
            Self::Topology(t) => t.kind(),
            Self::Surface(s) => s.kind(),
            Self::Blend(b) => b.class(),
            Self::Fill(w) => w.kind(),
            Self::Teeth(t) => t.kind(),
            Self::Threads(t) => t.kind(),
        }
    }
}

impl core::fmt::Display for Reason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Failed(what) => f.write_str(what),
            Self::EdgeOffItsFaces {
                gap,
                bound,
                tolerance,
            } => write!(
                f,
                "an intersection edge continued {gap:e} to its vertex would lie up to {bound:e} off its faces, past their tolerance {tolerance:e}"
            ),
            Self::Offset(o) => o.fmt(f),
            Self::Nurbs(n) => n.fmt(f),
            Self::Boolean(b) => b.fmt(f),
            Self::Defeature(d) => d.fmt(f),
            Self::Intersect(i) => i.fmt(f),
            Self::Primitive(p) => p.fmt(f),
            Self::Sweep(w) => w.fmt(f),
            Self::Mass(m) => m.fmt(f),
            Self::Heal(h) => h.fmt(f),
            Self::Geom(g) => g.fmt(f),
            Self::Curve(c) => c.fmt(f),
            Self::Datum(d) => d.fmt(f),
            Self::Develop(d) => d.fmt(f),
            Self::Query(q) => q.fmt(f),
            Self::Topology(t) => t.fmt(f),
            Self::Surface(s) => s.fmt(f),
            Self::Blend(b) => b.fmt(f),
            Self::Fill(w) => w.fmt(f),
            Self::Teeth(t) => t.fmt(f),
            Self::Threads(t) => t.fmt(f),
            Self::FootPastDomainEnd {
                support,
                s,
                uv,
                domain,
            } => write!(
                f,
                "a foot past its face's domain end: support {support} over the piece s in [{}, {}], its box u [{}, {}] v [{}, {}] past the net's domain u [{}, {}] v [{}, {}], in a direction its kind does not continue",
                s[0], s[1], uv[0][0], uv[0][1], uv[1][0], uv[1][1], domain[0][0], domain[0][1], domain[1][0], domain[1][1]
            ),
        }
    }
}

impl From<boolean::BooleanFailure> for Reason {
    fn from(b: boolean::BooleanFailure) -> Self {
        Self::Boolean(b)
    }
}

impl From<nurbs::NurbsFailure> for Reason {
    fn from(n: nurbs::NurbsFailure) -> Self {
        Self::Nurbs(n)
    }
}

impl From<fill::FillFailure> for Reason {
    fn from(w: fill::FillFailure) -> Self {
        Self::Fill(w)
    }
}

impl From<datum::DatumFailure> for Reason {
    fn from(d: datum::DatumFailure) -> Self {
        Self::Datum(d)
    }
}

impl From<develop::DevelopFailure> for Reason {
    fn from(d: develop::DevelopFailure) -> Self {
        Self::Develop(d)
    }
}

impl From<defeature::DefeatureFailure> for Reason {
    fn from(d: defeature::DefeatureFailure) -> Self {
        Self::Defeature(d)
    }
}

impl From<intersect::IntersectFailure> for Reason {
    fn from(i: intersect::IntersectFailure) -> Self {
        Self::Intersect(i)
    }
}

impl From<primitive::PrimitiveFailure> for Reason {
    fn from(p: primitive::PrimitiveFailure) -> Self {
        Self::Primitive(p)
    }
}

impl From<mass::MassFailure> for Reason {
    fn from(m: mass::MassFailure) -> Self {
        Self::Mass(m)
    }
}

impl From<heal::HealFailure> for Reason {
    fn from(h: heal::HealFailure) -> Self {
        Self::Heal(h)
    }
}

impl From<geom::GeomFailure> for Reason {
    fn from(g: geom::GeomFailure) -> Self {
        Self::Geom(g)
    }
}

impl From<offset::OffsetFailure> for Reason {
    fn from(o: offset::OffsetFailure) -> Self {
        Self::Offset(o)
    }
}

impl From<sweep::SweepFailure> for Reason {
    fn from(w: sweep::SweepFailure) -> Self {
        Self::Sweep(w)
    }
}

impl From<curve::CurveFailure> for Reason {
    fn from(c: curve::CurveFailure) -> Self {
        Self::Curve(c)
    }
}

impl From<query::QueryFailure> for Reason {
    fn from(q: query::QueryFailure) -> Self {
        Self::Query(q)
    }
}

impl From<topology::TopologyFailure> for Reason {
    fn from(t: topology::TopologyFailure) -> Self {
        Self::Topology(t)
    }
}

impl From<surface::SurfaceFailure> for Reason {
    fn from(s: surface::SurfaceFailure) -> Self {
        Self::Surface(s)
    }
}

impl From<blend::BlendFailure> for Reason {
    fn from(b: blend::BlendFailure) -> Self {
        Self::Blend(b)
    }
}

impl From<teeth::TeethFailure> for Reason {
    fn from(t: teeth::TeethFailure) -> Self {
        Self::Teeth(t)
    }
}

impl From<threads::ThreadFailure> for Reason {
    fn from(t: threads::ThreadFailure) -> Self {
        Self::Threads(t)
    }
}

/// The kind of an error that carries only a C++ status ([`SolidError::Upstream`],
/// until it is retired): the status's kind where solidcore has one for it,
/// [`ErrorKind::Failed`] otherwise. The kernel's, not a method of [`ErrorKind`]: the shared
/// crate the kind lives in holds no status numbers.
pub const fn kind_of_status(status: i32) -> ErrorKind {
    match status {
        SM_ERR_INVALID_INPUT => ErrorKind::InvalidInput,
        SM_ERR_NULL_POINTER => ErrorKind::Missing,
        SM_ERR_OUTSIDE_OF_DOMAIN => ErrorKind::OutsideDomain,
        SM_ERR_NOT_WITHIN_TOLERANCE => ErrorKind::NotWithinTolerance,
        SM_ERR_NOT_CONVERGING => ErrorKind::NotConverged,
        SM_ERR_OFFSET_WALLS_TOUCH => ErrorKind::OffsetWallsTouch,
        SM_ERR_OFFSET_EDGE_VANISHES => ErrorKind::OffsetEdgeVanishes,
        _ => ErrorKind::Failed,
    }
}

/// The largest size (a distance) that works, as a refusal's message ends with it, when there
/// is one.
fn fmt_size(size: Option<f64>) -> String {
    size.map_or_else(String::new, |s| {
        format!("; the largest size that works is {s}")
    })
}

impl SolidError {
    /// [`SolidError::Failed`] of `operation` for `reason`: the reason's entity and status, an
    /// empty site, no fit and no cause, built at the caller ([`Failure::origin`]). Shorthand
    /// for [`Failure::new`] followed by [`Failure::into_error`].
    #[must_use]
    #[track_caller]
    pub fn new(operation: &'static str, reason: impl Into<Reason>) -> Self {
        Failure::new(operation, reason).into_error()
    }

    /// [`SolidError::Upstream`] with code [`SM_ERR`] and no entity (upstream
    /// `return SE(SM_ERR)`).
    #[must_use]
    pub const fn sm_err(operation: &'static str) -> Self {
        Self::Upstream {
            operation,
            code: SM_ERR,
            entity: None,
        }
    }

    /// [`SolidError::Upstream`] with code [`SM_ERR_NULL_POINTER`] and no entity
    /// (upstream `NER(ptr)` on a `NULL` pointer).
    #[must_use]
    pub const fn null_pointer(operation: &'static str) -> Self {
        Self::Upstream {
            operation,
            code: SM_ERR_NULL_POINTER,
            entity: None,
        }
    }

    /// Maps the error of a failed NLib call inside an `Sm*` method to `SM_ERR` (upstream
    /// `if (NL_YES == N_...) SER(SM_ERR)`), letting [`SolidError::Unported`] and
    /// [`SolidError::Cancelled`] through. Replaced by [`SolidError::nurbs_routine`], which
    /// keeps the error as the cause: no library code calls it any more (#19848), and it stays
    /// for the tests that compare the old form with the new.
    #[cfg(test)]
    pub(crate) fn nl_ser(operation: &'static str) -> impl Fn(Self) -> Self {
        move |e| match e {
            Self::Unported { .. }
            | Self::Cancelled { .. }
            | Self::OutOfFuel { .. }
            | Self::PreparationRequired { .. } => e,
            e if e.is_not_certified() => e,
            _ => Self::sm_err(operation),
        }
    }

    /// [`SolidError::InvalidInput`]: input upstream would not survive (out-of-range
    /// reads, null dereferences, malformed data).
    #[must_use]
    pub const fn invalid_input(operation: &'static str, reason: &'static str) -> Self {
        Self::InvalidInput { operation, reason }
    }

    /// [`SolidError::PortInvariant`]: a port-side invariant or adapter failure with no
    /// upstream status.
    #[must_use]
    pub const fn port_invariant(operation: &'static str, reason: &'static str) -> Self {
        Self::PortInvariant { operation, reason }
    }

    /// The comparison hook, for difftest only: the status the pinned C++ reports for this
    /// failure, when it reports one exactly. Callers use [`SolidError::kind`], the
    /// [`Reason`] and [`SolidError::is_port_failure`] instead; this moves to a
    /// comparison-only module once the pre-#2615 variants are gone (see the module docs).
    ///
    /// By variant:
    ///
    /// - [`SolidError::Upstream`]: its `code`.
    /// - [`SolidError::Failed`]: its failure's `status`.
    /// - Every other variant: `None`. [`SolidError::InvalidInput`],
    ///   [`SolidError::NotFound`], [`SolidError::Degenerate`],
    ///   [`SolidError::NotConverged`] and [`SolidError::Unsupported`] are used both for
    ///   mapped upstream statuses and for port-side checks, so they are not exact; a
    ///   port that must surface a status exactly returns [`SolidError::Upstream`] with
    ///   it. [`SolidError::PortInvariant`], [`SolidError::Unported`] and
    ///   [`SolidError::PreparationRequired`] never stand for one.
    #[must_use]
    pub const fn sm_status(&self) -> Option<i32> {
        match self {
            Self::Upstream { code, .. }
            | Self::FilletRefused { code, .. }
            | Self::BlendRefused { code, .. }
            | Self::RoundRefused { code, .. } => Some(*code),
            Self::Failed(f) => Some(f.status),
            Self::InvalidInput { .. }
            | Self::MeshTopology { .. }
            | Self::MeshReductionTriangleUncertain { .. }
            | Self::MeshReductionBoundarySeal { .. }
            | Self::NotFound { .. }
            | Self::Degenerate { .. }
            | Self::NotConverged { .. }
            | Self::Unsupported { .. }
            | Self::PortInvariant { .. }
            | Self::PreparationRequired { .. }
            | Self::Cancelled { .. }
            | Self::OutOfFuel { .. }
            | Self::FaceTrimsUnavailable { .. }
            | Self::UnsureRegion { .. }
            | Self::ExtendRefused { .. }
            | Self::DefinitionNotCertified { .. }
            | Self::Unported { .. } => None,
        }
    }

    /// True for the five variants that carry a status today: a typed failure
    /// ([`SolidError::Failed`]), a status not typed yet ([`SolidError::Upstream`]) and the
    /// refused blends ([`SolidError::FilletRefused`], [`SolidError::BlendRefused`],
    /// [`SolidError::RoundRefused`]), named without reading the status, so it answers as
    /// `sm_status().is_some()` for every error. A [`SolidError::Failed`] counts whatever its
    /// cause chain holds, so unlike [`SolidError::is_status_answer`] it is true over a port
    /// failure or a cancellation. Callers that skip an entity when a call fails use it to
    /// pass every other variant on; redefining it on the cause would change what they skip,
    /// a behaviour step of its own (RFC 0024 §11 step 7).
    #[must_use]
    pub const fn is_operation_failure(&self) -> bool {
        match self {
            Self::Upstream { .. }
            | Self::FilletRefused { .. }
            | Self::BlendRefused { .. }
            | Self::RoundRefused { .. }
            | Self::Failed(_) => true,
            Self::InvalidInput { .. }
            | Self::MeshTopology { .. }
            | Self::MeshReductionTriangleUncertain { .. }
            | Self::MeshReductionBoundarySeal { .. }
            | Self::NotFound { .. }
            | Self::Degenerate { .. }
            | Self::NotConverged { .. }
            | Self::Unsupported { .. }
            | Self::PortInvariant { .. }
            | Self::PreparationRequired { .. }
            | Self::Cancelled { .. }
            | Self::OutOfFuel { .. }
            | Self::FaceTrimsUnavailable { .. }
            | Self::UnsureRegion { .. }
            | Self::ExtendRefused { .. }
            | Self::DefinitionNotCertified { .. }
            | Self::Unported { .. } => false,
        }
    }

    /// True when the error is a routine's failure that answers with an `SmStatus` the way a
    /// [`SolidError::Upstream`] does: an `Upstream` (a status not typed yet), or a
    /// [`SolidError::Failed`] whose reason replaced an `Upstream` site (the reasons
    /// [`SolidError::upstream_status`] lists). Named on the variant and the reason without
    /// reading the status, and `upstream_status()` reads the status through it, so it is
    /// true exactly when `upstream_status()` is `Some`. Unlike
    /// [`SolidError::is_operation_failure`] it is false for a [`Reason::Failed`] phrase, the
    /// refused blends and the causes that never replaced a status. Callers that skip a call failing
    /// this way use it (RFC 0024 step 2d). Both matches are exhaustive, so a new variant or
    /// reason is decided here.
    #[must_use]
    pub const fn is_failed_routine(&self) -> bool {
        match self {
            Self::Upstream { .. } => true,
            Self::Failed(f) => match &f.reason {
                Reason::Nurbs(nurbs::NurbsFailure::BSpline(_))
                | Reason::Intersect(_)
                | Reason::Primitive(_)
                | Reason::Mass(_)
                | Reason::Heal(_)
                | Reason::Geom(_)
                | Reason::Query(_)
                | Reason::Topology(_)
                | Reason::Surface(_) => true,
                Reason::Sweep(w) => w.replaces_upstream_status(),
                Reason::Curve(c) => c.replaces_upstream_status(),
                Reason::Offset(o) => o.replaces_upstream_status(),
                Reason::Blend(b) => b.replaces_upstream_status(),
                Reason::Failed(_)
                | Reason::Nurbs(_)
                | Reason::Boolean(_)
                | Reason::Defeature(_)
                | Reason::Datum(_)
                | Reason::Develop(_)
                | Reason::Fill(_)
                | Reason::Teeth(_)
                | Reason::Threads(_)
                | Reason::FootPastDomainEnd { .. }
                | Reason::EdgeOffItsFaces { .. } => false,
            },
            Self::FilletRefused { .. }
            | Self::BlendRefused { .. }
            | Self::RoundRefused { .. }
            | Self::InvalidInput { .. }
            | Self::MeshTopology { .. }
            | Self::MeshReductionTriangleUncertain { .. }
            | Self::MeshReductionBoundarySeal { .. }
            | Self::NotFound { .. }
            | Self::Degenerate { .. }
            | Self::NotConverged { .. }
            | Self::Unsupported { .. }
            | Self::PortInvariant { .. }
            | Self::PreparationRequired { .. }
            | Self::Cancelled { .. }
            | Self::OutOfFuel { .. }
            | Self::FaceTrimsUnavailable { .. }
            | Self::UnsureRegion { .. }
            | Self::ExtendRefused { .. }
            | Self::DefinitionNotCertified { .. }
            | Self::Unported { .. } => false,
        }
    }

    /// The status of an error that answers with an `SmStatus` the way a
    /// [`SolidError::Upstream`] does: its `code`, or the status of a failure that replaced
    /// an `Upstream` site ([`nurbs::BSplineFailure`], [`intersect::IntersectFailure`],
    /// [`primitive::PrimitiveFailure`], [`mass::MassFailure`], [`heal::HealFailure`],
    /// [`geom::GeomFailure`], [`query::QueryFailure`], [`topology::TopologyFailure`],
    /// [`surface::SurfaceFailure`], a [`sweep::SweepFailure`], [`curve::CurveFailure`] or
    /// [`offset::OffsetFailure`] or [`blend::BlendFailure`] that replaced one
    /// ([`sweep::SweepFailure::replaces_upstream_status`],
    /// [`curve::CurveFailure::replaces_upstream_status`],
    /// [`offset::OffsetFailure::replaces_upstream_status`],
    /// [`blend::BlendFailure::replaces_upstream_status`])). The callers that branch on an
    /// upstream status use it so that they treat both alike; it goes with `Upstream` in
    /// the last PR of the typed-errors work. Which errors have one is
    /// [`SolidError::is_failed_routine`]; the status is then [`SolidError::sm_status`]'s.
    #[must_use]
    pub fn upstream_status(&self) -> Option<i32> {
        if self.is_failed_routine() {
            self.sm_status()
        } else {
            None
        }
    }

    /// [`SolidError::Cancelled`]: cooperative cancellation observed in `operation`.
    #[must_use]
    pub const fn cancelled(operation: &'static str) -> Self {
        Self::Cancelled { operation }
    }

    /// True when this error is a stop its caller asked for: [`SolidError::Cancelled`], or
    /// [`SolidError::OutOfFuel`] (the caller's work budget spent). Either way the operation gave
    /// no answer on its input, and every fallback lets it through.
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled { .. } | Self::OutOfFuel { .. })
    }

    /// True when this error is [`SolidError::OutOfFuel`].
    #[must_use]
    pub const fn is_out_of_fuel(&self) -> bool {
        matches!(self, Self::OutOfFuel { .. })
    }

    /// True when this error must never be swallowed or remapped by an upstream
    /// status-ignoring fallback ([`SolidError::Unported`], [`SolidError::Cancelled`]
    /// or [`SolidError::FaceTrimsUnavailable`], which no upstream status stands for), or is a
    /// blend certificate that ran out of its work budget
    /// ([`crate::error::blend::BlendFailure::NotCertified`]): like a cancellation, work given
    /// up never becomes a different geometric result; or is a Boolean merge refused for a
    /// tolerance past the kernel's own check
    /// ([`crate::error::boolean::BooleanFailure::EdgeMergeOverreaches`]), which no fallback
    /// may turn into a body the check refuses; or is a curve drop that gave up
    /// ([`SolidError::is_drop_work_limit`]).
    #[must_use]
    pub fn is_unported_or_cancelled(&self) -> bool {
        matches!(
            self,
            Self::Unported { .. }
                | Self::Cancelled { .. }
                | Self::OutOfFuel { .. }
                | Self::FaceTrimsUnavailable { .. }
        ) || self.is_not_certified()
            || self.is_edge_merge_overreach()
            || self.is_drop_work_limit()
    }

    /// True for a curve drop that gave up on spans too short for its accuracy test
    /// ([`OP_DROP_SHORT_SPANS`], #30139): work given up, like a cancellation, so no fallback
    /// may go on without the curve and build a different result.
    #[must_use]
    pub fn is_drop_work_limit(&self) -> bool {
        matches!(self, Self::NotConverged { operation, .. } if *operation == OP_DROP_SHORT_SPANS)
    }

    /// True for a blend certificate that spent its work budget
    /// ([`crate::error::blend::BlendFailure::NotCertified`]). Every filter that passes a
    /// cancellation on passes this on too: work given up never becomes another result.
    #[must_use]
    pub fn is_not_certified(&self) -> bool {
        matches!(
            self.blend_failure(),
            Some(blend::BlendFailure::NotCertified { .. })
        )
    }

    /// [`SolidError::Unported`]: a call into `upstream` (a C++ symbol) of `unit`,
    /// which is not ported yet. Every site carries `// UNPORTED(<unit>): <symbol>`.
    #[must_use]
    pub const fn unported(upstream: &'static str, unit: &'static str) -> Self {
        Self::Unported { upstream, unit }
    }

    /// True only for a genuinely unported dependency; preparation requests return false.
    #[must_use]
    pub const fn is_unported(&self) -> bool {
        matches!(self, Self::Unported { .. })
    }

    /// True for the refusal of an offset that would move a vertex past the other end of
    /// its edge ([`ErrorKind::OffsetEdgeVanishes`]: [`offset::OffsetFailure::EdgeVanishes`],
    /// or an [`SolidError::Upstream`] with code [`SM_ERR_OFFSET_EDGE_VANISHES`]).
    #[must_use]
    pub fn is_offset_edge_vanishes(&self) -> bool {
        self.kind() == ErrorKind::OffsetEdgeVanishes
    }

    /// The stable solidcore [`ErrorKind`] of this error. A [`SolidError::Failed`] has its
    /// reason's kind; an error that carries only an upstream status has that status's
    /// kind (1007 is `invalid_input`, 1006 `missing`, 1022 `not_converged`, ...).
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidInput { .. }
            | Self::MeshTopology { .. }
            | Self::MeshReductionTriangleUncertain { .. }
            | Self::MeshReductionBoundarySeal { .. }
            | Self::DefinitionNotCertified { .. } => ErrorKind::InvalidInput,
            Self::NotFound { .. } => ErrorKind::NotFound,
            Self::Degenerate { .. } => ErrorKind::Degenerate,
            Self::NotConverged { .. } => ErrorKind::NotConverged,
            // a region the kernel cannot classify, or a side it cannot extend: unsupported
            Self::Unsupported { .. } | Self::UnsureRegion { .. } | Self::ExtendRefused { .. } => {
                ErrorKind::Unsupported
            }
            Self::FaceTrimsUnavailable { .. } => ErrorKind::FaceTrimsUnavailable,
            Self::Upstream { code, .. } => kind_of_status(*code),
            Self::BlendRefused { refusal, .. } => refusal.kind(),
            Self::PortInvariant { .. } => ErrorKind::PortInvariant,
            Self::PreparationRequired { .. } => ErrorKind::PreparationRequired,
            Self::Cancelled { .. } => ErrorKind::Cancelled,
            Self::OutOfFuel { .. } => ErrorKind::OutOfFuel,
            Self::FilletRefused { .. } => ErrorKind::FilletTooLarge,
            Self::RoundRefused { refusal, .. } => refusal.kind(),
            Self::Failed(f) => f.kind(),
            Self::Unported { .. } => ErrorKind::Unported,
        }
    }

    /// True for a solidcore-side failure rather than a failure of the operation on its
    /// input ([`ErrorKind::is_port_failure`], #1452). It follows the cause chain: a
    /// failure whose kept cause ([`SolidError::cause`], down to
    /// [`SolidError::root_cause`]) is a solidcore-side failure is one too, so a caller that
    /// skips an entity where the operation fails on it does not skip when the stage that
    /// failed was an unported call or a missing preparation.
    #[must_use]
    pub fn is_port_failure(&self) -> bool {
        let mut e = self;
        loop {
            if e.kind().is_port_failure() {
                return true;
            }
            match e.cause() {
                Some(cause) => e = cause,
                None => return false,
            }
        }
    }

    /// The class that decides whether this error is a defect or a refusal: that of the
    /// deepest error in its cause chain ([`SolidError::cause`], down to
    /// [`SolidError::root_cause`]) whose kind is a defect or a refusal, so a stage failure
    /// over a refusal reads as the refusal. A blend phrase cause
    /// ([`blend::BlendFailure::is_phrase`]) is neither until its site is converted, whatever
    /// its status's kind; `None` when no error in the chain is classed.
    fn deciding_class(&self) -> Option<ErrorKind> {
        self.deciding().map(Self::kind)
    }

    /// The error in this error's cause chain whose kind decides its class: the deepest classed
    /// one, a blend phrase cause not counting ([`SolidError::is_defect`]).
    fn deciding(&self) -> Option<&Self> {
        std::iter::successors(Some(self), |e| e.cause())
            .filter(|e| {
                !e.blend_failure()
                    .is_some_and(blend::BlendFailure::is_phrase)
            })
            .filter(|e| e.kind().is_defect() || e.kind().is_refusal())
            .last()
    }

    /// True when this error is the kernel's fault ([`ErrorKind::is_defect`]): report it. The
    /// deepest classed error in its cause chain decides, as [`SolidError::is_port_failure`]
    /// follows the chain; a blend phrase cause is not one. Never true together with
    /// [`SolidError::is_refusal`].
    #[must_use]
    pub fn is_defect(&self) -> bool {
        self.deciding_class().is_some_and(ErrorKind::is_defect)
    }

    /// True when this error is a refusal ([`ErrorKind::is_refusal`]): a fact of the geometry,
    /// so the way out is a different input. The deepest classed error in its cause chain
    /// decides; a blend phrase cause is not one.
    #[must_use]
    pub fn is_refusal(&self) -> bool {
        self.deciding_class().is_some_and(ErrorKind::is_refusal)
    }

    /// This error's class, as [`SolidError::is_port_failure`], [`SolidError::is_defect`] and
    /// [`SolidError::is_refusal`] decide it, in that order: a port failure anywhere in the cause
    /// chain makes it one, whatever its other errors say, as a caller that skips where the
    /// operation fails on its input must not skip on it (#1452); otherwise the deepest classed
    /// error in the chain decides between a defect and a refusal; otherwise it is unclassed.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        if self.is_port_failure() {
            return ErrorClass::PortFailure;
        }
        match self.deciding_class() {
            Some(kind) if kind.is_defect() => ErrorClass::Defect,
            Some(kind) if kind.is_refusal() => ErrorClass::Refusal,
            _ => ErrorClass::Unclassed,
        }
    }

    /// The code of the ops call `call` failing with this error: its kind's
    /// [`ErrorKind::code`], its [`SolidError::operation`] and its [`SolidError::class`].
    #[must_use]
    pub fn failure_code(&self, call: &'static str) -> FailureCode {
        FailureCode {
            call,
            kind: self.kind().code(),
            operation: self.operation(),
            class: self.class(),
        }
    }

    /// True when this error is a refusal a size that builds is the way out of
    /// ([`ErrorKind::sized`]), decided as [`SolidError::is_refusal`] is.
    #[must_use]
    pub fn sized(&self) -> bool {
        self.deciding_class().is_some_and(ErrorKind::sized)
    }

    /// Where the failure is on the caller's body, for a [`SolidError::Failed`] ([`Site`]).
    #[must_use]
    pub fn site(&self) -> Option<&Site> {
        self.failure().map(|f| &f.site)
    }

    /// The size that builds, for a [`SolidError::Failed`] whose check computed one.
    #[must_use]
    pub fn fit(&self) -> Option<Fit> {
        self.failure().and_then(|f| f.fit)
    }

    /// What the check sizes, for a [`SolidError::Failed`] whose check found that no size
    /// builds ([`Failure::none_builds`]).
    #[must_use]
    pub fn none_builds(&self) -> Option<FitMeasure> {
        self.failure().and_then(|f| f.none_builds)
    }

    /// This error followed by the refusal of a retry that ran after it, which `what` names
    /// ([`Failure::retry`]), for a [`SolidError::Failed`] whose message the retry's does not
    /// repeat. What failed, its class and its status stay this error's own; other errors,
    /// and a retry with the same message, are returned as they are.
    #[must_use]
    pub fn with_retry(self, what: &'static str, retry: Self) -> Self {
        match self {
            Self::Failed(mut f) if retry.to_string() != f.to_string() => {
                f.retry = Some((what, retry));
                Self::Failed(f)
            }
            other => other,
        }
    }

    /// This error with the empty slots of its site filled from `site` (a
    /// [`SolidError::Failed`]; other errors carry no site and are returned as they are). A
    /// slot already set is kept and nothing else changes, so a caller fills what it knows on
    /// the way up without changing what failed or any outcome.
    #[must_use]
    pub fn or_at(self, site: Site) -> Self {
        match self {
            Self::Failed(mut f) => {
                f.site = f.site.or(site);
                Self::Failed(f)
            }
            other => other,
        }
    }

    /// True when the error is a kernel status the operation answers with, and so stands for
    /// "no answer" rather than a failure of the call: it is exactly a status
    /// ([`SolidError::sm_status`]) and nothing in its cause chain ([`SolidError::cause`]) is a
    /// solidcore-side failure ([`SolidError::is_port_failure`]) or a cancellation
    /// ([`SolidError::is_cancelled`]). A stage that failed because a call was unported, or
    /// because the caller cancelled, is no answer of the operation on its input.
    #[must_use]
    pub fn is_status_answer(&self) -> bool {
        self.sm_status().is_some()
            && !self.is_port_failure()
            && !std::iter::successors(Some(self), |e| e.cause()).any(Self::is_cancelled)
    }

    /// The failure in solidcore's terms, for a [`SolidError::Failed`].
    #[must_use]
    pub fn failure(&self) -> Option<&Failure> {
        match self {
            Self::Failed(f) => Some(f),
            _ => None,
        }
    }

    /// The error of the stage this one comes from, where it was kept
    /// ([`Failure::cause`]).
    #[must_use]
    pub fn cause(&self) -> Option<&SolidError> {
        self.failure().and_then(|f| f.cause.as_ref())
    }

    /// The first error in the chain of [`SolidError::cause`]s: the stage where the
    /// failure began (this error itself when it keeps no cause).
    #[must_use]
    pub fn root_cause(&self) -> &SolidError {
        let mut e = self;
        while let Some(cause) = e.cause() {
            e = cause;
        }
        e
    }

    /// [`SolidError::Failed`] for a stage whose failure upstream reports as a generic
    /// `SER(SM_ERR)`: status [`SM_ERR`], keeping `cause`, the stage's error (#2511).
    pub fn failed_after(operation: &'static str, what: &'static str, cause: SolidError) -> Self {
        Failure::new(operation, Reason::Failed(what))
            .caused_by(cause)
            .into_error()
    }

    /// A callee refused an argument this routine built: the kernel's fault here. Any other
    /// error passes through unchanged (RFC 0024 §8.2).
    #[must_use]
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn own_argument(self, operation: &'static str, why: &'static str) -> Self {
        if matches!(self.kind(), ErrorKind::InvalidInput) {
            Failure::new(
                operation,
                Reason::Topology(topology::TopologyFailure::Defect { why }),
            )
            .caused_by(self)
            .into_error()
        } else {
            self
        }
    }

    /// [`SolidError::Failed`] for a stage that failed, as the phrase says, with status
    /// [`SM_ERR`] (upstream `return SE(SM_ERR)`).
    ///
    /// No library site builds it any more (the last ones went in #19856); the tests
    /// keep it to check the phrase causes still on the wire.
    #[cfg(test)]
    pub(crate) fn stage_failed(operation: &'static str, what: &'static str) -> Self {
        Failure::new(operation, Reason::Failed(what)).into_error()
    }

    /// [`SolidError::Failed`] for an entity a stage needs that is not there, as the phrase
    /// says, with status [`SM_ERR_NULL_POINTER`] (upstream `NER(ptr)` on a `NULL`
    /// pointer); its kind is [`ErrorKind::Failed`], as every [`Reason::Failed`]'s.
    ///
    /// No library site builds it any more (the last ones went in #19856); the tests
    /// keep it to check the phrase causes still on the wire.
    #[cfg(test)]
    pub(crate) fn entity_missing(operation: &'static str, what: &'static str) -> Self {
        Failure::new(operation, Reason::Failed(what))
            .with_status(SM_ERR_NULL_POINTER)
            .into_error()
    }

    /// The operation that produced this error (for [`SolidError::Unported`], the
    /// upstream symbol that is not ported yet).
    #[must_use]
    pub fn operation(&self) -> &'static str {
        match self {
            Self::InvalidInput { operation, .. }
            | Self::NotFound { operation, .. }
            | Self::Degenerate { operation, .. }
            | Self::NotConverged { operation, .. }
            | Self::Unsupported { operation, .. }
            | Self::UnsureRegion { operation, .. }
            | Self::PortInvariant { operation, .. }
            | Self::Upstream { operation, .. }
            | Self::FilletRefused { operation, .. }
            | Self::BlendRefused { operation, .. }
            | Self::RoundRefused { operation, .. }
            | Self::ExtendRefused { operation, .. }
            | Self::DefinitionNotCertified { operation, .. }
            | Self::PreparationRequired { operation }
            | Self::FaceTrimsUnavailable { operation, .. }
            | Self::Cancelled { operation }
            | Self::OutOfFuel { operation, .. } => operation,
            Self::Failed(f) => f.operation,
            Self::MeshTopology { .. } => "reconstruct mesh",
            Self::MeshReductionTriangleUncertain { .. }
            | Self::MeshReductionBoundarySeal { .. } => "mesh.reduce",
            Self::Unported { upstream, .. } => upstream,
        }
    }

    /// The entity this error refers to, if any.
    #[must_use]
    pub fn entity(&self) -> Option<EntityRef> {
        match self {
            Self::NotFound { entity, .. }
            | Self::FaceTrimsUnavailable { entity, .. }
            | Self::DefinitionNotCertified { face: entity, .. } => Some(*entity),
            Self::UnsureRegion { region, .. } => Some(EntityRef::Region(*region)),
            Self::Degenerate { entity, .. }
            | Self::Upstream { entity, .. }
            | Self::FilletRefused { entity, .. } => *entity,
            Self::BlendRefused { refusal, .. } => Some(refusal.entity()),
            Self::Failed(f) => f.entity,
            Self::InvalidInput { .. }
            | Self::MeshTopology { .. }
            | Self::MeshReductionTriangleUncertain { .. }
            | Self::MeshReductionBoundarySeal { .. }
            | Self::NotConverged { .. }
            | Self::Unsupported { .. }
            | Self::PortInvariant { .. }
            | Self::ExtendRefused { .. }
            | Self::Unported { .. }
            | Self::Cancelled { .. }
            | Self::OutOfFuel { .. }
            | Self::RoundRefused { .. }
            | Self::PreparationRequired { .. } => None,
        }
    }
}

/// The status `error` answers with the way a [`SolidError::Upstream`] does: an
/// `Upstream`'s code, or the status of a failure that replaced an `Upstream` site
/// ([`nurbs::BSplineFailure`], [`intersect::IntersectFailure`],
/// [`primitive::PrimitiveFailure`], [`mass::MassFailure`], [`heal::HealFailure`],
/// [`geom::GeomFailure`], [`query::QueryFailure`], [`topology::TopologyFailure`],
/// [`surface::SurfaceFailure`], a [`sweep::SweepFailure`], [`curve::CurveFailure`] or
/// [`offset::OffsetFailure`] or [`blend::BlendFailure`] that replaced one
/// ([`sweep::SweepFailure::replaces_upstream_status`],
/// [`curve::CurveFailure::replaces_upstream_status`],
/// [`offset::OffsetFailure::replaces_upstream_status`],
/// [`blend::BlendFailure::replaces_upstream_status`])).
///
/// For difftest's comparison only: it is removed with `Upstream` and `sm_status` in the
/// last PR of the typed-errors work. Callers match [`SolidError::kind`] and the
/// [`Reason`].
#[must_use]
pub fn upstream_status(error: &SolidError) -> Option<i32> {
    error.upstream_status()
}

/// The operation of [`SolidError::NotConverged`] when a curve drop's trace stops after more
/// spans shorter than its accuracy test's floor than would cover the curve at that length
/// (not upstream, #30139). [`SolidError::is_drop_work_limit`] reads it.
pub const OP_DROP_SHORT_SPANS: &str =
    "intersect::surface_drop_lib::Surface::drop_curve_base::short_spans";

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;

/// Samples for the tests of the decisions that read [`SolidError::upstream_status`] (#13790):
/// typed failures that replaced an [`SolidError::Upstream`], and typed failures that never
/// stood for an upstream status.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::missing_panics_doc, reason = "samples for tests")]
pub mod replaced_upstream_samples {
    use super::SolidError;

    /// The typed failures of five areas that replaced an `Upstream` with `code` (#13790):
    /// an intersection's, a geometry utility's, a topology routine's, an offset routine's and
    /// a blend routine's, at `entity` when one is given.
    pub fn replaced_upstream(
        operation: &'static str,
        code: i32,
        entity: Option<crate::error::EntityRef>,
    ) -> [SolidError; 5] {
        use crate::error::{
            blend::BlendFailure, geom::GeomFailure, intersect::IntersectFailure,
            offset::OffsetFailure, topology::TopologyFailure, Failure, Reason,
        };
        let typed = |reason: Reason| {
            let f = Failure::new(operation, reason).with_status(code);
            match entity {
                Some(e) => f.at(e),
                None => f,
            }
            .into_error()
        };
        [
            typed(Reason::Intersect(IntersectFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Geom(GeomFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Topology(TopologyFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Offset(OffsetFailure::Failed(
                "replaced an upstream status",
            ))),
            typed(Reason::Blend(BlendFailure::Failed(
                "replaced an upstream status",
            ))),
        ]
    }

    /// Typed failures with `code` that never stood for an upstream status (#13790): a sweep's
    /// station cap and a curve length's floor.
    pub fn native_failures(operation: &'static str, code: i32) -> [SolidError; 2] {
        use crate::error::{curve::CurveFailure, sweep::SweepFailure, Failure, Reason};
        let typed = |reason: Reason| {
            Failure::new(operation, reason)
                .with_status(code)
                .into_error()
        };
        let natives = [
            typed(Reason::Sweep(SweepFailure::RailPastStationCap {
                asked: 1e-6,
                reached: 1e-3,
                wires: 64,
            })),
            typed(Reason::Curve(CurveFailure::LengthBelowFloor {
                asked: 1e-12,
                floor: 1e-9,
                pieces: 8,
            })),
        ];
        for e in &natives {
            assert_eq!(e.upstream_status(), None, "{e:?}");
        }
        natives
    }

    
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, T1.
