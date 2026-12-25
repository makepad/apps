
    use super::*;
    use crate::SolidError;

    /// Each sweep cause keeps the status of the upstream `return` it replaced, answers
    /// with it as that `Upstream` did, and has its class.
    #[test]
    fn the_sweep_causes_keep_their_status_and_have_their_class() {
        use crate::topology::{BrepId, EdgeId, FaceId};
        let edge = EdgeId::from_index(3);
        let cases = [
            (
                SweepFailure::NullTarget,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::NullProfileCurve,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::EdgeWithoutCurve { edge },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::FaceWithoutSurface {
                    face: FaceId::from_index(2),
                },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::BrepWithoutInfiniteRegion {
                    brep: EntityRef::Brep(BrepId::from_index(1)),
                },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::UntaggedSilhouetteEdge { edge },
                SM_ERR_NULL_POINTER,
                ErrorKind::Unsupported,
            ),
            (
                SweepFailure::FaceCopyByFullTurn,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::UntaggedFace {
                    face: FaceId::from_index(2),
                },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::UntaggedEdge { edge },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::MergeOtherBodyConsumed,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::FaceAlreadySwept,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::SweepImageOfOtherKind {
                    image: EntityRef::Edge(edge),
                    expected: SweptKind::Vertex,
                    found: SweptKind::Edge,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::SweepTooShort {
                    moved: 1e-7,
                    least: 2e-6,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::RotationPastFullTurn { degrees: 450.0 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::PointOnRotationAxis {
                    distance: 0.0,
                    least: 1e-12,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::EdgeCrossesRotationAxis,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::EdgeEndsOffCurve {
                    distance: 1e-3,
                    tolerance: 1e-6,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::BaseCurveEndsCoincide,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::FaceVerticesCoincide,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::ProfileCurveNotThreeDimensional { dim: 2 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SweepFailure::BaseGeometryBuildsNothing,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SweepFailure::CurveWithoutBSplineForm {
                    entity: Some(EntityRef::Edge(edge)),
                },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SweepFailure::MergeOfTwoSweptEntities {
                    record: SweepRecord::SweptImage,
                },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SweepFailure::NearlyPerpendicularLine {
                    apart: 1e-3,
                    eps: 1e-6,
                },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SweepFailure::SweptBodyNotManifoldSolid,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SweepFailure::SweptSurfaceNormalsDisagree { dot: 0.5 },
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SweepFailure::CurveTangentToSweep,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SweepFailure::CylinderPieceNotOneFace { faces: 0 },
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SweepFailure::SweptFaceWithoutBoundary,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SweepFailure::SweptWallNearlySingular,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SweepFailure::SweptEdgeCurveDropped,
                SM_ERR_NULL_POINTER,
                ErrorKind::Degenerate,
            ),
            (
                SweepFailure::RevolutionSweepsNoFace,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SweepFailure::ProfileCurveStepFailed {
                    step: ProfileCurveStep::Nurbs,
                },
                SM_ERR,
                ErrorKind::Failed,
            ),
        ];
        for (failure, code, kind) in cases {
            let typed = SolidError::sweep("sweep::op", failure);
            let before = SolidError::Upstream {
                operation: "sweep::op",
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{failure:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{failure:?}");
            assert_eq!(super::super::upstream_status(&typed), Some(code));
            assert_eq!(typed.kind(), kind, "{failure:?}");
            assert_eq!(failure.kind(), kind, "{failure:?}");
            assert_eq!(typed.operation(), before.operation(), "{failure:?}");
            assert!(!typed.is_port_failure(), "{failure:?}");
            assert_eq!(typed.entity(), before.entity(), "{failure:?}");
            assert_eq!(
                typed.is_unported_or_cancelled(),
                before.is_unported_or_cancelled(),
                "{failure:?}"
            );
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert!(failure.replaces_upstream_status(), "{failure:?}");
            assert_eq!(typed.sweep_failure(), Some(&failure));
        }
        // a site whose status is not its cause's default keeps it
        let kept = SolidError::sweep_with_status(
            "sweep::op",
            SweepFailure::EdgeWithoutCurve { edge },
            SM_ERR,
        );
        assert_eq!(kept.upstream_status(), Some(SM_ERR));
        assert_eq!(kept.kind(), ErrorKind::InvalidInput);
        assert_eq!(
            SolidError::sweep("sweep::op", SweepFailure::EdgeWithoutCurve { edge }).to_string(),
            "sweep::op: edge 3 has no curve"
        );
        assert_eq!(
            SolidError::sweep("sweep::op", SweepFailure::FaceAlreadySwept).to_string(),
            "sweep::op: the face was already swept"
        );
        assert_eq!(SolidError::sm_err("sweep::op").sweep_failure(), None);
    }

    /// A face swept into its own body (#21673) is a refusal of solidcore's own: status
    /// `SM_ERR`, class `invalid_input`, and no upstream status (upstream returns success).
    #[test]
    fn a_face_swept_into_its_body_is_solidcores_own_refusal() {
        let into = SweepFailure::FaceSweptIntoBody {
            face: FaceId::from_index(0),
            depth: 5.0,
            tolerance: 1e-6,
        };
        let e = SolidError::sweep("sweep::op", into);
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), None);
        assert!(!into.replaces_upstream_status());
        assert_eq!(e.sweep_failure(), Some(&into));
        assert_eq!(
            e.to_string(),
            "sweep::op: face 0 is swept into its own body, 5e0 against its outward normal (more than 1e-6), not into the infinite region"
        );
    }

    /// An axis-side search that ran out of pieces (#25645) is a refusal of solidcore's own:
    /// status `SM_ERR`, class `unsupported`, no upstream status, and it names its bound.
    #[test]
    fn an_undecided_axis_side_is_solidcores_own_refusal() {
        let undecided = SweepFailure::AxisSideUndecided { pieces: 4096 };
        let e = SolidError::sweep("sweep::op", undecided);
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        assert_eq!(e.upstream_status(), None);
        assert!(!undecided.replaces_upstream_status());
        assert_eq!(e.sweep_failure(), Some(&undecided));
        assert_eq!(
            e.to_string(),
            "sweep::op: which side of the axis the profile reaches was not decided within the search's 4096 Bézier pieces, so the sweep is refused rather than guessed"
        );
    }

    /// The chord end condition's checks of its caller's sections (#15863) are refusals of
    /// solidcore's own: status `SM_ERR`, class `invalid_input`, no upstream status, and each
    /// names its end or its section count.
    #[test]
    fn the_chord_end_refusals_are_solidcores_own_invalid_input() {
        let cases = [
            (
                SweepFailure::LoftChordEndSections { sections: 1 },
                "a loft whose ends leave toward their neighbouring sections needs two sections, not 1",
            ),
            (
                SweepFailure::LoftChordEndNoStep { end: 0 },
                "loft end 0: no parameter step between the end section and its neighbour",
            ),
            (
                SweepFailure::LoftChordEndNotFinite { end: 1 },
                "loft end 1: the step toward the neighbouring section is not a finite number",
            ),
        ];
        for (failure, says) in cases {
            let e = SolidError::sweep("sweep::op", failure);
            assert_eq!(e.sm_status(), Some(SM_ERR), "{failure:?}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{failure:?}");
            assert_eq!(e.upstream_status(), None, "{failure:?}");
            assert!(!failure.replaces_upstream_status(), "{failure:?}");
            assert_eq!(e.sweep_failure(), Some(&failure));
            assert_eq!(e.to_string(), format!("sweep::op: {says}"));
        }
    }

    /// A railed loft's refusal reports what it reported before the sweep routines' failures
    /// joined it: status `SM_ERR`, kind `not_within_tolerance`, and no upstream status (it
    /// replaced none).
    #[test]
    fn a_railed_loft_refusal_reports_as_before() {
        let cap = SweepFailure::RailPastStationCap {
            asked: 1e-6,
            reached: 1e-3,
            wires: 64,
        };
        let e = SolidError::sweep("sweep::loft_rails", cap);
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::NotWithinTolerance);
        assert_eq!(e.upstream_status(), None);
        assert_eq!(super::super::upstream_status(&e), None);
        assert!(!cap.replaces_upstream_status());
        assert!(e.is_status_answer());
        assert!(!e.is_port_failure());
    }

    

    /// A reviewed defect is of class 127 with the status of the phrase cause it replaces,
    /// and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why =
            "the swept edge the sweep just made has no curve, which the sweep always gives it";
        let defect = SweepFailure::Defect { why };
        let op = "sweep::op";
        super::super::tests::assert_defect(
            &SolidError::sweep_defect(op, why),
            &SolidError::sweep(op, SweepFailure::FaceAlreadySwept),
            op,
            SM_ERR,
            &format!("{op}: stage_failed: {why}"),
        );
        let missing = SolidError::sweep_null_defect(op, why);
        super::super::tests::assert_defect(
            &missing,
            &SolidError::sweep(op, SweepFailure::NullTarget),
            op,
            SM_ERR_NULL_POINTER,
            &format!("{op}: stage_failed: {why}"),
        );
        assert_eq!(missing.sweep_failure(), Some(&defect));
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
