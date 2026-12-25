
    use super::*;
    use crate::error::Failure;

    /// An offset not certified either way sends the shell on to the feature taken off, as one
    /// that folds does (solidcraft#35632 answers the first where it answered the second); an
    /// offset refused for a cause no narrow feature has does not.
    #[test]
    fn an_offset_not_certified_counts_as_a_thin_feature() {
        let face = FaceId::from_index(0);
        let refused = |why| {
            refused_for_a_thin_feature(
                &Failure::new("offset::thin_features::tests", why).into_error(),
            )
        };
        let distance = -1.0;
        assert!(refused(OffsetFailure::NotCertified { face, distance }));
        assert!(refused(OffsetFailure::Folds {
            face,
            distance,
            largest: 0.5,
            at: None
        }));
        assert!(!refused(OffsetFailure::ShellVoidsTouch {
            face,
            at: [0.0; 3]
        }));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
