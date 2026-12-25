
    use super::{status, Error};
    use solidcore::error::{intersect::IntersectFailure, Failure, Reason};

    #[test]
    fn the_kernel_refusal_becomes_the_typed_error() {
        let e = Failure::new(
            "intersect::compute_point_parameters",
            Reason::Intersect(IntersectFailure::NotOneFoot { found: 2 }),
        )
        .into_error();
        let typed = status(e);
        assert_eq!(typed, Error::NotOneFoot { found: 2 });
        assert_eq!(
            typed.to_string(),
            "a classification found 2 nearest points on the face's surface, where one is needed"
        );
    }

    #[test]
    fn result_bounds_no_material_becomes_the_typed_error() {
        let e = Failure::new(
            "boolean::api_brep::boolean",
            Reason::Boolean(solidcore::error::boolean::BooleanFailure::ResultBoundsNoMaterial),
        )
        .into_error();
        let typed = status(e);
        assert_eq!(typed, Error::ResultBoundsNoMaterial);
        assert!(!typed.is_generic_kernel_failure());
        assert_eq!(
            typed.to_string(),
            solidcore::error::boolean::BooleanFailure::RESULT_BOUNDS_NO_MATERIAL
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
