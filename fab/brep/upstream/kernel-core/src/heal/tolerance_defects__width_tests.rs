
    use super::*;
    #[test]
    fn unnamed_width_edits_match_snapshot_and_refuse_a_dangling_use() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 2.0, 3.0, 4.0)
                .unwrap();
        b.set_naming(NamingScheme::Unknown);
        let e = b.edge_list()[0];
        let v = b.vertex_list()[0];
        let mut reference = b.clone_standing_for_self_keeping_definitions().unwrap();
        for t in [WidthTarget::Edge(e), WidthTarget::Vertex(v)] {
            let expected =
                try_non_regressing_local(&mut k, &mut reference, &[], &[], |b| t.set(b, 0.125))
                    .unwrap();
            assert!(expected);
            assert!(try_width(&mut k, &mut b, &[], &[], t, 0.125).unwrap());
        }
        assert_eq!(
            b.edge(e).unwrap().tolerance,
            reference.edge(e).unwrap().tolerance
        );
        assert_eq!(
            b.vertex(v).unwrap().tolerance,
            reference.vertex(v).unwrap().tolerance
        );
        let uses = |b: &Brep| {
            b.vertexuses()
                .iter()
                .map(|(i, u)| (i, *u))
                .collect::<Vec<_>>()
        };
        assert_eq!(uses(&b), uses(&reference));
        let before = uses(&b);
        b.vertex_mut(v)
            .unwrap()
            .vertexuses
            .push(VertexuseId::from_index(100000));
        assert!(!try_width(&mut k, &mut b, &[], &[], WidthTarget::Vertex(v), 0.25).unwrap());
        assert_eq!(b.vertex(v).unwrap().tolerance, 0.125);
        assert_eq!(uses(&b), before);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
