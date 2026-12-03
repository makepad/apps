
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
