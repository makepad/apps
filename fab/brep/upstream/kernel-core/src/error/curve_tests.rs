
    use super::*;
    use crate::SolidError;

    /// A curve stage failure with `status`, as a stage site builds one.
    fn stage_failed(operation: &'static str, status: i32) -> SolidError {
        Failure::new(operation, CurveFailure::StageFailed)
            .with_status(status)
            .into_error()
    }

    /// The causes that took their class from their status have it whatever status they are
    /// recorded with (#21871).
    #[test]
    fn curve_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_reviewed_class(&[(
            CurveFailure::PieceOutsideSpan {
                a: 0.0,
                b: 2.0,
                span_start: 0.0,
                span_end: 1.0,
            },
            ErrorKind::StageFailed,
        )]);
        crate::error::tests::assert_kind_of_cause(&[
            (CurveFailure::Failed("x"), ErrorKind::Failed),
            (CurveFailure::InfiniteTangent { t: 0.25 }, ErrorKind::Failed),
            (CurveFailure::Missing("x"), ErrorKind::Missing),
            (
                CurveFailure::PointOnCurveWhenMaximising { t: 0.25 },
                ErrorKind::Failed,
            ),
            (CurveFailure::SingleLinearCurve, ErrorKind::Failed),
            (CurveFailure::ZeroDirection("x"), ErrorKind::InvalidInput),
            (CurveFailure::ZeroTangent { t: 0.25 }, ErrorKind::Failed),
        ]);
    }

    #[test]
    fn curve_failures_keep_the_status_and_kind_of_the_upstream_they_replace() {
        let cases = [
            (CurveFailure::Failed("x"), SM_ERR),
            (CurveFailure::Missing("x"), SM_ERR_NULL_POINTER),
            (CurveFailure::ZeroDirection("x"), SM_ERR_INVALID_INPUT),
        ];
        for (failure, code) in cases {
            let typed = SolidError::curve("curve::op", failure);
            let before = SolidError::Upstream {
                operation: "curve::op",
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{failure:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{failure:?}");
            assert_eq!(super::super::upstream_status(&typed), Some(code));
            assert_eq!(typed.kind(), before.kind(), "{failure:?}");
            assert_eq!(typed.operation(), before.operation(), "{failure:?}");
            assert_eq!(typed.entity(), before.entity(), "{failure:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(
                typed.is_unported_or_cancelled(),
                before.is_unported_or_cancelled()
            );
            assert!(failure.replaces_upstream_status());
            assert_eq!(typed.curve_failure(), Some(&failure));
        }
        assert_eq!(
            SolidError::curve("curve::op", CurveFailure::Missing("the curve's cache")).to_string(),
            "curve::op: the curve's cache is missing"
        );
        assert_eq!(
            SolidError::curve(
                "curve::op",
                CurveFailure::Failed("the scale is not uniform")
            )
            .to_string(),
            "curve::op: the scale is not uniform"
        );
        assert_eq!(
            SolidError::curve("curve::op", CurveFailure::ZeroDirection("the direction"))
                .to_string(),
            "curve::op: the direction is the zero vector"
        );
        assert_eq!(SolidError::sm_err("curve::op").curve_failure(), None);
    }

    /// A stage that failed is a defect that keeps its site's status; a typed cause keeps
    /// the status and kind of the bare status it replaced.
    #[test]
    fn a_stage_failure_is_a_defect_and_a_typed_cause_keeps_its_status() {
        super::super::tests::assert_stage_failure(
            &stage_failed("curve::op", SM_ERR_NULL_POINTER),
            "curve::op",
            SM_ERR_NULL_POINTER,
        );
        super::super::tests::assert_stage_failure(
            &stage_failed("curve::op", SM_ERR),
            "curve::op",
            SM_ERR,
        );
        for cause in [
            CurveFailure::SingleLinearCurve,
            CurveFailure::InfiniteTangent { t: 0.25 },
            CurveFailure::ZeroTangent { t: 0.5 },
            CurveFailure::PointOnCurveWhenMaximising { t: 0.75 },
        ] {
            let e = SolidError::curve("curve::op", cause);
            assert_eq!(e.upstream_status(), Some(SM_ERR), "{cause:?}");
            assert_eq!(e.kind(), ErrorKind::Failed, "{cause:?}");
            assert!(!e.is_defect(), "{cause:?}");
            assert!(e.is_status_answer(), "{cause:?}");
        }
        assert_eq!(
            SolidError::curve("curve::op", CurveFailure::InfiniteTangent { t: 0.25 }).to_string(),
            "curve::op: the curve's tangent at t = 0.25 is infinite"
        );
    }

    /// A reviewed defect is of class 127 with the stage failure's status, and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why = "the cache rebuilt a moment ago has no span at a parameter inside the curve";
        let defect = CurveFailure::Defect { why };
        super::super::tests::assert_defect(
            &SolidError::curve("curve::op", defect),
            &stage_failed("curve::op", SM_ERR),
            "curve::op",
            SM_ERR,
            &format!("curve::op: stage_failed: {why}"),
        );
        let missing = Failure::new("curve::op", defect)
            .with_status(SM_ERR_NULL_POINTER)
            .into_error();
        super::super::tests::assert_defect(
            &missing,
            &stage_failed("curve::op", SM_ERR_NULL_POINTER),
            "curve::op",
            SM_ERR_NULL_POINTER,
            &format!("curve::op: stage_failed: {why}"),
        );
        assert_eq!(missing.curve_failure(), Some(&defect));
        assert!(defect.replaces_upstream_status());
    }

    /// A length bracket's refusals report what they reported before the curve routines'
    /// failures joined them: status `SM_ERR`, kind `not_within_tolerance`, no upstream status
    /// (they replaced none), and the same text.
    #[test]
    fn a_length_bracket_refusal_reports_as_before() {
        let refusals = [
            (
                CurveFailure::LengthBelowFloor {
                    asked: 1e-12,
                    floor: 1e-10,
                    pieces: 8,
                },
                "curve::length_bound: a length bracket 1e-12 wide was asked, below the 1e-10 its rounding over 8 pieces allows",
            ),
            (
                CurveFailure::LengthPastPieceCap {
                    asked: 1e-9,
                    reached: 1e-6,
                    pieces: 4096,
                },
                "curve::length_bound: a length bracket 1e-9 wide was asked; at its cap of 4096 pieces it is 1e-6 wide",
            ),
        ];
        for (refusal, text) in refusals {
            let e = Failure::new("curve::length_bound", refusal).into_error();
            assert_eq!(e.sm_status(), Some(SM_ERR));
            assert_eq!(e.kind(), ErrorKind::NotWithinTolerance);
            assert_eq!(e.upstream_status(), None);
            assert_eq!(super::super::upstream_status(&e), None);
            assert_eq!(e.operation(), "curve::length_bound");
            assert_eq!(e.entity(), None);
            assert!(!refusal.replaces_upstream_status());
            assert!(e.is_status_answer());
            assert!(!e.is_port_failure());
            assert_eq!(e.to_string(), text);
            assert_eq!(e.curve_failure(), Some(&refusal));
        }
        // solidcore-side port failure, and it replaced no status either
        let piece = CurveFailure::PieceOutsideSpan {
            a: 0.0,
            b: 2.0,
            span_start: 0.0,
            span_end: 1.0,
        };
        let e = Failure::new("curve::length_bound", piece).into_error();
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::StageFailed);
        assert!(!piece.replaces_upstream_status());
        assert!(e.is_defect() && !e.is_refusal());
        assert!(!e.is_port_failure());
    }

    /// The named causes keep the status of the phrase they replace, and `upstream_status`
    /// reads it, with the kind of what they check.
    #[test]
    fn the_named_causes_keep_their_sites_statuses() {
        use crate::geom::vector3d::Vec3;
        let cases = [
            (
                CurveFailure::TooManyDerivatives { asked: 4, most: 3 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::NonUniformScale {
                    scale: Vec3::new(1.0, 2.0, 1.0),
                },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                CurveFailure::BaseCurveNotOwned {
                    edit: CurveEdit::Trim,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::NoEvaluationOfItsOwn,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                CurveFailure::CornerByCurveExtension,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                CurveFailure::SamePointToleranceNotPositive { tolerance: 0.0 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::LineDistanceNotAboveTolerance {
                    distance: 0.5,
                    tolerance: 1.0,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::MidTangentOffChord { at: 0.0 },
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                CurveFailure::BreaksNotCurrent,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::KnotPastBreaks { knot: 2.0 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::ContinuityUndefined { at: 0.5 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::ProjectionVectorZero,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::AuxiliaryVectorZero,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::AuxiliaryAlongProjection,
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::StartsApart {
                    gap: 1.0,
                    tolerance: 0.1,
                },
                SM_ERR,
                ErrorKind::NotWithinTolerance,
            ),
            (
                CurveFailure::EndsApart {
                    gap: 1.0,
                    tolerance: 0.1,
                },
                SM_ERR,
                ErrorKind::NotWithinTolerance,
            ),
            (
                CurveFailure::OffsetDirectionUnknown { direction: 4 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (CurveFailure::NoOffsetCurve, SM_ERR, ErrorKind::Degenerate),
            (CurveFailure::NoSpans, SM_ERR, ErrorKind::Degenerate),
            (
                CurveFailure::TooFewKnots { knots: 1 },
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                CurveFailure::SpanNotBSpline,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::ControlPolygonTooShort { points: 1 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::AngleOutsideArc {
                    angle_deg: 100.0,
                    start_deg: 0.0,
                    end_deg: 90.0,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::AngleHasNoNurbParameter { angle_deg: 45.0 },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                CurveFailure::FastDropUnavailable {
                    reason: FastDropBlock::NotACircle,
                },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                CurveFailure::ZeroScale { scale: 0.0 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (CurveFailure::PlacementNotSet, SM_ERR, ErrorKind::Failed),
            (CurveFailure::NurbNotTransformed, SM_ERR, ErrorKind::Failed),
            (
                CurveFailure::EllipseWithoutNurb,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                CurveFailure::EndKnotsNotClamped,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                CurveFailure::PolarConversionNotSetUp,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::RadiusNotPositive { radius: 0.0 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::OffsetRadiusNegative {
                    offset_radius: -0.5,
                    tolerance: 1e-4,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (CurveFailure::JoinOtherKind, SM_ERR, ErrorKind::Unsupported),
            (
                CurveFailure::JoinMismatch {
                    check: JoinCheck::Centre,
                    off: 1.0,
                    tolerance: 1e-6,
                },
                SM_ERR,
                ErrorKind::NotWithinTolerance,
            ),
            (
                CurveFailure::JoinOtherNotStraight { tolerance: 1e-6 },
                SM_ERR,
                ErrorKind::NotWithinTolerance,
            ),
            (
                CurveFailure::OffsetWithoutBase,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::NoOffsetDirection { t: 0.5 },
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                CurveFailure::IntervalOutsideBase,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::RangeSolutionVariables { variables: 3 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::SolutionWithoutCurve { object: 1 },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::TooFewBreakpoints { given: 1 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::SubdivisionCap { limit: 8192 },
                SM_ERR,
                ErrorKind::NotWithinTolerance,
            ),
            (
                CurveFailure::IntervalNotSplittable { lo: 0.5, hi: 0.5 },
                SM_ERR,
                ErrorKind::NotWithinTolerance,
            ),
            (
                CurveFailure::CurveNodeWithoutData,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::CurveNodeWithoutChild,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::CacheNotBuilt,
                SM_ERR_NULL_POINTER,
                ErrorKind::Failed,
            ),
            (
                CurveFailure::CacheTypeNotCurve,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::TargetDistanceMissing,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::PropertyOptionMissing {
                    option: PropertyOption::Vectors,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::SecondCurveNotOnSurface,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::NoEvaluationSlots,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::SplitOutsideInterval {
                    split: 2.0,
                    start: 0.0,
                    end: 1.0,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::SplitAtEnd {
                    split: 1.0,
                    end: 1.0,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::UnknownCurveType { curve_type: 99 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::StackTooShort { values: 6 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::PieceNotContinuous {
                    knot_gap: 0.5,
                    point_gap: 0.0,
                },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                CurveFailure::BaseCurveMethod {
                    method: BaseCurveMethod::Trim,
                },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                CurveFailure::ParameterGuessCap { limit: 1000 },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (CurveFailure::LocalSolveFailed, SM_ERR, ErrorKind::Failed),
            (
                CurveFailure::RootNotEvaluated { t: 0.5 },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                CurveFailure::FunctionUndefined {
                    t: 0.5,
                    why: FunctionGap::NoCurvature,
                },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                CurveFailure::NoPropertyFunction,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (CurveFailure::TargetDidNotDrop, SM_ERR, ErrorKind::NotFound),
            (CurveFailure::CornerOnViewAxis, SM_ERR, ErrorKind::Failed),
        ];
        for (cause, status, kind) in cases {
            let e = SolidError::curve("curve::op", cause);
            assert_eq!(e.sm_status(), Some(status), "{cause:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status), "{cause:?}");
            assert_eq!(e.kind(), kind, "{cause:?}");
            assert!(cause.replaces_upstream_status(), "{cause:?}");
            assert!(!e.is_defect(), "{cause:?}");
            assert!(e.is_status_answer(), "{cause:?}");
            assert_eq!(e.curve_failure(), Some(&cause));
        }
        assert_eq!(
            SolidError::curve(
                "curve::op",
                CurveFailure::BaseCurveNotOwned {
                    edit: CurveEdit::Reparametrise
                }
            )
            .to_string(),
            "curve::op: the curve does not own its base curve, so it cannot be reparametrised"
        );
        assert_eq!(
            SolidError::curve(
                "curve::op",
                CurveFailure::TooManyDerivatives { asked: 4, most: 3 }
            )
            .to_string(),
            "curve::op: 4 derivatives were asked, more than the 3 the routine evaluates"
        );
    }

    /// Solidcore's own join-input guards report typed `InvalidInput` records with
    /// `SM_ERR_INVALID_INPUT` and no upstream status (they replaced none).
    #[test]
    fn join_validation_causes_report_typed_invalid_input() {
        let cases = [
            CurveFailure::JoinToleranceInvalid { tolerance: -1.0 },
            CurveFailure::JoinEndpointNonFinite,
            CurveFailure::JoinChordDegenerate { length: 0.0 },
            CurveFailure::JoinSegmentLengthInvalid {
                this_len: 0.0,
                other_len: 1.0,
                step_len: 1.0,
            },
            CurveFailure::JoinIntervalInvalid {
                delta_param: f64::INFINITY,
                domain_len: f64::INFINITY,
            },
            CurveFailure::JoinScaleInvalid { scale: 0.0 },
        ];
        for cause in cases {
            let e = SolidError::curve("curve::line::join_with", cause);
            assert_eq!(e.sm_status(), Some(SM_ERR_INVALID_INPUT), "{cause:?}");
            assert_eq!(e.upstream_status(), None, "{cause:?}");
            assert_eq!(super::super::upstream_status(&e), None, "{cause:?}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{cause:?}");
            assert!(!cause.replaces_upstream_status(), "{cause:?}");
            assert!(!e.is_defect(), "{cause:?}");
            assert!(e.is_status_answer(), "{cause:?}");
            assert_eq!(e.curve_failure(), Some(&cause));
            assert!(!e.to_string().is_empty(), "{cause:?}");
        }
        let nan_err = SolidError::curve(
            "curve::line::join_with",
            CurveFailure::JoinToleranceInvalid {
                tolerance: f64::NAN,
            },
        );
        assert_eq!(nan_err.sm_status(), Some(SM_ERR_INVALID_INPUT));
        assert!(matches!(
            nan_err.curve_failure(),
            Some(CurveFailure::JoinToleranceInvalid { tolerance }) if tolerance.is_nan()
        ));
    }

    

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
