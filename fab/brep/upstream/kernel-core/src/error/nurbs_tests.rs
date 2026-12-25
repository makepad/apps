
    use super::*;
    use crate::SolidError;

    /// The B-spline causes that took their class from their status have it whatever status
    /// they are recorded with (#21871).
    #[test]
    fn b_spline_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_reviewed_class(&[(
            NurbsFailure::BSpline(BSplineFailure::DegreeOutside {
                given: 9,
                min: 1,
                max: 3,
            }),
            ErrorKind::InvalidInput,
        )]);
        let cases = [
            (BSplineFailure::EndsCoincide, ErrorKind::Failed),
            (BSplineFailure::ExpansionChangesCounts, ErrorKind::Failed),
            (BSplineFailure::Failed("x"), ErrorKind::Failed),
            (BSplineFailure::JoinNotBuilt, ErrorKind::Failed),
            (BSplineFailure::Missing("x"), ErrorKind::Missing),
            (BSplineFailure::NoNurbsForm, ErrorKind::Failed),
            (
                BSplineFailure::ParameterOutside {
                    parameter: 2.0,
                    lo: 0.0,
                    hi: 1.0,
                },
                ErrorKind::Failed,
            ),
            (BSplineFailure::RoutineFailed, ErrorKind::Failed),
            (BSplineFailure::ZeroAxis, ErrorKind::InvalidInput),
        ]
        .map(|(b, kind)| (NurbsFailure::BSpline(b), kind));
        crate::error::tests::assert_kind_of_cause(&cases);
    }

    #[test]
    fn a_stage_failure_is_a_defect_and_a_typed_cause_keeps_its_status() {
        super::super::tests::assert_stage_failure(
            &SolidError::b_spline("nurbs::op", BSplineFailure::StageFailed),
            "nurbs::op",
            SM_ERR,
        );
        for cause in [
            BSplineFailure::EndsCoincide,
            BSplineFailure::EndsApart {
                distance: 0.5,
                tolerance: 0.01,
            },
        ] {
            let e = SolidError::b_spline("nurbs::op", cause);
            assert_eq!(e.upstream_status(), Some(SM_ERR), "{cause:?}");
            assert_eq!(e.kind(), ErrorKind::Failed, "{cause:?}");
            assert!(!e.is_defect() && e.is_status_answer(), "{cause:?}");
        }
    }

    /// The named causes that replace phrase sites keep the phrase's status, so
    /// `upstream_status()` reads as before, and carry the class of what they check.
    #[test]
    fn the_named_causes_keep_the_phrase_status_and_name_their_class() {
        let invalid = [
            BSplineFailure::ContinuityNotExtendable {
                continuity: ContinuityType::C0,
            },
            BSplineFailure::DimensionNot2Or3 { dim: 4 },
            BSplineFailure::TooManyVectors { given: 3 },
            BSplineFailure::NoControlPoints,
            BSplineFailure::DegreeTooLowToReduce { degree: 1 },
            BSplineFailure::StartTangentNotGiven,
            BSplineFailure::EndTangentNotGiven,
            BSplineFailure::IntervalSelectsNoControlPoints,
            BSplineFailure::JoinEndWeightZero,
            BSplineFailure::ControlPointCountsDiffer { ours: 5, theirs: 2 },
            BSplineFailure::DegreeBelowCurrent {
                given: 2,
                current: 3,
            },
            BSplineFailure::ControlPointIndex { index: 9, count: 5 },
            BSplineFailure::ControlPointsShort {
                span: 2,
                degree: 3,
                count: 2,
            },
            BSplineFailure::SphereArcCount { given: 2 },
            BSplineFailure::NotAnArc,
            BSplineFailure::ArcRadiiDiffer {
                radius: 1.0,
                other: 2.0,
                tolerance: 1e-6,
            },
            BSplineFailure::ArcCentresApart {
                distance: 1.0,
                tolerance: 1e-6,
            },
            BSplineFailure::ArcsDoNotMeet,
            BSplineFailure::CurvesNotCoplanar { tolerance: 1e-6 },
            BSplineFailure::NetIndexOutside {
                u_index: 5,
                v_index: 0,
                u_last: 2,
                v_last: 2,
            },
            BSplineFailure::DirectionNotUOrV {
                direction: SurfParamType::Both,
            },
            BSplineFailure::DegreeTooLarge { given: u64::MAX },
            BSplineFailure::EmptyGrid {
                rows: 0,
                columns: 4,
            },
            BSplineFailure::TooFewBreakpoints { given: 1 },
            BSplineFailure::TooFewBoundaryCurves { given: 3 },
            BSplineFailure::TrimDomainOutside,
            BSplineFailure::FreeBoundaryNotDegenerate,
            BSplineFailure::NoOutputSlot,
            BSplineFailure::WeightOnNonRational,
            BSplineFailure::NoNurbGiven,
            BSplineFailure::FairBlendInputs {
                points: 2,
                tangents: 1,
            },
            BSplineFailure::DerivativeCurvesMissing,
        ];
        let unsupported = [
            BSplineFailure::NotRational,
            BSplineFailure::NotIntersectionCurve,
            BSplineFailure::ArcKindUnsupported,
        ];
        let degenerate = [
            BSplineFailure::ArcLoopDegenerate {
                radius: 0.0,
                facing: 1.0,
                tolerance: 1e-6,
            },
            BSplineFailure::GeneratorOnAxis,
            BSplineFailure::TangentsVanish,
            BSplineFailure::PatchWithoutSpan,
            BSplineFailure::PatchTooCoarse {
                u_count: 4,
                v_count: 9,
                u_degree: 3,
                v_degree: 3,
            },
            BSplineFailure::ArcSweepDegenerate { angle: 0.0 },
        ];
        let tolerance = [
            BSplineFailure::DegreeNotReducible {
                error: 0.5,
                tolerance: 0.01,
            },
            BSplineFailure::PointOffSurface {
                residual: 0.5,
                tolerance: 1e-8,
            },
            BSplineFailure::SubdivisionCap { limit: 8192 },
            BSplineFailure::IntervalNotSplittable { lo: 1.0, hi: 1.0 },
            BSplineFailure::NoFootWithinTolerance { tolerance: 1e-6 },
        ];
        // a result the method could not build from valid input: class `failed`
        let failed = [BSplineFailure::ExpansionChangesCounts];
        // the caller's missing inputs keep upstream's `NER` status
        for cause in [
            BSplineFailure::BoundaryWithoutSurface,
            BSplineFailure::BoundaryCurveMissing,
            BSplineFailure::SpineRailMissing,
            BSplineFailure::RailIntersectionsMissing,
        ] {
            let e = SolidError::b_spline("nurbs::op", cause);
            assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER), "{cause:?}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{cause:?}");
        }
        for (causes, kind) in [
            (&invalid[..], ErrorKind::InvalidInput),
            (&unsupported[..], ErrorKind::Unsupported),
            (&degenerate[..], ErrorKind::Degenerate),
            (&tolerance[..], ErrorKind::NotWithinTolerance),
            (&failed[..], ErrorKind::Failed),
        ] {
            for &cause in causes {
                let e = SolidError::b_spline("nurbs::op", cause);
                assert_eq!(e.upstream_status(), Some(SM_ERR), "{cause:?}");
                assert_eq!(e.sm_status(), Some(SM_ERR), "{cause:?}");
                assert_eq!(e.kind(), kind, "{cause:?}");
                assert!(!e.is_defect() && !e.is_refusal(), "{cause:?}");
                assert_eq!(nlib_number(&e), None, "{cause:?}");
            }
        }
        // the numbers land in the text in their order
        assert_eq!(
            BSplineFailure::ControlPointCountsDiffer { ours: 5, theirs: 2 }.to_string(),
            "the curves have 5 and 2 control points, not the same number"
        );
        assert_eq!(
            BSplineFailure::ControlPointIndex { index: 9, count: 5 }.to_string(),
            "control point 9 is past the last of 5 control points"
        );
    }

    /// A reviewed defect is of class 127 with the stage failure's status, and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why = "the knot vector the insertion just built does not rise, which insertion keeps";
        let defect = BSplineFailure::Defect { why };
        let e = SolidError::b_spline("nurbs::op", defect);
        super::super::tests::assert_defect(
            &e,
            &SolidError::b_spline("nurbs::op", BSplineFailure::StageFailed),
            "nurbs::op",
            SM_ERR,
            &format!("nurbs::op: stage_failed: {why}"),
        );
        assert_eq!(e.nurbs_failure(), Some(&NurbsFailure::BSpline(defect)));
        assert_eq!(nlib_number(&e), None);
        let missing = Failure::new("nurbs::op", NurbsFailure::BSpline(defect))
            .with_status(SM_ERR_NULL_POINTER)
            .into_error();
        super::super::tests::assert_defect(
            &missing,
            &SolidError::b_spline("nurbs::op", BSplineFailure::Missing("x")),
            "nurbs::op",
            SM_ERR_NULL_POINTER,
            &format!("nurbs::op: stage_failed: {why}"),
        );
    }

    

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
