
    use super::*;
    use crate::SolidError;

    /// The causes that took their class from their status have it whatever status they are
    /// recorded with (#21871).
    #[test]
    fn heal_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_kind_of_cause(&[
            (HealFailure::Failed("x"), ErrorKind::Failed),
            (HealFailure::Inconsistent("x"), ErrorKind::Failed),
            (HealFailure::Missing("x"), ErrorKind::Missing),
            (HealFailure::NotYetHealable, ErrorKind::Failed),
        ]);
    }

    #[test]
    fn heal_failures_keep_the_status_and_kind_of_the_upstream_they_replace() {
        let cases = [
            (HealFailure::Failed("x"), SM_ERR),
            (HealFailure::Missing("x"), SM_ERR_NULL_POINTER),
            (HealFailure::Inconsistent("x"), SM_ERR_ASSERT_FAILURE),
            (HealFailure::NotYetHealable, SM_ERR_NOTYET_HEAL_FACE),
        ];
        for (failure, code) in cases {
            let typed = SolidError::heal("heal::op", failure);
            let before = SolidError::Upstream {
                operation: "heal::op",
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
            assert_eq!(typed.heal_failure(), Some(&failure));
        }
        assert_eq!(
            SolidError::heal("heal::op", HealFailure::Missing("the edge")).to_string(),
            "heal::op: the edge is missing"
        );
        assert_eq!(
            SolidError::heal("heal::op", HealFailure::Failed("x")).kind(),
            ErrorKind::Failed
        );
        assert_eq!(SolidError::sm_err("heal::op").heal_failure(), None);
    }

    

    /// A reviewed defect is of class 127 with the status of the phrase cause it replaces,
    /// and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why =
            "the stitcher lost the edge pairing it had just made, which its own matching keeps";
        let defect = HealFailure::Defect { why };
        let op = "heal::op";
        super::super::tests::assert_defect(
            &SolidError::heal(op, defect),
            &SolidError::heal(op, HealFailure::Failed("x")),
            op,
            SM_ERR,
            &format!("{op}: stage_failed: {why}"),
        );
        let missing = Failure::new(op, defect)
            .with_status(SM_ERR_NULL_POINTER)
            .into_error();
        super::super::tests::assert_defect(
            &missing,
            &SolidError::heal(op, HealFailure::Missing("x")),
            op,
            SM_ERR_NULL_POINTER,
            &format!("{op}: stage_failed: {why}"),
        );
        assert_eq!(missing.heal_failure(), Some(&defect));
    }

    /// The named causes of the stitcher and the healer keep the status of the phrase each
    /// replaced, and have their class.
    #[test]
    fn the_heal_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        let (distance, tolerance) = (1.5, 0.25);
        let cases = [
            (
                HealFailure::PairOfDifferentKinds,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                HealFailure::EdgeWithoutCurve,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (HealFailure::DegenerateEdgeInterval, SM_ERR, K::Degenerate),
            (HealFailure::EdgeNotSplit, SM_ERR, K::Failed),
            (HealFailure::FaceListsDiffer, SM_ERR, K::InvalidInput),
            (HealFailure::NotInBrep, SM_ERR, K::InvalidInput),
            (HealFailure::FacesDoNotMatch, SM_ERR, K::InvalidInput),
            (
                HealFailure::VerticesApart {
                    distance,
                    tolerance,
                },
                SM_ERR,
                K::NotWithinTolerance,
            ),
            (
                HealFailure::EdgesApart {
                    distance,
                    tolerance,
                },
                SM_ERR,
                K::NotWithinTolerance,
            ),
            (HealFailure::EdgesNotGlued, SM_ERR, K::Failed),
            (HealFailure::GapWithoutTwoEnds, SM_ERR, K::InvalidInput),
            (
                HealFailure::EmptySampleInterval,
                SM_ERR_ASSERT_FAILURE,
                K::InvalidInput,
            ),
            (HealFailure::HealStepNotRun, SM_ERR, K::InvalidInput),
            (HealFailure::CoincidentEdgesUnfixed, SM_ERR, K::Unsupported),
            (
                HealFailure::MissedEdgeIntersectionsUnfixed,
                SM_ERR,
                K::Unsupported,
            ),
            (HealFailure::ChangesStillTracked, SM_ERR, K::InvalidInput),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::heal("heal::op", failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.heal_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        let apart = HealFailure::EdgesApart {
            distance,
            tolerance,
        };
        assert_eq!(
            SolidError::heal("heal::op", apart).to_string(),
            "heal::op: the edges are 1.5 apart, farther than the tolerance 0.25"
        );
        // the glue's failure stays its cause, and decides defect or refusal
        let why = "a step the kernel got wrong";
        let cause = SolidError::heal("heal::op", HealFailure::Defect { why });
        let e = Failure::new("heal::op", HealFailure::EdgesNotGlued)
            .caused_by(cause.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&cause));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(SM_ERR));
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
