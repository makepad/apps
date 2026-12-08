
    use super::borrowed_tests::{register, Identities};
    use super::*;
    use crate::math::Vec3;
    use crate::sweep::topology_sweep::engine::SweepTargets;
    use crate::sweep::topology_sweep::geometry::SweepGeometry;
    use crate::sweep::topology_sweep::TopologySweep;
    use crate::sweep::trans_sweep_geometry::TranslationalSweepGeometry;
    #[test]
    fn public_translation_builds_a_wire_in_borrowed_shared_and_distinct_contexts() {
        for shared in [false, true] {
            let mut k1 = Kernel::default();
            let mut k2 = Kernel::default();
            let mut original = Brep::new_with_infinite_region().unwrap();
            let mut destination = Brep::new_with_infinite_region().unwrap();
            let v = original
                .add_vertex_record(crate::topology::Vertex::default())
                .unwrap();
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = AttributeStore::new();
            let mut next = 0;
            let mut store = SweepStore::new(&Identities, &mut records, &mut attributes, &mut next);
            let c1 = store.register_kernel(&mut k1).unwrap();
            let c2 = if shared {
                c1
            } else {
                store.register_kernel(&mut k2).unwrap()
            };
            let source = register(&mut store, c1, &mut original).unwrap();
            let dest = register(&mut store, c2, &mut destination).unwrap();
            let region = store.infinite_region(dest).unwrap();
            let mut sweep = TopologySweep {
                do_stitching: false,
                ..TopologySweep::default()
            };
            let mut targets = SweepTargets {
                vertices_higher: Some(vec![Some((source, v))]),
                ..SweepTargets::default()
            };
            let geometry = SweepGeometry::Translation(TranslationalSweepGeometry::new(Vec3::new(
                0.0, 0.0, 2.0,
            )));
            sweep
                .do_sweep(
                    &mut store,
                    &geometry,
                    Some(source),
                    Some((dest, region)),
                    &mut targets,
                )
                .unwrap();
            let result = store.brep(dest).unwrap();
            assert_eq!(result.vertices().len(), 2);
            assert_eq!(result.edges().len(), 1);
            assert_eq!(result.shells().len(), 1);
            let Some(SweepEntity::Vertex(owner, vertex)) =
                sweep.get_to_same(Some(SweepEntity::Vertex(source, v)))
            else {
                panic!("missing translated endpoint");
            };
            assert_eq!(owner, dest);
            assert_eq!(
                result.vertex(vertex).unwrap().point,
                Vec3::new(0.0, 0.0, 2.0)
            );
            let Some(SweepEntity::Edge(owner, edge)) =
                sweep.get_to_higher(Some(SweepEntity::Vertex(source, v)))
            else {
                panic!("missing swept edge");
            };
            assert_eq!(owner, dest);
            assert!(result.edge(edge).unwrap().vertices.contains(&vertex));
            assert_eq!(store.brep(source).unwrap().vertices().len(), 1);
            assert_eq!(store.brep(source).unwrap().shells().len(), 0);
            assert!(!store.kernel(source).unwrap().context.doing_boolean());
            assert!(!store.kernel(dest).unwrap().context.doing_boolean());
        }
    }
    #[test]
    fn borrowed_vertex_copies_keep_real_contexts_attributes_and_merge_mates() {
        use crate::geom::attribute::{Attribute, AttributeValue, Behavior};
        for shared in [false, true] {
            let (mut source_kernel, mut destination_kernel) =
                (Kernel::default(), Kernel::default());
            let mut source_body = Brep::new_with_infinite_region().unwrap();
            let mut destination_body = Brep::new_with_infinite_region().unwrap();
            let (mut records, mut attributes, mut next) = (
                crate::topology::topology::NotifyRecords::new(),
                AttributeStore::new(),
                29,
            );
            let mut store = SweepStore::new(&Identities, &mut records, &mut attributes, &mut next);
            let source_context = store.register_kernel(&mut source_kernel).unwrap();
            let destination_context = if shared {
                source_context
            } else {
                store.register_kernel(&mut destination_kernel).unwrap()
            };
            let source = register(&mut store, source_context, &mut source_body).unwrap();
            let destination =
                register(&mut store, destination_context, &mut destination_body).unwrap();
            let region = store.infinite_region(source).unwrap();
            let vertex = store
                .make_shell_vertex((source, region), Vec3::new(1., 2., 3.))
                .unwrap()
                .1
                 .1;
            let source_key = store
                .object_ref(source, EntityRef::Vertex(vertex))
                .unwrap()
                .key;
            let attribute = store
                .attributes_mut(source)
                .unwrap()
                .insert(Attribute::long(8765, 42, Behavior::Reference))
                .unwrap();
            store
                .attributes_mut(source)
                .unwrap()
                .add_attribute(source_key, attribute)
                .unwrap();
            let copied = store.copy_vertices(source, &[vertex], destination).unwrap()[0];
            let destination_key = store
                .object_ref(destination, EntityRef::Vertex(copied))
                .unwrap()
                .key;
            assert_ne!(source_key, destination_key);
            assert_eq!(
                store
                    .brep(destination)
                    .unwrap()
                    .vertex(copied)
                    .unwrap()
                    .point,
                Vec3::new(1., 2., 3.)
            );
            assert_eq!(
                store
                    .attributes(destination)
                    .unwrap()
                    .find_attribute(destination_key, 8765),
                Some(attribute)
            );
            assert_eq!(
                store
                    .attributes(source)
                    .unwrap()
                    .get(attribute)
                    .unwrap()
                    .value(),
                &AttributeValue::Long(42)
            );
            let merge = store
                .new_merge(source, destination, source, 0.01, 0.1)
                .unwrap();
            store
                .merge_relations(merge)
                .unwrap()
                .vertices
                .record(copied, vertex)
                .unwrap();
            store
                .copy_faces(source, &[], destination, merge, &mut BTreeMap::new())
                .unwrap();
            assert_eq!(
                store.merge_relations(merge).unwrap().vertices.other(copied),
                Some(vertex)
            );
            store.delete_merge(merge);
            store.delete_brep(source);
            store.delete_brep(destination);
            assert!(store.contains_brep(source));
            assert!(store.contains_brep(destination));
            drop(store);
            assert_eq!(attributes.find_attribute(source_key, 8765), Some(attribute));
            assert_eq!(
                attributes.find_attribute(destination_key, 8765),
                Some(attribute)
            );
            assert_eq!(next, 31);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
