
    use super::*;
    use crate::SolidError;

    /// A reviewed defect is of class 127 with the stage failure's status, and names its
    /// stage and why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why =
            "the loop the imprint just closed has a free end, which its own walk never leaves";
        let defect = BooleanFailure::Defect {
            stage: BooleanStage::CloseLoop,
            why,
        };
        let op = "boolean::op";
        let e = super::super::Failure::new(op, defect).into_error();
        super::super::tests::assert_defect(
            &e,
            &SolidError::boolean_stage_failed(op, BooleanStage::CloseLoop, "x"),
            op,
            SM_ERR,
            &format!("{op}: stage_failed: closing an intersection loop failed: {why}"),
        );
        assert_eq!(e.entity(), None);
        assert!(matches!(
            e.failure().map(|f| &f.reason),
            Some(super::super::Reason::Boolean(b)) if *b == defect
        ));
    }

    /// Each named cause of the merge and the topology intersector (#19856) keeps the
    /// status its site had and has its class; the two defect forms keep theirs.
    #[test]
    fn the_merge_causes_keep_their_statuses_and_classes() {
        use super::super::{ErrorKind as K, SM_ERR_NULL_POINTER as NULL};
        use BooleanFailure as F;
        let step = ClassificationStep::Homogenize;
        let cases = [
            (F::FaceWithoutSurface, NULL, K::InvalidInput),
            (F::EdgeWithoutCurve, NULL, K::InvalidInput),
            (F::MergeWithoutOperands, NULL, K::InvalidInput),
            (F::OperandWithoutFaces, NULL, K::InvalidInput),
            (F::TreeOperatorWithoutOperands, SM_ERR, K::InvalidInput),
            (F::UnknownTreeOperator { code: 9 }, SM_ERR, K::InvalidInput),
            (F::NoSurfacesToMerge, SM_ERR, K::InvalidInput),
            (F::SliceNeedsSheet, SM_ERR, K::InvalidInput),
            (F::EdgeNotSplit, SM_ERR, K::Failed),
            (F::TreeBooleanFailed, SM_ERR, K::Failed),
            (F::FaceInNoRegion, SM_ERR, K::Failed),
            (F::VertexInNoRegion, SM_ERR, K::Failed),
            (F::NoRadialEdgeUse, SM_ERR, K::Failed),
            (F::EmptyResult, SM_ERR, K::Failed),
            (F::ClassificationStepFailed { step }, SM_ERR, K::Failed),
            (F::ExistingRelationBetter, SM_ERR, K::Failed),
            (F::CoincidenceUnresolved, SM_ERR, K::Failed),
            (F::CoincidentEdgeEndsDiffer, SM_ERR, K::Failed),
            (F::CoincidentEdgeEndMatesConflict, SM_ERR, K::Failed),
            (F::CoincidentEdgeCollapsed, SM_ERR, K::Failed),
            (F::EdgeRelationNotRepaired, SM_ERR, K::Failed),
            (F::NoCommonSubinterval, SM_ERR, K::Failed),
            (F::NotRelatedPair, SM_ERR, K::Failed),
            (F::IntervalEdgeNotMade, SM_ERR, K::Failed),
            (F::OverlapGroupNotReplaced, SM_ERR, K::Failed),
            (
                F::SelfLoopSplitReachesVertex { needed: Some(0.5) },
                SM_ERR,
                K::Failed,
            ),
            (
                F::SelfLoopSplitReachesVertex { needed: None },
                SM_ERR,
                K::Failed,
            ),
            (
                F::AbsorbedCoverReachesVertex { needed: 0.5 },
                SM_ERR,
                K::Failed,
            ),
            (F::SelfLoopLeavesReach { reach: 0.5 }, SM_ERR, K::Failed),
            (F::LoopVertexUnrelated, NULL, K::Failed),
            (F::IntersectionCurveNotCopyable, SM_ERR, K::Unsupported),
            (F::IntersectionEdgeLeftOut, SM_ERR, K::Failed),
            (F::DegenerateCurveOnEdges, SM_ERR, K::Unsupported),
            (F::FaceListLimit { limit: 4 }, SM_ERR, K::Unsupported),
            (F::EdgeListLimit { limit: 4 }, SM_ERR, K::Unsupported),
            (
                F::VertexPairNotDropped {
                    brep_gap: 0.5,
                    other_gap: 0.25,
                },
                SM_ERR,
                K::NotConverged,
            ),
            (
                F::CoincidentFacesNotSettled { passes: 4 },
                SM_ERR,
                K::Unsupported,
            ),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::boolean("boolean::op", failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(failure.kind(), kind, "{failure:?}");
            assert!(!e.is_defect(), "{failure:?}");
            assert_eq!(e.to_string(), format!("boolean::op: {failure}"));
        }
        // the numbers a cause carries are in its words
        let e = SolidError::boolean(
            "boolean::op",
            F::VertexPairNotDropped {
                brep_gap: 0.5,
                other_gap: 0.25,
            },
        );
        assert!(e.to_string().contains("0.5 and 0.25"), "{e}");
        assert!(F::ClassificationStepFailed { step }
            .to_string()
            .contains(&step.to_string()));
        // the two defect forms: the stage failure's status, and the null pointer's
        let why = "a link the kernel keeps is gone";
        for (e, status) in [
            (
                SolidError::boolean_defect("boolean::op", BooleanStage::Merge, why),
                SM_ERR,
            ),
            (
                SolidError::boolean_null_defect("boolean::op", BooleanStage::Merge, why),
                NULL,
            ),
        ] {
            assert!(e.is_defect(), "{e:?}");
            assert_eq!(e.sm_status(), Some(status), "{e:?}");
            assert!(e.to_string().ends_with(why), "{e}");
        }
        // named self-intersecting operand refusal: keeps SM_ERR and InvalidInput
        let self_xsect = SolidError::boolean(
            "boolean::op",
            F::OperandSelfIntersects {
                face_a: FaceId::from_index(24),
                face_b: FaceId::from_index(35),
                in_other: false,
                at: Point3::new(15.1415, -2.5903, 2.0),
            },
        );
        assert!(!self_xsect.is_defect(), "{self_xsect:?}");
        assert_eq!(self_xsect.sm_status(), Some(SM_ERR));
        assert_eq!(self_xsect.kind(), K::InvalidInput);
        assert_eq!(self_xsect.entity(), None);
        assert!(
            self_xsect.to_string().contains("faces 24 and 35"),
            "{self_xsect}"
        );
        // named defect cause (#31708): keeps SM_ERR and StageFailed (is_defect)
        let void_result = SolidError::boolean("boolean::op", F::ResultBoundsNoMaterial);
        assert!(void_result.is_defect(), "{void_result:?}");
        assert_eq!(void_result.sm_status(), Some(SM_ERR));
        assert_eq!(void_result.kind(), K::StageFailed);
        assert_eq!(void_result.entity(), None);
        assert_eq!(
            void_result.to_string(),
            format!("boolean::op: {}", F::RESULT_BOUNDS_NO_MATERIAL)
        );
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
