
    use super::*;

    /// Every cause keeps its status through the record, reads as no phrase, stands in for
    /// the status its site returned, and takes its class from the cause.
    #[test]
    fn trace_causes_keep_their_status_and_class() {
        let causes = [
            (TraceFailure::LawCornerEndMissing { piece: 0 }, SM_ERR),
            (
                TraceFailure::BaseSurfaceNotOnFace { side: 1 },
                SM_ERR_NULL_POINTER,
            ),
            (TraceFailure::TraceBuiltNoSurface, SM_ERR_NULL_POINTER),
            (TraceFailure::SurfaceGeneratorMissing, SM_ERR_NULL_POINTER),
            (TraceFailure::SmoothedCurveMissing, SM_ERR_NULL_POINTER),
            (TraceFailure::TraceHasNoPoints, SM_ERR_NULL_POINTER),
            (TraceFailure::SkinningFailed, SM_ERR),
            (TraceFailure::ChordTooShort { length: 0.0 }, SM_ERR),
            (
                TraceFailure::RoundFades {
                    at: [0.0, 0.0, 30.0],
                },
                SM_ERR,
            ),
        ];
        for (cause, status) in causes {
            let e = SolidError::blend_trace("blend::op", cause);
            assert_eq!(e.sm_status(), Some(status), "{cause:?}");
            assert_eq!(e.upstream_status(), Some(status), "{cause:?}");
            assert_eq!(e.kind(), cause.class(), "{cause:?}");
            let b = e.blend_failure().unwrap();
            assert!(!b.is_phrase() && b.replaces_upstream_status(), "{cause:?}");
        }
        // A solve that stops with its numbers is a defect (failure-codes guide §6 rule 3),
        // and keeps the site's SM_ERR.
        let e = SolidError::blend_trace(
            "blend::op",
            TraceFailure::RailPointsDiverged {
                gap: 11.0,
                distance: 1.0,
            },
        );
        assert_eq!(e.kind(), ErrorKind::StationDidNotConverge);
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert!(e.is_defect());
        let d = SolidError::blend_null_defect("blend::op", "why");
        assert!(d.is_defect());
        assert_eq!(d.sm_status(), Some(SM_ERR_NULL_POINTER));
        let d = defect("blend::op", "why");
        assert!(d.is_defect());
        assert_eq!(d.upstream_status(), Some(SM_ERR));
    }

    /// The three wrapping causes keep `SM_ERR` and carry the caught error as their cause,
    /// as the sites in `fillet_intersector` build them; the caught error decides the
    /// defect-or-refusal reading.
    #[test]
    fn wrapping_causes_keep_the_caught_error() {
        for cause in [
            TraceFailure::SectionValuesFailed,
            TraceFailure::SmoothingFailed,
            TraceFailure::SkinningFailed,
        ] {
            let inner = SolidError::blend_null_defect("blend::inner", "why");
            let e = Failure::new("blend::op", BlendFailure::Trace(cause))
                .caused_by(inner.clone())
                .into_error();
            assert_eq!(e.sm_status(), Some(SM_ERR), "{cause:?}");
            assert_eq!(e.kind(), ErrorKind::Failed, "{cause:?}");
            assert_eq!(e.cause(), Some(&inner), "{cause:?}");
            // the caught error decides whether the failure is a defect or a refusal
            assert!(e.is_defect() && inner.is_defect(), "{cause:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
