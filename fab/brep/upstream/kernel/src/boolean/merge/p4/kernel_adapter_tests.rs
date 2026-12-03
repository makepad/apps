
    use super::*;
    use crate::geom::attribute::{Attribute, Behavior};
    use crate::geom::context::NotifyCallback;
    use crate::geom::object::NotifyOperation;
    use crate::math::Vec3;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::topology::topology_traverser::Entity;
    use crate::topology::{
        Edge, Edgeuse, EdgeuseId, EdgeuseOwner, Faceuse, Loopuse, LoopuseStart, Region, Vertexuse,
        VertexuseId, VertexuseOwner,
    };
    use std::sync::{Arc, Mutex};

    fn face(b: &mut Brep) -> FaceId {
        let shell = b.add_shell().unwrap();
        b.add_face(shell).unwrap()
    }

    #[test]
    fn close_intersection_loop_runs_the_co_ported_intersector() {
        let mut adapter = KernelManifoldIntersector::new(0).unwrap();
        let mut k = Kernel::default();
        let mut kernels = BooleanKernels {
            primary: &mut k,
            other: None,
        };
        let mut a = Brep::new();
        let v = a
            .add_vertex_record(crate::topology::Vertex::default())
            .unwrap();
        let mut b = Brep::new();
        let mut made = true;
        let mut deleted = (Vec::new(), Vec::new());
        // An unmated vertex is p2's NER early return; the flag is left alone and
        // nothing is deleted.
        let error = adapter
            .close_intersection_loop(
                &mut kernels,
                &mut a,
                &mut b,
                &mut AttributeStore::new(),
                v,
                &mut made,
                &mut deleted,
            )
            .unwrap_err();
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(error.kind(), crate::error::ErrorKind::Failed);
        assert!(made);
        assert!(deleted.0.is_empty() && deleted.1.is_empty());
        assert!(!adapter.topology_deleted());
    }

    #[test]
    fn canonical_relationships_drive_lists_and_face_helpers() {
        let mut adapter = KernelManifoldIntersector::new(7).unwrap();
        let mut a = Brep::new();
        let mut b = Brep::new();
        let v0 = a.add_vertex(Vec3::X).unwrap();
        let v1 = a.add_vertex(Vec3::Y).unwrap();
        let e0 = a.add_edge(v0, v1).unwrap();
        let e1 = a.add_edge(v1, v0).unwrap();
        adapter
            .merge
            .intersector
            .vertices
            .record(v1, VertexId::from_index(0))
            .unwrap();
        adapter
            .merge
            .intersector
            .vertices
            .record(v0, VertexId::from_index(1))
            .unwrap();
        adapter
            .merge
            .intersector
            .edges
            .record(e1, EdgeId::from_index(0))
            .unwrap();
        adapter
            .merge
            .intersector
            .edges
            .record(e0, EdgeId::from_index(1))
            .unwrap();
        assert_eq!(adapter.mapped_edges().unwrap(), [e1, e0]);
        assert_eq!(adapter.mapped_vertices().unwrap(), [v1, v0]);
        assert_eq!(
            adapter.common_edges(&a, &b).unwrap(),
            (
                vec![e0, e1],
                vec![EdgeId::from_index(1), EdgeId::from_index(0)]
            )
        );
        assert_eq!(adapter.common_vertices(&a, &b).unwrap().0, [v0, v1]);
        assert_eq!(adapter.edge_mate(e0), Some(EdgeId::from_index(1)));
        let f = face(&mut a);
        let of = face(&mut b);
        adapter.relate_faces(&mut a, f, &mut b, of).unwrap();
        assert_eq!(adapter.face_mate(f), Some(of));
        assert!(adapter
            .relate_faces(&mut a, f, &mut b, FaceId::from_index(8))
            .is_err());
        assert_eq!(adapter.face_mate(f), Some(of));
        assert_eq!(
            adapter
                .fix_face_coincidence(
                    &mut BooleanKernels {
                        primary: &mut Kernel::default(),
                        other: None
                    },
                    &mut a,
                    &mut b,
                    &mut AttributeStore::new(),
                    f,
                    of
                )
                .unwrap(),
            (vec![f], vec![of], false)
        );
        let r = a
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        assert_eq!(
            adapter
                .find_region_of_other_face(
                    &Kernel::default(),
                    &mut a,
                    &mut b,
                    FaceuseId::from_index(u32::MAX)
                )
                .unwrap(),
            Some(r)
        );
    }

    // Use both ends of an edge as a closed boundary, so the face helper really
    // visits a non-empty loop. The degenerate face needs no surface evaluation.
    fn face_on_wire(b: &mut Brep, edge: EdgeId) -> (FaceId, FaceuseId) {
        let f = face(b);
        let fu = b
            .add_faceuse_record(Faceuse {
                face: Some(f),
                shell: Some(b.face(f).unwrap().shell),
                ..Faceuse::default()
            })
            .unwrap();
        b.face_mut(f).unwrap().faceuse = Some(fu);
        let lu = b
            .add_loopuse_record(Loopuse {
                faceuse: Some(fu),
                ..Loopuse::default()
            })
            .unwrap();
        b.faceuse_mut(fu).unwrap().loopuses.push(lu);
        let uses = b.edge(edge).unwrap().edgeuses.clone();
        for (&eu, &next) in uses.iter().zip(uses.iter().cycle().skip(1)) {
            let data = b.edgeuse_mut(eu).unwrap();
            data.owner = EdgeuseOwner::Loopuse(Some(lu));
            data.ccw = Some(next);
            data.cw = Some(next);
        }
        b.loopuse_mut(lu).unwrap().start = LoopuseStart::Edgeuse(uses.first().copied());
        (f, fu)
    }

    #[test]
    fn coincidence_uses_each_operand_edge_map_direction() {
        let mut adapter = KernelManifoldIntersector::new(0).unwrap();
        let mut a = Brep::new();
        let mut b = Brep::new();
        let edge = wire(&mut a);
        wire(&mut b); // Offset the other arena's boundary id: 0 -> 1.
        let other_edge = wire(&mut b);
        assert_ne!(edge, other_edge);
        adapter
            .merge
            .intersector
            .edges
            .record(edge, other_edge)
            .unwrap();
        let (f, _) = face_on_wire(&mut a, edge);
        let (of, _) = face_on_wire(&mut b, other_edge);
        assert_eq!(
            adapter
                .fix_face_coincidence(
                    &mut BooleanKernels {
                        primary: &mut Kernel::default(),
                        other: None
                    },
                    &mut a,
                    &mut b,
                    &mut AttributeStore::new(),
                    f,
                    of
                )
                .unwrap(),
            (vec![f], vec![of], false)
        );
    }

    /// Faces whose edges are not mated reach `MergeCoincidentSurfaces` itself (it was
    /// an `UNPORTED(boolean.topology_intersector_p3)` stub): these faces have no
    /// surfaces, which that merge refuses as upstream's unchecked dereference.
    #[test]
    fn unmated_faces_reach_the_coincident_surface_merge() {
        let mut adapter = KernelManifoldIntersector::new(0).unwrap();
        let mut a = Brep::new();
        let mut b = Brep::new();
        let edge = wire(&mut a);
        let other_edge = wire(&mut b);
        let (f, _) = face_on_wire(&mut a, edge);
        let (of, _) = face_on_wire(&mut b, other_edge);
        let err = adapter
            .fix_face_coincidence(
                &mut BooleanKernels {
                    primary: &mut Kernel::default(),
                    other: None,
                },
                &mut a,
                &mut b,
                &mut AttributeStore::new(),
                f,
                of,
            )
            .unwrap_err();
        assert!(!err.is_unported(), "{err:?}");
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
    }

    #[test]
    fn region_lookup_uses_other_to_primary_edge_mates() {
        let mut adapter = KernelManifoldIntersector::new(0).unwrap();
        let mut a = Brep::new();
        let mut b = Brep::new();
        let r = a
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        a.add_region_record(Region {
            in_brep: true,
            ..Region::default()
        })
        .unwrap();
        let edge = wire(&mut a);
        let eu = *a.edge(edge).unwrap().edgeuses.first().unwrap();
        let shell = crate::topology::edgeuse::p1::shell(&a, eu)
            .unwrap()
            .unwrap();
        a.shell_mut(shell).unwrap().region = Some(r);
        wire(&mut b); // Disjoint lookup keys between the two map directions.
        let other_edge = wire(&mut b);
        let (_, other_fu) = face_on_wire(&mut b, other_edge);
        adapter
            .merge
            .intersector
            .edges
            .record(edge, other_edge)
            .unwrap();
        assert_eq!(
            adapter
                .find_region_of_other_face(&Kernel::default(), &mut a, &mut b, other_fu)
                .unwrap(),
            Some(r)
        );
    }

    #[test]
    fn cleanup_restores_the_same_mates_on_both_result_exits() {
        let mut adapter = KernelManifoldIntersector::new(0).unwrap();
        let v = VertexId::from_index(u32::MAX);
        adapter.merge.intersector.vertices.record(v, v).unwrap();
        adapter
            .merge
            .intersector
            .faces
            .record(FaceId::from_index(0), FaceId::from_index(2))
            .unwrap();
        let mut primary = Brep::new();
        let mut k = Kernel::default();
        let mut kernels = BooleanKernels {
            primary: &mut k,
            other: None,
        };
        let mut state = ManifoldState::default();
        adapter
            .post_process(
                &mut kernels,
                &mut primary,
                &mut AttributeStore::default(),
                &state,
                false,
            )
            .unwrap();
        state.intersection_vertices.push(v);
        assert!(adapter
            .post_process(
                &mut kernels,
                &mut primary,
                &mut AttributeStore::default(),
                &state,
                false,
            )
            .is_err());
        assert_eq!(adapter.merge.intersector.vertices.other(v), Some(v));
        assert_eq!(
            adapter.face_mate(FaceId::from_index(0)),
            Some(FaceId::from_index(2))
        );
    }

    type Notice = (NotifyOperation, ObjectRef, [Option<ObjectRef>; 3]);
    #[derive(Debug)]
    struct Notices(Arc<Mutex<Vec<Notice>>>);
    impl NotifyCallback for Notices {
        fn execute(
            &mut self,
            op: NotifyOperation,
            caller: ObjectRef,
            d1: Option<ObjectRef>,
            d2: Option<ObjectRef>,
            d3: Option<ObjectRef>,
        ) -> Result<()> {
            self.0.lock().unwrap().push((op, caller, [d1, d2, d3]));
            Ok(())
        }
    }

    #[test]
    fn region_propagation_uses_live_regions_attributes_and_primary_callback() {
        let mut adapter = KernelManifoldIntersector::new(10).unwrap();
        let mut a = Brep::new();
        let mut b = Brep::new();
        let r = a
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        let o = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        a.region_mut(r).unwrap().set_is_void(0);
        b.region_mut(o).unwrap().set_is_void(0);
        let rk = adapter.object_key(false, MergeEntity::Region(r));
        let ok = adapter.object_key(true, MergeEntity::Region(o));
        let lookup = Regions {
            body_ids: (BrepId::from_index(20), BrepId::from_index(21)),
            keys: NotificationKeys::Namespace(10),
            primary: &a,
            other: &b,
        };
        assert_ne!(
            lookup.resolve_region(rk).unwrap().brep_id,
            lookup.resolve_region(ok).unwrap().brep_id
        );
        assert!(lookup.resolve_region(ObjectKey(0)).is_err());
        let mut attrs = AttributeStore::new();
        let h = attrs.insert(Attribute::merge_region(rk, 0, ok, 0)).unwrap();
        attrs.add_attribute(rk, h).unwrap();
        let color_id = 81;
        let color = attrs
            .insert(Attribute::color(color_id, Vec3::Y, Behavior::Copy))
            .unwrap();
        attrs.add_attribute(ok, color).unwrap();
        for (kind, expected) in [(5, rk), (6, ok)] {
            assert_eq!(
                adapter
                    .source_regions(
                        &attrs,
                        ObjectRef {
                            key: key(10, false, kind, r.index()),
                            type_code: 0
                        }
                    )
                    .unwrap(),
                [expected]
            );
        }
        let mut k = Kernel::default();
        let mut other_k = Kernel::default();
        let primary_notices = Arc::new(Mutex::new(Vec::new()));
        let other_notices = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(Notices(primary_notices.clone()))));
        other_k
            .context
            .set_user_notify_callback(Some(Box::new(Notices(other_notices.clone()))));
        let mut kernels = BooleanKernels {
            primary: &mut k,
            other: Some(&mut other_k),
        };
        adapter
            .propagate_regions(&mut kernels, &a, &b, &mut attrs, BooleanOperation::Merge)
            .unwrap();
        assert!(attrs.find_attribute(rk, ids::OTHER_REGION_ID).is_none());
        assert!(attrs.find_attribute(rk, color_id).is_some());
        assert!(attrs.find_attribute(ok, color_id).is_some());
        let notices = primary_notices.lock().unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].0, NotifyOperation::RegPropagation);
        assert_eq!(notices[0].1.key, rk);
        assert_eq!(notices[0].2[0].unwrap().key, key(10, false, 5, r.index()));
        assert_eq!(notices[0].2[1].unwrap().key, key(10, false, 6, r.index()));
        assert_eq!(notices[0].2[2].unwrap().key, rk);
        assert!(other_notices.lock().unwrap().is_empty());
        drop(notices);
        // Upstream compares IsVoid() to TRUE, rather than treating every nonzero
        // state as void. Unknown must still propagate and issue its notification.
        a.region_mut(r).unwrap().set_is_void(-1);
        let merge = attrs.insert(Attribute::merge_region(rk, 0, ok, 0)).unwrap();
        attrs.add_attribute(rk, merge).unwrap();
        adapter
            .propagate_regions(&mut kernels, &a, &b, &mut attrs, BooleanOperation::Merge)
            .unwrap();
        assert!(attrs.find_attribute(rk, color_id).is_some());
        assert_eq!(primary_notices.lock().unwrap().len(), 2);
    }

    #[test]
    fn newly_partial_intersector_stages_restore_the_live_mates_on_error() {
        let mut adapter = KernelManifoldIntersector::new(3).unwrap();
        adapter.set_intersection_tolerances(1e-9, 0.3);
        let mut a = Brep::default();
        let mut b = Brep::default();
        let f = face(&mut a);
        let of = face(&mut b);
        let v = a.add_vertex(Vec3::ZERO).unwrap();
        let ov = b.add_vertex(Vec3::X).unwrap();
        adapter.relate_faces(&mut a, f, &mut b, of).unwrap();
        adapter.merge.intersector.vertices.record(v, ov).unwrap();
        assert!(adapter
            .remove_relationship(f, FaceId::from_index(of.index() + 1))
            .is_err());
        assert_eq!(adapter.face_mate(f), Some(of));
        adapter.remove_relationship(f, of).unwrap();
        assert_eq!(adapter.face_mate(f), None);
        assert_eq!(adapter.merge.intersector.faces.primary(of), None);
        assert_eq!(adapter.merge.intersector.vertices.primary(ov), Some(v));
        let mut k = Kernel::default();
        let mut attrs = AttributeStore::default();
        let mut kernels = BooleanKernels {
            primary: &mut k,
            other: None,
        };
        let out = adapter
            .fix_gaps(&mut kernels, &mut a, &mut b, &mut attrs, &[v])
            .unwrap();
        assert!(!out.modified_topology);
        adapter
            .delete_faces(&mut kernels, &mut a, &mut attrs, &[], Some(&[]))
            .unwrap();
        // (SmBrep::GetFaces is wired since #274, so the walk now reaches the test's
        // surface-less faces, which upstream dereferences)
        let err = adapter
            .intersect_insert_relate(&mut kernels, &mut a, &mut b, &mut attrs)
            .unwrap_err();
        assert!(
            matches!(
                err,
                SolidError::InvalidInput {
                    operation: "boolean::topology_intersector::p2::intersect_topology",
                    ..
                }
            ),
            "{err:?}"
        );
        assert!(adapter.intersector.proto_topology_manager().is_some());
        assert_eq!(adapter.merge.intersector.vertices.other(v), Some(ov));
        assert_eq!(adapter.merge.intersector.vertices.primary(ov), Some(v));
        assert_eq!(adapter.mapped_vertices().unwrap(), [v]);
    }

    #[test]
    fn notification_scope_preserves_marks_and_both_operand_callbacks_on_error() {
        use crate::boolean::topology_intersector::p1::IntersectorBrep;
        let mut k = Kernel::default();
        let mut other_k = Kernel::default();
        k.context.set_doing_boolean(true);
        let mut lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            crate::geom::context::ALL_MARKS,
        )
        .unwrap();
        let mark = lock.mark_type();
        let primary_events = Arc::new(Mutex::new(Vec::new()));
        let other_events = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(Notices(primary_events.clone()))));
        other_k
            .context
            .set_user_notify_callback(Some(Box::new(Notices(other_events.clone()))));
        let mut a = Brep::default();
        let mut b = Brep::default();
        let v = a.add_vertex(Vec3::ZERO).unwrap();
        let ov = b.add_vertex(Vec3::X).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        records.insert(
            notification_key(4, false, EntityRef::Vertex(v)).key,
            Topology::new(),
        );
        records.insert(
            notification_key(4, true, EntityRef::Vertex(ov)).key,
            Topology::new(),
        );
        let mut attrs = AttributeStore::default();
        let mut curves = Vec::new();
        let mut extra = Vec::new();
        let current_mark = k.context.current_mark(mark);
        let error: Result<()> = Context::with_notification_context(&mut k, |k, context| {
            assert!(k.context.is_mark_locked(mark));
            assert_eq!(k.context.current_mark(mark), current_mark);
            assert!(context.doing_boolean());
            let settings = cache_kernels(k, Some(&other_k), context);
            let mut pair = ArenaPair::new(
                &mut a,
                Some(&mut b),
                &mut curves,
                &mut extra,
                &mut records,
                &mut attrs,
                settings,
                context,
                Some(&mut other_k.context),
                NotificationKeys::Namespace(4),
            );
            pair.set_vertex_point(k, arena_pair::encode(EntityRef::Vertex(v), false), Vec3::Y)?;
            pair.set_vertex_point(k, arena_pair::encode(EntityRef::Vertex(ov), true), Vec3::Z)?;
            Err(SolidError::sm_err(OP))
        })
        .unwrap();
        assert!(error.is_err());
        assert!(k.context.user_notify_callback().is_some());
        assert!(other_k.context.user_notify_callback().is_some());
        assert!(k.context.is_mark_locked(mark));
        assert_eq!(a.vertex(v).unwrap().point, Vec3::Y);
        assert_eq!(b.vertex(ov).unwrap().point, Vec3::Z);
        assert_eq!(primary_events.lock().unwrap().len(), 1);
        assert_eq!(other_events.lock().unwrap().len(), 1);
        assert_eq!(
            primary_events.lock().unwrap()[0].1.key,
            notification_key(4, false, EntityRef::Vertex(v)).key
        );
        assert_eq!(
            other_events.lock().unwrap()[0].1.key,
            notification_key(4, true, EntityRef::Vertex(ov)).key
        );
        lock.release(std::slice::from_mut(&mut k.context)).unwrap();
    }

    #[test]
    fn caller_records_keys_curves_and_both_live_callbacks_survive_success_and_error() {
        use crate::boolean::topology_intersector::p1::IntersectorBrep;
        let identity = |other, entity| {
            let object = notification_key(23, other, entity);
            ObjectRef {
                key: ObjectKey(u64::MAX - object.key.0),
                ..object
            }
        };
        let primary_key = |entity| identity(false, entity);
        let other_key = |entity| identity(true, entity);
        let primary_curve = |edge: EdgeId, type_code| ObjectRef {
            key: ObjectKey(800_000 + u64::from(edge.index())),
            type_code,
        };
        let other_curve = |edge: EdgeId, type_code| ObjectRef {
            key: ObjectKey(900_000 + u64::from(edge.index())),
            type_code,
        };
        let source_lists = |region: RegionId| {
            [0, 1].map(|list| ObjectRef {
                key: ObjectKey(1_000_000 + u64::from(region.index()) * 2 + list),
                type_code: 0,
            })
        };
        let keys = ManifoldNotificationKeys {
            primary: &primary_key,
            other: &other_key,
            primary_curve: &|edge, kind| Ok(primary_curve(edge, kind)),
            other_curve: &|edge, kind| Ok(other_curve(edge, kind)),
            source_lists: &|region| Ok(source_lists(region)),
            actual_curve_identities: false,
        };
        for fail in [false, true] {
            let mut a = Brep::new();
            let mut b = Brep::new();
            let av = a.add_vertex(Vec3::ZERO).unwrap();
            let bv = b.add_vertex(Vec3::X).unwrap();
            let ak = primary_key(EntityRef::Vertex(av)).key;
            let bk = other_key(EntityRef::Vertex(bv)).key;
            let mut records = crate::topology::topology::NotifyRecords::from(BTreeMap::from([
                (ak, Topology::new()),
                (bk, Topology::new()),
            ]));
            let mut attributes = AttributeStore::new();
            let attr = attributes
                .insert(Attribute::long(78, 99, Behavior::Reference))
                .unwrap();
            attributes.add_attribute(ak, attr).unwrap();
            let mut k = Kernel::default();
            let mut other_k = Kernel::default();
            let notices = Arc::new(Mutex::new(Vec::new()));
            let other_notices = Arc::new(Mutex::new(Vec::new()));
            k.context
                .set_user_notify_callback(Some(Box::new(Notices(notices.clone()))));
            other_k
                .context
                .set_user_notify_callback(Some(Box::new(Notices(other_notices.clone()))));
            let mut lock = MarkLock::new(std::slice::from_mut(&mut k.context), 0, 1).unwrap();
            let mark = lock.mark_type();
            records.get_mut(&ak).unwrap().mark(Some(&k.context), mark);
            let before = k.context.current_mark(mark);
            let result: Result<()> =
                KernelManifoldIntersector::with_notifications(keys, &mut records, |adapter| {
                    assert!(adapter
                        .records
                        .get(&ak)
                        .unwrap()
                        .is_marked(&k.context, mark));
                    assert_eq!(adapter.object_key(false, MergeEntity::Vertex(av)), ak);
                    assert_eq!(adapter.object_key(true, MergeEntity::Vertex(bv)), bk);
                    let edge = EdgeId::from_index(0);
                    assert_eq!(
                        adapter.keys.curve(false, edge, 314).unwrap(),
                        primary_curve(edge, 314)
                    );
                    assert_eq!(
                        adapter.keys.curve(true, edge, 315).unwrap(),
                        other_curve(edge, 315)
                    );
                    Context::with_notification_context(&mut k, |k, context| {
                        let settings = cache_kernels(k, Some(&other_k), context);
                        let mut pair = ArenaPair::new(
                            &mut a,
                            Some(&mut b),
                            &mut adapter.curves,
                            &mut adapter.extra_curves,
                            &mut adapter.records,
                            &mut attributes,
                            settings,
                            context,
                            Some(&mut other_k.context),
                            adapter.keys,
                        );
                        let cache =
                            crate::intersect::topology_solver::p1::TopologyObjects::brep_cache(
                                &pair,
                                arena_pair::brep_h(0),
                            );
                        let mut cache = cache.unwrap().clone();
                        assert!(cache.vertex_tree_mut().is_some());
                        pair.set_vertex_point(
                            k,
                            arena_pair::encode(EntityRef::Vertex(av), false),
                            Vec3::Y,
                        )?;
                        pair.set_vertex_point(
                            k,
                            arena_pair::encode(EntityRef::Vertex(bv), true),
                            Vec3::Z,
                        )?;
                        if fail {
                            Err(SolidError::sm_err("test::after-notifications"))
                        } else {
                            Ok(())
                        }
                    })
                    .and_then(|r| r)
                });
            assert_eq!(result.is_err(), fail);
            assert_eq!(a.vertex(av).unwrap().point, Vec3::Y);
            assert_eq!(b.vertex(bv).unwrap().point, Vec3::Z);
            assert!(records.contains_key(&ak));
            assert!(records.contains_key(&bk));
            assert_eq!(attributes.find_attribute(ak, 78), Some(attr));
            assert_eq!(notices.lock().unwrap()[0].1.key, ak);
            assert_eq!(other_notices.lock().unwrap()[0].1.key, bk);
            assert!(k.context.is_mark_locked(mark));
            assert_eq!(k.context.current_mark(mark), before);
            lock.release(std::slice::from_mut(&mut k.context)).unwrap();
        }
    }

    #[test]
    fn caller_records_return_with_partial_edits_when_the_action_unwinds() {
        use std::panic::{catch_unwind, AssertUnwindSafe};

        let primary = |entity| notification_key(23, false, entity);
        let other = |entity| notification_key(23, true, entity);
        let curve = |edge: EdgeId, type_code| ObjectRef {
            key: ObjectKey(800_000 + u64::from(edge.index())),
            type_code,
        };
        let source_lists = |region: RegionId| {
            [0, 1].map(|list| ObjectRef {
                key: ObjectKey(1_000_000 + u64::from(region.index()) * 2 + list),
                type_code: 0,
            })
        };
        let keys = ManifoldNotificationKeys {
            primary: &primary,
            other: &other,
            primary_curve: &|edge, kind| Ok(curve(edge, kind)),
            other_curve: &|edge, kind| Ok(curve(edge, kind)),
            source_lists: &|region| Ok(source_lists(region)),
            actual_curve_identities: false,
        };
        let old = primary(EntityRef::Vertex(VertexId::from_index(0))).key;
        let added = primary(EntityRef::Vertex(VertexId::from_index(1))).key;
        let mut records = crate::topology::topology::NotifyRecords::from(BTreeMap::from([(
            old,
            Topology::new(),
        )]));
        let kernel = Kernel::default();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            KernelManifoldIntersector::with_notifications(keys, &mut records, |adapter| {
                adapter
                    .records
                    .get_mut(&old)
                    .unwrap()
                    .mark(Some(&kernel.context), MarkType::Mark);
                adapter.records.insert(added, Topology::new());
                panic!("injected caller action panic");
            });
        }));
        assert!(outcome.is_err());
        assert_eq!(records.len(), 2);
        assert!(records
            .get(&old)
            .unwrap()
            .is_marked(&kernel.context, MarkType::Mark));
        assert!(records.contains_key(&added));
    }

    #[test]
    fn transform_delegates_identity_and_reports_the_actual_boundary() {
        let mut adapter = KernelManifoldIntersector::new(5).unwrap();
        let mut k = Kernel::default();
        let mut b = Brep::default();
        let mut attrs = AttributeStore::default();
        let mut kernels = BooleanKernels {
            primary: &mut k,
            other: None,
        };
        adapter
            .transform_brep(
                &mut kernels,
                &mut b,
                false,
                &mut attrs,
                &Axis2Placement::default(),
                None,
                true,
            )
            .unwrap();
        let mut placement = Axis2Placement::default();
        placement.translate(Vec3::X);
        adapter
            .transform_brep(
                &mut kernels,
                &mut b,
                false,
                &mut attrs,
                &placement,
                None,
                true,
            )
            .unwrap();
        let id = 17;
        let entities = [
            EntityRef::Region(RegionId::from_index(id)),
            EntityRef::Face(FaceId::from_index(id)),
            EntityRef::Edge(EdgeId::from_index(id)),
            EntityRef::Vertex(VertexId::from_index(id)),
            EntityRef::Edgeuse(EdgeuseId::from_index(id)),
            EntityRef::Vertexuse(VertexuseId::from_index(id)),
        ];
        let keys: BTreeSet<_> = entities
            .into_iter()
            .flat_map(|e| {
                [
                    notification_key(5, false, e).key,
                    notification_key(5, true, e).key,
                ]
            })
            .collect();
        assert_eq!(keys.len(), 12);
    }

    fn wire(b: &mut Brep) -> EdgeId {
        let shell = b.add_shell().unwrap();
        let v = b.add_vertex(Vec3::ZERO).unwrap();
        let w = b.add_vertex(Vec3::X).unwrap();
        let e = b.add_edge_record(Edge::new([v, w])).unwrap();
        for (vertex, orientation) in [(v, OrientType::Same), (w, OrientType::Opposite)] {
            let eu = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(e),
                    owner: EdgeuseOwner::Shell(Some(shell)),
                    orientation,
                    ..Edgeuse::default()
                })
                .unwrap();
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(vertex),
                    owner: VertexuseOwner::Edgeuse(Some(eu)),
                    ..Vertexuse::default()
                })
                .unwrap();
            b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
            b.edge_mut(e).unwrap().edgeuses.push(eu);
            b.vertex_mut(vertex).unwrap().vertexuses.push(vu);
        }
        let data = b.edge_mut(e).unwrap();
        data.curve = Some(crate::curve::line::Line::from_points(Vec3::ZERO, Vec3::X, 3).into());
        data.interval = crate::geom::extent1d::Extent1d::from_raw(0.0, 1.0);
        e
    }

    #[test]
    fn wire_stage_uses_other_context_marks_and_resets_output() {
        let mut adapter = KernelManifoldIntersector::new(0).unwrap();
        let mut a = Brep::new();
        let mut b = Brep::new();
        let ae = wire(&mut a);
        let be = wire(&mut b);
        adapter.merge.intersector.edges.record(ae, be).unwrap();
        let mut k = Kernel::default();
        let mut other_k = Kernel::default();
        let lock = MarkLock::new(std::slice::from_mut(&mut other_k.context), 0, 1).unwrap();
        let mark = lock.mark_type();
        assert_ne!(
            k.context.current_mark(mark),
            other_k.context.current_mark(mark)
        );
        let mut state = ManifoldState::default();
        state.other_marks.mark(&other_k, Entity::Edge(be), mark);
        for v in b.vertices().ids() {
            state.other_marks.mark(&other_k, Entity::Vertex(v), mark);
        }
        let mut kernels = BooleanKernels {
            primary: &mut k,
            other: Some(&mut other_k),
        };
        let mut keep = vec![EdgeId::from_index(123)];
        adapter
            .process_wires(
                &mut kernels,
                &mut a,
                &mut b,
                &mut state,
                &mut AttributeStore::new(),
                BooleanOperation::Merge,
                mark,
                mark,
                &mut keep,
            )
            .unwrap();
        assert_eq!(keep, [ae]);
    }

    #[test]
    fn surface_subset_uses_shared_owner_identity_and_can_be_cleared() {
        let mut adapter = KernelManifoldIntersector::new(0).unwrap();
        let mut b = Brep::new();
        let f0 = face(&mut b);
        let f1 = face(&mut b);
        let f2 = face(&mut b);
        let mut surface: crate::surface::surface::Surface =
            crate::surface::plane::p1::Plane::from_normal(Vec3::ZERO, Vec3::Z).into();
        *surface.owner_mut() = Some(arena_identity(CacheObject::Face(f0)));
        b.face_mut(f0).unwrap().surface = Some(surface.clone());
        b.face_mut(f1).unwrap().surface = Some(surface);
        b.face_mut(f2).unwrap().surface =
            Some(crate::surface::plane::p1::Plane::from_normal(Vec3::ZERO, Vec3::Z).into());
        adapter.set_surface_subset(&[KernelManifoldIntersector::surface_identity(&b, f0).unwrap()]);
        assert!(!adapter.excluded_surface(&b, f0).unwrap());
        assert!(!adapter.excluded_surface(&b, f1).unwrap());
        assert!(adapter.excluded_surface(&b, f2).unwrap());
        adapter.set_surface_subset(&[]);
        assert!(!adapter.excluded_surface(&b, f2).unwrap());
        adapter.topology_deleted = true;
        assert!(adapter.topology_deleted());
        adapter.clear_topology_deleted();
        assert!(!adapter.topology_deleted());
    }

    #[test]
    fn tolerances_match_the_canonical_merge_constructor() {
        use crate::math::EFF_ZERO;
        let mut a = Brep::new();
        let mut b = Brep::new();
        wire(&mut a);
        wire(&mut b);
        a.set_tolerance(EFF_ZERO * 0.8);
        b.set_tolerance(EFF_ZERO * 0.4);

        let mut adapter = KernelManifoldIntersector::new(9).unwrap();
        adapter.merge.options = p1::MergeOptions::new(true, true, false, true, true);
        adapter.merge.tag_id = 42;
        adapter.merge.manifold_boolean = Some(false);
        adapter.merge.intersection_loop_closed = Some(false);
        let options = adapter.merge.options;
        let kernel = Kernel::default();
        for requested in [0.0, -0.0, -1.0, EFF_ZERO * 0.5, EFF_ZERO, 0.123] {
            for angle in [0.0, 0.345] {
                let expected = MergeState::<TopologyIntersector<MergeOperand>>::with_breps(
                    &kernel,
                    (&a, MergeOperand::Primary),
                    Some((&b, MergeOperand::Other)),
                    requested,
                    angle,
                    None,
                )
                .unwrap();
                adapter
                    .configure_operands(&kernel, &a, &b, requested, angle)
                    .unwrap();
                assert_eq!(adapter.merge.options, options);
                assert_eq!(adapter.merge.tag_id, 42);
                assert_eq!(adapter.merge.manifold_boolean, Some(false));
                assert_eq!(adapter.merge.intersection_loop_closed, Some(false));
                assert_eq!(
                    adapter.intersection_tolerances(),
                    (
                        expected.intersector.this_approx_tol_3d(),
                        expected.intersector.this_ang_tol_rad()
                    )
                );
            }
        }
    }

    #[test]
    fn notification_key_blocks_never_alias_across_operands_or_classes() {
        let a = KernelManifoldIntersector::new(0).unwrap();
        let b = KernelManifoldIntersector::new(0x03ff_ffff).unwrap();
        assert!(KernelManifoldIntersector::new(0x0400_0000).is_err());
        // the largest namespace's keys stay below the kernel's reserved range
        assert!(!crate::geom::context::is_reserved_key(b.object_key(
            true,
            MergeEntity::Vertex(VertexId::from_index(u32::MAX))
        )));
        let mut keys = BTreeSet::new();
        for adapter in [&a, &b] {
            for other in [false, true] {
                for i in [0, u32::MAX] {
                    for entity in [
                        MergeEntity::Vertex(VertexId::from_index(i)),
                        MergeEntity::Edge(EdgeId::from_index(i)),
                        MergeEntity::Face(FaceId::from_index(i)),
                        MergeEntity::Region(RegionId::from_index(i)),
                    ] {
                        assert!(keys.insert(adapter.object_key(other, entity)));
                    }
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
