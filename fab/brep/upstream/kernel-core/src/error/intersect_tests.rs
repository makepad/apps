
    use super::*;
    use crate::SolidError;

    /// The causes that took their class from their status have it whatever status they are
    /// recorded with (#21871).
    #[test]
    fn intersect_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_reviewed_class(&[
            (IntersectFailure::NoEndSector, ErrorKind::StageFailed),
            (IntersectFailure::NoSectorEdgeuse, ErrorKind::StageFailed),
            (IntersectFailure::SurfaceCacheNotBuilt, ErrorKind::Failed),
        ]);
        crate::error::tests::assert_kind_of_cause(&[
            (IntersectFailure::ApproachHitBoundary, ErrorKind::Failed),
            (
                IntersectFailure::ApproachNotCertified { points: 16 },
                ErrorKind::Failed,
            ),
            (
                IntersectFailure::ApproachStepNotFound { tries: 3 },
                ErrorKind::Failed,
            ),
            (
                IntersectFailure::BoundaryDropNotOneOrTwo { found: 3 },
                ErrorKind::Failed,
            ),
            (IntersectFailure::BoundaryFixRefused, ErrorKind::Failed),
            (IntersectFailure::Failed("x"), ErrorKind::Failed),
            (IntersectFailure::Inconsistent("x"), ErrorKind::Failed),
            (
                IntersectFailure::IntervalCountsDiffer { this: 1, other: 2 },
                ErrorKind::Failed,
            ),
            (IntersectFailure::IntervalEndMisplaced, ErrorKind::Failed),
            (IntersectFailure::IntervalNotDegenerate, ErrorKind::Failed),
            (
                IntersectFailure::LawParameterNotInverted { parameter: 0.5 },
                ErrorKind::Failed,
            ),
            (IntersectFailure::Missing("x"), ErrorKind::Missing),
            (
                IntersectFailure::NoDeltaStep { tries: 3 },
                ErrorKind::Failed,
            ),
            (IntersectFailure::NoFoot, ErrorKind::Failed),
            (IntersectFailure::NoIntersection, ErrorKind::Failed),
            (IntersectFailure::NoKnots, ErrorKind::Failed),
            (
                IntersectFailure::NotClassifiedWithinSamples { limit: 8 },
                ErrorKind::Failed,
            ),
            (
                IntersectFailure::NotOnSplitEdges { parameter: 0.5 },
                ErrorKind::Failed,
            ),
            (IntersectFailure::NotOneFoot { found: 2 }, ErrorKind::Failed),
            (IntersectFailure::OnlyInterval, ErrorKind::Failed),
            (
                IntersectFailure::OutsideDomain("x"),
                ErrorKind::OutsideDomain,
            ),
            (
                IntersectFailure::ParameterOffClassifiedCurve {
                    past_end: true,
                    distance: 1e-3,
                    tolerance: 1e-6,
                },
                ErrorKind::OutsideDomain,
            ),
            (IntersectFailure::PointClassNotInserted, ErrorKind::Failed),
            (
                IntersectFailure::RepairDidNotSettle { restarts: 4 },
                ErrorKind::Failed,
            ),
            (
                IntersectFailure::SeamJumpNotSnapped,
                ErrorKind::OutsideDomain,
            ),
            (IntersectFailure::SeamTouchOffSeam, ErrorKind::Failed),
            (IntersectFailure::SectionNotClosed, ErrorKind::Failed),
            (
                IntersectFailure::SphereTrimNotCertified {
                    why:
                        crate::intersect::surface_intersector::sphere_span::SweepRefusal::TurnsBack,
                },
                ErrorKind::Failed,
            ),
            (IntersectFailure::SqueezeStalled, ErrorKind::Failed),
            (IntersectFailure::StepTangentTooShort, ErrorKind::Failed),
            (IntersectFailure::Tangent, ErrorKind::Failed),
            (
                IntersectFailure::ThroughPointNotEvaluated,
                ErrorKind::Failed,
            ),
            (
                IntersectFailure::TouchesUnpaired { count: 3 },
                ErrorKind::Failed,
            ),
            (IntersectFailure::UvPolygonNotInDomain, ErrorKind::Failed),
        ]);
    }

    #[test]
    fn intersect_failures_keep_the_status_and_kind_of_the_upstream_they_replace() {
        let cases = [
            (IntersectFailure::Failed("x"), SM_ERR),
            (IntersectFailure::Missing("x"), SM_ERR_NULL_POINTER),
            (
                IntersectFailure::OutsideDomain("x"),
                SM_ERR_OUTSIDE_OF_DOMAIN,
            ),
            (IntersectFailure::Inconsistent("x"), SM_ERR_ASSERT_FAILURE),
        ];
        for (failure, code) in cases {
            let typed = SolidError::intersect("intersect::op", failure);
            let before = SolidError::Upstream {
                operation: "intersect::op",
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{failure:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{failure:?}");
            assert_eq!(typed.kind(), before.kind(), "{failure:?}");
            assert_eq!(typed.operation(), before.operation(), "{failure:?}");
            assert_eq!(typed.entity(), None, "{failure:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.intersect_failure(), Some(&failure));
        }
        assert_eq!(
            SolidError::intersect(
                "intersect::op",
                IntersectFailure::Missing("the edge's curve")
            )
            .to_string(),
            "intersect::op: the edge's curve is missing"
        );
    }

    /// A sample of the second set of converted files (`surface_intersector/p2` to `p4`,
    /// `topology_solver/p1` and `p2`): each keeps the operation, status, kind and entity of
    /// its `Upstream`.
    #[test]
    fn the_surface_intersector_and_topology_solver_samples_keep_their_upstream_answers() {
        let samples = [
            (
                "intersect::surface_intersector::p2::SurfaceIntersector::compute_point_values",
                IntersectFailure::Failed("the surface point has no normal"),
                SM_ERR,
            ),
            (
                "intersect::surface_intersector::p3::SurfaceIntersector::find_boundary_start_points",
                IntersectFailure::Missing("the surface's cache"),
                SM_ERR_NULL_POINTER,
            ),
            (
                "intersect::surface_intersector::p4::SurfaceIntersector::do_law_intersection",
                IntersectFailure::Missing("the first surface's offset surface"),
                SM_ERR_NULL_POINTER,
            ),
            (
                "intersect::topology_solver::p1::LocalSolver::solve_it",
                IntersectFailure::Failed("the base, point and curve local solvers solve nothing"),
                SM_ERR,
            ),
            (
                "intersect::topology_solver::p2::LocalSolver::solve_face_face",
                IntersectFailure::Missing("the first surface to solve against"),
                SM_ERR_NULL_POINTER,
            ),
        ];
        for (operation, failure, code) in samples {
            let typed = SolidError::intersect(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(super::super::upstream_status(&typed), Some(code));
            assert_eq!(typed.kind(), before.kind(), "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(
                typed.is_unported_or_cancelled(),
                before.is_unported_or_cancelled()
            );
        }
    }

    #[test]
    fn a_stage_failure_is_a_defect_and_a_typed_cause_keeps_its_status() {
        for status in [SM_ERR, SM_ERR_NULL_POINTER] {
            super::super::tests::assert_stage_failure(
                &Failure::new("intersect::op", IntersectFailure::StageFailed)
                    .with_status(status)
                    .into_error(),
                "intersect::op",
                status,
            );
        }
        let e = SolidError::intersect("intersect::op", IntersectFailure::StepTangentTooShort);
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::Failed);
        assert!(!e.is_defect() && e.is_status_answer());
        let e = SolidError::intersect_uv_polygon_not_in_domain("intersect::op");
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::Failed);
        assert!(!e.is_defect() && e.is_status_answer());
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::UvPolygonNotInDomain)
        );
        assert_eq!(
            e.to_string(),
            "intersect::op: the traced UV control polygon is not proved inside the surface domain"
        );
    }

    /// A reviewed defect is of class 127 with the stage failure's status, and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why = "the trace lost the branch it was started on, which its own step control keeps";
        let defect = IntersectFailure::Defect { why };
        for status in [SM_ERR, SM_ERR_NULL_POINTER] {
            let e = Failure::new("intersect::op", defect)
                .with_status(status)
                .into_error();
            super::super::tests::assert_defect(
                &e,
                &Failure::new("intersect::op", IntersectFailure::StageFailed)
                    .with_status(status)
                    .into_error(),
                "intersect::op",
                status,
                &format!("intersect::op: stage_failed: {why}"),
            );
            assert_eq!(e.intersect_failure(), Some(&defect));
        }
        super::super::tests::assert_defect(
            &SolidError::intersect("intersect::op", defect),
            &Failure::new("intersect::op", IntersectFailure::StageFailed)
                .with_status(SM_ERR)
                .into_error(),
            "intersect::op",
            SM_ERR,
            &format!("intersect::op: stage_failed: {why}"),
        );
    }

    /// The named causes of the drops, the point classification, the ray tracer and the
    /// intersection entries keep the status of the phrase each replaced, so
    /// `upstream_status` reads what it did, and have their class.
    #[test]
    fn the_drop_classification_and_ray_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        use IntersectFailure as F;
        let op = "intersect::op";
        let cases = [
            (F::NoIntersection, SM_ERR, K::Failed),
            (F::NoFoot, SM_ERR, K::Failed),
            (F::NotOneFoot { found: 2 }, SM_ERR, K::Failed),
            (F::BoundaryFixRefused, SM_ERR, K::Failed),
            (F::CurveCacheNotBuilt, SM_ERR_NULL_POINTER, K::Failed),
            (F::ParametersNotSet, SM_ERR, K::InvalidInput),
            (F::FaceWithoutSurface, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::EdgeWithoutCurve, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::NoClassObject, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::NoObjectToSolve, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::NotSetUp, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::EmptyStack, SM_ERR, K::InvalidInput),
            (F::DomainOutsideSurface, SM_ERR, K::InvalidInput),
            (F::EmptyDomain, SM_ERR, K::InvalidInput),
            (F::NotFinite, SM_ERR, K::InvalidInput),
            (
                F::PolyFaceWithoutEdges,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (F::UnsupportedObjectKind, SM_ERR, K::Unsupported),
            (F::EdgeNotSplit, SM_ERR, K::InvalidInput),
            (F::CurveNotBSpline, SM_ERR_NULL_POINTER, K::Unsupported),
            (F::SingularPointInside, SM_ERR, K::Unsupported),
            (F::TooManyControlPoints { limit: 9 }, SM_ERR, K::Unsupported),
            (F::NoSurfaceNormal, SM_ERR, K::Degenerate),
            (F::DegenerateTangent, SM_ERR, K::Degenerate),
            (
                F::TangentAlongNormal { degrees: 1.5 },
                SM_ERR,
                K::Degenerate,
            ),
            (F::DegenerateDomain, SM_ERR, K::Degenerate),
            (
                F::SeamJumpNotSnapped,
                SM_ERR_OUTSIDE_OF_DOMAIN,
                K::OutsideDomain,
            ),
            (
                F::MoveNotProved { budget: 1e-6 },
                SM_ERR,
                K::NotWithinTolerance,
            ),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::intersect(op, failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(
                super::super::upstream_status(&e),
                Some(status),
                "{failure:?}"
            );
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.intersect_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
            assert!(e.is_status_answer(), "{failure:?}");
        }
        // a site whose status is not the cause's default keeps its own
        let e = Failure::new(op, F::FaceWithoutSurface)
            .with_status(SM_ERR)
            .into_error();
        assert_eq!(super::super::upstream_status(&e), Some(SM_ERR));
        assert_eq!(e.kind(), K::InvalidInput);
        // the cache build's error stays the cause, and decides defect or refusal
        let why = "a step the kernel got wrong";
        let cause = SolidError::intersect(op, F::Defect { why });
        let e = Failure::new(op, F::CurveCacheNotBuilt)
            .caused_by(cause.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&cause));
        assert!(e.is_defect());
        assert_eq!(super::super::upstream_status(&e), Some(SM_ERR_NULL_POINTER));
    }

    /// The marching surface/surface intersector's causes (#19844, TE-O-11 part 1) keep the
    /// status of the site they replace and have their class.
    #[test]
    fn the_surface_intersector_causes_keep_their_status_and_have_their_class() {
        use crate::intersect::surface_intersector::sphere_span::{Refusal, SweepRefusal};
        use ErrorKind as K;
        use IntersectFailure as F;
        let op = "intersect::op";
        let cases = [
            (F::Tangent, SM_ERR, K::Failed),
            (F::NoSurfaceCaches, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::SelfIntersectionUnsupported, SM_ERR, K::Unsupported),
            (
                F::PointOutsideDomain { surface: 1 },
                SM_ERR,
                K::OutsideDomain,
            ),
            (F::TraceStalled { points: 200 }, SM_ERR, K::Unsupported),
            (F::TraceTooLong { limit: 5000 }, SM_ERR, K::Unsupported),
            (F::PointCountNotTaken { given: 1 }, SM_ERR, K::InvalidInput),
            (
                F::SurfaceNotOffset { surface: 0 },
                SM_ERR_NULL_POINTER,
                K::Unsupported,
            ),
            (F::PointNotOnBothSurfaces, SM_ERR, K::InvalidInput),
            (
                F::SphereTrimNotCertified {
                    why: SweepRefusal::Off(Refusal::Off),
                },
                SM_ERR,
                K::Failed,
            ),
            (
                F::SphereTrimNotCertified {
                    why: SweepRefusal::Shape,
                },
                SM_ERR,
                K::Failed,
            ),
            (
                F::NotClassifiedWithinSamples { limit: 64 },
                SM_ERR,
                K::Failed,
            ),
            (
                F::LawParameterNotInverted { parameter: 1.5 },
                SM_ERR,
                K::Failed,
            ),
            (F::NoDeltaStep { tries: 6 }, SM_ERR, K::Failed),
            (F::ApproachStepNotFound { tries: 9 }, SM_ERR, K::Failed),
            (F::ApproachHitBoundary, SM_ERR, K::Failed),
            (F::ApproachNotCertified { points: 16 }, SM_ERR, K::Failed),
            (F::NoCurveToReverse, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::StartPointLost, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::DeltaStepUnsupported, SM_ERR, K::Unsupported),
            (F::PointAtEye, SM_ERR, K::Degenerate),
            (F::TracerHasNoPointValues, SM_ERR, K::Unsupported),
            (F::TracerHasNoPointSolve, SM_ERR, K::Unsupported),
            (F::TracerHasNoBoundaryDrop, SM_ERR, K::Unsupported),
            (F::AbstractLocalSolver, SM_ERR, K::Unsupported),
            (F::BoundaryDropNotOneOrTwo { found: 3 }, SM_ERR, K::Failed),
            (
                F::ReversalLeftNoPoints,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::intersect(op, failure);
            assert_eq!(
                super::super::upstream_status(&e),
                Some(status),
                "{failure:?}"
            );
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.intersect_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
            assert!(!e.to_string().is_empty());
        }
        // one sentence, no run of spaces from a broken line continuation
        assert_eq!(
            F::TraceStalled { points: 200 }.to_string(),
            "the trace's last 200 points go back and forth, walking ten times as far as they \
             get: it no longer advances along the curve"
        );
        // a cache build or a through point's evaluation keeps the error it chains as its
        // cause, which decides defect or not, and its own status
        let why = "a step the kernel got wrong";
        let cause = SolidError::intersect(op, F::Defect { why });
        for (failure, status) in [
            (F::SurfaceCacheNotBuilt, SM_ERR_NULL_POINTER),
            (F::ThroughPointNotEvaluated, SM_ERR),
            (F::Tangent, SM_ERR),
        ] {
            let e = Failure::new(op, failure)
                .caused_by(cause.clone())
                .into_error();
            assert_eq!(e.cause(), Some(&cause));
            assert!(e.is_defect(), "{failure:?}");
            assert_eq!(
                super::super::upstream_status(&e),
                Some(status),
                "{failure:?}"
            );
        }
    }

    /// The curve classification's causes keep the status of the phrase each replaced, and
    /// a chained cause decides defect or refusal.
    #[test]
    fn the_curve_classification_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        use IntersectFailure as F;
        let op = "intersect::curve_class::op";
        let cases = [
            (F::NoSourceCurve, SM_ERR_NULL_POINTER, K::InvalidInput),
            (F::NoClassFace, SM_ERR, K::InvalidInput),
            (
                F::IntervalIndexPastEnd { index: 3, size: 3 },
                SM_ERR,
                K::InvalidInput,
            ),
            (
                F::ParameterOutsideRange {
                    param: 2.0,
                    min: 0.0,
                    max: 1.0,
                },
                SM_ERR,
                K::InvalidInput,
            ),
            (F::SurfaceCacheNotBuilt, SM_ERR_NULL_POINTER, K::Failed),
            (
                F::TouchesUnpaired { count: 3 },
                SM_ERR_ASSERT_FAILURE,
                K::Failed,
            ),
            (F::SeamTouchOffSeam, SM_ERR, K::Failed),
            (F::SectionNotClosed, SM_ERR, K::Failed),
            (F::NoSectorEdgeuse, SM_ERR_NULL_POINTER, K::StageFailed),
            (F::SqueezeStalled, SM_ERR, K::Failed),
            (F::RepairDidNotSettle { restarts: 4 }, SM_ERR, K::Failed),
            (F::IntervalEndMisplaced, SM_ERR, K::Failed),
            (F::PointClassNotInserted, SM_ERR, K::Failed),
            (F::NoEndSector, SM_ERR_NULL_POINTER, K::StageFailed),
            (
                F::IntervalCountsDiffer { this: 2, other: 3 },
                SM_ERR,
                K::Failed,
            ),
            (F::OnlyInterval, SM_ERR, K::Failed),
            (F::IntervalNotDegenerate, SM_ERR, K::Failed),
            (F::NoKnots, SM_ERR, K::Failed),
            (F::UvCurveAgainstVolume, SM_ERR, K::Unsupported),
            (F::UnalignedDiscontinuities, SM_ERR, K::Unsupported),
            (
                F::CurveHandleUnresolved,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                F::CacheItemNotOnBoundary,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                F::EdgeuseWithoutTrimCurve,
                SM_ERR_NULL_POINTER,
                K::Unsupported,
            ),
            (
                F::ParameterOffClassifiedCurve {
                    past_end: true,
                    distance: 1e-3,
                    tolerance: 1e-6,
                },
                SM_ERR_OUTSIDE_OF_DOMAIN,
                K::OutsideDomain,
            ),
            (F::PositionNotAnEnd, SM_ERR, K::InvalidInput),
            (F::NotOnSplitEdges { parameter: 0.5 }, SM_ERR, K::Failed),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::intersect(op, failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(
                super::super::upstream_status(&e),
                Some(status),
                "{failure:?}"
            );
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.intersect_failure(), Some(&failure));
            assert_eq!(
                e.is_defect(),
                matches!(failure, F::NoEndSector | F::NoSectorEdgeuse),
                "{failure:?}"
            );
            assert!(!e.is_refusal(), "{failure:?}");
        }
        // a cache or squeeze failure keeps the error it chains as its cause
        let why = "a step the kernel got wrong";
        let cause = SolidError::intersect(op, F::Defect { why });
        for failure in [F::SurfaceCacheNotBuilt, F::SqueezeStalled] {
            let e = Failure::new(op, failure)
                .caused_by(cause.clone())
                .into_error();
            assert_eq!(e.cause(), Some(&cause));
            assert!(e.is_defect(), "{failure:?}");
            assert_eq!(e.sm_status(), Some(failure.comparison_status()));
        }
        // a kernel link that is not there is a defect keeping the null pointer status
        let e = Failure::new(op, F::Defect { why })
            .with_status(SM_ERR_NULL_POINTER)
            .into_error();
        assert!(e.is_defect());
        assert_eq!(e.kind(), K::StageFailed);
        assert_eq!(super::super::upstream_status(&e), Some(SM_ERR_NULL_POINTER));
    }

    

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
