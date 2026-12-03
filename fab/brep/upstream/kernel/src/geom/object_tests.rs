
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::geom::context::NotifyCallback;
    use crate::geom::tree::NodeId;

    type Log = Arc<Mutex<Vec<(u8, NotifyOperation, ObjectRef, [Option<ObjectRef>; 3])>>>;

    #[derive(Debug)]
    struct Recorder {
        tag: u8,
        log: Log,
    }

    impl NotifyCallback for Recorder {
        fn execute(
            &mut self,
            operation: NotifyOperation,
            caller: ObjectRef,
            data1: Option<ObjectRef>,
            data2: Option<ObjectRef>,
            data3: Option<ObjectRef>,
        ) -> Result<()> {
            self.log
                .lock()
                .unwrap()
                .push((self.tag, operation, caller, [data1, data2, data3]));
            Err(SolidError::InvalidInput {
                operation: "test",
                reason: "ignored",
            })
        }
    }

    fn obj(k: u64) -> ObjectRef {
        ObjectRef {
            type_code: OBJECT_TYPE,
            key: ObjectKey(k),
        }
    }

    #[test]
    fn object_type_system() {
        assert!(is_kind_of(OBJECT_TYPE));
        assert!(!is_kind_of(Shape::TYPE));
        assert!(assert_valid());
        assert_eq!(OBJECT_TYPE_STRING, "SmObject_TYPE");
        for op in NotifyOperation::ALL {
            assert_eq!(NotifyOperation::from_code(op.code()), Some(op));
        }
        assert_eq!(NotifyOperation::from_code(17), None);
        assert_eq!(NotifyOperation::Destruction.code(), 15);
    }

    #[test]
    fn notify_calls_user_then_system() {
        let log: Log = Arc::default();
        let mut ctx = Context::default();
        notify(
            Some(&mut ctx),
            NotifyOperation::Copy,
            obj(1),
            Some(obj(2)),
            None,
            None,
        );
        assert!(log.lock().unwrap().is_empty());
        ctx.set_sys_notify_callback(Some(Box::new(Recorder {
            tag: 2,
            log: log.clone(),
        })));
        ctx.set_user_notify_callback(Some(Box::new(Recorder {
            tag: 1,
            log: log.clone(),
        })));
        notify(
            Some(&mut ctx),
            NotifyOperation::Split,
            obj(1),
            Some(obj(2)),
            Some(obj(3)),
            None,
        );
        notify(None, NotifyOperation::Merge, obj(9), None, None, None);
        let l = log.lock().unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].0, 1);
        assert_eq!(l[1].0, 2);
        assert_eq!(l[1].1, NotifyOperation::Split);
        assert_eq!(l[1].2, obj(1));
        assert_eq!(l[1].3, [Some(obj(2)), Some(obj(3)), None]);
    }

    #[test]
    fn an_atomic_edit_commits_owner_links_in_order_and_discards_them_on_unwind() {
        use crate::topology::brep::p3::with_lent_context;
        use crate::topology::topology::TrackTopologyChanges;
        use crate::BrepId;
        use std::panic::{catch_unwind, AssertUnwindSafe};

        let mut k = Kernel::default();
        let tracker =
            TrackTopologyChanges::new(Some(BrepId::from_index(0)), 1, true, Some(&mut k.context));
        let log: Log = Arc::default();
        k.context.set_user_notify_callback(Some(Box::new(Recorder {
            tag: 1,
            log: log.clone(),
        })));
        let curve = ObjectRef {
            type_code: crate::curve::curve::p2::LINE_TYPE,
            key: ObjectKey(1),
        };
        let edge_ref = |key| ObjectRef {
            type_code: edge::TYPE,
            key: ObjectKey(key),
        };

        Context::with_committed_notifications(&mut k, |k| {
            report_owner_link(Some(&mut k.context), curve.key, Some(edge_ref(2)));
            let panicked = catch_unwind(AssertUnwindSafe(|| {
                Context::with_committed_notifications(k, |k| -> Result<()> {
                    with_lent_context(k, |_, ctx| {
                        report_owner_link(Some(ctx), curve.key, Some(edge_ref(3)));
                        notify(
                            Some(ctx),
                            NotifyOperation::PostEdit,
                            curve,
                            Some(curve),
                            None,
                            None,
                        );
                        panic!("discard the nested edit")
                    })?
                })
            }));
            assert!(panicked.is_err());
            notify(
                Some(&mut k.context),
                NotifyOperation::PostEdit,
                curve,
                Some(curve),
                None,
                None,
            );
            assert!(tracker.lists().notify_events.is_empty());
            assert!(log.lock().unwrap().is_empty());
            Ok(())
        })
        .unwrap();
        assert!(tracker.failure().is_none());
        assert_eq!(tracker.lists().chg_list, [edge_ref(2).key]);
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn temporary_change_value_restores() {
        let mut b = 5.0;
        {
            let mut g = TemporaryChangeValue::new(&mut b, 25.0);
            assert_eq!(g.get(), Some(&25.0));
            {
                let inner = TemporaryChangeValue::new(g.get_mut().unwrap(), 7.0);
                assert_eq!(inner.get(), Some(&7.0));
            }
            assert_eq!(g.get(), Some(&25.0));
            g.use_orig_value();
            assert_eq!(g.get(), Some(&5.0));
            g.set_new_value(3.0);
            g.use_temp_value();
            assert_eq!(g.get(), Some(&3.0));
        }
        assert_eq!(b, 5.0);
        {
            let mut g = TemporaryChangeValue::new(&mut b, 1.0);
            g.clear();
            assert!(!g.is_enabled());
        }
        assert_eq!(b, 1.0);
        {
            let mut g: TemporaryChangeValue<'_, f64> = TemporaryChangeValue::empty();
            g.use_orig_value();
            g.use_temp_value();
            assert_eq!(g.get(), None);
            g.set(&mut b, 2.0);
        }
        assert_eq!(b, 1.0);
    }

    #[test]
    fn empty_shape() {
        let s = Shape::new(&mut Kernel::default(), &NoBreps, &[], &[], &[], &[]).unwrap();
        let top = s.vertex_tree().node(NodeId(0)).unwrap();
        assert_eq!(top.bbox.min(), Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(top.bbox.max(), Vec3::new(1.0, 1.0, 1.0));
        assert_eq!(s.curve_tree().nodes().len(), 1);
        assert_eq!(s.surface_tree().nodes().len(), 1);
        assert!(s.faces().is_empty() && s.edges().is_empty() && s.vertices().is_empty());
        let b = BrepId::from_index(0);
        assert!(!s.is_in_shape(ShapeMember::Face((b, FaceId::from_index(0)))));
        assert!(!s.is_in_shape(ShapeMember::Other));
        assert!(s.is_kind_of(Shape::TYPE) && s.is_kind_of(OBJECT_TYPE) && !s.is_kind_of(1));
        assert_eq!((s.type_code(), s.type_string()), (16500, "SmShape_TYPE"));
    }

    #[test]
    fn shape_of_vertices_loads_each_once() {
        let mut k = Kernel::default();
        let mut brep = Brep::new_with_infinite_region().unwrap();
        let v0 = brep.add_vertex(Vec3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = brep.add_vertex(Vec3::new(2.0, 3.0, 4.0)).unwrap();
        let b = BrepId::from_index(0);
        let store = (b, &brep);
        // a listed vertex comes first, then the B-rep's; each is in the tree once
        let s = Shape::new(&mut k, &store, &[b], &[], &[], &[(b, v1)]).unwrap();
        assert_eq!(s.vertices(), &[(b, v1), (b, v0)]);
        assert_eq!(s.vertex_tree().object_list().unwrap().len(), 2);
        assert!(s.faces().is_empty() && s.edges().is_empty());
        let top = s.vertex_tree().top_node().unwrap();
        let bbox = s.vertex_tree().node(top).unwrap().bbox;
        assert!(Extent3d::from_point(Vec3::new(2.0, 3.0, 4.0)).is_contained_by(&bbox, 0.0));
        assert!(s.is_in_shape(ShapeMember::Vertex((b, v0))));
    }

    #[test]
    fn a_shape_with_members_claims_and_releases_a_context_mark() {
        // SmShape::SmShape's SmNewMarkAndLock: NewMark adds 2 to the first unlocked
        // mark, which is unlocked again when the constructor returns; an empty shape
        // takes no mark
        use crate::geom::context::MarkType;
        let mut k = Kernel::default();
        let before = k.context.current_mark(MarkType::Mark);
        Shape::new(&mut k, &NoBreps, &[], &[], &[], &[]).unwrap();
        assert_eq!(k.context.current_mark(MarkType::Mark), before);
        let brep = Brep::new_with_infinite_region().unwrap();
        let b = BrepId::from_index(0);
        Shape::new(&mut k, &(b, &brep), &[b], &[], &[], &[]).unwrap();
        assert_eq!(k.context.current_mark(MarkType::Mark), before + 2);
        assert!(!k.context.is_mark_locked(MarkType::Mark));
    }

    #[test]
    fn shape_keys_must_resolve() {
        let mut k = Kernel::default();
        let brep = Brep::new();
        let b = BrepId::from_index(0);
        let invalid = |r: Result<Shape>| matches!(r, Err(SolidError::InvalidInput { .. }));
        // a key whose B-rep the store does not hold
        let other = BrepId::from_index(1);
        assert!(invalid(Shape::new(
            &mut k,
            &(b, &brep),
            &[other],
            &[],
            &[],
            &[]
        )));
        // the last object a B-rep without infinite region: upstream's null context
        assert!(invalid(Shape::new(
            &mut k,
            &(b, &brep),
            &[b],
            &[],
            &[],
            &[]
        )));
        // a face that does not exist
        assert!(Shape::new(
            &mut k,
            &(b, &brep),
            &[],
            &[(b, FaceId::from_index(0))],
            &[],
            &[]
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
