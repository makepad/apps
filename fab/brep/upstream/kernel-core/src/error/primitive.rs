//! Why a primitive, extrusion, revolution, skin or taper fails, in solidcore's terms.
//!
//! Upstream: none. These describe failures of the primitive-creation subsystem
//! (`crate::primitive`: the primitive solids and sheets, extrusions, revolutions, curve
//! and planar-path sweeps, skins, tapered walls and the curve and surface helpers of
//! the primitive API). Each also records, for difftest only, the status the C++ reports
//! for it (crate-private `comparison_status`, read through
//! [`crate::SolidError::sm_status`]).
//!
//! | Rust                                   | Status difftest compares      |
//! |----------------------------------------|-------------------------------|
//! | [`PrimitiveFailure::AxisInsideFace`]   | `SM_ERR_AXIS_INSIDE_FACE`     |
//! | [`PrimitiveFailure::Defect`]           | `SM_ERR` (or the site's, through `with_status`) |
//! | [`PrimitiveFailure::EdgeWithoutCurve`], [`PrimitiveFailure::NoCurveGiven`], [`PrimitiveFailure::NoRegion`], [`PrimitiveFailure::TreeLeftNoBrep`], [`PrimitiveFailure::MergeOperandMissing`], [`PrimitiveFailure::MergeGaveNoBrep`], [`PrimitiveFailure::PlanarDifferenceEmpty`], [`PrimitiveFailure::FaceWithoutSurface`], [`PrimitiveFailure::EdgeWithoutFace`], [`PrimitiveFailure::SphereEdgeNotDropped`], [`PrimitiveFailure::ClosestPointNotFound`] | `SM_ERR_NULL_POINTER` |
//! | [`PrimitiveFailure::Failed`]           | `SM_ERR`                      |
//! | [`PrimitiveFailure::HeightTooSmall`], [`PrimitiveFailure::TreeLeavesMoreBreps`], [`PrimitiveFailure::PathTurnsBack`], [`PrimitiveFailure::SweepDoesNotClose`], [`PrimitiveFailure::SweepEnclosesNoMaterial`], [`PrimitiveFailure::SweepAngleTooSmall`], [`PrimitiveFailure::ConeSideTooShort`], [`PrimitiveFailure::ConeHasNoRadius`], [`PrimitiveFailure::ProfileFrameDegenerate`], [`PrimitiveFailure::TooFewProfiles`], [`PrimitiveFailure::ProfilesDoNotMatch`], [`PrimitiveFailure::ProfileMakesSeveralFaces`], [`PrimitiveFailure::ProfileNotOneComposite`], [`PrimitiveFailure::OffsetMakesNoCurves`], [`PrimitiveFailure::SeamWeightNotPositive`], [`PrimitiveFailure::SeamLeavesSpan`], [`PrimitiveFailure::CurvesMakeNoLoop`], [`PrimitiveFailure::OffsetMakesNoSurface`], [`PrimitiveFailure::HelixNotEvaluated`], [`PrimitiveFailure::PolygonSideNotMade`], [`PrimitiveFailure::SheetHasNoFace`], [`PrimitiveFailure::CircleNotMade`], [`PrimitiveFailure::CylinderDomainNotSet`], [`PrimitiveFailure::ConeSurfaceNotMade`], [`PrimitiveFailure::AnalyticSweepRefused`], [`PrimitiveFailure::SweptSurfaceNotMade`], [`PrimitiveFailure::SweptFaceNotMade`], [`PrimitiveFailure::NoProfiles`], [`PrimitiveFailure::SectionNotFinite`], [`PrimitiveFailure::SectionLoopNoInterval`], [`PrimitiveFailure::SectionLayersDiffer`], [`PrimitiveFailure::OffsetMapMissing`], [`PrimitiveFailure::OffsetMapIndexOutOfRange`], [`PrimitiveFailure::OffsetFacesMissing`], [`PrimitiveFailure::RuledSidesTooShort`], [`PrimitiveFailure::ProfileSlotEmpty`], [`PrimitiveFailure::ProfileMakesNoWire`], [`PrimitiveFailure::CappedSweepNoRepetition`], [`PrimitiveFailure::CappedRevolutionRepeats`], [`PrimitiveFailure::AxisNormalToProfile`] | `SM_ERR` |
//! | [`PrimitiveFailure::HelixDeviates`]    | `SM_ERR_NOT_WITHIN_TOLERANCE` |
//! | [`PrimitiveFailure::Missing`]          | `SM_ERR_NULL_POINTER`         |
//! | [`PrimitiveFailure::PlaneCannotCover`] | `SM_ERR_INVALID_INPUT`        |
//!
//! [`PrimitiveFailure::Defect`] is a failure reviewed at its site as the kernel's fault, with its
//! reason: a defect ([`ErrorKind::StageFailed`], class 127). The phrase causes are sites
//! not yet converted (the conversion guide: `docs/failure-codes-and-reproduction.md` §6).
//!
//! Deviations: not upstream. A failure says in a phrase (or its data) what went wrong;
//! the failure's `operation` path says which routine. No failure names an entity: the
//! sites they replace named none. The checks of a caller's arguments that report no
//! status stay [`crate::SolidError::InvalidInput`]; those that report one are causes of
//! class [`ErrorKind::InvalidInput`] keeping it. [`PrimitiveFailure::PlaneCannotCover`] is
//! not upstream: it is the refusal of WR-536's fix (`Boolean2D` refuses a plane it cannot grow
//! to cover the other faces).

use super::{
    ErrorKind, Failure, Reason, SM_ERR, SM_ERR_AXIS_INSIDE_FACE, SM_ERR_INVALID_INPUT,
    SM_ERR_NOT_WITHIN_TOLERANCE, SM_ERR_NULL_POINTER,
};

/// Why a primitive, extrusion, revolution, skin or taper fails.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum PrimitiveFailure {
    /// The caller's curve cannot be revolved about the axis into one analytic face.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    AnalyticSweepRefused(AnalyticSweepRefusal),
    /// A revolution's axis runs inside the face it would turn, or, for a capped partial
    /// revolution, crosses the face's plane inside the face (not upstream, #21671), so
    /// the revolved solid would cross itself.
    AxisInsideFace,
    /// A capped partial revolution's axis is square to the plane of the face it would
    /// turn, so the turn keeps the face within its tolerance of that plane: both caps lie
    /// in the plane and the body between them encloses no volume (not upstream, #22036).
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    AxisNormalToProfile,
    /// The caller asked for a capped partial revolution repeated other than once.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    CappedRevolutionRepeats {
        /// The caller's repetitions.
        repetitions: u64,
    },
    /// The caller asked for a capped repeated sweep with no repetitions.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    CappedSweepNoRepetition,
    /// The circle or its planar face could not be made (the constructor's error is the
    /// cause). Class `failed`, status `SM_ERR`.
    CircleNotMade,
    /// The closest point on the caller's scale reference curve was not found. Class
    /// `failed`, status `SM_ERR_NULL_POINTER`.
    ClosestPointNotFound,
    /// Both of the caller's cone radii are within the tolerance, so the profile has no
    /// side away from the axis. [`ErrorKind::InvalidInput`], status `SM_ERR`.
    ConeHasNoRadius {
        /// The base radius as built (the base's distance from the axis).
        base: f64,
        /// The top radius as built.
        top: f64,
        /// The radius one of them must exceed (the profile's scaled zero).
        minimum: f64,
    },
    /// A side of the cone's profile, from the caller's height and radii, is no longer
    /// than the tolerance. [`ErrorKind::InvalidInput`], status `SM_ERR`.
    ConeSideTooShort {
        /// The side's length.
        length: f64,
        /// The length a side must exceed (the profile's scaled zero).
        minimum: f64,
    },
    /// The elliptic-ended cone's surface could not be made from the caller's ends (the
    /// constructor's error is the cause). Class `failed`, status `SM_ERR`.
    ConeSurfaceNotMade,
    /// The caller's curves were ordered, and none of them closes a loop.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    CurvesMakeNoLoop,
    /// The cylinder could not be bounded to the caller's height (the bound's error is the
    /// cause). Class `failed`, status `SM_ERR`.
    CylinderDomainNotSet,
    /// A failure that is the kernel's fault, reviewed at its site, with the written reason:
    /// `why` names the step that failed and why that is the kernel's fault, not the
    /// geometry's. A defect ([`ErrorKind::StageFailed`]); status `SM_ERR` unless its site
    /// says otherwise.
    Defect {
        /// The step that failed, and why that is the kernel's fault.
        why: &'static str,
    },
    /// An edge of the caller's body has no curve. [`ErrorKind::InvalidInput`], status
    /// `SM_ERR_NULL_POINTER`.
    EdgeWithoutCurve,
    /// An edge of the caller's body that the other body shares bounds no face (a wire
    /// edge). [`ErrorKind::InvalidInput`], status `SM_ERR_NULL_POINTER`.
    EdgeWithoutFace,
    /// A face of the caller's body has no surface. [`ErrorKind::InvalidInput`], status
    /// `SM_ERR_NULL_POINTER`.
    FaceWithoutSurface,
    /// The routine could not continue, as the phrase says (for example "a cone side has
    /// zero length").
    Failed(&'static str),
    /// The caller's height is below the zero tolerance. [`ErrorKind::InvalidInput`],
    /// status `SM_ERR`.
    HeightTooSmall {
        /// The caller's height.
        height: f64,
        /// The smallest height that passes (`SM_EFF_ZERO`).
        minimum: f64,
    },
    /// The fitted helix strays from the analytic helix by more than the caller's
    /// tolerance.
    HelixDeviates {
        /// The largest distance found between the fitted and the analytic helix.
        deviation: f64,
        /// The caller's tolerance.
        tolerance: f64,
    },
    /// The fitted helix could not be evaluated where its deviation is measured (the
    /// evaluation's error is the cause). Class `failed`, status `SM_ERR`.
    HelixNotEvaluated,
    /// A merge's Boolean returned without a result B-rep. Class `failed`, status
    /// `SM_ERR_NULL_POINTER`.
    MergeGaveNoBrep,
    /// A merge stage was given no operand on one side (`other` is false for the
    /// primary): an earlier stage's Boolean consumed it, or the merge released it. Class
    /// `failed`, status `SM_ERR_NULL_POINTER`.
    MergeOperandMissing {
        /// The missing operand is the other (second) one.
        other: bool,
    },
    /// Something the routine needs is missing, as the phrase says (for example "the
    /// face's surface").
    Missing(&'static str),
    /// The caller gave no curve to build from. [`ErrorKind::InvalidInput`], status
    /// `SM_ERR_NULL_POINTER`.
    NoCurveGiven,
    /// The caller gave no profile to sweep. [`ErrorKind::InvalidInput`], status `SM_ERR`.
    NoProfiles,
    /// There is no region to build the primitive's faces in: the primitive creation was
    /// made without one, or the caller's B-rep has no infinite region.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR_NULL_POINTER`.
    NoRegion,
    /// The offset curve's faces are missing: its generator is already married, or the
    /// caller said so. Class `failed`, status `SM_ERR`.
    OffsetFacesMissing,
    /// The untrimmed offset of the taper's profile makes no curves (every offset curve
    /// failed its B-spline approximation). Class `failed`, status `SM_ERR`.
    OffsetMakesNoCurves,
    /// The offset of the caller's surface by the caller's distance collapses, so it makes
    /// no surface (for example a cone offset past its apex). [`ErrorKind::Degenerate`],
    /// status `SM_ERR`.
    OffsetMakesNoSurface,
    /// An index of the caller's offset map is outside its curves.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    OffsetMapIndexOutOfRange {
        /// The map's index.
        index: u64,
        /// The number of curves the index must stay under.
        len: usize,
    },
    /// The caller's offset curve carries no offset map. [`ErrorKind::InvalidInput`],
    /// status `SM_ERR`.
    OffsetMapMissing,
    /// The caller's path turns back on itself at a corner, within 2 degrees, where no
    /// mitre can be cut (not upstream: WR-793). [`ErrorKind::Unsupported`], status
    /// `SM_ERR`.
    PathTurnsBack,
    /// A planar difference had an operand with no faces, so it made no B-rep (the offset
    /// profile collapsed to nothing). [`ErrorKind::Degenerate`], status
    /// `SM_ERR_NULL_POINTER`.
    PlanarDifferenceEmpty,
    /// A planar 2D boolean's face lies on a plane that cannot be grown to cover the
    /// other faces, so the faces rebuilt on it would carry edges far off their surface
    /// (not upstream: WR-536's fix refuses these, where upstream builds them).
    PlaneCannotCover,
    /// A point body's coordinate is not finite (#30918). [`ErrorKind::InvalidInput`],
    /// status `SM_ERR_INVALID_INPUT`.
    PointNotFinite,
    /// A side of the polygon could not be made from its two corners (the line's error is
    /// the cause, and decides defect or refusal). Class `failed`, status `SM_ERR`.
    PolygonSideNotMade,
    /// The frame of the revolved profile, from the caller's frame and start angle, is
    /// degenerate (the frame's error is the cause). [`ErrorKind::InvalidInput`], status
    /// `SM_ERR`.
    ProfileFrameDegenerate,
    /// A profile curve could not be made a wire edge (the wire's error is the cause).
    /// Class `failed`, status `SM_ERR`.
    ProfileMakesNoWire,
    /// A planar profile of the caller's skin bounds more than one face.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    ProfileMakesSeveralFaces {
        /// The faces it bounds.
        faces: usize,
    },
    /// The caller's profile curves do not join into one composite curve.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    ProfileNotOneComposite {
        /// The composite curves they make.
        composites: usize,
    },
    /// A slot of the caller's profile curves is empty, where the profile is made of wire
    /// edges (the `SM_ERR` of that path; [`PrimitiveFailure::NoCurveGiven`] elsewhere).
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    ProfileSlotEmpty,
    /// A profile of the caller's skin is not of the first profile's kind: it bounds no
    /// planar face where the first does (that construction's error is the cause), or it
    /// is open where the profiles are closed wires. [`ErrorKind::InvalidInput`], status
    /// `SM_ERR`.
    ProfilesDoNotMatch {
        /// The profile's index among the caller's.
        profile: usize,
    },
    /// Both sides of the ruled surface are shorter than twice the tolerance.
    /// [`ErrorKind::Degenerate`], status `SM_ERR`.
    RuledSidesTooShort {
        /// The first and the second rule curve's approximate lengths.
        lengths: [f64; 2],
        /// The shortest length that passes (twice the tolerance).
        minimum: f64,
    },
    /// A piece of a cone wall's seam pcurve leaves the span of the cone it was cut for.
    /// Class `failed`, status `SM_ERR`.
    SeamLeavesSpan {
        /// The piece's parameter across its span, outside 0 to 1.
        tau: f64,
    },
    /// A cone wall's seam pcurve has a weight that is not positive in one of the cone's
    /// spans, so it is no rational B-spline. Class `failed`, status `SM_ERR`.
    SeamWeightNotPositive {
        /// The weight.
        weight: f64,
    },
    /// The caller's skin sections have different numbers of loops.
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    SectionLayersDiffer {
        /// The first section's loops.
        first: usize,
        /// This section's loops.
        this: usize,
    },
    /// A section loop of the caller's skin, joined, has no finite parameter interval of
    /// positive length. [`ErrorKind::InvalidInput`], status `SM_ERR`.
    SectionLoopNoInterval,
    /// A section of the caller's skin gives a non-finite centroid or correspondence
    /// distance (its coordinates overflow, or its area all but vanishes).
    /// [`ErrorKind::InvalidInput`], status `SM_ERR`.
    SectionNotFinite,
    /// The sheet's constructor returned a B-rep without a face: the rectangle's ignores its
    /// face constructor's status, as upstream, and the disc's face maker found no face.
    /// Class `failed`, status `SM_ERR`.
    SheetHasNoFace,
    /// The drop of a band patch's edge onto a cap patch of the pole-less sphere found no
    /// UV curve at the caller's tolerance. Class `failed`, status `SM_ERR_NULL_POINTER`.
    SphereEdgeNotDropped {
        /// The caller's tolerance the drop used.
        tolerance: f64,
    },
    /// The caller's sweep angle is below the zero tolerance. [`ErrorKind::InvalidInput`],
    /// status `SM_ERR`.
    SweepAngleTooSmall {
        /// The caller's sweep angle, in degrees.
        angle: f64,
        /// The smallest angle that passes (`SM_EFF_ZERO`; for a partial revolve, the
        /// circle builder's `CONIC_ANGLE_TOL_DEG`, below which its arcs are full turns).
        minimum: f64,
    },
    /// The sweep of the caller's closed profile meant as a solid does not close, for
    /// example at a corner too sharp for its mitre (not upstream: WR-793).
    /// [`ErrorKind::Unsupported`], status `SM_ERR`.
    SweepDoesNotClose,
    /// The swept pieces bound a manifold whose regions are all void. Class `failed`,
    /// status `SM_ERR`.
    SweepEnclosesNoMaterial,
    /// The face on the revolved curve's surface could not be made (the face's error is
    /// the cause). Class `failed`, status `SM_ERR`.
    SweptFaceNotMade,
    /// The analytic surface of the revolved curve could not be made (its constructor's
    /// status is ignored as upstream). Class `failed`, status `SM_ERR`.
    SweptSurfaceNotMade,
    /// The caller gave a skin fewer than two profiles. [`ErrorKind::InvalidInput`],
    /// status `SM_ERR`.
    TooFewProfiles {
        /// The caller's profiles.
        profiles: usize,
    },
    /// The caller's Boolean tree leaves more B-reps than it was given: it names a B-rep
    /// twice and combines neither leaf. [`ErrorKind::InvalidInput`], status `SM_ERR`.
    TreeLeavesMoreBreps {
        /// The B-reps the tree leaves.
        left: usize,
        /// The B-reps it was given.
        given: usize,
    },
    /// A slot the caller's Boolean tree leaves holds no B-rep: a Boolean of the tree gave
    /// no result, or the tree names a B-rep twice. Class `failed`, status
    /// `SM_ERR_NULL_POINTER`.
    TreeLeftNoBrep,
    /// A wire curve's start or end point is not finite (#30918). [`ErrorKind::InvalidInput`],
    /// status `SM_ERR_INVALID_INPUT`.
    WireCurveEndpointNotFinite,
    /// A wire curve's arc length could not be proved strictly greater than the B-rep's
    /// tolerance (#30918). [`ErrorKind::NotWithinTolerance`], status
    /// `SM_ERR_NOT_WITHIN_TOLERANCE`.
    WireCurveLengthNotProved,
    /// A wire curve is shorter than the B-rep's tolerance (#30918).
    /// [`ErrorKind::InvalidInput`], status `SM_ERR_INVALID_INPUT`.
    WireCurveTooShort,
    /// A wire body requires at least one curve (#30918). [`ErrorKind::InvalidInput`],
    /// status `SM_ERR_INVALID_INPUT`.
    WireHasNoCurves,
    /// A wire body's curves do not meet end-to-start within the B-rep's tolerance (#30918).
    /// [`ErrorKind::InvalidInput`], status `SM_ERR_INVALID_INPUT`.
    WireNotConnected,
}

/// Why the caller's curve cannot be revolved about the axis into one analytic face
/// ([`PrimitiveFailure::AnalyticSweepRefused`]).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum AnalyticSweepRefusal {
    /// The arc is neither a half nor a full circle.
    ArcNotHalfOrFull {
        /// The arc's angle, in degrees.
        angle: f64,
    },
    /// The curve crosses the axis inside its ends.
    CrossesAxis,
    /// The full circle meets the axis.
    FullCircleMeetsAxis,
    /// An end of the half circle is off the axis by more than the B-rep's tolerance.
    HalfCircleEndOffAxis {
        /// The end's distance from the axis.
        distance: f64,
        /// The B-rep's tolerance, the largest distance that passes.
        tolerance: f64,
    },
    /// The line lies on the axis.
    LineOnAxis,
    /// The line is skew to the axis: it sweeps a hyperboloid, not a cone (not upstream,
    /// WR-776).
    LineSkewToAxis,
    /// The curve is neither a line nor an arc.
    NotLineOrArc,
    /// The curve runs along the axis.
    RunsAlongAxis,
}

impl core::fmt::Display for AnalyticSweepRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ArcNotHalfOrFull { angle } => {
                write!(f, "the arc of {angle} degrees is neither a half nor a full circle")
            }
            Self::CrossesAxis => f.write_str("the curve crosses the axis inside its ends"),
            Self::FullCircleMeetsAxis => f.write_str("the full circle meets the axis"),
            Self::HalfCircleEndOffAxis {
                distance,
                tolerance,
            } => write!(
                f,
                "an end of the half circle is {distance} off the axis, more than the tolerance {tolerance}"
            ),
            Self::LineOnAxis => f.write_str("the line lies on the axis"),
            Self::LineSkewToAxis => {
                f.write_str("the line is skew to the axis: it sweeps a hyperboloid, not a cone")
            }
            Self::NotLineOrArc => f.write_str("the curve is neither a line nor an arc"),
            Self::RunsAlongAxis => f.write_str("the curve runs along the axis"),
        }
    }
}

impl PrimitiveFailure {
    /// The status the C++ reports for the failure (a comparison detail).
    pub(crate) const fn comparison_status(&self) -> i32 {
        match self {
            Self::AnalyticSweepRefused(_)
            | Self::AxisNormalToProfile
            | Self::CappedRevolutionRepeats { .. }
            | Self::CappedSweepNoRepetition
            | Self::CircleNotMade
            | Self::ConeHasNoRadius { .. }
            | Self::ConeSideTooShort { .. }
            | Self::ConeSurfaceNotMade
            | Self::CurvesMakeNoLoop
            | Self::CylinderDomainNotSet
            | Self::Defect { .. }
            | Self::Failed(_)
            | Self::HeightTooSmall { .. }
            | Self::HelixNotEvaluated
            | Self::NoProfiles
            | Self::OffsetFacesMissing
            | Self::OffsetMakesNoCurves
            | Self::OffsetMakesNoSurface
            | Self::OffsetMapIndexOutOfRange { .. }
            | Self::OffsetMapMissing
            | Self::PathTurnsBack
            | Self::PolygonSideNotMade
            | Self::ProfileFrameDegenerate
            | Self::ProfileMakesNoWire
            | Self::ProfileMakesSeveralFaces { .. }
            | Self::ProfileNotOneComposite { .. }
            | Self::ProfileSlotEmpty
            | Self::ProfilesDoNotMatch { .. }
            | Self::RuledSidesTooShort { .. }
            | Self::SeamLeavesSpan { .. }
            | Self::SeamWeightNotPositive { .. }
            | Self::SectionLayersDiffer { .. }
            | Self::SectionLoopNoInterval
            | Self::SectionNotFinite
            | Self::SheetHasNoFace
            | Self::SweepAngleTooSmall { .. }
            | Self::SweepDoesNotClose
            | Self::SweepEnclosesNoMaterial
            | Self::SweptFaceNotMade
            | Self::SweptSurfaceNotMade
            | Self::TooFewProfiles { .. }
            | Self::TreeLeavesMoreBreps { .. } => SM_ERR,
            Self::AxisInsideFace => SM_ERR_AXIS_INSIDE_FACE,
            Self::ClosestPointNotFound
            | Self::EdgeWithoutCurve
            | Self::EdgeWithoutFace
            | Self::FaceWithoutSurface
            | Self::MergeGaveNoBrep
            | Self::MergeOperandMissing { .. }
            | Self::Missing(_)
            | Self::NoCurveGiven
            | Self::NoRegion
            | Self::PlanarDifferenceEmpty
            | Self::SphereEdgeNotDropped { .. }
            | Self::TreeLeftNoBrep => SM_ERR_NULL_POINTER,
            Self::HelixDeviates { .. } | Self::WireCurveLengthNotProved => {
                SM_ERR_NOT_WITHIN_TOLERANCE
            }
            Self::PlaneCannotCover
            | Self::PointNotFinite
            | Self::WireCurveEndpointNotFinite
            | Self::WireCurveTooShort
            | Self::WireHasNoCurves
            | Self::WireNotConnected => SM_ERR_INVALID_INPUT,
        }
    }

    /// The failure's stable [`ErrorKind`]: [`ErrorKind::Missing`] for
    /// [`PrimitiveFailure::Missing`], [`ErrorKind::NotWithinTolerance`] for
    /// [`PrimitiveFailure::HelixDeviates`], [`ErrorKind::InvalidInput`] for
    /// [`PrimitiveFailure::PlaneCannotCover`] and the checks of the caller's arguments and
    /// body, [`ErrorKind::Unsupported`] for a path or a sweep the planar-path sweep does not
    /// take, [`ErrorKind::Degenerate`] for a collapsed offset or planar difference,
    /// [`ErrorKind::Failed`] otherwise.
    /// [`PrimitiveFailure::Defect`] is [`ErrorKind::StageFailed`], a defect.
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        match self {
            Self::AnalyticSweepRefused(_)
            | Self::AxisNormalToProfile
            | Self::CappedRevolutionRepeats { .. }
            | Self::CappedSweepNoRepetition
            | Self::ConeHasNoRadius { .. }
            | Self::ConeSideTooShort { .. }
            | Self::CurvesMakeNoLoop
            | Self::EdgeWithoutCurve
            | Self::EdgeWithoutFace
            | Self::FaceWithoutSurface
            | Self::HeightTooSmall { .. }
            | Self::NoCurveGiven
            | Self::NoProfiles
            | Self::NoRegion
            | Self::OffsetMapIndexOutOfRange { .. }
            | Self::OffsetMapMissing
            | Self::PlaneCannotCover
            | Self::PointNotFinite
            | Self::ProfileFrameDegenerate
            | Self::ProfileMakesSeveralFaces { .. }
            | Self::ProfileNotOneComposite { .. }
            | Self::ProfileSlotEmpty
            | Self::ProfilesDoNotMatch { .. }
            | Self::SectionLayersDiffer { .. }
            | Self::SectionLoopNoInterval
            | Self::SectionNotFinite
            | Self::SweepAngleTooSmall { .. }
            | Self::TooFewProfiles { .. }
            | Self::TreeLeavesMoreBreps { .. }
            | Self::MergeOperandMissing { .. }
            | Self::WireCurveEndpointNotFinite
            | Self::WireCurveTooShort
            | Self::WireHasNoCurves
            | Self::WireNotConnected => ErrorKind::InvalidInput,
            Self::Defect { .. } | Self::MergeGaveNoBrep => ErrorKind::StageFailed,
            Self::AxisInsideFace
            | Self::CircleNotMade
            | Self::ClosestPointNotFound
            | Self::ConeSurfaceNotMade
            | Self::CylinderDomainNotSet
            | Self::Failed(_)
            | Self::HelixNotEvaluated
            | Self::OffsetFacesMissing
            | Self::OffsetMakesNoCurves
            | Self::PolygonSideNotMade
            | Self::ProfileMakesNoWire
            | Self::SeamLeavesSpan { .. }
            | Self::SeamWeightNotPositive { .. }
            | Self::SheetHasNoFace
            | Self::SphereEdgeNotDropped { .. }
            | Self::SweepEnclosesNoMaterial
            | Self::SweptFaceNotMade
            | Self::SweptSurfaceNotMade
            | Self::TreeLeftNoBrep => ErrorKind::Failed,
            Self::HelixDeviates { .. } | Self::WireCurveLengthNotProved => {
                ErrorKind::NotWithinTolerance
            }
            Self::Missing(_) => ErrorKind::Missing,
            Self::OffsetMakesNoSurface
            | Self::PlanarDifferenceEmpty
            | Self::RuledSidesTooShort { .. } => ErrorKind::Degenerate,
            Self::PathTurnsBack | Self::SweepDoesNotClose => ErrorKind::Unsupported,
        }
    }
}

impl core::fmt::Display for PrimitiveFailure {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::AnalyticSweepRefused(refusal) => refusal.fmt(f),
            Self::AxisInsideFace => {
                f.write_str("the revolution axis runs inside the face it would turn")
            }
            Self::AxisNormalToProfile => f.write_str(
                "the revolution axis is square to the profile's plane, so the turn keeps \
                 the profile in that plane and encloses no volume",
            ),
            Self::CappedRevolutionRepeats { repetitions } => write!(
                f,
                "a capped revolution repeats once, not {repetitions} times"
            ),
            Self::CappedSweepNoRepetition => {
                f.write_str("a capped repeated sweep needs at least one repetition")
            }
            Self::CircleNotMade => f.write_str("the circle could not be built"),
            Self::ClosestPointNotFound => {
                f.write_str("the closest point on the scale reference was not found")
            }
            Self::ConeHasNoRadius { base, top, minimum } => write!(
                f,
                "the cone's radii {base} and {top} are both within the tolerance {minimum}"
            ),
            Self::ConeSideTooShort { length, minimum } => write!(
                f,
                "a cone side of length {length} is not longer than the tolerance {minimum}"
            ),
            Self::ConeSurfaceNotMade => f.write_str("the cone surface could not be built"),
            Self::CurvesMakeNoLoop => f.write_str("the curves make no loop"),
            Self::CylinderDomainNotSet => {
                f.write_str("the cylinder could not be bounded to the height")
            }
            Self::Defect { why } => write!(f, "{}: {why}", ErrorKind::StageFailed),
            Self::EdgeWithoutCurve => f.write_str("the edge has no curve"),
            Self::EdgeWithoutFace => f.write_str("the edge bounds no face"),
            Self::FaceWithoutSurface => f.write_str("the face has no surface"),
            Self::Failed(what) => f.write_str(what),
            Self::HeightTooSmall { height, minimum } => write!(
                f,
                "the height {height} is below the zero tolerance {minimum}"
            ),
            Self::HelixDeviates {
                deviation,
                tolerance,
            } => write!(
                f,
                "the fitted helix strays {deviation} from the helix, more than the tolerance {tolerance}"
            ),
            Self::HelixNotEvaluated => f.write_str("the fitted helix could not be evaluated"),
            Self::MergeGaveNoBrep => f.write_str("the merge gave no result B-rep"),
            Self::MergeOperandMissing { other: false } => {
                f.write_str("the merge stage has no primary operand")
            }
            Self::MergeOperandMissing { other: true } => {
                f.write_str("the merge stage has no other operand")
            }
            Self::Missing(what) => write!(f, "{what} is missing"),
            Self::NoCurveGiven => f.write_str("no curve was given"),
            Self::NoProfiles => f.write_str("no profiles to sweep"),
            Self::NoRegion => f.write_str("there is no region to build the faces in"),
            Self::OffsetFacesMissing => f.write_str("the offset curve's faces are missing"),
            Self::OffsetMakesNoCurves => f.write_str("the untrimmed offset makes no curves"),
            Self::OffsetMakesNoSurface => {
                f.write_str("the offset collapses the surface, so it makes no surface")
            }
            Self::OffsetMapIndexOutOfRange { index, len } => write!(
                f,
                "the offset map's index {index} is outside its {len} curves"
            ),
            Self::OffsetMapMissing => f.write_str("the offset curve has no offset map"),
            Self::PathTurnsBack => f.write_str("the path turns back on itself at a corner"),
            Self::PlanarDifferenceEmpty => f.write_str(
                "the planar difference had an operand with no faces, so it made no B-rep",
            ),
            Self::PlaneCannotCover => {
                f.write_str("a face's plane cannot be grown to cover the other faces")
            }
            Self::PointNotFinite => f.write_str("point coordinate is not finite"),
            Self::PolygonSideNotMade => f.write_str("a polygon side could not be made"),
            Self::ProfileFrameDegenerate => f.write_str("the profile's frame is degenerate"),
            Self::ProfileMakesNoWire => f.write_str("a profile curve makes no wire"),
            Self::ProfileMakesSeveralFaces { faces } => {
                write!(f, "a profile makes {faces} faces, not one")
            }
            Self::ProfileNotOneComposite { composites } => write!(
                f,
                "the profile's curves make {composites} composite curves, not one"
            ),
            Self::ProfileSlotEmpty => f.write_str("a profile curve slot is empty"),
            Self::ProfilesDoNotMatch { profile } => {
                write!(f, "profile {profile} does not match the first")
            }
            Self::RuledSidesTooShort {
                lengths: [offset, generator],
                minimum,
            } => write!(
                f,
                "both ruled sides, of lengths {offset} and {generator}, are shorter than {minimum}"
            ),
            Self::SeamLeavesSpan { tau } => {
                write!(f, "a seam piece leaves its span, at {tau} across it")
            }
            Self::SeamWeightNotPositive { weight } => {
                write!(f, "a seam pcurve weight {weight} is not positive")
            }
            Self::SectionLayersDiffer { first, this } => write!(
                f,
                "the sections have different numbers of loops: {first} in the first, {this} in this one"
            ),
            Self::SectionLoopNoInterval => {
                f.write_str("a section loop has no finite parameter interval")
            }
            Self::SectionNotFinite => f.write_str("a section gives a non-finite value"),
            Self::SheetHasNoFace => f.write_str("the sheet's face could not be made"),
            Self::SphereEdgeNotDropped { tolerance } => write!(
                f,
                "the drop of a sphere patch's edge onto the cap patch found no UV curve at the tolerance {tolerance}"
            ),
            Self::SweepAngleTooSmall { angle, minimum } => write!(
                f,
                "the sweep angle {angle} is below the zero tolerance {minimum}"
            ),
            Self::SweepDoesNotClose => f.write_str("the sweep does not close"),
            Self::SweepEnclosesNoMaterial => f.write_str("the sweep encloses no material"),
            Self::SweptFaceNotMade => f.write_str("the analytic face could not be built"),
            Self::SweptSurfaceNotMade => f.write_str("no analytic surface could be built"),
            Self::TooFewProfiles { profiles } => {
                write!(f, "a skin needs at least two profiles, not {profiles}")
            }
            Self::TreeLeavesMoreBreps { left, given } => write!(
                f,
                "the Boolean tree leaves {left} B-reps, more than the {given} it was given"
            ),
            Self::TreeLeftNoBrep => f.write_str("a slot the Boolean tree leaves holds no B-rep"),
            Self::WireCurveEndpointNotFinite => f.write_str("wire curve endpoint is not finite"),
            Self::WireCurveLengthNotProved => {
                f.write_str("wire curve length could not be proved greater than tolerance")
            }
            Self::WireCurveTooShort => f.write_str("wire curve is shorter than tolerance"),
            Self::WireHasNoCurves => f.write_str("a wire requires at least one curve"),
            Self::WireNotConnected => f.write_str("wire curves do not form a connected chain"),
        }
    }
}

impl crate::SolidError {
    /// [`crate::SolidError::Failed`] for a primitive-creation routine that fails with
    /// `failure`.
    #[must_use]
    #[track_caller]
    pub(crate) fn primitive(operation: &'static str, failure: PrimitiveFailure) -> Self {
        Failure::new(operation, failure).into_error()
    }

    /// [`crate::SolidError::Failed`] for a reviewed defect of a primitive-creation routine
    /// ([`PrimitiveFailure::Defect`]), with the status [`SM_ERR_NULL_POINTER`] of the
    /// `NER` it replaces: `why` names the link of the kernel's own that is missing, and
    /// why that is the kernel's fault.
    #[must_use]
    #[track_caller]
    pub(crate) fn primitive_broken_link(operation: &'static str, why: &'static str) -> Self {
        Failure::new(operation, PrimitiveFailure::Defect { why })
            .with_status(SM_ERR_NULL_POINTER)
            .into_error()
    }

    /// The primitive-creation failure behind this error, for a
    /// [`crate::SolidError::Failed`] with a [`Reason::Primitive`].
    #[must_use]
    pub fn primitive_failure(&self) -> Option<&PrimitiveFailure> {
        match self {
            Self::Failed(f) => match &f.reason {
                Reason::Primitive(p) => Some(p),
                _ => None,
            },
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "primitive_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, T1.
