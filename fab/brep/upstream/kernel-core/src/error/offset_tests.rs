
    use super::*;
    use crate::SolidError;

    /// The causes that took their class from their status have it whatever status they are
    /// recorded with (#21871).
    #[test]
    fn offset_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_kind_of_cause(&[
            (OffsetFailure::Failed("x"), ErrorKind::Failed),
            (OffsetFailure::Inconsistent("x"), ErrorKind::Failed),
            (OffsetFailure::InvalidValue("x"), ErrorKind::InvalidInput),
            (OffsetFailure::Missing("x"), ErrorKind::Missing),
        ]);
    }

    /// The offset failures that replaced a bare status or a stage failure keep its status and
    /// operation, and answer as the status did; their class is their own (a defect's is
    /// [`ErrorKind::StageFailed`]), and so is their entity (the input face a cause names, where
    /// the stage failure named none). A sample of each converted file
    /// (`offset_executive/{crossing_loops,cavity,reach,step_gaps}`, `draft`).
    #[test]
    fn offset_failures_keep_the_status_of_the_upstream_they_replace() {
        let face = FaceId::from_index(3);
        let defect = OffsetFailure::Defect { why: "x" };
        // (the operation, the failure, the status kept, its class)
        let samples = [
            (
                "offset::offset_executive::crossing_loops::resolve_crossing_loops",
                defect,
                Some(SM_ERR_ASSERT_FAILURE),
                ErrorKind::StageFailed,
            ),
            (
                "offset::offset_executive::cavity::is_cavity_region",
                defect,
                Some(SM_ERR_NULL_POINTER),
                ErrorKind::StageFailed,
            ),
            (
                "offset::offset_executive::crossing_loops::resolve_crossing_loops",
                OffsetFailure::FaceHasNoSurface { face },
                None,
                ErrorKind::InvalidInput,
            ),
            (
                "offset::draft",
                OffsetFailure::FaceHasNoSurface { face },
                Some(SM_ERR_INVALID_INPUT),
                ErrorKind::InvalidInput,
            ),
            (
                "offset::draft",
                OffsetFailure::FaceHasNoOuterFaceuse { face },
                Some(SM_ERR_INVALID_INPUT),
                ErrorKind::InvalidInput,
            ),
            (
                "offset::offset_executive::step_gaps",
                OffsetFailure::LoopGapPassLimit {
                    face: Some(face),
                    limit: 64,
                },
                None,
                ErrorKind::StageFailed,
            ),
            (
                "offset::offset_executive::step_gaps",
                OffsetFailure::LoopGapEndsAmbiguous {
                    face: None,
                    end_distance: 1e-4,
                    start_distance: 2e-4,
                    tolerance: 1e-3,
                },
                None,
                ErrorKind::StageFailed,
            ),
            (
                "offset::offset_executive::step_gaps",
                OffsetFailure::SplitAtEdgeEnd {
                    face: None,
                    vertex_tolerance: 1e-3,
                },
                None,
                ErrorKind::StageFailed,
            ),
            (
                "offset::op",
                OffsetFailure::Failed("x"),
                None,
                ErrorKind::Failed,
            ),
        ];
        let statuses = [
            SM_ERR_ASSERT_FAILURE,
            SM_ERR_NULL_POINTER,
            SM_ERR_NULL_POINTER,
            SM_ERR_INVALID_INPUT,
            SM_ERR_INVALID_INPUT,
            SM_ERR,
            SM_ERR,
            SM_ERR,
            SM_ERR,
        ];
        for ((operation, failure, kept, class), code) in samples.into_iter().zip(statuses) {
            assert!(failure.replaces_upstream_status());
            let typed = match kept {
                Some(status) => Failure::new(operation, failure).with_status(status),
                None => Failure::new(operation, failure),
            }
            .into_error();
            let before = SolidError::Upstream {
                operation,
                code,
                entity: failure.entity(),
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(super::super::upstream_status(&typed), Some(code));
            assert_eq!(typed.kind(), class, "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), before.entity(), "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(
                typed.is_unported_or_cancelled(),
                before.is_unported_or_cancelled()
            );
            assert_eq!(typed.offset_failure(), Some(&failure));
        }
        // the face is said once, after the text, as the bare status's entity was
        assert_eq!(
            Failure::new("offset::draft", OffsetFailure::FaceHasNoSurface { face })
                .with_status(SM_ERR_INVALID_INPUT)
                .into_error()
                .to_string(),
            "offset::draft: invalid input: the face has no surface (face 3)"
        );
        assert_eq!(
            SolidError::offset(
                "offset::op",
                OffsetFailure::LoopGapPassLimit {
                    face: Some(face),
                    limit: 64,
                },
            )
            .to_string(),
            "offset::op: stage_failed: the gap search of an offset face's loops closes one gap \
             per pass and reached its limit of 64 passes before a pass found no gap (face 3)"
        );
        // a refusal replaced no status and does not answer as one
        let folds = SolidError::offset(
            "offset::op",
            OffsetFailure::Folds {
                face: FaceId::from_index(1),
                distance: 2.0,
                largest: 1.0,
                at: None,
            },
        );
        assert_eq!(folds.upstream_status(), None);
        assert_eq!(SolidError::sm_err("offset::op").offset_failure(), None);
    }

    /// Every offset failure's class, and whether it is a phrase (a routine's failure not yet
    /// given a cause of its own) or a defect of the kernel, pinned. A new reason must answer
    /// all three (`kind`, `is_phrase` and `is_defect` match exhaustively) and adds its arm to
    /// `name` and its row here, each at its place in name order, so a caller outside the
    /// crate, which has to match with a wildcard, still gets its class and never only its
    /// text (#15035). Nothing is numbered: the rows are checked to be in name order.
    #[test]
    fn every_offset_failure_keeps_its_class() {
        use OffsetFailure as O;
        let face = FaceId::from_index(1);
        // (the failure, its class, a phrase, a defect, whether it replaces an upstream status),
        // in name order
        let pinned = [
            (
                O::BlendRailWithoutSupport {
                    edge: EdgeId::from_index(2),
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::BlendSectionNotFound { face },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::BossInsetsPart {
                    face,
                    distance: 2.0,
                    below: 1.0,
                },
                ErrorKind::OffsetCollapses,
                false,
                false,
                false,
            ),
            (
                O::BreakthroughWindingUnresolved { face: Some(face) },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (O::BrepNotGiven, ErrorKind::InvalidInput, false, false, true),
            (
                O::Collapses {
                    face,
                    distance: -5.0,
                    radius: 5.0,
                },
                ErrorKind::OffsetCollapses,
                false,
                false,
                false,
            ),
            (
                O::CrossingUndecided,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::CurveKindUnsupported {
                    edge: None,
                    curve_type: 0,
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            // a failure reviewed as the kernel's fault, with its reason
            (
                O::Defect { why: "x" },
                ErrorKind::StageFailed,
                false,
                true,
                true,
            ),
            (
                O::DistanceUnresolved {
                    distance: 1e-9,
                    resolution: 1e-6,
                },
                ErrorKind::InvalidInput,
                false,
                false,
                false,
            ),
            (
                O::DraftClosesWall {
                    face,
                    wall: face,
                    largest: 0.04,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::EdgeHasNoCurve { edge: None },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::EdgeOffsetsUnpaired {
                    edge: EdgeId::from_index(4),
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::EdgeVanishes {
                    edge: None,
                    face: None,
                },
                ErrorKind::OffsetEdgeVanishes,
                false,
                false,
                false,
            ),
            (
                O::EdgeuseHasNoEdge {
                    edgeuse: EdgeuseId::from_index(3),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::EdgeuseHasNoFaceuse {
                    edgeuse: EdgeuseId::from_index(3),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::EdgeuseHasNoMate {
                    edgeuse: EdgeuseId::from_index(3),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::EdgeuseHasNoRadial {
                    edgeuse: EdgeuseId::from_index(3),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::EdgeuseHasNoUvTrim { edge: None },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::EdgeuseNotGiven,
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::ExactCurveUncut,
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::ExtendedCurveOffDomain {
                    edge: None,
                    outside: 12.5,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::ExtendedEdgeUntrimmed,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ExtendedFaceCollapses {
                    face,
                    distance: 0.5,
                },
                ErrorKind::OffsetCollapses,
                false,
                false,
                true,
            ),
            (
                O::FaceCloses {
                    face,
                    beside: [face, face],
                    largest: 0.5,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            // its class is its cause's
            (
                O::FaceDomainUnresolved,
                ErrorKind::Failed,
                false,
                false,
                true,
            ),
            (
                O::FaceHasNoFaceuse { face },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::FaceHasNoOuterFaceuse { face },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::FaceHasNoSurface { face },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::FaceMoveEmpty {
                    faces: 0,
                    distance: 1.0,
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::FacesApart { face },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::FacesMoveRefused {
                    refusal: OffsetFacesRefusal::NoRoom,
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::FaceuseHasNoFace {
                    faceuse: FaceuseId::from_index(2),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::FaceuseHasNoMate {
                    faceuse: FaceuseId::from_index(2),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::FaceuseHasNoShell {
                    faceuse: FaceuseId::from_index(2),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::FaceuseNotGiven,
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (O::Failed("x"), ErrorKind::Failed, true, false, true),
            (
                O::Folds {
                    face,
                    distance: 2.0,
                    largest: 1.0,
                    at: None,
                },
                ErrorKind::OffsetFolds,
                false,
                false,
                false,
            ),
            (
                O::FollowedBlendIncomplete,
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            // its cause decides
            (
                O::GapCornerBlendNotMade {
                    edge: EdgeId::from_index(4),
                },
                ErrorKind::Failed,
                false,
                false,
                true,
            ),
            (
                O::GapEndWithoutEdge {
                    edge: EdgeId::from_index(4),
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            // a consistency check of the kernel's own data that did not hold: its fault
            (O::Inconsistent("x"), ErrorKind::Failed, true, true, true),
            (
                O::InvalidValue("x"),
                ErrorKind::InvalidInput,
                true,
                false,
                true,
            ),
            (
                O::LaminaEdgeOtherSide,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::LocalFaceNotListed,
                ErrorKind::StageFailed,
                false,
                true,
                true,
            ),
            (
                O::LoopGapEndsAmbiguous {
                    face: None,
                    end_distance: 1e-4,
                    start_distance: 2e-4,
                    tolerance: 1e-3,
                },
                ErrorKind::StageFailed,
                false,
                true,
                true,
            ),
            (
                O::LoopGapOpen {
                    face: None,
                    beside: None,
                    off: 2e-3,
                    tolerance: 1e-3,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::LoopGapPassLimit {
                    face: None,
                    limit: 64,
                },
                ErrorKind::StageFailed,
                false,
                true,
                true,
            ),
            (
                O::LoopGapUncertified { face: None },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::LoopsCross {
                    face: None,
                    crossing: LoopCrossing::SharesEdge,
                },
                ErrorKind::OffsetLoopsCross,
                false,
                false,
                false,
            ),
            (
                O::LooseTangentEdge {
                    edge: None,
                    max_drop_to_surf: 0.5,
                    meet_tol: 1e-4,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (O::Missing("x"), ErrorKind::Missing, true, false, true),
            (
                O::MoveCollapses {
                    face,
                    distance: -1.0,
                },
                ErrorKind::OffsetCollapses,
                false,
                false,
                true,
            ),
            (
                O::NarrowerThanWall {
                    face,
                    distance: -5.0,
                },
                ErrorKind::OffsetCollapses,
                false,
                false,
                false,
            ),
            (
                O::NotCertified {
                    face,
                    distance: 2.0,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::OffsetBaseKindUnsupported { surface_type: 7 },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::PastSide {
                    face,
                    side: face,
                    largest: 480.0,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::PeriodicBranchAmbiguous,
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::PeriodicSeamIncidence {
                    face: FaceId::from_index(1),
                    seam: EdgeId::from_index(2),
                    ends: 4,
                    rims: 1,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::RailIntervalsDiffer {
                    first: [0.0, 1.0],
                    second: [0.0, 2.0],
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ReachUncertified { face },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::SeamOpened { face },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::SelfIntersectionWithoutUvCurve { face },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::SheetClosedBesideOpen { face },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::SheetFaceVanishes {
                    face,
                    distance: -21.0,
                },
                ErrorKind::OffsetCollapses,
                false,
                false,
                false,
            ),
            (
                O::SheetNonManifold {
                    edge: EdgeId::from_index(2),
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::SheetNotJoined {
                    defect: "CurveOffSheet",
                    stage: "the closedness check (S2)",
                    cause: None,
                    face: Some(face),
                    edge: Some(EdgeId::from_index(2)),
                    unextended: None,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::SheetOffsetEmpty { distance: -10.0 },
                ErrorKind::OffsetCollapses,
                false,
                false,
                false,
            ),
            (
                O::ShellFaceNotOfBody { index: 1 },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::ShellFeatureOverhangsRound {
                    at: [1.0, 2.0, 3.0],
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ShellHasNoRegion {
                    shell: ShellId::from_index(1),
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::ShellLeavesNoCavity { distance: -5.0 },
                ErrorKind::OffsetCollapses,
                false,
                false,
                true,
            ),
            (
                O::ShellTangentCurveUncertified,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ShellTangentUvUnmatched,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ShellTangentVertexMoveTooFar {
                    moved: 1e-3,
                    bound: 1e-5,
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ShellVoidsTouch {
                    face: FaceId::from_index(1),
                    at: [1.0, 2.0, 3.0],
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ShellWallUnresolved {
                    wall: 0.1,
                    smallest: 0.25,
                },
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::SideMissesFace {
                    face,
                    side: face,
                    vertex: VertexId::from_index(4),
                    clear: 4.5,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::SplitAtEdgeEnd {
                    face: None,
                    vertex_tolerance: 1e-3,
                },
                ErrorKind::StageFailed,
                false,
                true,
                true,
            ),
            // a stage that failed with no reason the kernel names: its fault, in its class
            (O::StageFailed, ErrorKind::StageFailed, false, true, true),
            (
                O::TangentBranchUncertified,
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::TangentEndOffCurve,
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::TangentGapsAtConcaveEdge,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::ToleranceUnresolved { tolerance: 1e-13 },
                ErrorKind::InvalidInput,
                false,
                false,
                false,
            ),
            (
                O::TrimPastExtension,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::TubeFolds {
                    edge: EdgeId::from_index(2),
                    distance: 1.2,
                    largest: Some(1.0),
                },
                ErrorKind::OffsetFolds,
                false,
                false,
                false,
            ),
            (
                O::TubeNotCertified {
                    edge: EdgeId::from_index(2),
                    distance: 1.2,
                },
                ErrorKind::OffsetFolds,
                false,
                false,
                false,
            ),
            (
                O::UnnamedFaceHasNoSurface,
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::Unsound {
                    what: Unsoundness::NotManifoldSolid,
                },
                ErrorKind::Unsupported,
                false,
                false,
                false,
            ),
            (
                O::VertexArcInPlane,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::VertexArcMissesPlane {
                    distance: 30.0,
                    radius: 1.0,
                },
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            // its cause decides
            (
                O::VertexArcsNotOneSphere,
                ErrorKind::Failed,
                false,
                false,
                true,
            ),
            (
                O::VertexCurveNotArc,
                ErrorKind::Unsupported,
                false,
                false,
                true,
            ),
            (
                O::VertexNotGiven,
                ErrorKind::InvalidInput,
                false,
                false,
                true,
            ),
            (
                O::WallsMeetAcross {
                    face,
                    distance: 1.0,
                    largest: 1.0,
                },
                ErrorKind::OffsetCollapses,
                false,
                false,
                false,
            ),
            (
                O::WallsTouch {
                    face: None,
                    contact: WallContact::Touch,
                },
                ErrorKind::OffsetWallsTouch,
                false,
                false,
                false,
            ),
        ];
        let name = |o: &O| -> &'static str {
            match o {
                O::BlendRailWithoutSupport { .. } => "BlendRailWithoutSupport",
                O::BlendSectionNotFound { .. } => "BlendSectionNotFound",
                O::BreakthroughWindingUnresolved { .. } => "BreakthroughWindingUnresolved",
                O::BrepNotGiven => "BrepNotGiven",
                O::Collapses { .. } => "Collapses",
                O::NarrowerThanWall { .. } => "NarrowerThanWall",
                O::CrossingUndecided => "CrossingUndecided",
                O::CurveKindUnsupported { .. } => "CurveKindUnsupported",
                O::Defect { .. } => "Defect",
                O::DistanceUnresolved { .. } => "DistanceUnresolved",
                O::DraftClosesWall { .. } => "DraftClosesWall",
                O::EdgeHasNoCurve { .. } => "EdgeHasNoCurve",
                O::EdgeOffsetsUnpaired { .. } => "EdgeOffsetsUnpaired",
                O::EdgeVanishes { .. } => "EdgeVanishes",
                O::EdgeuseHasNoEdge { .. } => "EdgeuseHasNoEdge",
                O::EdgeuseHasNoFaceuse { .. } => "EdgeuseHasNoFaceuse",
                O::EdgeuseHasNoMate { .. } => "EdgeuseHasNoMate",
                O::EdgeuseHasNoRadial { .. } => "EdgeuseHasNoRadial",
                O::EdgeuseHasNoUvTrim { .. } => "EdgeuseHasNoUvTrim",
                O::EdgeuseNotGiven => "EdgeuseNotGiven",
                O::ExactCurveUncut => "ExactCurveUncut",
                O::ExtendedEdgeUntrimmed => "ExtendedEdgeUntrimmed",
                O::ExtendedFaceCollapses { .. } => "ExtendedFaceCollapses",
                O::FaceCloses { .. } => "FaceCloses",
                O::FaceDomainUnresolved => "FaceDomainUnresolved",
                O::FaceHasNoFaceuse { .. } => "FaceHasNoFaceuse",
                O::FaceHasNoOuterFaceuse { .. } => "FaceHasNoOuterFaceuse",
                O::FaceHasNoSurface { .. } => "FaceHasNoSurface",
                O::FaceMoveEmpty { .. } => "FaceMoveEmpty",
                O::FaceMoveSurfacesUnmatched { .. } => "FaceMoveSurfacesUnmatched",
                O::FacesApart { .. } => "FacesApart",
                O::FacesMoveRefused { .. } => "FacesMoveRefused",
                O::FaceuseHasNoFace { .. } => "FaceuseHasNoFace",
                O::FaceuseHasNoMate { .. } => "FaceuseHasNoMate",
                O::FaceuseHasNoShell { .. } => "FaceuseHasNoShell",
                O::FaceuseNotGiven => "FaceuseNotGiven",
                O::Failed(_) => "Failed",
                O::Folds { .. } => "Folds",
                O::FollowedBlendIncomplete => "FollowedBlendIncomplete",
                O::GapCornerBlendNotMade { .. } => "GapCornerBlendNotMade",
                O::GapEndWithoutEdge { .. } => "GapEndWithoutEdge",
                O::Inconsistent(_) => "Inconsistent",
                O::InvalidValue(_) => "InvalidValue",
                O::LaminaEdgeOtherSide => "LaminaEdgeOtherSide",
                O::LocalFaceNotListed => "LocalFaceNotListed",
                O::LoopGapEndsAmbiguous { .. } => "LoopGapEndsAmbiguous",
                O::LoopGapOpen { .. } => "LoopGapOpen",
                O::LoopGapPassLimit { .. } => "LoopGapPassLimit",
                O::LoopGapUncertified { .. } => "LoopGapUncertified",
                O::LoopsCross { .. } => "LoopsCross",
                O::LooseTangentEdge { .. } => "LooseTangentEdge",
                O::ExtendedCurveOffDomain { .. } => "ExtendedCurveOffDomain",
                O::Missing(_) => "Missing",
                O::MoveCollapses { .. } => "MoveCollapses",
                O::NotCertified { .. } => "NotCertified",
                O::OffsetBaseKindUnsupported { .. } => "OffsetBaseKindUnsupported",
                O::PastSide { .. } => "PastSide",
                O::PeriodicBranchAmbiguous => "PeriodicBranchAmbiguous",
                O::PeriodicSeamIncidence { .. } => "PeriodicSeamIncidence",
                O::RailIntervalsDiffer { .. } => "RailIntervalsDiffer",
                O::ReachUncertified { .. } => "ReachUncertified",
                O::SeamOpened { .. } => "SeamOpened",
                O::SectionOrderLost { .. } => "SectionOrderLost",
                O::SheetClosedBesideOpen { .. } => "SheetClosedBesideOpen",
                O::SheetNotJoined { .. } => "SheetNotJoined",
                O::SheetFaceVanishes { .. } => "SheetFaceVanishes",
                O::SheetNonManifold { .. } => "SheetNonManifold",
                O::SheetOffsetEmpty { .. } => "SheetOffsetEmpty",
                O::SelfIntersectionWithoutUvCurve { .. } => "SelfIntersectionWithoutUvCurve",
                O::ShellFaceNotOfBody { .. } => "ShellFaceNotOfBody",
                O::ShellFeatureOverhangsRound { .. } => "ShellFeatureOverhangsRound",
                O::ShellHasNoRegion { .. } => "ShellHasNoRegion",
                O::ShellLeavesNoCavity { .. } => "ShellLeavesNoCavity",
                O::ShellTangentCurveUncertified => "ShellTangentCurveUncertified",
                O::ShellTangentUvUnmatched => "ShellTangentUvUnmatched",
                O::ShellTangentVertexMoveTooFar { .. } => "ShellTangentVertexMoveTooFar",
                O::ShellVoidsTouch { .. } => "ShellVoidsTouch",
                O::ShellWallUnresolved { .. } => "ShellWallUnresolved",
                O::SideMissesFace { .. } => "SideMissesFace",
                O::SplitAtEdgeEnd { .. } => "SplitAtEdgeEnd",
                O::StageFailed => "StageFailed",
                O::TangentBranchUncertified => "TangentBranchUncertified",
                O::TangentEndOffCurve => "TangentEndOffCurve",
                O::TangentGapsAtConcaveEdge => "TangentGapsAtConcaveEdge",
                O::ToleranceUnresolved { .. } => "ToleranceUnresolved",
                O::TrimPastExtension => "TrimPastExtension",
                O::TubeFolds { .. } => "TubeFolds",
                O::TubeNotCertified { .. } => "TubeNotCertified",
                O::UnnamedFaceHasNoSurface => "UnnamedFaceHasNoSurface",
                O::Unsound { .. } => "Unsound",
                O::VertexArcInPlane => "VertexArcInPlane",
                O::VertexArcMissesPlane { .. } => "VertexArcMissesPlane",
                O::VertexArcsNotOneSphere => "VertexArcsNotOneSphere",
                O::VertexCurveNotArc => "VertexCurveNotArc",
                O::VertexNotGiven => "VertexNotGiven",
                O::WallsMeetAcross { .. } => "WallsMeetAcross",
                O::BossInsetsPart { .. } => "BossInsetsPart",
                O::WallsTouch { .. } => "WallsTouch",
            }
        };
        let names: Vec<&str> = pinned.iter().map(|(o, ..)| name(o)).collect();
        assert!(
            names.windows(2).all(|w| w[0] < w[1]),
            "each failure is listed once, in name order: {names:?}"
        );
        for (o, class, phrase, defect, replaces) in &pinned {
            assert_eq!(o.kind(), *class, "{o:?}");
            assert_eq!(o.is_phrase(), *phrase, "{o:?}");
            assert_eq!(o.is_defect(), *defect, "{o:?}");
            // what replaced a bare status is a phrase, a stage failure built on purpose, or a
            // cause named at a site of `offset_faces` or `offset_geometry_creation` that returned
            // a status (TE-O-18, TE-O-19); `FaceCloses` and `DraftClosesWall` are refusals of
            // their own, raised where no status was returned
            assert_eq!(o.replaces_upstream_status(), *replaces, "{o:?}");
        }
    }

    /// A joined offset that could not be closed says what was found and where, and nothing
    /// more: the constructor builds no body, so the message claims no apart result (a caller
    /// that moves the faces apart says so with its own result).
    #[test]
    fn a_sheet_not_joined_says_what_was_found_and_builds_nothing() {
        let not_joined = |cause, unextended| OffsetFailure::SheetNotJoined {
            defect: "CurveOffSheet",
            stage: "the closedness check (S2)",
            cause,
            face: Some(FaceId::from_index(1)),
            edge: Some(EdgeId::from_index(2)),
            unextended,
        };
        assert_eq!(
            not_joined(None, None).to_string(),
            "the joined offset could not be closed at edge 2 of face 1 in the closedness \
             check (S2) (CurveOffSheet)"
        );
        assert_eq!(
            not_joined(
                Some(ErrorKind::Failed),
                Some((ErrorKind::OffsetFolds, "extend"))
            )
            .to_string(),
            format!(
                "the joined offset could not be closed at edge 2 of face 1 in the closedness \
                 check (S2) (CurveOffSheet, {}; beside it a face's unmoved copy was not \
                 extended: extend, {})",
                ErrorKind::Failed.name(),
                ErrorKind::OffsetFolds.name()
            )
        );
    }

    #[test]
    fn a_stage_failure_is_a_defect_with_its_sites_status() {
        for status in [SM_ERR, SM_ERR_NULL_POINTER] {
            let e = SolidError::offset_stage_failed("offset::op", status);
            super::super::tests::assert_stage_failure(&e, "offset::op", status);
            assert_eq!(e.offset_failure(), Some(&OffsetFailure::StageFailed));
        }
    }

    /// A reviewed defect is of class 127 with the stage failure's status, and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why =
            "the offset edge use just built has no mate, which the offset's own pairing gives it";
        let defect = OffsetFailure::Defect { why };
        for status in [SM_ERR, SM_ERR_NULL_POINTER] {
            let e = Failure::new("offset::op", defect)
                .with_status(status)
                .into_error();
            super::super::tests::assert_defect(
                &e,
                &SolidError::offset_stage_failed("offset::op", status),
                "offset::op",
                status,
                &format!("offset::op: stage_failed: {why}"),
            );
            assert_eq!(e.offset_failure(), Some(&defect));
            assert_eq!(e.entity(), None);
        }
        assert_eq!(
            SolidError::offset("offset::op", defect).sm_status(),
            Some(SM_ERR)
        );
    }

    /// The causes named at the bare and stage sites of `offset_faces` and
    /// `offset_geometry_creation` answer with the status of the site they replaced, for the
    /// goldens (`upstream_status`), and name the input's entity where they carry one.
    #[test]
    fn the_named_offset_causes_keep_the_status_of_their_site() {
        let edge = EdgeId::from_index(4);
        let face = FaceId::from_index(3);
        let samples = [
            (
                OffsetFailure::FacesMoveRefused {
                    refusal: OffsetFacesRefusal::NoEffect,
                },
                SM_ERR,
                None,
            ),
            (
                OffsetFailure::BlendRailWithoutSupport { edge },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edge(edge)),
            ),
            (
                OffsetFailure::EdgeHasNoCurve { edge: Some(edge) },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edge(edge)),
            ),
            (
                OffsetFailure::FaceHasNoSurface { face },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Face(face)),
            ),
            (
                OffsetFailure::MoveCollapses {
                    face,
                    distance: -2.0,
                },
                SM_ERR,
                Some(EntityRef::Face(face)),
            ),
            (
                OffsetFailure::FaceMoveEmpty {
                    faces: 0,
                    distance: 1.0,
                },
                SM_ERR_INVALID_INPUT,
                None,
            ),
            (
                OffsetFailure::CurveKindUnsupported {
                    edge: None,
                    curve_type: 7,
                },
                SM_ERR_NULL_POINTER,
                None,
            ),
            (OffsetFailure::ExtendedEdgeUntrimmed, SM_ERR, None),
            (OffsetFailure::LocalFaceNotListed, SM_ERR, None),
            (OffsetFailure::VertexArcsNotOneSphere, SM_ERR, None),
            (
                OffsetFailure::UnnamedFaceHasNoSurface,
                SM_ERR_NULL_POINTER,
                None,
            ),
            // and those of `offset_executive::p1` (TE-O-18)
            (
                OffsetFailure::OffsetBaseKindUnsupported { surface_type: 7 },
                SM_ERR,
                None,
            ),
            (
                OffsetFailure::EdgeOffsetsUnpaired { edge },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edge(edge)),
            ),
            (
                OffsetFailure::GapEndWithoutEdge { edge },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edge(edge)),
            ),
            (
                OffsetFailure::GapCornerBlendNotMade { edge },
                SM_ERR,
                Some(EntityRef::Edge(edge)),
            ),
            (OffsetFailure::FaceuseNotGiven, SM_ERR_NULL_POINTER, None),
            (
                OffsetFailure::SelfIntersectionWithoutUvCurve { face },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Face(face)),
            ),
            (
                OffsetFailure::FaceuseHasNoFace {
                    faceuse: FaceuseId::from_index(2),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Faceuse(FaceuseId::from_index(2))),
            ),
            // and those of `offset_executive::p2` (TE-O-18)
            (OffsetFailure::BrepNotGiven, SM_ERR_NULL_POINTER, None),
            (
                OffsetFailure::ShellLeavesNoCavity { distance: -5.0 },
                SM_ERR_INVALID_INPUT,
                None,
            ),
            (
                OffsetFailure::ShellWallUnresolved {
                    wall: 0.1,
                    smallest: 0.25,
                },
                SM_ERR_INVALID_INPUT,
                None,
            ),
            (
                OffsetFailure::ShellFeatureOverhangsRound {
                    at: [1.0, 2.0, 3.0],
                },
                SM_ERR_INVALID_INPUT,
                None,
            ),
            (
                OffsetFailure::ShellVoidsTouch {
                    face,
                    at: [1.0, 2.0, 3.0],
                },
                SM_ERR_INVALID_INPUT,
                None,
            ),
            (
                OffsetFailure::ShellFaceNotOfBody { index: 1 },
                SM_ERR_INVALID_INPUT,
                None,
            ),
            (
                OffsetFailure::ExtendedFaceCollapses {
                    face,
                    distance: 0.5,
                },
                SM_ERR,
                Some(EntityRef::Face(face)),
            ),
            (OffsetFailure::TrimPastExtension, SM_ERR, None),
            (
                OffsetFailure::FaceHasNoFaceuse { face },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Face(face)),
            ),
            (
                OffsetFailure::FaceuseHasNoShell {
                    faceuse: FaceuseId::from_index(2),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Faceuse(FaceuseId::from_index(2))),
            ),
            (
                OffsetFailure::ShellHasNoRegion {
                    shell: ShellId::from_index(1),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Shell(ShellId::from_index(1))),
            ),
            (
                OffsetFailure::FaceuseHasNoMate {
                    faceuse: FaceuseId::from_index(2),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Faceuse(FaceuseId::from_index(2))),
            ),
            (
                OffsetFailure::EdgeuseHasNoEdge {
                    edgeuse: EdgeuseId::from_index(3),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edgeuse(EdgeuseId::from_index(3))),
            ),
            (
                OffsetFailure::EdgeuseHasNoMate {
                    edgeuse: EdgeuseId::from_index(3),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edgeuse(EdgeuseId::from_index(3))),
            ),
            (
                OffsetFailure::EdgeuseHasNoRadial {
                    edgeuse: EdgeuseId::from_index(3),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edgeuse(EdgeuseId::from_index(3))),
            ),
            (
                OffsetFailure::EdgeuseHasNoFaceuse {
                    edgeuse: EdgeuseId::from_index(3),
                },
                SM_ERR_NULL_POINTER,
                Some(EntityRef::Edgeuse(EdgeuseId::from_index(3))),
            ),
        ];
        for (cause, status, entity) in samples {
            // the creator's face list is the executive's own (`build_local`): a defect
            let defect = matches!(cause, OffsetFailure::LocalFaceNotListed);
            assert!(cause.replaces_upstream_status(), "{cause:?}");
            assert!(!cause.is_phrase(), "{cause:?}");
            assert_eq!(cause.is_defect(), defect, "{cause:?}");
            let e = SolidError::offset("offset::op", cause);
            assert_eq!(e.upstream_status(), Some(status), "{cause:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.sm_status(), Some(status), "{cause:?}");
            assert_eq!(e.entity(), entity, "{cause:?}");
            assert_eq!(e.is_defect(), defect, "{cause:?}");
        }
        // a solidcore-native refusal (#21743) replaced no status: it is not an upstream
        // status, but reports `SM_ERR` to the comparison and names its edge
        let cause = OffsetFailure::ExtendedCurveOffDomain {
            edge: Some(edge),
            outside: 12.5,
        };
        assert!(!cause.replaces_upstream_status(), "{cause:?}");
        assert!(!cause.is_phrase() && !cause.is_defect(), "{cause:?}");
        let e = SolidError::offset("offset::op", cause);
        assert_eq!(e.upstream_status(), None, "{cause:?}");
        assert_eq!(e.sm_status(), Some(SM_ERR), "{cause:?}");
        assert_eq!(e.entity(), Some(EntityRef::Edge(edge)), "{cause:?}");
        assert_eq!(e.kind(), ErrorKind::Unsupported, "{cause:?}");
        // a site that kept another status keeps it through `with_status`
        let e = Failure::new("offset::op", OffsetFailure::FaceHasNoOuterFaceuse { face })
            .with_status(SM_ERR_INVALID_INPUT)
            .into_error();
        assert_eq!(e.upstream_status(), Some(SM_ERR_INVALID_INPUT));
        assert_eq!(
            e.to_string(),
            "offset::op: invalid input: the face has no face use on the outside of its body \
             (face 3)"
        );
        // a contextual cause's kept cause decides its class: a defect, a refusal, or
        // neither (an invalid input), whose own class the cause keeps
        for cause in [
            OffsetFailure::FaceDomainUnresolved,
            OffsetFailure::VertexArcsNotOneSphere,
            OffsetFailure::GapCornerBlendNotMade { edge },
        ] {
            let around = |inner: SolidError| {
                Failure::new("offset::op", cause)
                    .caused_by(inner)
                    .into_error()
            };
            let defect = around(SolidError::offset_stage_failed("offset::inner", SM_ERR));
            assert!(defect.is_defect() && !defect.is_refusal(), "{cause:?}");
            assert_eq!(defect.upstream_status(), Some(SM_ERR));
            let refusal = around(SolidError::offset(
                "offset::inner",
                OffsetFailure::Folds {
                    face,
                    distance: 2.0,
                    largest: 1.0,
                    at: None,
                },
            ));
            assert!(refusal.is_refusal() && !refusal.is_defect(), "{cause:?}");
            assert_eq!(refusal.upstream_status(), Some(SM_ERR));
            let input = around(SolidError::invalid_input(
                "geom::extent2d::Extent2d::intersect",
                "disjoint",
            ));
            assert!(!input.is_refusal() && !input.is_defect(), "{cause:?}");
            assert_eq!(input.kind(), ErrorKind::Failed);
            assert_eq!(
                input.cause().map(SolidError::kind),
                Some(ErrorKind::InvalidInput)
            );
            assert_eq!(input.upstream_status(), Some(SM_ERR));
        }
    }

    /// A body whose edge or vertex tolerance grew past its certificate's bound is refused
    /// naming the input's entity it comes from and both numbers (#15035); the reasons without
    /// an entity name none.
    #[test]
    fn an_unsound_body_names_the_entity_its_check_names() {
        let edge = EntityRef::Edge(EdgeId::from_index(4));
        let grown = |entity| OffsetFailure::Unsound {
            what: Unsoundness::ToleranceBeyondBound {
                entity,
                tolerance: 2e-4,
                bound: 1e-5,
            },
        };
        assert_eq!(grown(Some(edge)).entity(), Some(edge));
        assert_eq!(grown(Some(edge)).kind(), ErrorKind::Unsupported);
        assert_eq!(
            grown(Some(edge)).to_string(),
            "the tolerance at edge 4 of the input grew to 2e-4, past the 1e-5 its certificate \
             allows: refused, the input unchanged"
        );
        // an edge or vertex that comes from none of the input's
        assert_eq!(grown(None).entity(), None);
        assert_eq!(
            grown(None).to_string(),
            "the tolerance of an edge or vertex grew to 2e-4, past the 1e-5 its certificate \
             allows: refused, the input unchanged"
        );
        for (what, says) in [
            (
                Unsoundness::LoopOrientationUndecided,
                "a loop of the body built has a certified area that leaves its orientation \
                 undecided",
            ),
            (
                Unsoundness::LoopGapNotClosable,
                "a gap in a loop of the body built cannot be closed within the tolerances its \
                 certificates allow",
            ),
        ] {
            let o = OffsetFailure::Unsound { what };
            assert_eq!(what.entity(), None);
            assert_eq!(o.entity(), None);
            assert_eq!(
                o.to_string(),
                format!("{says}: refused, the input unchanged")
            );
        }
    }

    

    

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
