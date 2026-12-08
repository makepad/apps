
    use super::{status, Error};
    use crate::datum::DatumRefusal;
    use solidcore::error::datum::DatumFailure;
    use solidcore::error::{Failure, Reason};

    #[test]
    fn a_datum_refusal_arrives_typed() {
        let e = Failure::new(
            "geom::datum::test",
            Reason::Datum(DatumFailure::ParallelPlanes),
        )
        .into_error();
        assert_eq!(status(e), Error::Datum(DatumRefusal::ParallelPlanes));
    }

    #[test]
    fn a_development_refusal_arrives_typed() {
        use solidcore::develop::DevelopFailure;
        let e = Failure::new(
            "develop::test",
            Reason::Develop(DevelopFailure::NotExactClass),
        )
        .into_error();
        assert_eq!(
            status(e),
            Error::Develop(crate::develop::DevelopRefusal {
                face: None,
                why: DevelopFailure::NotExactClass,
            })
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
