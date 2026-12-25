
    use super::{status, Error, OpenLoop};
    use solidcore::error::boolean::BooleanFailure;
    use solidcore::error::topology::TopologyFailure;
    use solidcore::error::Failure;
    use solidcore::SolidError;

    const OP: &str = "boolean::merge::p4::manifold_boolean";

    /// `later` with the left-out edge at the root of its chain, as the merge keeps it.
    fn rooted(later: Failure) -> SolidError {
        let dropped = SolidError::topology(
            "topology::proto_topology::p2::imprint_edge_definition",
            TopologyFailure::NoFinalVertexAtEnd,
        );
        later
            .caused_by(
                Failure::new(OP, BooleanFailure::IntersectionEdgeLeftOut)
                    .caused_by(dropped)
                    .into_error(),
            )
            .into_error()
    }

    #[test]
    fn an_open_loop_after_a_left_out_edge_says_where_it_was_left_open() {
        let overreach = BooleanFailure::EdgeMergeOverreaches {
            needed: 0.1,
            limit: 0.01,
        };
        let plain = status(Failure::new(OP, overreach).into_error());
        let named = status(rooted(Failure::new(OP, overreach)));
        assert!(matches!(
            plain,
            Error::LoopLeftOpen(OpenLoop::EdgeOverreaches {
                edge_left_out: false,
                ..
            })
        ));
        assert!(matches!(
            named,
            Error::LoopLeftOpen(OpenLoop::EdgeOverreaches {
                edge_left_out: true,
                ..
            })
        ));
        assert_eq!(plain.to_string(), BooleanFailure::LOOP_LEFT_OPEN);
        assert_eq!(
            named.to_string(),
            format!(
                "{}; {}",
                BooleanFailure::LOOP_LEFT_OPEN,
                OpenLoop::EDGE_LEFT_OUT
            )
        );
        assert_eq!(
            named.is_generic_kernel_failure(),
            plain.is_generic_kernel_failure()
        );
    }

    #[test]
    fn a_bare_status_after_a_left_out_edge_stays_that_status() {
        let later = || {
            Failure::new(
                "boolean::merge::p2::make_faceuse",
                BooleanFailure::NoRadialEdgeUse,
            )
        };
        let plain = status(later().into_error());
        let named = status(rooted(later()));
        assert_eq!(named, plain);
        assert!(named.is_generic_kernel_failure());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
