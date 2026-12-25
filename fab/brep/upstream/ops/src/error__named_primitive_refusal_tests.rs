
    use super::{status, Error};
    use solidcore::error::{primitive::PrimitiveFailure, Failure, Reason};

    fn typed(failure: PrimitiveFailure) -> Error {
        status(
            Failure::new(
                "primitive::primitive_creation::p3",
                Reason::Primitive(failure),
            )
            .into_error(),
        )
    }

    #[test]
    fn a_turn_square_to_its_profile_is_refused_by_name_not_as_a_bare_status() {
        let e = typed(PrimitiveFailure::AxisNormalToProfile);
        assert_eq!(e, Error::AxisNormalToProfile);
        assert!(!e.is_generic_kernel_failure());
        assert!(
            e.to_string().contains("square to the profile's plane"),
            "{e}"
        );
    }

    #[test]
    fn a_loft_between_sections_with_different_loop_counts_says_how_many() {
        let e = typed(PrimitiveFailure::SectionLayersDiffer { first: 2, this: 1 });
        assert_eq!(e, Error::SectionLayersDiffer { first: 2, this: 1 });
        assert!(!e.is_generic_kernel_failure());
        assert!(
            e.to_string().contains("2 in the first, 1 in this one"),
            "{e}"
        );
    }

    #[test]
    fn the_other_primitive_refusals_keep_their_status() {
        assert!(typed(PrimitiveFailure::AxisInsideFace).is_axis_inside_face());
        assert!(typed(PrimitiveFailure::SectionLoopNoInterval).is_generic_kernel_failure());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
