
    use super::*;
    use crate::geom::context::ALL_MARKS;
    use crate::topology::{Face, FaceuseId, LoopId, ShellId, Vertex, VertexId};
    pub(super) fn register<'a>(
        store: &mut SweepStore<'a>,
        context: ContextId,
        brep: &'a mut Brep,
    ) -> Result<BrepId> {
        let id = BrepId::from_index(*store.bodies.next);
        brep.set_key(
            store
                .identities
                .0
                .unwrap()
                .topology(id, EntityRef::Brep(id))
                .key,
        );
        store.register_brep(context, brep)
    }
    pub(super) struct Identities;
    impl SweepIdentities for Identities {
        fn source_lists(&self, b: BrepId, r: crate::topology::RegionId) -> Result<[ObjectRef; 2]> {
            Ok([30_u64, 31].map(|kind| ObjectRef {
                type_code: 0,
                key: ObjectKey((u64::from(b.index()) << 40) | (kind << 32) | u64::from(r.index())),
            }))
        }
        fn topology(&self, b: BrepId, e: EntityRef) -> ObjectRef {
            let (kind, index) = match e {
                EntityRef::Brep(i) => (0, i.index()),
                EntityRef::Shell(i) => (1, i.index()),
                EntityRef::Face(i) => (2, i.index()),
                EntityRef::Loop(i) => (3, i.index()),
                EntityRef::Edge(i) => (4, i.index()),
                EntityRef::Vertex(i) => (5, i.index()),
                EntityRef::Region(i) => (6, i.index()),
                EntityRef::Faceuse(i) => (7, i.index()),
                EntityRef::Loopuse(i) => (8, i.index()),
                EntityRef::Edgeuse(i) => (9, i.index()),
                EntityRef::Vertexuse(i) => (10, i.index()),
            };
            let type_code = match e {
                EntityRef::Brep(_) => 16011,
                EntityRef::Shell(_) => 16013,
                EntityRef::Face(_) => 16002,
                EntityRef::Loop(_) => 16003,
                EntityRef::Edge(_) => 16016,
                EntityRef::Vertex(_) => 16021,
                EntityRef::Region(_) => 16012,
                EntityRef::Faceuse(_) => 16022,
                EntityRef::Loopuse(_) => 16004,
                EntityRef::Edgeuse(_) => 16005,
                EntityRef::Vertexuse(_) => 16006,
            };
            ObjectRef {
                type_code,
                key: ObjectKey((u64::from(b.index()) << 40) | (kind << 32) | u64::from(index)),
            }
        }
        fn curve(&self, b: BrepId, e: EdgeId, _: &Curve) -> ObjectRef {
            ObjectRef {
                type_code: 11001,
                key: ObjectKey((u64::from(b.index()) << 40) | (20 << 32) | u64::from(e.index())),
            }
        }
        fn owned_auxiliary_objects(&self, _: BrepId, _: &Brep) -> Vec<ObjectKey> {
            Vec::new()
        }
    }
    #[test]
    fn borrowed_key_mismatch_rejected_without_consuming_handle() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        b.set_key(ObjectKey(991));
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::new();
        let mut next = 15;
        let mut store = SweepStore::new(&Identities, &mut records, &mut attributes, &mut next);
        let c = store.register_kernel(&mut k).unwrap();
        assert!(store.register_brep(c, &mut b).is_err());
        assert_eq!(*store.bodies.next, 15);
        assert!(store.bodies.slots.is_empty());
    }
    #[test]
    fn adopted_bodies_keep_their_identities_and_can_be_taken_back() {
        let mut k = Kernel::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::new();
        let mut next = 4;
        let mut store = SweepStore::new(&Identities, &mut records, &mut attributes, &mut next);
        let c = store.register_kernel(&mut k).unwrap();
        let id = BrepId::from_index(4);
        let mut wrong = Brep::new();
        wrong.set_key(ObjectKey(991));
        assert!(store.adopt_brep(c, wrong).is_err());
        let mut b = Brep::new_with_infinite_region().unwrap();
        b.set_key(Identities.topology(id, EntityRef::Brep(id)).key);
        b.set_tolerance(0.25);
        assert_eq!(store.adopt_brep(c, b).unwrap(), id);
        // nothing is re-keyed or registered for the adopted body
        assert_eq!(
            store.brep(id).unwrap().key(),
            Identities.topology(id, EntityRef::Brep(id)).key
        );
        assert!(store.records.is_empty());
        let b = store.take_brep(id).unwrap();
        assert_eq!(b.tolerance(), 0.25);
        assert!(!store.contains_brep(id));
        assert!(store.take_brep(id).is_err());
        // a store without caller identities cannot adopt
        let mut owned = SweepStore::owned();
        let c = owned.insert_kernel(Kernel::default()).unwrap();
        assert!(owned.adopt_brep(c, Brep::new()).is_err());
    }
    #[test]
    fn actual_shared_and_distinct_contexts_and_borrow_orders() {
        let mut k1 = Kernel::default();
        let mut k2 = Kernel::default();
        k1.context.set_doing_boolean(true);
        k1.tolerances.zone_tol_3d = 0.002;
        k2.tolerances.zone_tol_3d = 0.007;
        let mut a = Brep::new();
        let mut b = Brep::new();
        let mut c = Brep::new();
        a.set_editing_enabled(true);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::new();
        let mut next_handle = 0;
        let mut store =
            SweepStore::new(&Identities, &mut records, &mut attributes, &mut next_handle);
        let shared = store.register_kernel(&mut k1).unwrap();
        let distinct = store.register_kernel(&mut k2).unwrap();
        let a = register(&mut store, shared, &mut a).unwrap();
        let b = register(&mut store, shared, &mut b).unwrap();
        let c = register(&mut store, distinct, &mut c).unwrap();
        assert!(std::ptr::eq(
            store.kernel(a).unwrap(),
            store.kernel(b).unwrap()
        ));
        assert!(!std::ptr::eq(
            store.kernel(a).unwrap(),
            store.kernel(c).unwrap()
        ));
        for (source, destination) in [(a, c), (c, a), (a, b), (b, a)] {
            let expected = store.kernel(destination).unwrap().context.doing_boolean();
            let tolerance = store.kernel(destination).unwrap().tolerances.zone_tol_3d;
            store
                .with_breps_mut(source, destination, |k, src, dst, _, face, _, env| {
                    assert_eq!(k.context.doing_boolean(), expected);
                    assert_eq!(k.tolerances.zone_tol_3d, tolerance);
                    assert!(env.context.is_some());
                    assert_eq!(
                        face(FaceId::from_index(12)),
                        (env.key_of)(EntityRef::Face(FaceId::from_index(12)))
                    );
                    src.set_editing_enabled(true);
                    dst.set_editing_enabled(false);
                    Ok(())
                })
                .unwrap();
        }
        assert!(store
            .with_breps_mut(a, a, |_, _, _, _, _, _, _| Ok(()))
            .is_err());
        assert!(store
            .with_breps_mut(
                a,
                BrepId::from_index(u32::MAX),
                |_, _, _, _, _, _, _| Ok(())
            )
            .is_err());
        let error: Result<()> = store.with_brep_mut(a, |_, _, _, env| {
            assert!(env.context.is_some());
            Err(invalid("injected borrowed-adapter error"))
        });
        assert!(error.is_err());
        assert!(store.kernel(a).unwrap().context.doing_boolean());
    }
    #[test]
    fn retained_marks_partial_traversal_and_owned_cleanup() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let mut face = Face::new(ShellId::from_index(0));
        face.loops.push(LoopId::from_index(99));
        face.faceuse = Some(FaceuseId::from_index(99));
        let f = b.add_face_record(face).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::new();
        let mut next_handle = 0;
        let mut store =
            SweepStore::new(&Identities, &mut records, &mut attributes, &mut next_handle);
        let ctx = store.register_kernel(&mut k).unwrap();
        let id = register(&mut store, ctx, &mut b).unwrap();
        let m = store.lock_mark(id, ALL_MARKS).unwrap();
        assert!(store.kernel(id).unwrap().context.is_mark_locked(m));
        let mut faces = vec![FaceId::from_index(77)];
        assert!(store.collect_faces((id, f), m, &mut faces).is_err());
        assert_eq!(faces, vec![f]);
        assert!(store.is_marked(SweepEntity::Face(id, f), m).unwrap());
        store.collect_faces((id, f), m, &mut faces).unwrap();
        assert!(faces.is_empty());
        // A notification-side record update is the next traversal's authority.
        store
            .with_brep_notifications(id, |_, env| {
                let key = (env.key_of)(EntityRef::Face(f)).key;
                env.records.insert(key, Topology::default());
                Ok(())
            })
            .unwrap();
        assert!(!store.is_marked(SweepEntity::Face(id, f), m).unwrap());
        assert!(store.collect_faces((id, f), m, &mut faces).is_err());
        assert_eq!(faces, vec![f]);
        let m2 = store.lock_mark(id, ALL_MARKS).unwrap();
        assert_ne!(m, m2);
        store.unlock_mark(id, m2).unwrap();
        assert!(store.kernel(id).unwrap().context.is_mark_locked(m));
        store.unlock_mark(id, m).unwrap();
        assert!(store
            .mark(SweepEntity::Vertex(id, VertexId::from_index(90)), m)
            .is_err());
        let owned = store.new_brep(id).unwrap();
        let v = store
            .brep_mut(owned)
            .unwrap()
            .add_vertex_record(Vertex::default())
            .unwrap();
        let value = SweepEntity::Vertex(owned, v);
        store
            .add_tag(
                value,
                TagData {
                    primary_id: 41,
                    ..TagData::default()
                },
            )
            .unwrap();
        store
            .add_tag(
                value,
                TagData {
                    primary_id: 42,
                    ..TagData::default()
                },
            )
            .unwrap();
        assert_eq!(store.tag(value).unwrap().unwrap().primary_id, 41);
        let (owner, topology) = entity(value);
        let key = store.object_ref(owner, topology).unwrap().key;
        store.records.insert(key, Topology::default());
        store.delete_brep(owned);
        store.delete_brep(owned);
        assert!(store.brep(owned).is_err());
        assert!(store.attributes.attributes(key).is_empty());
        assert!(!store.records.contains_key(&key));
        let later = store.new_brep(id).unwrap();
        assert!(later.index() > owned.index());
        store.delete_brep(id);
        assert!(store.brep(id).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
