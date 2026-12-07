
    use super::*;
    use crate::SolidError;

    #[test]
    fn a_develop_failure_reads_back_with_its_kind() {
        let e = SolidError::develop("develop::test", DevelopFailure::NotExactClass);
        assert_eq!(e.develop_failure(), Some(&DevelopFailure::NotExactClass));
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        let past = SolidError::develop("develop::test", DevelopFailure::PastApex { radius: -1.0 });
        assert_eq!(past.kind(), ErrorKind::OutsideDomain);
        let differ = DevelopFailure::EdgesDiffer {
            from: 1.0,
            to: 2.0,
            allowed: 0.0,
        };
        assert_eq!(differ.kind(), ErrorKind::InvalidInput);
        assert_eq!(DevelopFailure::EdgeNoLength.kind(), ErrorKind::Degenerate);
        assert_eq!(
            DevelopFailure::BehindApex { radius: -1.0 }.kind(),
            ErrorKind::OutsideDomain
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
