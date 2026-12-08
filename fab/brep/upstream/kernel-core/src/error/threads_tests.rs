
    use super::*;
    use crate::SolidError;

    /// Every failure: its kind, the status difftest compares, its words, and the error that
    /// carries it.
    #[test]
    fn kinds_words_and_the_error() {
        let failures = [
            (
                ThreadFailure::NotFinite { what: "diameter" },
                ErrorKind::InvalidInput,
                "the diameter is not a finite number",
            ),
            (
                ThreadFailure::OutOfRange {
                    what: "pitch",
                    value: -1.0,
                    above: 0.0,
                    up_to: 100.0,
                },
                ErrorKind::InvalidInput,
                "the pitch -1 is outside the range above 0 up to 100",
            ),
            (
                ThreadFailure::Invalid {
                    why: "the pitch is too coarse for the diameter",
                },
                ErrorKind::InvalidInput,
                "not a thread: the pitch is too coarse for the diameter",
            ),
            (
                ThreadFailure::NotFound { what: "class" },
                ErrorKind::InvalidInput,
                "no such class",
            ),
            (
                ThreadFailure::Arithmetic {
                    what: "pitch diameter",
                },
                ErrorKind::Unsupported,
                "the pitch diameter cannot be worked out exactly for these numbers",
            ),
        ];
        for (f, kind, words) in failures {
            assert_eq!(f.kind(), kind, "{f:?}");
            assert_eq!(f.comparison_status(), SM_ERR, "{f:?}");
            assert_eq!(f.to_string(), words);
            let e = SolidError::new("threads::x", f);
            assert_eq!(e.thread_failure(), Some(&f));
            assert_eq!(e.to_string(), format!("threads::x: {words}"));
            assert_eq!(e.kind(), kind, "{f:?}");
            assert_eq!(e.operation(), "threads::x");
            assert_eq!(e.sm_status(), Some(SM_ERR));
        }
        assert_eq!(SolidError::sm_err("threads::x").thread_failure(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
