
    use super::*;
    use crate::geom::object::NotifyOperation;
    use crate::topology::EdgeuseOwner;

    #[test]
    fn cancellation_status_split_refusal_is_not_a_boundary_answer() {
        for error in [
            SolidError::cancelled("split-edge"),
            SolidError::unported("split-edge", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "split-edge",
                entity: EntityRef::Face(FaceId::from_index(0)),
            },
        ] {
            let mut k = Kernel::default();
            let mut b = crate::primitive::api_primitives::create_box(
                &mut k,
                Point3::ZERO,
                10.0,
                20.0,
                30.0,
            )
            .unwrap();
            let edge = b.edge_list()[0];
            let record = b.edge(edge).unwrap();
            let point = record
                .curve
                .as_ref()
                .unwrap()
                .evaluate_point(&k, record.interval.evaluate(0.5))
                .unwrap();
            let mut reached = false;
            let result =
                test_and_split_edge_with(&mut k, &mut b, edge, point, 0.01, |_, _, _, _| {
                    reached = true;
                    Err(error.clone())
                });
            assert!(reached, "the real box edge must reach its split");
            assert_eq!(result.unwrap_err(), error);
        }
    }

    #[derive(Debug)]
    struct RefusingStitchEdits {
        error: SolidError,
        calls: usize,
    }
    impl StitchEditContext for RefusingStitchEdits {
        fn set_point(
            &mut self,
            _k: &mut Kernel,
            b: &mut Brep,
            v: VertexId,
            point: Point3,
        ) -> Result<()> {
            b.vertex_mut(v)?.point = point;
            Ok(())
        }
        fn glue_vertices(
            &mut self,
            _k: &mut Kernel,
            _b: &mut Brep,
            _keep: VertexId,
            _delete: VertexId,
            _wire: Option<&[EdgeId]>,
        ) -> Result<()> {
            self.calls += 1;
            Err(self.error.clone())
        }
        fn remove_faces(
            &mut self,
            _k: &mut Kernel,
            _b: &mut Brep,
            _faces: &[FaceId],
        ) -> Result<()> {
            panic!("unexpected edit in cancellation propagation test")
        }
        fn glue_edges(
            &mut self,
            _k: &mut Kernel,
            _b: &mut Brep,
            _keep: EdgeId,
            _orientation: OrientType,
            _dist: f64,
            _nest: bool,
            _delete: EdgeId,
            _inside: Option<&[FaceuseId]>,
        ) -> Result<()> {
            self.calls += 1;
            Err(self.error.clone())
        }
        fn squeeze_edge(
            &mut self,
            _k: &mut Kernel,
            _b: &mut Brep,
            _e: Option<EdgeId>,
            _keep: VertexId,
        ) -> Result<()> {
            panic!("unexpected edit in cancellation propagation test")
        }
        fn split_edge(
            &mut self,
            _k: &mut Kernel,
            _b: &mut Brep,
            _e: EdgeId,
            _t: f64,
        ) -> Result<(Option<EdgeId>, Option<EdgeId>, Option<VertexId>)> {
            panic!("unexpected edit in cancellation propagation test")
        }
        fn brep_pre_edit(&mut self, _k: &mut Kernel, _b: &mut Brep) -> Result<()> {
            panic!("unexpected edit in cancellation propagation test")
        }
        fn delete_face(
            &mut self,
            _k: &mut Kernel,
            _b: &mut Brep,
            _f: FaceId,
            _delete_ev: bool,
            _nest: bool,
            _out: Option<&mut Vec<EntityRef>>,
            _region: Option<RegionId>,
        ) -> Result<()> {
            panic!("unexpected edit in cancellation propagation test")
        }
        fn face_notify(
            &mut self,
            _b: &mut Brep,
            _f: FaceId,
            _operation: NotifyOperation,
            _data1: Option<EntityRef>,
            _data3: Option<EntityRef>,
        ) -> Result<()> {
            panic!("unexpected edit in cancellation propagation test")
        }
    }

    #[test]
    fn cancellation_status_stitch_glue_errors_propagate_even_when_problems_are_ignored() {
        for error in [
            SolidError::cancelled("stitch-glue"),
            SolidError::unported("stitch-glue", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "stitch-glue",
                entity: EntityRef::Face(FaceId::from_index(0)),
            },
        ] {
            for ignore_problems in [false, true] {
                let mut k = Kernel::default();
                let mut b = crate::primitive::api_primitives::create_box(
                    &mut k,
                    Point3::ZERO,
                    10.0,
                    20.0,
                    30.0,
                )
                .unwrap();
                let vertices = b.vertex_list().to_vec();
                let mut edits = RefusingStitchEdits {
                    error: error.clone(),
                    calls: 0,
                };
                let mut cb = DefaultStitchCallback::new();
                let mut stitch = Stitch::new(&mut cb, 100.0, false, false);
                stitch.ignore_problems = ignore_problems;
                stitch.edits = Some(&mut edits);
                let result = stitch.stitch_vertex_pairs(
                    &mut k,
                    &mut b,
                    &mut [Some(vertices[0])],
                    &mut [Some(vertices[1])],
                );
                assert_eq!(result.unwrap_err(), error);
                assert_eq!(edits.calls, 1, "the vertex glue must actually be reached");

                let mut b = Brep::new_with_infinite_region().unwrap();
                let shell = b
                    .add_shell_record(crate::topology::Shell {
                        region: b.infinite_region(),
                        ..Default::default()
                    })
                    .unwrap();
                let edges = edges_between(&mut b, EdgeuseOwner::Shell(Some(shell)), 2);
                for &edge in &edges {
                    b.edge_mut(edge).unwrap().curve = Some(Curve::from(
                        crate::curve::line::Line::from_points(Point3::ZERO, Point3::X, 3),
                    ));
                }
                let vertex = b.edge(edges[0]).unwrap().vertices[0];
                let mut edits = RefusingStitchEdits {
                    error: error.clone(),
                    calls: 0,
                };
                let mut cb = DefaultStitchCallback::new();
                let mut stitch = Stitch::new(&mut cb, 0.01, false, false);
                stitch.ignore_problems = ignore_problems;
                stitch.edits = Some(&mut edits);
                let result = stitch.stitch_edges_of_vertices(&mut k, &mut b, &[Some(vertex)]);
                assert_eq!(result.unwrap_err(), error);
                assert_eq!(edits.calls, 1, "the edge glue must actually be reached");
            }
        }
    }

    /// A glue that fails with an ordinary error ends the edge stitch with
    /// `EdgesNotGlued`: the glue's error is its cause and decides its class, and the
    /// status stays `SM_ERR`.
    #[test]
    fn a_failed_edge_glue_is_the_cause_of_edges_not_glued() {
        let why = "a glue step the kernel got wrong";
        let error = SolidError::heal("stitch-glue", HealFailure::Defect { why });
        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let shell = b
            .add_shell_record(crate::topology::Shell {
                region: b.infinite_region(),
                ..Default::default()
            })
            .unwrap();
        let edges = edges_between(&mut b, EdgeuseOwner::Shell(Some(shell)), 2);
        for &edge in &edges {
            b.edge_mut(edge).unwrap().curve = Some(Curve::from(
                crate::curve::line::Line::from_points(Point3::ZERO, Point3::X, 3),
            ));
        }
        let vertex = b.edge(edges[0]).unwrap().vertices[0];
        let mut edits = RefusingStitchEdits {
            error: error.clone(),
            calls: 0,
        };
        let mut cb = DefaultStitchCallback::new();
        let mut stitch = Stitch::new(&mut cb, 0.01, false, false);
        stitch.edits = Some(&mut edits);
        let e = stitch
            .stitch_edges_of_vertices(&mut k, &mut b, &[Some(vertex)])
            .unwrap_err();
        assert_eq!(edits.calls, 1, "the edge glue must actually be reached");
        assert_eq!(e.heal_failure(), Some(&HealFailure::EdgesNotGlued));
        assert_eq!(e.operation(), OP);
        assert_eq!(e.cause(), Some(&error));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// The stitcher's checks of the caller's arguments, and its declined split, are named
    /// causes with the status of the phrases they replaced.
    #[test]
    fn the_stitch_argument_checks_are_named_causes() {
        use crate::error::{ErrorKind, SM_ERR};
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let v = b.vertex_list()[0];
        let e = b.edge_list()[0];
        let faces = b.face_list().to_vec();
        let mut cb = DefaultStitchCallback::new();
        for (first, second) in [
            (EntityRef::Vertex(v), EntityRef::Edge(e)),
            (EntityRef::Edge(e), EntityRef::Vertex(v)),
        ] {
            let err = select_topology_to_keep(&mut cb, &k, &b, first, second, 0.0).unwrap_err();
            assert_eq!(err.heal_failure(), Some(&HealFailure::PairOfDifferentKinds));
            assert_eq!(err.upstream_status(), Some(SM_ERR_NULL_POINTER));
            assert_eq!(err.kind(), ErrorKind::InvalidInput);
        }
        let mut stitch = Stitch::new(&mut cb, 0.01, false, false);
        let lists: [(&[FaceId], &[FaceId]); 3] =
            [(&[], &[]), (&faces[..1], &[]), (&faces[..1], &faces[1..3])];
        for (keep, delete) in lists {
            let err = stitch
                .do_simple_face_stitch(&mut k, &mut b, keep, delete)
                .unwrap_err();
            assert_eq!(err.heal_failure(), Some(&HealFailure::FaceListsDiffer));
            assert_eq!(err.upstream_status(), Some(SM_ERR));
            assert_eq!(err.kind(), ErrorKind::InvalidInput);
        }
        // a declined split (at an end of the edge, or with editing off) is named
        let start = b.edge(e).unwrap().interval.min();
        for editing in [false, true] {
            b.set_editing_enabled(editing);
            let err = make_vertex_split_edge(&mut k, &mut b, e, start).unwrap_err();
            assert_eq!(err.heal_failure(), Some(&HealFailure::EdgeNotSplit));
            assert_eq!(err.upstream_status(), Some(SM_ERR));
        }
        // vertex lists with no vertex in a B-rep
        let err = stitch
            .stitch_vertex_pairs(&mut k, &mut b, &mut [None], &mut [None])
            .unwrap_err();
        assert_eq!(err.heal_failure(), Some(&HealFailure::NotInBrep));
        assert_eq!(err.upstream_status(), Some(SM_ERR));
        // an edge without its curve
        let point = b.vertex(v).unwrap().point;
        b.edge_mut(e).unwrap().curve = None;
        let err = test_and_split_edge(&mut k, &mut b, e, point, 0.01).unwrap_err();
        assert_eq!(err.heal_failure(), Some(&HealFailure::EdgeWithoutCurve));
        assert_eq!(err.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(err.kind(), ErrorKind::InvalidInput);
    }

    /// The kernel's reused arena record map is bound to one B-rep value: a later edit of
    /// the same value starts on a fresh seeding of it whatever the edit before changed,
    /// and an edit of another value (here a box with the same arena layout, so the same
    /// keys) starts on an empty map, never on the other's records.
    #[test]
    fn arena_records_are_bound_to_one_brep() {
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;
        let mut k = Kernel::default();
        let mut b1 = create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let mut b2 = create_box(&mut k, Point3::ZERO, 4.0, 5.0, 6.0).unwrap();
        let fresh = |b: &Brep| (*ArenaNotifyState::new(b).records).clone();
        // an edit of b1 that changes a record
        let edit = |k: &mut Kernel, b: &mut Brep, reused: bool| {
            let (tag, records) = take_arena_records(k, b);
            assert_eq!(records.is_empty(), !reused);
            let mut state = ArenaNotifyState::with_attributes_of_reusing(records, b, None);
            assert_eq!(*state.records, fresh(b));
            let key = *state.records.keys().next().unwrap();
            state.records.get_mut(&key).unwrap().set_user_index1(5);
            state.restore_attributes(b).unwrap();
            k.arena_notify_records = (tag, state.into_records());
        };
        edit(&mut k, &mut b1, false);
        edit(&mut k, &mut b1, true);
        edit(&mut k, &mut b2, false);
        edit(&mut k, &mut b1, false);
        // a copy is another value
        let mut copy = b1.clone_standing_for_self().unwrap();
        edit(&mut k, &mut copy, false);
    }

    #[test]
    fn actual_stitch_split_keeps_curve_identity_and_refusal_prefix() {
        use crate::curve::curve::Curve;
        use crate::geom::attribute::{ids, Attribute, Behavior};
        use crate::topology::brep::{p3, p9};
        use crate::topology::edge::notification_test_support as callbacks;
        use std::cell::RefCell;
        for refuse_copy in [false, true] {
            let mut k = Kernel::default();
            let mut b = crate::primitive::api_primitives::create_box(
                &mut k,
                Point3::ZERO,
                10.0,
                20.0,
                30.0,
            )
            .unwrap();
            b.set_editing_enabled(true);
            let edge = b.edge_list()[0];
            let serial = b.notify_serial().unwrap();
            let key_of = |entity| p3::topology_ref(serial, entity);
            let interval = b.edge(edge).unwrap().interval;
            let parameter = interval.evaluate(0.5);
            let original = b.edge_mut(edge).unwrap().curve.as_mut().unwrap();
            let original_key = k
                .context
                .geometry_key(original.notify_identity_slot())
                .unwrap();
            let before = (b.edge_list().len(), b.vertex_list().len());
            let mut records = crate::topology::topology::NotifyRecords::new();
            p3::seed_records(&mut records, &b, &key_of);
            let mut attributes = AttributeStore::default();
            let marker = attributes
                .insert(Attribute::long(ids::USER_1, 73, Behavior::Copy))
                .unwrap();
            attributes.add_attribute(original_key, marker).unwrap();
            let events = callbacks::install(&mut k.context);
            let issued = RefCell::new(Vec::new());
            let issuer = |id: EdgeId, curve: &mut Curve, env: &mut edge::NotifyEnv<'_>| {
                assert!(env.context.as_deref().unwrap().doing_boolean());
                if refuse_copy && id != edge {
                    assert_eq!(curve.notify_key(), None);
                    return Err(SolidError::invalid_input(
                        "test stitch issuer",
                        "refused actual copy",
                    ));
                }
                let identity = p9::issue_curve_identity(id, curve, env)?;
                issued.borrow_mut().push((id, identity));
                Ok(identity)
            };
            k.context.set_doing_boolean(true);
            let result = Context::with_notification_context(&mut k, |k, context| {
                let mut env = edge::NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: Some(context),
                    key_of: &key_of,
                };
                let mut edits = BorrowedStitchEdits {
                    env: &mut env,
                    curve_identity: p9::CurveIdentity::Actual(&issuer),
                };
                edits.split_edge(k, &mut b, edge, parameter)
            })
            .unwrap();
            assert!(k.context.doing_boolean());
            callbacks::assert_installed(&k.context, &events);
            assert_eq!(
                (b.edge_list().len(), b.vertex_list().len()),
                (before.0 + 1, before.1 + 1)
            );
            assert_eq!(issued.borrow()[0].1.key, original_key);
            let new_edge = *b.edge_list().last().unwrap();
            if refuse_copy {
                assert!(result.is_err());
                assert_eq!(issued.borrow().len(), 1);
                assert!(b.edge(new_edge).unwrap().curve.is_none());
                assert!(!events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| event.operation == NotifyOperation::Split));
            } else {
                let (_, Some(created), Some(_)) = result.unwrap() else {
                    panic!("missing real split outputs")
                };
                assert_eq!(created, new_edge);
                let key = issued.borrow()[1].1.key;
                assert_ne!(key, original_key);
                assert_ne!(key, key_of(EntityRef::Edge(created)).key);
                let curve = b.edge(created).unwrap().curve.as_ref().unwrap();
                assert_eq!(curve.notify_key(), Some(key));
                assert_eq!(curve.owner(), Some(key_of(EntityRef::Edge(created))));
                let copied = attributes.find_attribute(key, ids::USER_1).unwrap();
                assert_ne!(copied, marker);
                assert_eq!(attributes.get(copied).unwrap().long_value(), Some(73));
                assert!(events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| event.operation == NotifyOperation::Split));
            }
        }
    }

    #[test]
    fn sort_by_param_matches_insertion_order() {
        let p = [3.0, 1.0, 2.0, 1.0, 5.0];
        let s = sort_by_param(5, |_| false, &p).unwrap();
        assert_eq!(s, vec![3, 1, 2, 0, 4]);
    }

    #[test]
    fn stitch_defaults() {
        let mut cb = DefaultStitchCallback::new();
        let s = Stitch::new(&mut cb, 0.01, true, true);
        assert!(s.split_edges_with_vertices && s.making_manifold_solid);
        assert!(!s.ignore_problems && !s.fast_edge_compare && !s.squeeze_small_edges);
        assert!(!s.remove_laminar_slivers);
        assert!((s.stitch_tol_3d() - 0.01).abs() < 1e-15);
    }

    #[test]
    fn contextual_notifications_use_actual_attribute_users_and_callback() {
        use crate::geom::attribute::{ids, Attribute, Behavior};
        use crate::topology::brep::p3::{notify_serial, topology_ref};
        let (mut k, events) = recording_kernel();
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let face = b.add_face(shell).unwrap();
        let copied_face = b.add_face(shell).unwrap();
        let vertex = b.add_vertex(Point3::ZERO).unwrap();
        let serial = notify_serial(&mut k.context, &mut b).unwrap();
        let key_of = |entity| topology_ref(serial, entity);
        let face_key = key_of(EntityRef::Face(face)).key;
        let vertex_key = key_of(EntityRef::Vertex(vertex)).key;
        let copied_face_key = key_of(EntityRef::Face(copied_face)).key;
        let mut attributes = AttributeStore::new();
        let marker = attributes
            .insert(Attribute::new(
                ids::ALL_FILLET_EDGES,
                Behavior::StandaloneReference,
            ))
            .unwrap();
        attributes.add_attribute(face_key, marker).unwrap();
        attributes.add_attribute(vertex_key, marker).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        records.insert(face_key, Topology::new());
        records.insert(copied_face_key, Topology::new());
        records.insert(vertex_key, Topology::new());
        let reject_curve = |_, _| {
            Err(SolidError::Unported {
                upstream: "unregistered split curve",
                unit: "topology.brep_p9",
            })
        };
        Context::with_notification_context(&mut k, |k, context| {
            let mut env = edge::NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: Some(context),
                key_of: &key_of,
            };
            let mut edits = BorrowedStitchEdits {
                env: &mut env,
                curve_identity: crate::topology::brep::p9::CurveIdentity::Checked(&reject_curve),
            };
            let mut callback = DefaultStitchCallback::new();
            let mut stitch = Stitch::new(&mut callback, 0.01, true, true);
            stitch.edits = Some(&mut edits);
            stitch.edit_set_point(k, &mut b, vertex, Point3::X).unwrap();
            stitch
                .edit_face_notify(
                    &mut b,
                    face,
                    NotifyOperation::Copy,
                    Some(EntityRef::Face(copied_face)),
                    None,
                )
                .unwrap();
        })
        .unwrap();
        assert_eq!(b.vertex(vertex).unwrap().point, Point3::X);
        assert_eq!(
            attributes.users(marker).unwrap(),
            vec![face_key, vertex_key, copied_face_key]
        );
        assert_eq!(attributes.attributes(copied_face_key), vec![marker]);
        assert!(events
            .lock()
            .unwrap()
            .contains(&NotifyOperation::ChangeGeometry));
        assert!(events.lock().unwrap().contains(&NotifyOperation::Copy));
    }

    /// A notify callback that records the operations it sees.
    #[derive(Debug, Default)]
    struct Recorder(std::sync::Arc<std::sync::Mutex<Vec<NotifyOperation>>>);

    impl crate::geom::context::NotifyCallback for Recorder {
        fn execute(
            &mut self,
            operation: NotifyOperation,
            _caller: ObjectRef,
            _data1: Option<ObjectRef>,
            _data2: Option<ObjectRef>,
            _data3: Option<ObjectRef>,
        ) -> Result<()> {
            self.0.lock().unwrap().push(operation);
            Ok(())
        }
    }

    /// A kernel with a recording user notify callback, and the record it writes.
    fn recording_kernel() -> (
        Kernel,
        std::sync::Arc<std::sync::Mutex<Vec<NotifyOperation>>>,
    ) {
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut k = Kernel::default();
        k.context
            .set_user_notify_callback(Some(Box::new(Recorder(events.clone()))));
        (k, events)
    }

    /// Two vertices, a shell and `n` edges between the vertices, each with two edge
    /// uses owned by `owner` (a shell: wire edges; a loop use: face-bounded edges).
    fn edges_between(b: &mut Brep, owner: EdgeuseOwner, n: usize) -> Vec<EdgeId> {
        use crate::geom::extent1d::Extent1d;
        use crate::topology::{Edge, Edgeuse, Vertex, Vertexuse, VertexuseOwner};
        let mut vertex = |point| {
            b.add_vertex_record(Vertex {
                point,
                ..Vertex::default()
            })
            .unwrap()
        };
        let (a, c) = (vertex(Vec3::ZERO), vertex(Vec3::X));
        (0..n)
            .map(|_| {
                let e = b
                    .add_edge_record(Edge {
                        vertices: [a, c],
                        edgeuses: Vec::new(),
                        interval: Extent1d::from_raw(0.0, 1.0),
                        tolerance: 0.0,
                        curve: None,
                    })
                    .unwrap();
                for (v, orientation) in [(a, OrientType::Same), (c, OrientType::Opposite)] {
                    let eu = b
                        .add_edgeuse_record(Edgeuse {
                            edge: Some(e),
                            owner,
                            orientation,
                            ..Edgeuse::default()
                        })
                        .unwrap();
                    let vu = b
                        .add_vertexuse_record(Vertexuse {
                            vertex: Some(v),
                            owner: VertexuseOwner::Edgeuse(Some(eu)),
                            ..Vertexuse::default()
                        })
                        .unwrap();
                    b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
                    b.vertex_mut(v).unwrap().vertexuses.push(vu);
                    b.edge_mut(e).unwrap().edgeuses.push(eu);
                }
                e
            })
            .collect()
    }

    #[test]
    fn glue_edges_general_forwards_callbacks_and_defers_at_delete_edge() {
        use crate::topology::Shell;
        // Two wire edges between the same vertices: the wrapper runs the part 7 routine
        // (its notifies are live since #149) on the kernel's context, so the installed
        // callback sees the B-rep PreEdit that upstream emits (SmBrep.cpp:9840-9848)
        // first, then the wire edge's `SmBrep::DeleteEdge` (topology.brep_p4) runs,
        // and the callback is back on the kernel afterwards. The same edge twice is the
        // upstream no-op.
        let (mut k, events) = recording_kernel();
        let mut b = Brep::new();
        let shell = b.add_shell_record(Shell::default()).unwrap();
        let edges = edges_between(&mut b, EdgeuseOwner::Shell(Some(shell)), 2);
        let (e0, e1) = (edges[0], edges[1]);
        // The wire edge's `DeleteEdge` refuses on this B-rep, whose editing is disabled:
        // upstream ignores that status and the fork passes it on (WR-658,
        // tangency-labs/smlib e7ebc8d), so the refusal is returned after the PreEdit.
        let r = glue_edges_general(&mut k, &mut b, e0, OrientType::Same, 0.0, false, e1, None);
        assert!(
            matches!(&r, Err(e) if e.operation() == "topology::brep::p4::delete_edge"
                && e.sm_status() == Some(1001)
                && e.to_string().contains("editing is not enabled")),
            "{r:?}"
        );
        let seen = events.lock().unwrap().len();
        assert_eq!(
            events.lock().unwrap().first(),
            Some(&NotifyOperation::PreEdit)
        );
        assert!(k.context.user_notify_callback().is_some());
        glue_edges_general(&mut k, &mut b, e0, OrientType::Same, 0.0, false, e0, None).unwrap();
        assert_eq!(events.lock().unwrap().len(), seen);
    }

    #[test]
    fn glue_edges_general_notifies_merge_in_brep_for_face_bounded_edges() {
        use crate::topology::Loopuse;
        // Face-bounded (non-wire) edges reach part 7's SM_NO_MERGE_IN_BREP notify
        // (SmBrep.cpp:9854), whose SmTopology propagation needs a record for both
        // edges: with the seeded arena records it runs and the callback sees it (with
        // an empty record map it would fail as "not a topology object", swallowed).
        let (mut k, events) = recording_kernel();
        let mut b = Brep::new();
        let lu = b.add_loopuse_record(Loopuse::default()).unwrap();
        let edges = edges_between(&mut b, EdgeuseOwner::Loopuse(Some(lu)), 2);
        let result = glue_edges_general(
            &mut k,
            &mut b,
            edges[0],
            OrientType::Same,
            0.0,
            false,
            edges[1],
            None,
        );
        let seen = events.lock().unwrap().clone();
        assert!(
            seen.contains(&NotifyOperation::MergeInBrep),
            "{seen:?} {result:?}"
        );
        // Past the notify this minimal fixture is degenerate (its loop use has no face
        // use): part 7 stops at its face lookup, where upstream would dereference null
        // (SmEdgeuse.cpp:336), not at a notification failure.
        assert!(
            matches!(&result, Err(SolidError::InvalidInput { reason, .. }) if reason.contains("loop use without face use")),
            "{result:?}"
        );
        assert!(k.context.user_notify_callback().is_some());
    }

    #[test]
    fn stitch_vertex_pairs_preserves_closed_sphere_pole() {
        use crate::primitive::api_primitives::create_sphere;
        use crate::topology::brep::p2::make_shell_vertex_topology;

        let center = Point3::new(50.0, 0.0, 0.0);
        let r = 2.5;
        let north = Point3::new(50.0, 0.0, r);
        let off_pole = Point3::new(50.0 + 3.74e-6, 1.0e-8, r - 2.8e-12);

        for pole_in_keep_list in [true, false] {
            let mut k = Kernel::default();
            let mut b = create_sphere(&mut k, center, r).unwrap();
            b.set_editing_enabled(true);
            let pole_v = b
                .vertex_list()
                .iter()
                .copied()
                .find(|&v| b.vertex(v).unwrap().point.distance(north) < 1e-9)
                .expect("north pole vertex");
            let inf = b.infinite_region();
            let (_, off_v) = make_shell_vertex_topology(&mut b, inf).unwrap();
            b.vertex_mut(off_v).unwrap().point = off_pole;
            b.vertex_mut(off_v).unwrap().tolerance = 1e-6;

            let mut callback = DefaultStitchCallback::new();
            let mut stitch = Stitch::new(&mut callback, 1e-4, false, false);
            let (mut list1, mut list2) = if pole_in_keep_list {
                (vec![Some(pole_v)], vec![Some(off_v)])
            } else {
                (vec![Some(off_v)], vec![Some(pole_v)])
            };
            let out = stitch
                .stitch_vertex_pairs(&mut k, &mut b, &mut list1, &mut list2)
                .unwrap();
            assert_eq!(out.processed.len(), 1);
            let survivor = out.processed[0];
            assert!(
                b.vertex(survivor).unwrap().point.distance(north) < 1e-12,
                "pole_in_keep_list={pole_in_keep_list}: survivor moved to {:?}",
                b.vertex(survivor).unwrap().point
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
