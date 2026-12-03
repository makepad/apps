
    use super::*;
    use crate::heal::stitch::p1::StitchCallback;
    use crate::sweep::topology_sweep::TopologySweepOptions;

    #[test]
    fn stitch_callback_preserves_brep_namespace_and_map_side_effects() {
        let brep = BrepId::from_index(7);
        let other = BrepId::from_index(2);
        let original = VertexId::from_index(3);
        let image = VertexId::from_index(4);
        let mut sweep = TopologySweep::default();
        let from = SweepEntity::Vertex(brep, original);
        let to = SweepEntity::Vertex(brep, image);
        let unrelated = SweepEntity::Vertex(other, original);
        sweep.set_same(Some(from), Some(to));
        sweep.set_same(Some(unrelated), Some(unrelated));
        let mut callback = SweepStitchCallback {
            brep,
            sweep: &mut sweep,
        };
        let result = callback
            .select_topology_to_keep(
                &Kernel::default(),
                &Brep::new(),
                EntityRef::Vertex(original),
                EntityRef::Vertex(image),
                0.375,
            )
            .unwrap();
        assert!(result.keep_first);
        assert_eq!(result.max_distance, 0.0);
        assert_eq!(sweep.get_to_same(Some(from)), Some(from));
        assert_eq!(sweep.get_from_same(Some(to)), None);
        assert_eq!(sweep.get_to_same(Some(unrelated)), Some(unrelated));
    }
    #[test]
    fn stitch_callback_preserves_owner_and_updates_sweep_maps() {
        let owner = BrepId::from_index(7);
        let kernel = Kernel::default();
        let model = Brep::new();
        for (first, second, original, copy) in [
            (
                EntityRef::Vertex(VertexId::from_index(1)),
                EntityRef::Vertex(VertexId::from_index(2)),
                SweepEntity::Vertex(owner, VertexId::from_index(1)),
                SweepEntity::Vertex(owner, VertexId::from_index(2)),
            ),
            (
                EntityRef::Edge(EdgeId::from_index(1)),
                EntityRef::Edge(EdgeId::from_index(2)),
                SweepEntity::Edge(owner, EdgeId::from_index(1)),
                SweepEntity::Edge(owner, EdgeId::from_index(2)),
            ),
        ] {
            let mut sweep = TopologySweep::new(TopologySweepOptions::default());
            sweep.set_same(Some(original), Some(copy));
            let mut callback = SweepStitchCallback {
                brep: owner,
                sweep: &mut sweep,
            };
            let choice = callback
                .select_topology_to_keep(&kernel, &model, second, first, 3.5)
                .unwrap();
            assert!(!choice.keep_first);
            assert_eq!(choice.max_distance, 0.0);
            assert_eq!(sweep.get_to_same(Some(original)), Some(original));
            assert_eq!(sweep.get_from_same(Some(original)), Some(original));
            assert_eq!(sweep.get_from_same(Some(copy)), None);
        }
    }

    #[test]
    fn stitch_callback_propagates_conflicting_sweep_originals() {
        let owner = BrepId::from_index(7);
        let first = EdgeId::from_index(1);
        let second = EdgeId::from_index(2);
        let mut sweep = TopologySweep::new(TopologySweepOptions::default());
        for edge in [first, second] {
            sweep.set_same(
                Some(SweepEntity::Edge(owner, edge)),
                Some(SweepEntity::Edge(owner, EdgeId::from_index(3))),
            );
        }
        let mut callback = SweepStitchCallback {
            brep: owner,
            sweep: &mut sweep,
        };
        assert!(callback
            .select_topology_to_keep(
                &Kernel::default(),
                &Brep::new(),
                EntityRef::Edge(first),
                EntityRef::Edge(second),
                3.5,
            )
            .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
