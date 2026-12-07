
    use super::*;
    use crate::geom::solution_array::ObjectKind;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Edge(u8);

    impl ClassObject for Edge {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Edge
        }
    }

    impl SolutionObject for Edge {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Edge
        }
    }

    #[test]
    fn squeezed_edges_leave_both_mate_maps_even_when_only_one_side_deletes() {
        let pairs = [(Edge(0), Edge(1)), (Edge(2), Edge(3)), (Edge(4), Edge(5))];
        for (deleted_primary, deleted_other, remaining) in [
            (Some(Edge(0)), None, vec![pairs[1], pairs[2]]),
            (None, Some(Edge(1)), vec![pairs[1], pairs[2]]),
            (Some(Edge(0)), Some(Edge(1)), vec![pairs[1], pairs[2]]),
            (Some(Edge(0)), Some(Edge(3)), vec![pairs[2]]),
            (None, None, pairs.to_vec()),
            (Some(Edge(6)), Some(Edge(7)), pairs.to_vec()),
        ] {
            let mut ti = TopologyIntersector::new(None, None, 1e-5, 0.1);
            ti.seed_mates_for_test(&pairs);
            ti.forget_deleted_edge_relationships(deleted_primary, deleted_other)
                .unwrap();
            assert_eq!(
                ti.mapped_brep_objects(ClassObjectKind::Edge).unwrap(),
                remaining.iter().map(|&(a, _)| a).collect::<Vec<_>>(),
                "deleted {deleted_primary:?} / {deleted_other:?}"
            );
            for (primary, other) in pairs {
                let kept = remaining.contains(&(primary, other));
                assert_eq!(ti.other_mate(Some(primary)), kept.then_some(other));
                assert_eq!(ti.brep_mate(Some(other)), kept.then_some(primary));
            }
            // Repeating cleanup is harmless; a deleted edge has no remaining mate.
            ti.forget_deleted_edge_relationships(deleted_primary, deleted_other)
                .unwrap();
        }
    }

    /// The glue failure of an edge-face coincidence is reported as its named cause (same
    /// operation and status), keeping the glue's error as its cause, whose class it takes
    /// (#13790, #19856).
    #[test]
    fn an_unresolved_edge_face_coincidence_keeps_the_glue_error() {
        let reason = crate::error::Reason::Boolean(BooleanFailure::CoincidenceUnresolved);
        for cause in [
            SolidError::sm_err("glue"),
            SolidError::blend("glue", crate::error::blend::BlendFailure::StageFailed),
            SolidError::PreparationRequired { operation: "glue" },
        ] {
            let e = coincidence_unresolved(cause.clone());
            assert_eq!(e.operation(), OP_EDGE_FACE_COIN, "{e:?}");
            assert_eq!(e.failure().map(|f| &f.reason), Some(&reason), "{e:?}");
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR), "{e:?}");
            assert_eq!(e.kind(), crate::error::ErrorKind::Failed, "{e:?}");
            assert_eq!(e.cause(), Some(&cause), "{e:?}");
            let source = std::error::Error::source(e.failure().unwrap()).map(ToString::to_string);
            assert_eq!(source, Some(cause.to_string()));
            assert_eq!(
                e.to_string(),
                format!("{OP_EDGE_FACE_COIN}: {reason}; caused by {cause}")
            );
            assert_eq!(e.is_defect(), cause.is_defect(), "{e:?}");
            assert_eq!(e.is_refusal(), cause.is_refusal(), "{e:?}");
            assert_eq!(e.is_port_failure(), cause.is_port_failure(), "{e:?}");
        }
        // a bare status under it leaves it unclassed, as it was; a stage failure under it
        // reads as a defect, a solidcore-side failure as no status answer
        let bare = coincidence_unresolved(SolidError::sm_err("glue"));
        assert!(!bare.is_defect() && !bare.is_refusal() && bare.is_status_answer());
        let stage = coincidence_unresolved(SolidError::blend(
            "glue",
            crate::error::blend::BlendFailure::StageFailed,
        ));
        assert!(stage.is_defect() && stage.is_status_answer());
        let port = coincidence_unresolved(SolidError::PreparationRequired { operation: "glue" });
        assert!(port.is_port_failure() && !port.is_status_answer());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
