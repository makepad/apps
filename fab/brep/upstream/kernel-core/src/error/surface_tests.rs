
    use super::*;
    use crate::error::EntityRef;
    use crate::SolidError;

    /// The causes that took their class from their status have it whatever status they are
    /// recorded with (#21871).
    #[test]
    fn surface_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_kind_of_cause(&[
            (SurfaceFailure::AsItselfNetUnexpected, ErrorKind::Failed),
            (SurfaceFailure::AsItselfWeightNotPositive, ErrorKind::Failed),
            (SurfaceFailure::DirectrixNotFound, ErrorKind::Failed),
            (SurfaceFailure::EllipseBoundsNotCertified, ErrorKind::Failed),
            (
                SurfaceFailure::EllipsesNotOnOneExactPlane,
                ErrorKind::Failed,
            ),
            (SurfaceFailure::EvaluationFailedBefore, ErrorKind::Failed),
            (SurfaceFailure::ExtensionNotMadeInBracket, ErrorKind::Failed),
            (SurfaceFailure::ExtensionSpanNotPositive, ErrorKind::Failed),
            (SurfaceFailure::ExtensionSpansPastBound, ErrorKind::Failed),
            (SurfaceFailure::ExtensionTowardFailed, ErrorKind::Failed),
            (SurfaceFailure::Failed("x"), ErrorKind::Failed),
            (SurfaceFailure::GeneratorCircleUndefined, ErrorKind::Failed),
            (SurfaceFailure::InvalidValue("x"), ErrorKind::InvalidInput),
            (SurfaceFailure::InvertedPointOffOffset, ErrorKind::Failed),
            (SurfaceFailure::IsoCircleUndefined, ErrorKind::Failed),
            (SurfaceFailure::Missing("x"), ErrorKind::Missing),
            (SurfaceFailure::NetNotCertified, ErrorKind::Failed),
            (SurfaceFailure::NoCommonEllipsePlane, ErrorKind::Failed),
            (SurfaceFailure::NoNonsingularStepoff, ErrorKind::Failed),
            (
                SurfaceFailure::OffSurface("x"),
                ErrorKind::NotWithinTolerance,
            ),
            (SurfaceFailure::OutsideDomain("x"), ErrorKind::OutsideDomain),
            (SurfaceFailure::PlaneCanvasNotFinite, ErrorKind::Failed),
            (SurfaceFailure::PlanesLineNearlySingular, ErrorKind::Failed),
            (SurfaceFailure::PointNotOnGenerator, ErrorKind::Failed),
            (
                SurfaceFailure::PointOffSurface,
                ErrorKind::NotWithinTolerance,
            ),
            (SurfaceFailure::PointOnAxis, ErrorKind::Failed),
            (SurfaceFailure::RevolutionArcOutOfRange, ErrorKind::Failed),
            (SurfaceFailure::RevolutionAxisDegenerate, ErrorKind::Failed),
            (SurfaceFailure::RotationSenseUndefined, ErrorKind::Failed),
            (SurfaceFailure::VectorNotDropped, ErrorKind::Failed),
        ]);
    }

    #[test]
    fn surface_failures_keep_the_status_and_kind_of_the_upstream_they_replace() {
        let cases = [
            (SurfaceFailure::Failed("x"), SM_ERR),
            (SurfaceFailure::Missing("x"), SM_ERR_NULL_POINTER),
            (SurfaceFailure::InvalidValue("x"), SM_ERR_INVALID_INPUT),
            (
                SurfaceFailure::PlaneOffsetDisplacementNotFinite,
                SM_ERR_INVALID_INPUT,
            ),
            (
                SurfaceFailure::WallTrimRailKnotsIncompatible,
                SM_ERR_INVALID_INPUT,
            ),
            (SurfaceFailure::OutsideDomain("x"), SM_ERR_OUTSIDE_OF_DOMAIN),
            (SurfaceFailure::OffSurface("x"), SM_ERR_NOT_WITHIN_TOLERANCE),
        ];
        for (failure, code) in cases {
            let typed = SolidError::surface("surface::op", failure);
            let before = SolidError::Upstream {
                operation: "surface::op",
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
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
        assert_eq!(
            SolidError::surface(
                "surface::op",
                SurfaceFailure::Missing("the surface's cache")
            )
            .to_string(),
            "surface::op: the surface's cache is missing"
        );
        assert_eq!(
            SolidError::surface(
                "surface::op",
                SurfaceFailure::Failed("the generator has no NURB form")
            )
            .to_string(),
            "surface::op: the generator has no NURB form"
        );
        assert_eq!(
            SolidError::surface(
                "surface::op",
                SurfaceFailure::OffSurface("the point is off")
            )
            .to_string(),
            "surface::op: the point is off"
        );
        assert_eq!(SolidError::sm_err("surface::op").surface_failure(), None);
    }

    /// The named causes of the general surface evaluation (TE-O-07) keep the status of the
    /// phrase cause each replaced, with their own class.
    #[test]
    fn the_surface_evaluation_causes_keep_their_status_with_their_class() {
        use ErrorKind as K;
        let cases = [
            (
                SurfaceFailure::DerivativeOrderTooHigh { max: 3 },
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::NoNurb, SM_ERR_NULL_POINTER, K::InvalidInput),
            (SurfaceFailure::UnsupportedCacheKind, SM_ERR, K::Unsupported),
            (
                SurfaceFailure::SurfaceCacheNotBuilt,
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (
                SurfaceFailure::SurfaceCacheTreeNotBuilt,
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (
                SurfaceFailure::SurfaceCacheHasNoTree,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::CurveCacheNotBuilt,
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (
                SurfaceFailure::CurveCacheTreeNotBuilt,
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (
                SurfaceFailure::ApproximationNotConverged {
                    achieved: 2e-3,
                    tolerance: 1e-3,
                },
                SM_ERR,
                K::StageFailed,
            ),
            (
                SurfaceFailure::ParameterOutsideInterval { param: 2.0 },
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::ZeroLengthTangent, SM_ERR, K::Degenerate),
            (SurfaceFailure::NoNormal, SM_ERR, K::Degenerate),
            (SurfaceFailure::ParallelNormals, SM_ERR, K::Degenerate),
            (
                SurfaceFailure::NormalsCancel,
                SM_ERR_INVALID_INPUT,
                K::Degenerate,
            ),
            (SurfaceFailure::TangentAlongNormal, SM_ERR, K::Degenerate),
            (
                SurfaceFailure::TooFewSolverVariables { needed: 2 },
                SM_ERR,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::InputNotGiven {
                    what: SolveInput::Plane,
                },
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::TrimmedCacheHasNoFace,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::EndPointOutsideDomain,
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::TooFewUniqueKnots, SM_ERR, K::Degenerate),
            (
                SurfaceFailure::UnsupportedTangencyType,
                SM_ERR,
                K::Unsupported,
            ),
            (
                SurfaceFailure::InvalidDerivativeSurface,
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::PointDoesNotDrop, SM_ERR, K::Failed),
            (SurfaceFailure::NoParameterDirection, SM_ERR, K::Failed),
            (
                SurfaceFailure::ReferencePointOnBoundary,
                SM_ERR,
                K::Degenerate,
            ),
            (SurfaceFailure::NoTangentTowardDirection, SM_ERR, K::Failed),
            (SurfaceFailure::AtPole, SM_ERR, K::Unsupported),
        ];
        for (failure, code, kind) in cases {
            let typed = SolidError::surface("surface::op", failure);
            assert_eq!(typed.sm_status(), Some(code), "{failure:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{failure:?}");
            assert_eq!(typed.kind(), kind, "{failure:?}");
            assert!(typed.is_status_answer(), "{failure:?}");
            assert_eq!(typed.is_defect(), kind == K::StageFailed, "{failure:?}");
            assert_eq!(typed.surface_failure(), Some(&failure));
            assert!(!typed.to_string().is_empty());
        }
        assert_eq!(
            SolidError::surface(
                "surface::op",
                SurfaceFailure::InputNotGiven {
                    what: SolveInput::TargetDistance
                }
            )
            .to_string(),
            "surface::op: the target distance was not given"
        );
        // a cache failure's defect-ness follows its cause
        let defect =
            SolidError::surface("surface::inner", SurfaceFailure::Defect { why: "the step" });
        let chained = Failure::new("surface::op", SurfaceFailure::SurfaceCacheNotBuilt)
            .caused_by(defect)
            .into_error();
        assert!(chained.is_defect());
        assert_eq!(chained.sm_status(), Some(SM_ERR_NULL_POINTER));
    }

    /// A sample of the second set of converted files (`extend` and its sides, `side`,
    /// `implicit`, the volumes, `srf_in_volume`, `procedural_blend` and its offset,
    /// `trim_srf_cache`): each keeps the operation, status, kind and entity of its
    /// `Upstream`.
    #[test]
    fn the_extend_volume_and_blend_samples_keep_their_upstream_answers() {
        let samples = [
            (
                "surface::extend::analytic::analytic_extended_sides",
                SurfaceFailure::Failed("the joint is not an interior knot"),
                SM_ERR,
            ),
            (
                "surface::extend::ball",
                SurfaceFailure::Failed("the B-spline surface has no NURB"),
                SM_ERR,
            ),
            (
                "surface::volume::p1::Volume::copy",
                SurfaceFailure::Failed("a plain volume cannot be copied"),
                SM_ERR,
            ),
            (
                "surface::srf_in_volume",
                SurfaceFailure::Failed("the volume's inversion failed"),
                SM_ERR,
            ),
            (
                "surface::procedural_blend::ProceduralBlend::read_from_db",
                SurfaceFailure::Missing("the input stream"),
                SM_ERR_NULL_POINTER,
            ),
            (
                "surface::trim_srf_cache::TrimSrfCache::build_tree_with_face",
                SurfaceFailure::DisjointFaceDomain,
                SM_ERR_INVALID_INPUT,
            ),
            (
                "surface::side",
                SurfaceFailure::Failed("the iso curve has no NURB"),
                SM_ERR,
            ),
        ];
        for (operation, failure, code) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), before.kind(), "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
        }
        // the re-certification refusal keeps the face the bare status named
        let face = EntityRef::Face(crate::topology::FaceId::from_index(3));
        let typed = Failure::new(
            "surface::procedural_blend::recertify_faces",
            SurfaceFailure::NetNotCertified,
        )
        .at(face)
        .into_error();
        let before = SolidError::Upstream {
            operation: "surface::procedural_blend::recertify_faces",
            code: SM_ERR,
            entity: Some(face),
        };
        assert_eq!(typed.sm_status(), before.sm_status());
        assert_eq!(typed.upstream_status(), Some(SM_ERR));
        assert_eq!(typed.kind(), before.kind());
        assert_eq!(typed.operation(), before.operation());
        assert_eq!(typed.entity(), Some(face));
        assert_eq!(typed.is_status_answer(), before.is_status_answer());
    }

    /// Each named cause keeps the status of the phrase it replaced and says its class; a
    /// cause that chains the stage's error keeps it.
    #[test]
    fn the_solver_causes_keep_their_status_and_say_their_class() {
        let op = "surface::op";
        let cases: [(SurfaceFailure, i32, ErrorKind); 17] = [
            (
                SurfaceFailure::SolverWithout {
                    part: SolverPart::SurfaceCache,
                },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::SolveCacheNotMade,
                SM_ERR_NULL_POINTER,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::LineDirectionZero,
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (SurfaceFailure::EmptyDomain, SM_ERR, ErrorKind::InvalidInput),
            (
                SurfaceFailure::BlendDefinitionNotFromBoundary,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::BlendSurfaceNotMade,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::MergedRangeReversed {
                    start: 1.0,
                    end: 0.5,
                },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::KnotsAndContinuitiesDisagree {
                    knots: 3,
                    continuities: 4,
                },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::DegenerateParameterNotFound,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::DistanceNotEnclosed,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::FartherThanGuess {
                    found: 2.0,
                    guess: 1.0,
                },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::SingularBoundaryNotPole {
                    boundary: 1.0,
                    found: 2.0,
                },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::RecursionPastBound { bound: 16 },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::IsoCurveKindNotLiftable,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SurfaceFailure::NoContinuousDomain,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (SurfaceFailure::NothingLifted, SM_ERR, ErrorKind::Failed),
            (
                SurfaceFailure::SolverWithout {
                    part: SolverPart::CurveTree,
                },
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::surface(op, failure);
            assert_eq!(e.upstream_status(), Some(status), "{e:?}");
            assert_eq!(e.kind(), kind, "{e:?}");
            assert_eq!(e.operation(), op, "{e:?}");
            assert_eq!(e.surface_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{e:?}");
            assert!(e.to_string().starts_with(op), "{e}");
        }
        // the site's status, through `with_status`, keeps the class
        let e = Failure::new(op, SurfaceFailure::LineDirectionZero)
            .with_status(SM_ERR)
            .into_error();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        // a chained cause is kept
        let stage = SolidError::invalid_input("stage::op", "bad");
        let e = Failure::new(op, SurfaceFailure::SolveCacheNotMade)
            .caused_by(stage.clone())
            .into_error();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.cause(), Some(&stage));
    }

    

    /// The named causes of the offset and procedural blend surfaces keep the status of the
    /// phrase causes they replaced, with the kind their condition is: the caller's input, or
    /// a failure of the geometry.
    #[test]
    fn the_named_offset_and_blend_causes_keep_the_status_they_replaced() {
        use crate::error::ErrorKind as K;
        let cases = [
            (
                SurfaceFailure::BlendCurveNotBSpline,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::BlendDefinitionUnreadable,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::CurveDimensionTooLarge,
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::NoBSplineForm, SM_ERR, K::Unsupported),
            (
                SurfaceFailure::DoesNotContinueAsItself,
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::OffsetNestedTooDeep, SM_ERR, K::InvalidInput),
            (
                SurfaceFailure::DerivativeOrderTooHigh { max: 3 },
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::BaseSurfaceNotOwned, SM_ERR, K::InvalidInput),
            (
                SurfaceFailure::RecordDoesNotRebuild,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (SurfaceFailure::NetNotCertified, SM_ERR, K::Failed),
            (SurfaceFailure::NoNormal, SM_ERR, K::Degenerate),
            (
                SurfaceFailure::SurfaceNotBSplineKind,
                SM_ERR_NULL_POINTER,
                K::Unsupported,
            ),
            (SurfaceFailure::InvertedPointOffOffset, SM_ERR, K::Failed),
            (SurfaceFailure::ExtensionTowardFailed, SM_ERR, K::Failed),
            (SurfaceFailure::RevolutionArcOutOfRange, SM_ERR, K::Failed),
            (SurfaceFailure::ExtensionSpanNotPositive, SM_ERR, K::Failed),
            (SurfaceFailure::ExtensionSpansPastBound, SM_ERR, K::Failed),
            (SurfaceFailure::AsItselfNetUnexpected, SM_ERR, K::Failed),
            (SurfaceFailure::RevolutionAxisDegenerate, SM_ERR, K::Failed),
            (SurfaceFailure::GeneratorCircleUndefined, SM_ERR, K::Failed),
            (SurfaceFailure::AsItselfWeightNotPositive, SM_ERR, K::Failed),
            (SurfaceFailure::RotationSenseUndefined, SM_ERR, K::Failed),
            (SurfaceFailure::NoNonsingularStepoff, SM_ERR, K::Failed),
        ];
        for (failure, code, kind) in cases {
            let e = SolidError::surface("surface::op", failure);
            assert_eq!(e.sm_status(), Some(code), "{failure:?}");
            assert_eq!(e.upstream_status(), Some(code), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(code), "{failure:?}");
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.surface_failure(), Some(&failure));
            assert!(!e.is_defect(), "{failure:?}");
        }
    }

    /// The named causes of a plane on ellipses have status `SM_ERR` and class `failed`.
    #[test]
    fn the_plane_on_ellipses_causes_have_their_status_and_class() {
        let op = "surface::op";
        for failure in [
            SurfaceFailure::NoCommonEllipsePlane,
            SurfaceFailure::EllipseBoundsNotCertified,
            SurfaceFailure::EllipsesNotOnOneExactPlane,
            SurfaceFailure::PlaneCanvasNotFinite,
        ] {
            let e = SolidError::surface(op, failure);
            assert_eq!(e.upstream_status(), Some(SM_ERR), "{failure:?}");
            assert_eq!(e.kind(), ErrorKind::Failed, "{failure:?}");
            assert_eq!(e.surface_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
    }

    /// The named causes keep the status of the phrase each replaced, so `upstream_status`
    /// (which most goldens units read) is unchanged; their class says whose the failure is,
    /// and a cause chained under one decides whether it is a defect.
    #[test]
    fn the_analytic_and_swept_causes_keep_their_status_and_say_their_class() {
        let op = "surface::op";
        let cases = [
            (
                SurfaceFailure::OperationNotTaken,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SurfaceFailure::LineCrossingSingular,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SurfaceFailure::PlanesLineNearlySingular,
                SM_ERR_WARNING,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::ScaleNotUniform,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::TrimDomainOutside,
                SM_ERR,
                ErrorKind::OutsideDomain,
            ),
            (
                SurfaceFailure::NurbAxesParallel,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SurfaceFailure::PlaneTangentUnmeasurable,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (SurfaceFailure::NurbNotMade, SM_ERR, ErrorKind::Failed),
            (
                SurfaceFailure::NurbEvaluationFailed,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::RadiusNotPositive,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::SurfaceWithoutGenerator,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::DomainPastApex,
                SM_ERR_INVALID_INPUT,
                ErrorKind::OutsideDomain,
            ),
            (
                SurfaceFailure::DerivativeOrderTooHigh { max: 3 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::DegenerateIsoCurve,
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::NoPolarConverter,
                SM_ERR_NULL_POINTER,
                ErrorKind::Unsupported,
            ),
            (SurfaceFailure::NotACylinder, SM_ERR, ErrorKind::Unsupported),
            (
                SurfaceFailure::ConeClosesWithinSpan,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SurfaceFailure::LeanNotFinite,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::NurbNotAnalytic {
                    check: AnalyticCheck::EndArcsTwisted,
                },
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SurfaceFailure::PointNotOnGenerator,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::GeneratorNotPerpendicular,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (SurfaceFailure::DirectrixNotFound, SM_ERR, ErrorKind::Failed),
            (
                SurfaceFailure::ToleranceNotADistance,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::GeneratorOnAxis,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::ParameterOutsideGenerator,
                SM_ERR,
                ErrorKind::OutsideDomain,
            ),
            (SurfaceFailure::AngleNotMeasured, SM_ERR, ErrorKind::Failed),
            (
                SurfaceFailure::PointOffSurface,
                SM_ERR_NOT_WITHIN_TOLERANCE,
                ErrorKind::NotWithinTolerance,
            ),
            (
                SurfaceFailure::PointOutsideSweep,
                SM_ERR_OUTSIDE_OF_DOMAIN,
                ErrorKind::OutsideDomain,
            ),
            (
                SurfaceFailure::PolarConversionImpossible,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SurfaceFailure::GeneratorNotPlanar,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SurfaceFailure::CurveInversionFailed,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::InversionNotAnswered,
                SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                SurfaceFailure::UnknownSurfaceType { code: 7 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::ClassificationWithoutIntervals,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::TreeNotOfSurfaceCache,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::CacheWithoutSurfaceHandle,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::EvaluationFailedBefore,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::NoSurfaceGiven,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (SurfaceFailure::EvaluationFailed, SM_ERR, ErrorKind::Failed),
            (
                SurfaceFailure::StepWithoutBase,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::CrossSectionValuesDisagree,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (SurfaceFailure::SingularPoint, SM_ERR, ErrorKind::Degenerate),
            (SurfaceFailure::VectorNotDropped, SM_ERR, ErrorKind::Failed),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::surface(op, failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(
                super::super::upstream_status(&e),
                Some(status),
                "{failure:?}"
            );
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.operation(), op, "{failure:?}");
            assert_eq!(e.surface_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        assert_eq!(
            SolidError::surface(
                op,
                SurfaceFailure::NurbNotAnalytic {
                    check: AnalyticCheck::HeightDegenerate
                }
            )
            .to_string(),
            "surface::op: the NURB is not of the analytic kind: its height is degenerate"
        );
        // a NURB not made keeps the site's status, and its make's defect decides the class
        let made = Err(SolidError::surface(op, SurfaceFailure::Defect { why: "x" }));
        let e = SolidError::surface_nurb_not_made(op, SM_ERR_NULL_POINTER, made);
        assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NurbNotMade));
        assert!(e.is_defect());
        let e = SolidError::surface_nurb_not_made(op, SM_ERR, Ok(()));
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert!(e.cause().is_none() && !e.is_defect());
    }

    /// The named causes of the surface extensions and the ball patch keep the status of the
    /// phrase causes they replaced (a site whose status differs from the cause's own keeps
    /// it through `with_status`), with the kind their condition is: the caller's input, or a
    /// failure of the geometry.
    #[test]
    fn the_named_extension_causes_keep_the_status_they_replaced() {
        use crate::error::ErrorKind as K;
        let cases = [
            (
                SurfaceFailure::ScaleNotUniform,
                None,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::NoNurb,
                Some(SM_ERR),
                SM_ERR,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::CurveWithoutNurb,
                None,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::NoInputStream,
                None,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                SurfaceFailure::BallDefinitionUnreadable,
                None,
                SM_ERR,
                K::InvalidInput,
            ),
            (SurfaceFailure::PointOnAxis, None, SM_ERR, K::Failed),
            (SurfaceFailure::IsoCircleUndefined, None, SM_ERR, K::Failed),
            (
                SurfaceFailure::ExtensionNotMadeInBracket,
                None,
                SM_ERR,
                K::Failed,
            ),
        ];
        for (failure, status, code, kind) in cases {
            let mut f = Failure::new("surface::op", failure);
            if let Some(s) = status {
                f = f.with_status(s);
            }
            let e = f.into_error();
            assert_eq!(e.sm_status(), Some(code), "{failure:?}");
            assert_eq!(e.upstream_status(), Some(code), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(code), "{failure:?}");
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.surface_failure(), Some(&failure));
            assert!(!e.is_defect(), "{failure:?}");
        }
        assert_eq!(
            SurfaceFailure::NoNurb.comparison_status(),
            SM_ERR_NULL_POINTER
        );
    }

    /// A reviewed defect is of class 127 with the status of the phrase cause it replaces,
    /// and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why = "the B-spline form the surface just converted to has no control net, which conversion always gives";
        let defect = SurfaceFailure::Defect { why };
        let op = "surface::op";
        super::super::tests::assert_defect(
            &SolidError::surface(op, defect),
            &SolidError::surface(op, SurfaceFailure::Failed("x")),
            op,
            SM_ERR,
            &format!("{op}: stage_failed: {why}"),
        );
        let missing = Failure::new(op, defect)
            .with_status(SM_ERR_NULL_POINTER)
            .into_error();
        super::super::tests::assert_defect(
            &missing,
            &SolidError::surface(op, SurfaceFailure::Missing("x")),
            op,
            SM_ERR_NULL_POINTER,
            &format!("{op}: stage_failed: {why}"),
        );
        assert_eq!(missing.surface_failure(), Some(&defect));
    }

    /// The named causes of the surface caches and point solvers keep the status of the
    /// phrase they replace, with their own class.
    #[test]
    fn the_surface_cache_and_solver_causes_keep_their_status_with_their_class() {
        use crate::surface::surface::p7::chained;
        use SurfaceFailure as F;
        let cases = [
            (F::UnsupportedCacheKind, SM_ERR, ErrorKind::Unsupported),
            (
                F::TrimmedCacheHasNoFace,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                F::SurfaceNotBSplineKind,
                SM_ERR_NULL_POINTER,
                ErrorKind::Unsupported,
            ),
            (
                F::CurveNotBSplineKind,
                SM_ERR_NULL_POINTER,
                ErrorKind::Unsupported,
            ),
            (F::SolverSurfaceNotBSpline, SM_ERR, ErrorKind::Unsupported),
            (F::NoControlPoints, SM_ERR, ErrorKind::Failed),
            (F::PointsDoNotTurnOneWay, SM_ERR, ErrorKind::Degenerate),
            (
                F::CurvesNotCached,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (F::UnsupportedSurfaceKind, SM_ERR, ErrorKind::Unsupported),
            (
                F::FaceHasNoSurface,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                F::UnsupportedSolverOperation,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (F::NoRoughGuess, SM_ERR, ErrorKind::NotFound),
            (F::ZeroStepOutsideDomain, SM_ERR, ErrorKind::OutsideDomain),
            (F::LineSearchNormUnsigned, SM_ERR, ErrorKind::InvalidInput),
            (F::LineSearchNotBracketed, SM_ERR, ErrorKind::InvalidInput),
            (
                F::DisjointFaceDomain,
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (
                F::EdgeuseHasNoTrimCurve,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (F::AltCachesFull, SM_ERR, ErrorKind::InvalidInput),
            (F::NodeNotSurfaceNode, SM_ERR, ErrorKind::InvalidInput),
            (F::NodeHasChildren, SM_ERR, ErrorKind::InvalidInput),
            (
                F::NodeHasNoSurface,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
        ];
        for (failure, code, kind) in cases {
            let typed = SolidError::surface("surface::op", failure);
            assert_eq!(typed.sm_status(), Some(code), "{failure:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{failure:?}");
            assert_eq!(typed.kind(), kind, "{failure:?}");
            assert!(!typed.is_defect(), "{failure:?}");
            assert!(!typed.is_port_failure(), "{failure:?}");
            assert!(typed.is_status_answer(), "{failure:?}");
            assert_eq!(typed.surface_failure(), Some(&failure));
            assert!(!typed.to_string().is_empty());
        }
        // a caught cause is chained, a port failure too (which makes the answer one)
        let cause = SolidError::surface("surface::inner", F::NoRoughGuess);
        let caught = chained("surface::op", F::NoRoughGuess, cause);
        assert_eq!(caught.sm_status(), Some(SM_ERR));
        assert!(caught.is_status_answer());
        assert_eq!(
            caught.cause().and_then(SolidError::surface_failure),
            Some(&F::NoRoughGuess)
        );
        let port = SolidError::unported("x", "y");
        let kept = chained("surface::op", F::NoControlPoints, port.clone());
        assert_eq!(kept.sm_status(), Some(SM_ERR));
        assert_eq!(kept.cause(), Some(&port));
        assert!(kept.is_port_failure());
        assert!(!kept.is_status_answer());
    }

    /// Each named cause keeps the status of the phrase it replaced and says its class; it
    /// is neither a defect nor a refusal by itself.
    #[test]
    fn the_named_causes_keep_their_status_and_say_their_class() {
        let op = "surface::op";
        let analytic = |check| SurfaceFailure::NurbNotAnalytic { check };
        let cases = [
            (
                SurfaceFailure::ScaleNotUniform,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::NoNurb,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (SurfaceFailure::NurbNotMade, SM_ERR, ErrorKind::Failed),
            (
                SurfaceFailure::RadiusNotPositive,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::SurfaceWithoutGenerator,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                SurfaceFailure::DerivativeOrderTooHigh { max: 3 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                analytic(AnalyticCheck::DegreeAndRationality),
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                analytic(AnalyticCheck::IsoCirclesNotOfKind),
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                analytic(AnalyticCheck::MeridianOnAxis),
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                analytic(AnalyticCheck::GeneratorDegenerate),
                SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                SurfaceFailure::GeneratorNotMade,
                SM_ERR_NULL_POINTER,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::CentreHasNoParameters,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                SurfaceFailure::ConeBoundaryOnAxis,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::surface(op, failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.operation(), op);
            assert_eq!(e.surface_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        // a NURB that could not be made keeps the site's status and chains the make's error
        let made = SolidError::surface(op, SurfaceFailure::RadiusNotPositive);
        let e = SolidError::surface_nurb_not_made(op, SM_ERR_NULL_POINTER, Err(made.clone()));
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NurbNotMade));
        assert_eq!(e.cause(), Some(&made));
        let e = SolidError::surface_nurb_not_made(op, SM_ERR, Ok(()));
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert!(e.cause().is_none());
    }

    

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
