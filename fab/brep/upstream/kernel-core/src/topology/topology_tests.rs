
    use super::*;
    use crate::kernel::Kernel;

    /// `reset_to_keys` leaves exactly the map a fresh store seeded with the keys has,
    /// whatever was changed (one key, through each mutable access, or in bulk), added or
    /// removed before it.
    #[test]
    fn reset_to_keys_matches_a_fresh_seeding() {
        let fresh = |keys: &[u64]| -> BTreeMap<ObjectKey, Topology> {
            keys.iter()
                .map(|&k| (ObjectKey(k), Topology::default()))
                .collect()
        };
        let keys = |ks: &[u64]| -> Vec<ObjectKey> { ks.iter().map(|&k| ObjectKey(k)).collect() };
        let mut r = NotifyRecords::from(fresh(&[1, 2, 3, 5]));
        r.reset_to_keys(&keys(&[1, 2, 3, 5]));
        assert_eq!(*r, fresh(&[1, 2, 3, 5]));
        // single changes through each access, a new key, then a smaller and larger set
        r.get_mut(&ObjectKey(2)).unwrap().set_user_index1(7);
        r.or_default(ObjectKey(9)).set_user_index1(8);
        r.insert(ObjectKey(3), {
            let mut t = Topology::default();
            t.set_user_index1(9);
            t
        });
        r.topology_mut(ObjectKey(5)).unwrap().set_user_index1(10);
        r.reset_to_keys(&keys(&[0, 2, 3, 4, 5, 11]));
        assert_eq!(*r, fresh(&[0, 2, 3, 4, 5, 11]));
        // a bulk change
        for t in r.values_mut() {
            t.set_user_index1(1);
        }
        r.reset_to_keys(&keys(&[2, 4]));
        assert_eq!(*r, fresh(&[2, 4]));
        // past the change list's bound
        for _ in 0..10 {
            r.get_mut(&ObjectKey(4)).unwrap().set_user_index1(3);
        }
        r.get_mut(&ObjectKey(2)).unwrap().set_user_index1(4);
        r.reset_to_keys(&keys(&[2, 4]));
        assert_eq!(*r, fresh(&[2, 4]));
        r.reset_to_keys(&[]);
        assert!(r.is_empty());
    }

    /// A test key per entity: `kind * 1_000_000 + index` (vertex 1, edge 2, face 3).
    fn dep_key(e: EntityRef) -> ObjectKey {
        match e {
            EntityRef::Vertex(v) => ObjectKey(1_000_000 + u64::from(v.index())),
            EntityRef::Edge(x) => ObjectKey(2_000_000 + u64::from(x.index())),
            EntityRef::Face(f) => ObjectKey(3_000_000 + u64::from(f.index())),
            _ => ObjectKey(0),
        }
    }

    fn dep_entity(key: ObjectKey) -> Option<EntityRef> {
        let i = u32::try_from(key.0 % 1_000_000).ok()?;
        match key.0 / 1_000_000 {
            1 => Some(EntityRef::Vertex(crate::topology::VertexId::from_index(i))),
            2 => Some(EntityRef::Edge(EdgeId::from_index(i))),
            3 => Some(EntityRef::Face(FaceId::from_index(i))),
            _ => None,
        }
    }

    /// `StopTracking` after a tracked `MakeVertexSplitEdge` of a box edge: the split
    /// vertex's two edges and the faces around it are recorded for replacement.
    #[test]
    fn stop_tracking_records_the_dependencies_of_an_edge_split() {
        use crate::topology::brep::p3 as brep_p3;
        use crate::topology::brep::p9;
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        b.set_editing_enabled(true);
        let e = b.edge_list()[0];
        let ivl = b.edge(e).unwrap().interval;
        let faces = edge::faces(&b, e, None).unwrap();
        assert_eq!(faces.len(), 2);

        let (split, lists, failure) = brep_p3::with_lent_context(&mut k, |k, ctx| {
            let mut tracker =
                TrackTopologyChanges::new(Some(BrepId::from_index(0)), 7, true, Some(&mut *ctx));
            let split = brep_p3::kernel_named_edit(k, ctx, &mut b, |k, b, env| {
                p9::make_vertex_split_edge_with_curve_identity(
                    k,
                    b,
                    e,
                    ivl.mid(),
                    env,
                    p9::CurveIdentity::Actual(&p9::issue_curve_identity),
                )
            })
            .unwrap();
            let serial = b.notify_serial().unwrap();
            tracker
                .stop_tracking_with_brep(
                    Some(&mut *ctx),
                    &b,
                    &|key| brep_p3::topology_entity(serial, key),
                    &|x| brep_p3::topology_ref(serial, x).key,
                )
                .unwrap();
            let lists = tracker.lists();
            let failure = tracker.failure();
            tracker.finish(Some(ctx));
            (split, lists, failure)
        })
        .unwrap();
        assert!(failure.is_none());
        assert!(split.split);
        let serial = b.notify_serial().unwrap();
        let key = |x| brep_p3::topology_ref(serial, x).key;
        let [e1, e2] = split.edges.unwrap();
        for x in [EntityRef::Edge(e1), EntityRef::Edge(e2)]
            .into_iter()
            .chain(faces.iter().map(|&f| EntityRef::Face(f)))
        {
            assert!(lists.rm_list.contains(&key(x)), "{x:?} not removed");
            assert!(lists.add_list.contains(&key(x)), "{x:?} not added");
        }
    }

    #[test]
    fn record_dependencies_adds_a_box_vertex_s_edges_and_faces() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let v = b.vertex_list()[0];
        let edges = vertex::edges(&b, v, None).unwrap();
        let faces = vertex::faces(&b, v).unwrap();
        assert_eq!((edges.len(), faces.len()), (3, 3));

        // an added vertex and a stale key (no live entity)
        let stale = ObjectKey(9_000_000);
        let mut lists = TopologyChangeLists {
            add_list: vec![dep_key(EntityRef::Vertex(v)), stale],
            ..TopologyChangeLists::default()
        };
        lists
            .record_dependencies(&b, &dep_entity, &dep_key)
            .unwrap();

        // edges first (each also a target, whose faces are already listed), then faces
        let mut expected: Vec<ObjectKey> =
            edges.iter().map(|&e| dep_key(EntityRef::Edge(e))).collect();
        expected.extend(faces.iter().map(|&f| dep_key(EntityRef::Face(f))));
        assert_eq!(lists.rm_list, expected);
        let mut added = vec![dep_key(EntityRef::Vertex(v)), stale];
        added.extend(expected.iter().copied());
        assert_eq!(lists.add_list, added);
        assert!(lists.chg_list.is_empty() && lists.notify_events.is_empty());

        // an added edge records only its two faces
        let e = edges[0];
        let mut lists = TopologyChangeLists {
            add_list: vec![dep_key(EntityRef::Edge(e))],
            ..TopologyChangeLists::default()
        };
        lists
            .record_dependencies(&b, &dep_entity, &dep_key)
            .unwrap();
        let edge_faces: Vec<ObjectKey> = edge::faces(&b, e, None)
            .unwrap()
            .into_iter()
            .map(|f| dep_key(EntityRef::Face(f)))
            .collect();
        assert_eq!(edge_faces.len(), 2);
        assert_eq!(lists.rm_list, edge_faces);
    }

    fn r(k: u64) -> ObjectRef {
        ObjectRef {
            type_code: TYPE,
            key: ObjectKey(k),
        }
    }

    fn pool(n: u64) -> NotifyRecords {
        (0..n).map(|k| (ObjectKey(k), Topology::new())).collect()
    }

    #[test]
    fn types_and_defaults() {
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(a_object::TYPE));
        assert!(!is_kind_of(a_object::SAG_TYPE));
        let t = Topology::new();
        assert_eq!(t, Topology::default());
        assert_eq!(t.tolerance(), 1.0e-5);
        assert!(!t.is_connected_to(None));
        assert_eq!((t.owner(), t.next(), t.last()), (None, None, None));
    }

    #[test]
    fn marks_follow_context() {
        let ctx = Context::default();
        let mut t = Topology::new();
        assert!(!t.is_marked(&ctx, MarkType::Mark));
        t.mark(Some(&ctx), MarkType::Mark2);
        assert!(t.is_marked(&ctx, MarkType::Mark2));
        assert_eq!(
            t.get_mark(MarkType::Mark2),
            ctx.current_mark(MarkType::Mark2)
        );
        t.mark(Some(&ctx), MarkType::AllMarks);
        assert_eq!(
            t.get_mark(MarkType::MarkIo),
            ctx.current_mark(MarkType::AllMarks)
        );
        let before = t;
        t.mark(None, MarkType::Mark);
        t.mark(Some(&ctx), MarkType::NoMark);
        assert_eq!(t, before);
    }

    #[test]
    fn notify_split_merge_copy() {
        let mut recs = pool(3);
        let mut attrs = AttributeStore::new();
        let src = recs.get_mut(&ObjectKey(0)).unwrap();
        src.set_all_flags(5);
        src.set_user_index1(7);
        src.marks = [1, 2, 3, 4, 5];
        notify(
            &mut recs,
            &mut attrs,
            None,
            NotifyOperation::Split,
            r(0),
            Some(r(1)),
            Some(r(2)),
            None,
        )
        .unwrap();
        for k in [1, 2] {
            let t = recs[&ObjectKey(k)];
            assert_eq!(t.all_flags(), 5);
            assert_eq!(t.user_index1(), 7);
            assert_eq!(t.marks, [1, 2, 3, 0, 0]);
        }
        recs.get_mut(&ObjectKey(2)).unwrap().set_all_flags(8);
        notify(
            &mut recs,
            &mut attrs,
            None,
            NotifyOperation::Merge,
            r(0),
            Some(r(1)),
            Some(r(2)),
            None,
        )
        .unwrap();
        assert_eq!(recs[&ObjectKey(1)].all_flags(), 13);
        assert_eq!(recs[&ObjectKey(2)].all_flags(), 13);
        notify(
            &mut recs,
            &mut attrs,
            None,
            NotifyOperation::Copy,
            r(0),
            Some(r(1)),
            None,
            None,
        )
        .unwrap();
        assert_eq!(recs[&ObjectKey(1)].all_flags(), 5);
        assert_eq!(recs[&ObjectKey(1)].marks, [0, 0, 0, 0, 0]);
        let missing = notify(
            &mut recs,
            &mut attrs,
            None,
            NotifyOperation::Copy,
            r(0),
            Some(r(9)),
            None,
            None,
        );
        assert!(matches!(missing, Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn destroy_unlisted_and_linked() {
        use crate::topology::proto_topology::p1::destroy_topology;
        let mut recs = NotifyRecords::new();
        recs.insert(ObjectKey(0), Topology::new());
        assert!(destroy_topology(&mut recs, ObjectKey(0)).is_ok());
        // an owner without list data (never an SmOwningTopology here)
        recs.insert(ObjectKey(1), Topology::new());
        if let Some(r) = recs.get_mut(&ObjectKey(0)) {
            r.set_list_links(Some(ObjectKey(1)), None, None);
        }
        assert!(matches!(
            destroy_topology(&mut recs, ObjectKey(0)),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn tracking_installs_and_removes_callback() {
        let mut ctx = Context::default();
        let t = TrackTopologyChanges::new(Some(BrepId::from_index(0)), 7, true, Some(&mut ctx));
        assert!(t.is_tracking(Some(&ctx)));
        let mut other = TrackTopologyChanges::new(Some(BrepId::from_index(0)), 8, false, None);
        other.start_tracking(Some(&mut ctx));
        assert!(!other.is_tracking(Some(&ctx)));
        other.stop_tracking(Some(&mut ctx));
        assert!(t.is_tracking(Some(&ctx)));
        t.finish(Some(&mut ctx));
        assert!(ctx.sys_notify_callback().is_none());
        let none = TrackTopologyChanges::new(None, 1, true, Some(&mut ctx));
        assert!(!none.is_tracking(Some(&ctx)));
        assert!(none.rm_list().is_empty() && none.add_list().is_empty());
    }
    #[test]
    fn tracker_snapshots_real_callback_changes_on_stop() {
        let mut context = Context::default();
        let mut tracker =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 91, true, Some(&mut context));
        let vertex = ObjectRef {
            type_code: 16021,
            key: ObjectKey(77),
        };
        context
            .sys_notify_callback_mut()
            .unwrap()
            .execute(NotifyOperation::PostEdit, vertex, Some(vertex), None, None)
            .unwrap();
        tracker.stop_tracking(Some(&mut context));
        assert_eq!(tracker.rm_list(), &[vertex.key]);
        assert_eq!(tracker.add_list(), &[vertex.key]);
        assert_eq!(tracker.lists().notify_events.len(), 1);
        assert!(context.sys_notify_callback().is_none());
    }

    #[test]
    fn geometry_tracking_requires_real_owner_metadata_and_bounds_cycles() {
        let curve = ObjectRef {
            type_code: crate::curve::curve::p2::LINE_TYPE,
            key: ObjectKey(77),
        };
        let mut callback = TopologyChangeCallback::new(1);
        assert!(callback
            .execute(NotifyOperation::PostEdit, curve, Some(curve), None, None)
            .is_err());
        assert!(callback.failure().is_some());
        assert!(callback.lists().chg_list.is_empty());
        let mut owners = BTreeMap::new();
        owners.insert(curve.key, Some(curve));
        let mut callback = TopologyChangeCallback::with_owners(1, owners);
        assert!(callback
            .execute(NotifyOperation::PostEdit, curve, Some(curve), None, None)
            .is_err());
        assert!(callback.lists().notify_events.is_empty());
    }
    #[test]
    fn captured_lists_survive_callback_replacement_and_active_reset() {
        let mut context = Context::default();
        let mut tracker =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 91, true, Some(&mut context));
        let vertex = ObjectRef {
            type_code: 16021,
            key: ObjectKey(77),
        };
        context
            .sys_notify_callback_mut()
            .unwrap()
            .execute(NotifyOperation::PostEdit, vertex, Some(vertex), None, None)
            .unwrap();
        assert_eq!(tracker.add_list(), vec![vertex.key]);
        tracker.reset_arrays();
        assert!(tracker.add_list().is_empty());
        context
            .sys_notify_callback_mut()
            .unwrap()
            .execute(NotifyOperation::PostEdit, vertex, Some(vertex), None, None)
            .unwrap();
        context.set_sys_notify_callback(Some(Box::new(TopologyChangeCallback::new(92))));
        tracker.stop_tracking(Some(&mut context));
        assert_eq!(tracker.rm_list(), vec![vertex.key]);
        assert_eq!(tracker.add_list(), vec![vertex.key]);
        // The replacing callback is not this tracker's, so it stays installed (WR-17).
        let installed = context
            .sys_notify_callback()
            .and_then(NotifyCallback::as_any)
            .and_then(|any| any.downcast_ref::<TopologyChangeCallback>())
            .unwrap();
        assert_eq!(installed.tracker(), 92);
    }

    fn topo(kind: i64, k: u64) -> ObjectRef {
        ObjectRef {
            type_code: kind,
            key: ObjectKey(k),
        }
    }

    /// The base constructor has no upstream `bSmall` argument — nothing in the port
    /// sets `m_bIsSmallTopology` — so the predicate is false for every object the API
    /// can build. A `-> false` mutation is equivalent for that reason; `-> true` is
    /// not.
    #[test]
    fn small_topology_predicate_is_false() {
        assert!(!Topology::new().is_small_topology());
    }

    #[test]
    fn tracker_key_and_brep_accessors() {
        let t = TrackTopologyChanges::new(Some(BrepId::from_index(3)), 7, false, None);
        assert_eq!(t.key(), 7);
        assert_eq!(t.brep(), Some(BrepId::from_index(3)));
        assert!(!t.last_notify_callback());
    }

    /// `with_owners` supplies the owner links a geometry walk follows: the event's
    /// caller is the curve, the recorded change is its owner.
    #[test]
    fn change_tracker_uses_owner_metadata() {
        let curve = topo(crate::curve::curve::p2::LINE_TYPE, 77);
        let owner = topo(16021, 5);
        let mut owners = BTreeMap::new();
        owners.insert(curve.key, Some(owner));
        let mut cb = TopologyChangeCallback::with_owners(1, owners);
        cb.execute(NotifyOperation::PostEdit, curve, Some(curve), None, None)
            .unwrap();
        assert!(cb.failure().is_none());
        let lists = cb.lists();
        assert_eq!(lists.chg_list, vec![owner.key]);
        assert_eq!(lists.notify_events.len(), 1);
        let ev = lists.notify_events[0];
        assert_eq!(ev.operation, NotifyOperation::PostEdit);
        assert_eq!((ev.caller, ev.data1), (Some(curve), Some(curve)));
    }

    /// Reported owner links (a UV trim curve's edge use, the edge use's edge) carry a
    /// curve's `SM_NO_POST_EDIT` to the edge, as upstream's `GetOwner()` / `GetEdge()`
    /// walk; a curve without a reported link stays a failure.
    #[test]
    fn owner_links_reach_the_edge_through_an_edgeuse() {
        let curve = topo(crate::curve::curve::p2::BSPLINE_CURVE_TYPE, 77);
        let edgeuse = topo(16005, 6);
        let edge = topo(16016, 7);
        let mut cb = TopologyChangeCallback::new(1);
        cb.owner_link(curve.key, Some(edgeuse));
        cb.owner_link(edgeuse.key, Some(edge));
        cb.execute(NotifyOperation::PostEdit, curve, Some(curve), None, None)
            .unwrap();
        assert!(cb.failure().is_none());
        let lists = cb.lists();
        assert_eq!(lists.chg_list, vec![edge.key]);
        assert_eq!(lists.notify_events.len(), 1);
        let unlinked = topo(crate::curve::curve::p2::BSPLINE_CURVE_TYPE, 78);
        assert!(cb
            .execute(
                NotifyOperation::PostEdit,
                unlinked,
                Some(unlinked),
                None,
                None
            )
            .is_err());
    }

    /// `ChangeOwner` maintains the owner map; other events must not invent entries.
    #[test]
    fn change_owner_maintains_owner_metadata() {
        let mut cb = TopologyChangeCallback::new(1);
        let curve = topo(crate::curve::curve::p2::LINE_TYPE, 77);
        let owner = topo(16021, 5);
        cb.execute(NotifyOperation::ChangeOwner, curve, Some(owner), None, None)
            .unwrap();
        cb.execute(NotifyOperation::PostEdit, curve, Some(curve), None, None)
            .unwrap();
        assert_eq!(cb.lists().chg_list, vec![owner.key]);
        // the walk must not consume the owner entry
        cb.execute(NotifyOperation::PostEdit, curve, Some(curve), None, None)
            .unwrap();
        assert_eq!(cb.lists().notify_events.len(), 2);
        // an unrelated event does not invent metadata for its caller
        let other_curve = topo(crate::curve::curve::p2::LINE_TYPE, 78);
        let other_owner = topo(16021, 6);
        cb.execute(
            NotifyOperation::RmFromBrep,
            other_curve,
            Some(other_owner),
            None,
            None,
        )
        .unwrap();
        assert!(cb
            .execute(
                NotifyOperation::PostEdit,
                other_curve,
                Some(other_curve),
                None,
                None,
            )
            .is_err());
    }

    /// `Destruction` drops the destroyed object's owner entry; a later walk needs it.
    #[test]
    fn destruction_removes_owner_metadata() {
        let curve = topo(crate::curve::curve::p2::LINE_TYPE, 77);
        let owner = topo(16021, 5);
        let mut owners = BTreeMap::new();
        owners.insert(curve.key, Some(owner));
        let mut cb = TopologyChangeCallback::with_owners(1, owners);
        cb.execute(NotifyOperation::Destruction, curve, Some(curve), None, None)
            .unwrap();
        assert!(cb
            .execute(NotifyOperation::PostEdit, curve, Some(curve), None, None)
            .is_err());
    }

    /// Every tracked operation maintains the lists and the event history.
    #[test]
    fn change_tracker_maintains_lists_and_events() {
        let mut cb = TopologyChangeCallback::new(1);
        let face = topo(16002, 1);
        let e1 = topo(16016, 2);
        let e2 = topo(16016, 3);
        let e3 = topo(16016, 4);

        // PostEdit/ChangeGeometry track the caller, not data1.
        cb.execute(NotifyOperation::PostEdit, face, None, None, None)
            .unwrap();
        assert_eq!(cb.lists().rm_list, vec![face.key]);
        assert_eq!(cb.lists().add_list, vec![face.key]);
        cb.execute(NotifyOperation::ChangeGeometry, e1, None, None, None)
            .unwrap();
        assert_eq!(cb.lists().chg_list, vec![e1.key]);
        assert_eq!(cb.lists().notify_events.len(), 2);

        // SplitInBrep: remove data1 from add/chg, add data2/data3.
        cb.execute(NotifyOperation::AddToBrep, e1, Some(e1), None, None)
            .unwrap();
        assert!(cb.lists().add_list.contains(&e1.key));
        cb.execute(
            NotifyOperation::SplitInBrep,
            e2,
            Some(e1),
            Some(e2),
            Some(e3),
        )
        .unwrap();
        let lists = cb.lists();
        assert!(lists.rm_list.contains(&e1.key));
        assert!(!lists.add_list.contains(&e1.key));
        assert!(!lists.chg_list.contains(&e1.key));
        assert!(lists.add_list.contains(&e2.key) && lists.add_list.contains(&e3.key));
        assert!(lists
            .notify_events
            .iter()
            .any(|ev| ev.operation == NotifyOperation::SplitInBrep && ev.data1 == Some(e1)));

        // TrimNoSplitInBrep: remove from chg, add it back.
        cb.execute(NotifyOperation::ChangeGeometry, e2, None, None, None)
            .unwrap();
        assert!(cb.lists().chg_list.contains(&e2.key));
        cb.execute(NotifyOperation::TrimNoSplitInBrep, e2, Some(e2), None, None)
            .unwrap();
        let lists = cb.lists();
        assert!(!lists.chg_list.contains(&e2.key));
        assert!(lists.add_list.contains(&e2.key));

        // Destruction: drop the object from the add and change lists.
        cb.execute(NotifyOperation::ChangeGeometry, e3, None, None, None)
            .unwrap();
        assert!(cb.lists().add_list.contains(&e3.key) && cb.lists().chg_list.contains(&e3.key));
        cb.execute(NotifyOperation::Destruction, e3, Some(e3), None, None)
            .unwrap();
        let lists = cb.lists();
        assert!(!lists.add_list.contains(&e3.key));
        assert!(!lists.chg_list.contains(&e3.key));
    }

    /// The geometry owner walk stops at 64 links; the short chain covered above also
    /// catches a bound that rejects early.
    #[test]
    fn change_tracker_bounds_long_owner_chains() {
        let start = topo(crate::curve::curve::p2::LINE_TYPE, 1000);
        let mut owners = BTreeMap::new();
        for i in 0..70u64 {
            owners.insert(
                ObjectKey(1000 + i),
                Some(topo(crate::curve::curve::p2::LINE_TYPE, 1001 + i)),
            );
        }
        owners.insert(ObjectKey(1070), Some(topo(16021, 2000)));
        let mut cb = TopologyChangeCallback::with_owners(1, owners);
        let err = cb
            .execute(NotifyOperation::PostEdit, start, Some(start), None, None)
            .unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }));
        assert!(cb.failure().is_some());
    }

    #[derive(Debug)]
    struct ForeignCb(Arc<Mutex<usize>>);

    impl NotifyCallback for ForeignCb {
        fn execute(
            &mut self,
            _operation: NotifyOperation,
            _caller: ObjectRef,
            _data1: Option<ObjectRef>,
            _data2: Option<ObjectRef>,
            _data3: Option<ObjectRef>,
        ) -> Result<()> {
            *self.0.lock().unwrap() += 1;
            Ok(())
        }
    }

    /// WR-17: a tracker constructed with `start_now = false` (`last_notify_callback == false`)
    /// leaves a later-installed callback installed and live on `StopTracking`, where
    /// upstream wipes it out.
    #[test]
    fn wr17_unstarted_tracker_preserves_foreign_callback() {
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let v_key = dep_key(EntityRef::Vertex(brep.vertex_list()[0]));
        let v_ref = topo(16021, v_key.0);

        // `a` was never started and is not the installed callback, so neither
        // `stop_tracking` nor `stop_tracking_with_brep` clears `b`'s callback, and
        // notifications still reach `b`.
        let mut ctx = Context::default();
        let mut a =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 1, false, Some(&mut ctx));
        assert!(!a.last_notify_callback());
        let b = TrackTopologyChanges::new(Some(BrepId::from_index(0)), 2, true, Some(&mut ctx));
        assert!(b.is_tracking(Some(&ctx)));
        a.stop_tracking(Some(&mut ctx));
        assert!(b.is_tracking(Some(&ctx)));
        a.stop_tracking_with_brep(Some(&mut ctx), &brep, &dep_entity, &dep_key)
            .unwrap();
        assert!(b.is_tracking(Some(&ctx)));
        ctx.sys_notify_callback_mut()
            .unwrap()
            .execute(
                NotifyOperation::AddToBrep,
                topo(16001, 1),
                Some(v_ref),
                None,
                None,
            )
            .unwrap();
        assert_eq!(b.add_list(), vec![v_key]);

        // Also holds when the installed callback is a custom `NotifyCallback` rather than
        // another `TrackTopologyChanges`.
        let hits = Arc::new(Mutex::new(0usize));
        ctx.set_sys_notify_callback(Some(Box::new(ForeignCb(Arc::clone(&hits)))));
        a.stop_tracking(Some(&mut ctx));
        assert!(ctx.sys_notify_callback().is_some());
        ctx.sys_notify_callback_mut()
            .unwrap()
            .execute(NotifyOperation::PostEdit, v_ref, Some(v_ref), None, None)
            .unwrap();
        assert_eq!(*hits.lock().unwrap(), 1);
    }

    /// WR-17: when tracker `a` starts on an empty context and another caller replaces
    /// `sys_notify_callback` before `a` stops, `stop_tracking_with_brep` preserves the
    /// foreign callback and skips post-edit dependency expansion on `a`, where upstream
    /// clears the foreign callback and runs `record_dependencies` on `a`.
    #[test]
    fn wr17_replaced_callback_preserved_on_stop() {
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let v = brep.vertex_list()[0];
        let v_key = dep_key(EntityRef::Vertex(v));
        let v_ref = topo(16021, v_key.0);

        // A foreign callback stays installed and post-edit `record_dependencies` does
        // not run on `a_foreign`.
        let mut ctx_foreign = Context::default();
        let mut a_foreign = TrackTopologyChanges::new(
            Some(BrepId::from_index(0)),
            10,
            true,
            Some(&mut ctx_foreign),
        );
        assert!(a_foreign.is_tracking(Some(&ctx_foreign)));
        assert!(!a_foreign.last_notify_callback());
        ctx_foreign
            .sys_notify_callback_mut()
            .unwrap()
            .execute(
                NotifyOperation::AddToBrep,
                topo(16001, 1),
                Some(v_ref),
                None,
                None,
            )
            .unwrap();
        let hits_foreign = Arc::new(Mutex::new(0usize));
        ctx_foreign.set_sys_notify_callback(Some(Box::new(ForeignCb(Arc::clone(&hits_foreign)))));
        assert!(!a_foreign.is_tracking(Some(&ctx_foreign)));
        a_foreign
            .stop_tracking_with_brep(Some(&mut ctx_foreign), &brep, &dep_entity, &dep_key)
            .unwrap();
        assert!(ctx_foreign.sys_notify_callback().is_some());
        assert!(a_foreign.rm_list().is_empty());
        assert_eq!(a_foreign.add_list(), vec![v_key]);
        ctx_foreign
            .sys_notify_callback_mut()
            .unwrap()
            .execute(NotifyOperation::PostEdit, v_ref, Some(v_ref), None, None)
            .unwrap();
        assert_eq!(*hits_foreign.lock().unwrap(), 1);

        // The same when replaced by another tracker's callback.
        let mut ctx_tracker = Context::default();
        let mut a_tracker = TrackTopologyChanges::new(
            Some(BrepId::from_index(0)),
            11,
            true,
            Some(&mut ctx_tracker),
        );
        ctx_tracker
            .sys_notify_callback_mut()
            .unwrap()
            .execute(
                NotifyOperation::AddToBrep,
                topo(16001, 1),
                Some(v_ref),
                None,
                None,
            )
            .unwrap();
        ctx_tracker.set_sys_notify_callback(Some(Box::new(TopologyChangeCallback::new(99))));
        assert!(!a_tracker.is_tracking(Some(&ctx_tracker)));
        a_tracker
            .stop_tracking_with_brep(Some(&mut ctx_tracker), &brep, &dep_entity, &dep_key)
            .unwrap();
        let installed = ctx_tracker
            .sys_notify_callback()
            .and_then(NotifyCallback::as_any)
            .and_then(|any| any.downcast_ref::<TopologyChangeCallback>())
            .unwrap();
        assert_eq!(installed.tracker(), 99);
        assert!(a_tracker.rm_list().is_empty());
        assert_eq!(a_tracker.add_list(), vec![v_key]);

        // The same when replaced by a fresh callback under this tracker's key: the key
        // alone does not make it this tracker's.
        let mut ctx_same_key = Context::default();
        let mut a_same_key = TrackTopologyChanges::new(
            Some(BrepId::from_index(0)),
            12,
            true,
            Some(&mut ctx_same_key),
        );
        ctx_same_key.set_sys_notify_callback(Some(Box::new(TopologyChangeCallback::new(12))));
        ctx_same_key
            .sys_notify_callback_mut()
            .unwrap()
            .execute(
                NotifyOperation::AddToBrep,
                topo(16001, 1),
                Some(v_ref),
                None,
                None,
            )
            .unwrap();
        assert!(!a_same_key.is_tracking(Some(&ctx_same_key)));
        a_same_key
            .stop_tracking_with_brep(Some(&mut ctx_same_key), &brep, &dep_entity, &dep_key)
            .unwrap();
        let installed = ctx_same_key
            .sys_notify_callback()
            .and_then(NotifyCallback::as_any)
            .and_then(|any| any.downcast_ref::<TopologyChangeCallback>())
            .unwrap();
        assert_eq!(installed.lists().add_list, vec![v_key]);
        assert!(a_same_key.add_list().is_empty());
    }

    /// WR-17: a tracker started a second time finds its own callback in the slot
    /// (`last_notify_callback`); stopping it still removes that callback and records the
    /// edit's dependencies, where upstream leaves the callback installed for good.
    #[test]
    fn wr17_tracker_started_twice_stops() {
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let v = brep.vertex_list()[0];
        let v_key = dep_key(EntityRef::Vertex(v));
        let v_ref = topo(16021, v_key.0);
        let edges = vertex::edges(&brep, v, None).unwrap();
        let faces = vertex::faces(&brep, v).unwrap();
        let mut expected_deps: Vec<ObjectKey> =
            edges.iter().map(|&e| dep_key(EntityRef::Edge(e))).collect();
        expected_deps.extend(faces.iter().map(|&f| dep_key(EntityRef::Face(f))));

        let mut context = Context::default();
        let mut tracker =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 31, true, Some(&mut context));
        tracker.start_tracking(Some(&mut context));
        assert!(tracker.last_notify_callback());
        assert!(tracker.is_tracking(Some(&context)));
        context
            .sys_notify_callback_mut()
            .unwrap()
            .execute(
                NotifyOperation::AddToBrep,
                topo(16001, 1),
                Some(v_ref),
                None,
                None,
            )
            .unwrap();
        tracker
            .stop_tracking_with_brep(Some(&mut context), &brep, &dep_entity, &dep_key)
            .unwrap();
        assert!(context.sys_notify_callback().is_none());
        assert!(!tracker.is_tracking(Some(&context)));
        assert_eq!(tracker.rm_list(), expected_deps);
        let mut expected_add = vec![v_key];
        expected_add.extend(expected_deps);
        assert_eq!(tracker.add_list(), expected_add);
    }

    /// WR-17: an active tracker still clears its own callback and records connected
    /// edge/face dependencies identically to upstream, and nested trackers
    /// (`last_notify_callback == true`) still leave the outer tracker active through
    /// both stop methods.
    #[test]
    fn wr17_active_tracker_still_clears_and_records_dependencies() {
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let v = brep.vertex_list()[0];
        let v_key = dep_key(EntityRef::Vertex(v));
        let v_ref = topo(16021, v_key.0);
        let edges = vertex::edges(&brep, v, None).unwrap();
        let faces = vertex::faces(&brep, v).unwrap();
        let mut expected_deps: Vec<ObjectKey> =
            edges.iter().map(|&e| dep_key(EntityRef::Edge(e))).collect();
        expected_deps.extend(faces.iter().map(|&f| dep_key(EntityRef::Face(f))));

        let mut context = Context::default();
        let mut outer =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 21, true, Some(&mut context));
        assert!(outer.is_tracking(Some(&context)));

        // Nested trackers leave `outer` active when stopped by either method.
        let mut nested_plain =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 22, true, Some(&mut context));
        assert!(nested_plain.last_notify_callback());
        assert!(!nested_plain.is_tracking(Some(&context)));
        nested_plain.stop_tracking(Some(&mut context));
        assert!(outer.is_tracking(Some(&context)));

        let mut nested_with_brep =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 23, true, Some(&mut context));
        assert!(nested_with_brep.last_notify_callback());
        assert!(!nested_with_brep.is_tracking(Some(&context)));
        nested_with_brep
            .stop_tracking_with_brep(Some(&mut context), &brep, &dep_entity, &dep_key)
            .unwrap();
        assert!(outer.is_tracking(Some(&context)));

        context
            .sys_notify_callback_mut()
            .unwrap()
            .execute(
                NotifyOperation::AddToBrep,
                topo(16001, 1),
                Some(v_ref),
                None,
                None,
            )
            .unwrap();
        outer
            .stop_tracking_with_brep(Some(&mut context), &brep, &dep_entity, &dep_key)
            .unwrap();
        assert!(context.sys_notify_callback().is_none());
        assert!(!outer.is_tracking(Some(&context)));
        assert_eq!(outer.rm_list(), expected_deps);
        let mut expected_add = vec![v_key];
        expected_add.extend(expected_deps);
        assert_eq!(outer.add_list(), expected_add);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
