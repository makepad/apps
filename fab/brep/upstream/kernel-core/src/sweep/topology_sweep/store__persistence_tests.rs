
    use super::borrowed_tests::{register, Identities};
    use super::*;
    use crate::curve::line::Line;
    use crate::geom::context::{NotifyCallback, ALL_MARKS};
    use crate::geom::object::{self, NotifyOperation};
    use crate::math::Vec3;
    use crate::topology::{Edge, Vertex, VertexId};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[derive(Debug)]
    struct Counter(Arc<AtomicUsize>);
    impl NotifyCallback for Counter {
        fn execute(
            &mut self,
            _: NotifyOperation,
            _: ObjectRef,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
        ) -> Result<()> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }
    #[test]
    fn actual_callbacks_survive_early_error_and_mark_exhaustion_preserves_owner() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut k = Kernel::default();
        k.context
            .set_user_notify_callback(Some(Box::new(Counter(calls.clone()))));
        let mut foreign = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            MarkType::Mark.code(),
        )
        .unwrap();
        let mut b = Brep::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::new();
        let mut next = 0;
        {
            let mut store = SweepStore::new(&Identities, &mut records, &mut attrs, &mut next);
            let c = store.register_kernel(&mut k).unwrap();
            let id = register(&mut store, c, &mut b).unwrap();
            let error: Result<()> = store.with_brep_mut(id, |_, _, _, env| {
                object::notify(
                    env.context.as_deref_mut(),
                    NotifyOperation::PreEdit,
                    (env.key_of)(EntityRef::Brep(id)),
                    None,
                    None,
                    None,
                );
                Err(invalid("injected borrowed-adapter error"))
            });
            assert!(error.is_err());
            store
                .with_brep_notifications(id, |_, env| {
                    object::notify(
                        env.context.as_deref_mut(),
                        NotifyOperation::PostEdit,
                        (env.key_of)(EntityRef::Brep(id)),
                        None,
                        None,
                        None,
                    );
                    Ok(())
                })
                .unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 2);
            assert!(store.lock_mark(id, MarkType::Mark.code()).is_err());
            assert!(store
                .kernel(id)
                .unwrap()
                .context
                .is_mark_locked(MarkType::Mark));
            let _owned = store.lock_mark(id, ALL_MARKS).unwrap();
        }
        assert!(k.context.is_mark_locked(MarkType::Mark));
        assert!(!k.context.is_mark_locked(MarkType::Mark2));
        assert!(k.context.user_notify_callback().is_some());
        foreign
            .release(std::slice::from_mut(&mut k.context))
            .unwrap();
    }
    struct StableOriginal {
        local: BrepId,
    }
    impl SweepIdentities for StableOriginal {
        fn source_lists(&self, b: BrepId, r: crate::topology::RegionId) -> Result<[ObjectRef; 2]> {
            Identities.source_lists(b, r)
        }
        fn topology(&self, b: BrepId, e: EntityRef) -> ObjectRef {
            Identities.topology(
                if b == self.local {
                    BrepId::from_index(0)
                } else {
                    b
                },
                e,
            )
        }
        fn curve(&self, _: BrepId, _: EdgeId, c: &Curve) -> ObjectRef {
            ObjectRef {
                type_code: c.type_code(),
                key: ObjectKey(900_000),
            }
        }
        fn owned_auxiliary_objects(&self, _: BrepId, _: &Brep) -> Vec<ObjectKey> {
            Vec::new()
        }
    }
    #[test]
    fn persistent_original_attributes_monotonic_handles_and_curve_identity() {
        let mut k = Kernel::default();
        let mut original = Brep::new();
        let v = original.add_vertex_record(Vertex::default()).unwrap();
        let mut edge = Edge::new([v, v]);
        edge.curve =
            Some(Line::from_points(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 3).into());
        let edge = original.add_edge_record(edge).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::new();
        let mut next = 0;
        let old_temporary;
        let curve_tag = attrs
            .insert(Attribute::tag(
                ids::TAG,
                TagData {
                    primary_id: 73,
                    ..TagData::default()
                },
                Behavior::Copy,
            ))
            .unwrap();
        attrs.add_attribute(ObjectKey(900_000), curve_tag).unwrap();
        {
            let identities = StableOriginal {
                local: BrepId::from_index(next),
            };
            let mut store = SweepStore::new(&identities, &mut records, &mut attrs, &mut next);
            let c = store.register_kernel(&mut k).unwrap();
            let id = register(&mut store, c, &mut original).unwrap();
            store
                .add_tag(
                    SweepEntity::Vertex(id, v),
                    TagData {
                        primary_id: 81,
                        ..TagData::default()
                    },
                )
                .unwrap();
            assert_eq!(store.curve_tag((id, edge)).unwrap().unwrap().primary_id, 73);
            old_temporary = store.new_brep(id).unwrap();
            let temporary_v = store
                .brep_mut(old_temporary)
                .unwrap()
                .add_vertex_record(Vertex::default())
                .unwrap();
            store
                .add_tag(
                    SweepEntity::Vertex(old_temporary, temporary_v),
                    TagData::default(),
                )
                .unwrap();
        }
        let temporary_key = Identities
            .topology(old_temporary, EntityRef::Vertex(VertexId::from_index(0)))
            .key;
        assert!(attrs.attributes(temporary_key).is_empty());
        {
            let identities = StableOriginal {
                local: BrepId::from_index(next),
            };
            let mut store = SweepStore::new(&identities, &mut records, &mut attrs, &mut next);
            let c = store.register_kernel(&mut k).unwrap();
            let id = register(&mut store, c, &mut original).unwrap();
            assert_eq!(
                store
                    .tag(SweepEntity::Vertex(id, v))
                    .unwrap()
                    .unwrap()
                    .primary_id,
                81
            );
            assert_eq!(store.curve_tag((id, edge)).unwrap().unwrap().primary_id, 73);
            assert!(store.brep(old_temporary).is_err());
            let new = store.new_brep(id).unwrap();
            assert!(new.index() > old_temporary.index());
        }
        assert!(attrs.is_live(curve_tag));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
