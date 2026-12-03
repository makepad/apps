
    use super::*;
    use crate::math::det;

    /// The face-orientation repair's final status 1 (upstream `TRUE`) comes back as
    /// [`OrientSheetNote::Reoriented`] on the success path, and a caller that stops on it
    /// (the Boolean slice with its statuses passed on, the split by a sheet) gets the
    /// status 1 it got before.
    #[test]
    fn issue_15020_reorienting_a_sheet_returns_its_note_with_the_result() {
        let mut k = Kernel::default();
        let lines = [
            (Point3::ZERO, Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
        ]
        .map(|(a, b)| Curve::from(crate::curve::line::Line::from_points(a, b, 3)));
        let mut b = crate::sweep::api_brep::create_linear_sweep(
            &mut k,
            &[Some(&lines[0]), Some(&lines[1])],
            Vec3::Z,
            1.0,
            false,
        )
        .unwrap();
        b.set_editing_enabled(true);
        let faces = brep_faces(&b).unwrap();
        assert_eq!(faces.len(), 2);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };

        // an oriented sheet: SM_SUCCESS, no note
        assert!(is_oriented_sheet(&mut k, &b).unwrap());
        let r = orient_sheet_surfaces(&mut k, &mut b, Some(faces[0]), true, &mut env);
        assert_eq!(r, Ok(None));

        // turn one face over: the repair walks the faces and returns its note
        let mut marks = crate::topology::topology_traverser::Marks::default();
        swap_face_uv(&k, &mut b, &mut marks, faces[1], &mut env).unwrap();
        assert!(!is_oriented_sheet(&mut k, &b).unwrap());
        let r = orient_sheet_surfaces(&mut k, &mut b, Some(faces[0]), true, &mut env);
        assert_eq!(r, Ok(Some(OrientSheetNote::Reoriented)));
        assert!(is_oriented_sheet(&mut k, &b).unwrap());

        // a caller that stops on the note gets the status 1 the repair returned before
        let e = OrientSheetNote::stop_on_note(r).unwrap_err();
        assert_eq!(e.sm_status(), Some(1));
        assert_eq!(e.upstream_status(), Some(1));
        assert_eq!(e.operation(), OP);
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert_eq!(e.entity(), None);
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::SheetReoriented)
        );
        assert_eq!(OrientSheetNote::stop_on_note(Ok(None)), Ok(()));
    }

    /// A UV trim curve that cannot be split does not leave the edge split half done
    /// (review of #16956): the split of a box edge whose uses carry trim curves on a
    /// face without surface (the trim split's `NER` on the surface) completes, with the new
    /// edge and vertex in the B-rep, the uses rewired to it, and the trim curves of the
    /// uses dropped. A box edge has four uses (each of its two faces is used from both
    /// sides), split in mate pairs; every face they reach loses its surface, so every
    /// trim split fails. Before, the trim split's error was returned after the uses had been
    /// rewired to an edge the B-rep never took in.
    #[test]
    fn a_failed_uv_trim_split_still_completes_the_edge_split() {
        use crate::topology::edgeuse::p1 as eu1;
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        b.set_editing_enabled(true);
        let edge = b.edge_list()[0];
        let interval = b.edge(edge).unwrap().interval;
        let parameter = (interval.min() + interval.max()) * 0.5;
        let uses = b.edge(edge).unwrap().edgeuses.clone();
        assert_eq!(uses.len(), 4);
        for &eu in &uses {
            // the edge's own curve stands in as the trim curve: the split only needs its
            // interval to hold the split parameter well inside
            let trim = b.edge(edge).unwrap().curve.clone().unwrap();
            eu1::set_uv_trim_curve(
                &mut b,
                eu,
                eu1::UvTrimCurveArg::New(Box::new(trim)),
                0.0,
                false,
                None,
            )
            .unwrap();
            // `SetUVTrimCurve` keeps the curve on the same-oriented use of the mate pair
            assert!(eu1::uv_trim_curve(&b, eu).unwrap().0.is_some());
        }
        for &eu in &uses {
            let face = eu1::face(&b, eu).unwrap().unwrap();
            b.face_mut(face).unwrap().surface = None;
        }
        let (edges, vertices) = (b.edge_list().len(), b.vertex_list().len());

        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        let curve_ref =
            |e: EdgeId, _type_code: i64| crate::topology::loopuse::notify_ref(EntityRef::Edge(e));
        let out =
            make_vertex_split_edge(&mut k, &mut b, edge, parameter, &mut env, &curve_ref).unwrap();

        assert!(out.split);
        let [first, second] = out.edges.unwrap();
        let new_edge = if first == edge { second } else { first };
        assert_ne!(new_edge, edge);
        assert_eq!(b.edge_list().len(), edges + 1);
        assert_eq!(b.vertex_list().len(), vertices + 1);
        assert!(b.edge_list().contains(&new_edge));
        assert!(b.vertex_list().contains(&out.vertex.unwrap()));
        let new_uses = b.edge(new_edge).unwrap().edgeuses.clone();
        assert_eq!(new_uses.len(), uses.len());
        for &eu in uses.iter().chain(&new_uses) {
            assert!(eu1::uv_trim_curve(&b, eu).unwrap().0.is_none(), "{eu:?}");
        }
        for &eu in &new_uses {
            assert_eq!(b.edgeuse(eu).unwrap().edge, Some(new_edge));
        }
    }

    mod notifications {
        use super::*;
        use crate::geom::attribute::{ids, Attribute, AttributeStore, Behavior, ObjectKey};
        use crate::geom::context::{Context, MarkLock, ALL_MARKS};
        use crate::geom::object::ObjectRef;
        use crate::topology::edge::notification_test_support as callbacks;
        use crate::topology::topology::Topology;
        use std::collections::BTreeMap;

        fn split_key(entity: EntityRef) -> ObjectRef {
            let (base, index, type_code) = match entity {
                EntityRef::Edge(id) => (100, id.index(), edge::TYPE),
                EntityRef::Vertex(id) => (200, id.index(), vertex::TYPE),
                EntityRef::Edgeuse(id) => (300, id.index(), crate::topology::edgeuse::p1::TYPE),
                EntityRef::Vertexuse(id) => (400, id.index(), vertexuse::TYPE),
                EntityRef::Shell(id) => (
                    500,
                    id.index(),
                    crate::topology::loopuse::notify_ref(entity).type_code,
                ),
                _ => panic!("unexpected split entity"),
            };
            ObjectRef {
                key: ObjectKey(base + u64::from(index)),
                type_code,
            }
        }

        fn split_curve_ref(edge: EdgeId, type_code: i64) -> ObjectRef {
            ObjectRef {
                key: ObjectKey(1000 + u64::from(edge.index())),
                type_code,
            }
        }

        fn split_wire() -> (Brep, EdgeId) {
            let mut b = Brep::new();
            b.set_key(ObjectKey(77));
            b.set_editing_enabled(true);
            let start = b.add_vertex(Point3::ZERO).unwrap();
            let end = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
            let edge = b.add_edge(start, end).unwrap();
            b.edge_mut(edge).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
            b.edge_mut(edge).unwrap().curve = Some(Curve::from(
                crate::curve::line::Line::from_points(Point3::ZERO, Point3::new(1.0, 0.0, 0.0), 3),
            ));
            for (vertex, orientation) in [(start, OrientType::Same), (end, OrientType::Opposite)] {
                let vu = b
                    .add_vertexuse_record(Vertexuse {
                        vertex: Some(vertex),
                        ..Vertexuse::default()
                    })
                    .unwrap();
                let eu = b
                    .add_edgeuse_record(crate::topology::Edgeuse {
                        edge: Some(edge),
                        owner: crate::topology::EdgeuseOwner::Shell(None),
                        vertexuse: Some(vu),
                        orientation,
                        ..crate::topology::Edgeuse::default()
                    })
                    .unwrap();
                b.vertexuse_mut(vu).unwrap().owner = VertexuseOwner::Edgeuse(Some(eu));
                b.vertex_mut(vertex).unwrap().vertexuses.push(vu);
                b.edge_mut(edge).unwrap().edgeuses.push(eu);
            }
            (b, edge)
        }

        #[test]
        fn actual_split_issues_copied_curve_identity_and_retains_refusal_prefix() {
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
                let key_of = |entity| crate::topology::brep::p3::topology_ref(serial, entity);
                let interval = b.edge(edge).unwrap().interval;
                let parameter = (interval.min() + interval.max()) * 0.5;
                let primary = edge::primary_edgeuse(&b, edge).unwrap().unwrap();
                let same = b.edgeuse(primary).unwrap().orientation == OrientType::Same;
                let expected_interval = if same {
                    Extent1d::from_min_max(interval.min(), parameter)
                } else {
                    Extent1d::from_min_max(parameter, interval.max())
                };
                let original = b.edge_mut(edge).unwrap().curve.as_mut().unwrap();
                let original_key = k
                    .context
                    .geometry_key(original.notify_identity_slot())
                    .unwrap();
                let original_ref = ObjectRef {
                    key: original_key,
                    type_code: original.type_code(),
                };
                let before = (b.edge_list().len(), b.vertex_list().len());
                let mut records = crate::topology::topology::NotifyRecords::new();
                crate::topology::brep::p3::seed_records(&mut records, &b, &key_of);
                let mut attributes = AttributeStore::default();
                let label = attributes
                    .insert(Attribute::long(ids::USER_1, 73, Behavior::Copy))
                    .unwrap();
                attributes.add_attribute(original_key, label).unwrap();
                let events = callbacks::install(&mut k.context);
                let issued = RefCell::new(Vec::new());
                let issuer = |id: EdgeId, curve: &mut Curve, env: &mut edge::NotifyEnv<'_>| {
                    let before = curve.notify_key();
                    assert!(env.context.as_deref().unwrap().doing_boolean());
                    if refuse_copy && id != edge {
                        assert_eq!(before, None);
                        return Err(SolidError::invalid_input(
                            "test curve issuer",
                            "refused copied curve",
                        ));
                    }
                    let reference = issue_curve_identity(id, curve, env)?;
                    issued.borrow_mut().push((id, before, reference));
                    Ok(reference)
                };
                let result = make_vertex_split_edge_with_kernel_curve_identity(
                    &mut k,
                    &mut b,
                    edge,
                    parameter,
                    &mut edge::NotificationStores {
                        records: &mut records,
                        attributes: &mut attributes,
                        key_of: &key_of,
                    },
                    CurveIdentity::Actual(&issuer),
                );
                assert!(!k.context.doing_boolean());
                callbacks::assert_installed(&k.context, &events);
                assert_eq!(
                    (b.edge_list().len(), b.vertex_list().len()),
                    (before.0 + 1, before.1 + 1)
                );
                assert_eq!(b.edge(edge).unwrap().interval, expected_interval);
                assert_eq!(issued.borrow()[0], (edge, Some(original_key), original_ref));
                let new_edge = *b.edge_list().last().unwrap();
                let events = events.lock().unwrap();
                if refuse_copy {
                    assert!(result.is_err());
                    assert_eq!(issued.borrow().len(), 1);
                    assert!(b.edge(new_edge).unwrap().curve.is_none());
                    assert!(events
                        .iter()
                        .any(|event| event.operation == NotifyOperation::PreEdit));
                    assert!(!events
                        .iter()
                        .any(|event| event.operation == NotifyOperation::Split));
                } else {
                    let output = result.unwrap();
                    assert!(output.split);
                    assert_eq!(issued.borrow().len(), 2);
                    let (id, before, new_ref) = issued.borrow()[1];
                    assert_eq!((id, before), (new_edge, None));
                    assert_ne!(new_ref.key, original_key);
                    assert_ne!(new_ref.key, key_of(EntityRef::Edge(new_edge)).key);
                    let installed = b.edge(new_edge).unwrap().curve.as_ref().unwrap();
                    assert_eq!(installed.notify_key(), Some(new_ref.key));
                    assert_eq!(installed.owner(), Some(key_of(EntityRef::Edge(new_edge))));
                    let copied = attributes.find_attribute(new_ref.key, ids::USER_1).unwrap();
                    assert_ne!(copied, label);
                    assert_eq!(attributes.get(copied).unwrap().long_value(), Some(73));
                    let split: Vec<_> = events
                        .iter()
                        .filter(|event| event.operation == NotifyOperation::Split)
                        .collect();
                    assert_eq!(split.len(), 2);
                    assert_eq!((split[0].callback, split[1].callback), ("user", "system"));
                    for event in split {
                        assert_eq!(event.caller, original_ref);
                        assert_eq!(
                            event.data,
                            [
                                Some(original_ref),
                                Some(new_ref),
                                Some(key_of(EntityRef::Edge(edge)))
                            ]
                        );
                    }
                }
                assert_eq!(
                    b.edge(edge).unwrap().curve.as_ref().unwrap().notify_key(),
                    Some(original_key)
                );
            }
        }

        #[test]
        fn split_uses_real_stores_callbacks_and_restores_each_context_on_success() {
            #[derive(Clone, Copy)]
            enum Binding {
                Kernel,
                External(bool),
                Null,
            }

            for previous in [false, true] {
                for binding in [
                    Binding::Kernel,
                    Binding::External(false),
                    Binding::External(true),
                    Binding::Null,
                ] {
                    let mut k = Kernel::default();
                    k.context.set_doing_boolean(previous);
                    let kernel_events = callbacks::install(&mut k.context);
                    let mut external = Context::default();
                    let external_events = callbacks::install(&mut external);
                    if let Binding::External(previous) = binding {
                        external.set_doing_boolean(previous);
                    }
                    let mut outer =
                        MarkLock::new(core::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
                    let mark = outer.mark_type();
                    let mark_value = k.context.current_mark(mark);
                    let (mut b, edge) = split_wire();
                    let edge_ref = split_key(EntityRef::Edge(edge));
                    let curve_type = b.edge(edge).unwrap().curve.as_ref().unwrap().type_code();
                    let original_curve = split_curve_ref(edge, curve_type);
                    let mut record = Topology::default();
                    record.set_user_index1(912);
                    record.mark(Some(&k.context), mark);
                    let mut records = crate::topology::topology::NotifyRecords::from(
                        BTreeMap::from([(edge_ref.key, record)]),
                    );
                    for (id, _) in b.vertices().iter() {
                        records.insert(split_key(EntityRef::Vertex(id)).key, Topology::default());
                    }
                    for (id, _) in b.edgeuses().iter() {
                        records.insert(split_key(EntityRef::Edgeuse(id)).key, Topology::default());
                    }
                    for (id, _) in b.vertexuses().iter() {
                        records
                            .insert(split_key(EntityRef::Vertexuse(id)).key, Topology::default());
                    }
                    let mut attributes = AttributeStore::default();
                    let label = attributes
                        .insert(Attribute::long(ids::USER_1, 73, Behavior::Copy))
                        .unwrap();
                    attributes.add_attribute(original_curve.key, label).unwrap();
                    let tessellating = attributes
                        .insert(Attribute::new(ids::TESSELLATING, Behavior::Reference))
                        .unwrap();
                    attributes.add_attribute(b.key(), tessellating).unwrap();
                    let result = match binding {
                        Binding::Kernel => make_vertex_split_edge_with_kernel_context(
                            &mut k,
                            &mut b,
                            edge,
                            0.5,
                            &mut edge::NotificationStores {
                                records: &mut records,
                                attributes: &mut attributes,
                                key_of: &split_key,
                            },
                            &split_curve_ref,
                        ),
                        Binding::External(_) | Binding::Null => make_vertex_split_edge(
                            &mut k,
                            &mut b,
                            edge,
                            0.5,
                            &mut edge::NotifyEnv {
                                records: &mut records,
                                attributes: &mut attributes,
                                context: if matches!(binding, Binding::External(_)) {
                                    Some(&mut external)
                                } else {
                                    None
                                },
                                key_of: &split_key,
                            },
                            &split_curve_ref,
                        ),
                    };
                    let output = result.unwrap();
                    assert!(output.split);
                    assert_eq!(output.edges, Some([edge, EdgeId::from_index(1)]));
                    assert_eq!(output.vertex, Some(VertexId::from_index(2)));
                    assert_eq!(
                        b.vertex(VertexId::from_index(2)).unwrap().point,
                        Point3::new(0.5, 0.0, 0.0)
                    );
                    assert_eq!((b.edge_list().len(), b.vertex_list().len()), (2, 3));
                    assert_eq!(k.context.doing_boolean(), previous);
                    assert!(k.context.is_mark_locked(mark));
                    assert_eq!(k.context.current_mark(mark), mark_value);
                    assert!(records
                        .get(&edge_ref.key)
                        .unwrap()
                        .is_marked(&k.context, mark));
                    assert_eq!(records.get(&edge_ref.key).unwrap().user_index1(), 912);
                    assert_eq!(
                        records
                            .get(&split_key(EntityRef::Edge(EdgeId::from_index(1))).key)
                            .unwrap()
                            .user_index1(),
                        912
                    );
                    if let Binding::External(previous) = binding {
                        assert_eq!(external.doing_boolean(), previous);
                    }
                    callbacks::assert_installed(&k.context, &kernel_events);
                    callbacks::assert_installed(&external, &external_events);
                    let new_edge = EdgeId::from_index(1);
                    let new_curve = split_curve_ref(new_edge, curve_type);
                    assert_eq!(
                        b.edge(new_edge).unwrap().curve.as_ref().unwrap().owner(),
                        Some(split_key(EntityRef::Edge(new_edge)))
                    );
                    let copied_label = attributes
                        .find_attribute(new_curve.key, ids::USER_1)
                        .unwrap();
                    assert_ne!(copied_label, label);
                    assert_eq!(attributes.get(copied_label).unwrap().long_value(), Some(73));
                    assert_eq!(
                        attributes.find_attribute(original_curve.key, ids::USER_1),
                        Some(label)
                    );
                    assert_eq!(
                        attributes.find_attribute(b.key(), ids::TESSELLATING),
                        Some(tessellating)
                    );
                    let kernel_log = kernel_events.lock().unwrap();
                    let external_log = external_events.lock().unwrap();
                    let events = match binding {
                        Binding::Kernel => {
                            assert!(external_log.is_empty());
                            &*kernel_log
                        }
                        Binding::External(_) => {
                            assert!(kernel_log.is_empty());
                            &*external_log
                        }
                        Binding::Null => {
                            assert!(kernel_log.is_empty());
                            assert!(external_log.is_empty());
                            outer
                                .release(core::slice::from_mut(&mut k.context))
                                .unwrap();
                            continue;
                        }
                    };
                    let expected = [
                        (NotifyOperation::PreEdit, edge_ref),
                        (
                            NotifyOperation::ChangeGeometry,
                            split_key(EntityRef::Edge(new_edge)),
                        ),
                        (NotifyOperation::ChangeOwner, new_curve),
                        (NotifyOperation::Split, original_curve),
                        (
                            NotifyOperation::ChangeGeometry,
                            split_key(EntityRef::Vertex(VertexId::from_index(2))),
                        ),
                        (NotifyOperation::AddToBrep, brep_ref(&b)),
                        (NotifyOperation::SplitInBrep, brep_ref(&b)),
                    ];
                    assert_eq!(events.len(), expected.len() * 2);
                    for (pair, (operation, caller)) in events.chunks_exact(2).zip(expected) {
                        assert_eq!((pair[0].callback, pair[1].callback), ("user", "system"));
                        for event in pair {
                            assert_eq!((event.operation, event.caller), (operation, caller));
                            assert_eq!(event.data, pair[0].data);
                        }
                    }
                    assert_eq!(events[0].data, [Some(edge_ref), Some(brep_ref(&b)), None]);
                    assert_eq!(
                        events[6].data,
                        [Some(original_curve), Some(new_curve), Some(edge_ref)]
                    );
                    assert_eq!(
                        events[10].data,
                        [
                            Some(split_key(EntityRef::Vertex(VertexId::from_index(2)))),
                            Some(brep_ref(&b)),
                            None
                        ]
                    );
                    assert_eq!(
                        events[12].data,
                        [
                            Some(edge_ref),
                            Some(edge_ref),
                            Some(split_key(EntityRef::Edge(new_edge)))
                        ]
                    );
                    outer
                        .release(core::slice::from_mut(&mut k.context))
                        .unwrap();
                }
            }
        }

        #[test]
        fn kernel_shell_vertex_registers_real_topology_and_notifies_in_order() {
            let mut k = Kernel::default();
            let events = callbacks::install(&mut k.context);
            let mut b = Brep::new();
            let region = b
                .add_region_record(crate::topology::Region::default())
                .unwrap();
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let result = make_shell_vertex_with_kernel_context(
                &mut k,
                &mut b,
                Some(region),
                Point3::ZERO,
                &mut edge::NotificationStores {
                    records: &mut records,
                    attributes: &mut attributes,
                    key_of: &split_key,
                },
            );
            let (shell, vertex) = result.unwrap();
            assert_eq!(b.vertices().len(), 1);
            assert_eq!(b.shells().len(), 1);
            assert_eq!(b.vertexuses().len(), 1);
            assert_eq!(b.region(region).unwrap().shells, vec![shell]);
            assert_eq!(b.shell(shell).unwrap().region, Some(region));
            assert_eq!(b.vertex(vertex).unwrap().point, Point3::ZERO);
            assert_eq!(b.vertex(vertex).unwrap().tolerance, b.tolerance());
            let vu = b.vertex(vertex).unwrap().vertexuses[0];
            assert_eq!(records.len(), 3);
            for entity in [
                EntityRef::Shell(shell),
                EntityRef::Vertex(vertex),
                EntityRef::Vertexuse(vu),
            ] {
                assert!(records.contains_key(&split_key(entity).key));
            }
            callbacks::assert_installed(&k.context, &events);
            let events = events.lock().unwrap();
            let vertex_ref = split_key(EntityRef::Vertex(vertex));
            let shell_ref = split_key(EntityRef::Shell(shell));
            let expected = [
                (
                    NotifyOperation::ChangeGeometry,
                    split_key(EntityRef::Vertexuse(vu)),
                ),
                (NotifyOperation::ChangeGeometry, vertex_ref),
                (NotifyOperation::AddToBrep, brep_ref(&b)),
                (NotifyOperation::AddToBrep, brep_ref(&b)),
            ];
            assert_eq!(events.len(), expected.len() * 2, "{events:?}");
            for (pair, (operation, caller)) in events.chunks_exact(2).zip(expected) {
                assert_eq!((pair[0].callback, pair[1].callback), ("user", "system"));
                for event in pair {
                    assert_eq!((event.operation, event.caller), (operation, caller));
                    assert_eq!(event.data, pair[0].data);
                }
            }
            assert_eq!(events[0].data, [None; 3]);
            assert_eq!(events[2].data, [None; 3]);
            assert_eq!(events[4].data, [Some(vertex_ref), Some(brep_ref(&b)), None]);
            assert_eq!(events[6].data, [Some(shell_ref), Some(brep_ref(&b)), None]);
        }

        #[test]
        fn kernel_split_refusals_restore_state_without_notifying() {
            for previous in [false, true] {
                let mut k = Kernel::default();
                k.context.set_doing_boolean(previous);
                let events = callbacks::install(&mut k.context);
                let (mut b, edge) = split_wire();
                let mut records =
                    crate::topology::topology::NotifyRecords::from(BTreeMap::from([(
                        split_key(EntityRef::Edge(edge)).key,
                        Topology::default(),
                    )]));
                let mut attributes = AttributeStore::default();
                let mut stores = edge::NotificationStores {
                    records: &mut records,
                    attributes: &mut attributes,
                    key_of: &split_key,
                };
                for parameter in [0.0, 1.0, -1.0, 2.0, f64::MAX] {
                    let output = make_vertex_split_edge_with_kernel_context(
                        &mut k,
                        &mut b,
                        edge,
                        parameter,
                        &mut stores,
                        &|_, _| panic!("refusal must precede curve identity lookup"),
                    )
                    .unwrap();
                    assert!(!output.split);
                    assert_eq!(k.context.doing_boolean(), previous);
                }
                b.set_editing_enabled(false);
                let output = make_vertex_split_edge_with_kernel_context(
                    &mut k,
                    &mut b,
                    EdgeId::from_index(999),
                    0.5,
                    &mut stores,
                    &split_curve_ref,
                )
                .unwrap();
                assert!(!output.split);
                assert_eq!(k.context.doing_boolean(), previous);
                assert!(events.lock().unwrap().is_empty());
                callbacks::assert_installed(&k.context, &events);
                assert_eq!((b.edge_list().len(), b.vertex_list().len()), (1, 2));
            }
        }
    }

    #[test]
    fn ray_errors_without_an_upstream_status_propagate() {
        assert!(ray_success(&Ok(())).unwrap());
        assert!(!ray_success(&Err(SolidError::sm_err(OP))).unwrap());
        assert!(!ray_success(&Err(SolidError::invalid_input(OP, "native"))).unwrap());
        let internal = [
            SolidError::Unported {
                upstream: "SmShell::RayFire",
                unit: "topology.shell",
            },
            SolidError::NotFound {
                operation: OP,
                entity: EntityRef::Edge(EdgeId::from_index(7)),
            },
            SolidError::PreparationRequired { operation: OP },
            SolidError::port_invariant("topology::brep_cache", "edge owner is not in source B-rep"),
            // A port invariant from any operation, not only the B-rep cache's own
            // identity errors (these used to pass for a missed ray).
            SolidError::port_invariant("topology::shell", "faceuse without face"),
            SolidError::port_invariant("query::brep", "solver owner is not a cache owner"),
        ];
        for e in internal {
            assert_eq!(ray_success(&Err(e.clone())), Err(e));
        }
    }

    #[test]
    fn zero_ray_direction_retains_the_defined_native_status() {
        let e = ray_direction(Vec3::ZERO).unwrap_err();
        assert_eq!(e.upstream_status(), Some(1007));
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::ZeroLengthVector)
        );
        assert_eq!(ray_direction(Vec3::Z).unwrap(), Vec3::Z);
    }

    /// WR-469: a box face's diagonal, given with its UV trim, overshooting its far corner
    /// by 0.7 of that corner's tolerance along the face. Returns the far corner's
    /// tolerance before and after and the end gap, or `None` when a dependency the
    /// success path needs is still unported.
    fn diagonal_overshooting_its_corner() -> Option<(f64, f64, f64)> {
        use crate::topology::edgeuse::p1 as eu1;
        let k = &mut Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 10.0, 10.0)
            .unwrap();
        b.set_editing_enabled(true);
        let eu = b
            .edgeuses()
            .ids()
            .find(|&e| eu1::face(&b, e).is_ok_and(|f| f.is_some()))
            .unwrap();
        let face = eu1::face(&b, eu).unwrap().unwrap();
        let opposite = eu1::cw_edgeuse(&b, eu1::cw_edgeuse(&b, eu).unwrap().unwrap())
            .unwrap()
            .unwrap();
        let (near, far) = (
            eu1::vertexuse(&b, eu).unwrap().unwrap(),
            eu1::vertexuse(&b, opposite).unwrap().unwrap(),
        );
        let vertex_of = |b: &Brep, vu: VertexuseId| b.vertexuse(vu).unwrap().vertex.unwrap();
        let (p, q) = (
            vertex::point(&b, vertex_of(&b, near)).unwrap(),
            vertex::point(&b, vertex_of(&b, far)).unwrap(),
        );
        let tolerance = vertex::tolerance(&b, vertex_of(&b, far)).unwrap();
        let gap = 0.7 * tolerance;
        let end = q + (q - p) * (gap / q.distance(p));
        // The UV trim given, as an intersection gives it: no curve drop, whose edge
        // tolerance would cover the gap.
        let crate::surface::surface::SurfaceKind::Plane(plane) =
            b.face(face).unwrap().surface.as_ref().unwrap().kind()
        else {
            panic!("box face is not a plane");
        };
        let (uv_p, uv_end) = (
            plane.project_point_to_uv_domain(p),
            plane.project_point_to_uv_domain(end),
        );
        let uv_trim = Curve::from(crate::curve::line::Line::from_points(
            Point3::new(uv_p.x, uv_p.y, 0.0),
            Point3::new(uv_end.x, uv_end.y, 0.0),
            3,
        ));
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let key_of = |e: EntityRef| crate::topology::loopuse::notify_ref(e);
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        let curve_ref = |e: EdgeId, type_code: i64| crate::geom::object::ObjectRef {
            key: crate::geom::attribute::ObjectKey(1000 + u64::from(e.index())),
            type_code,
        };
        let made = make_edge_in_face_with_vu(
            k,
            &mut b,
            EdgeInFaceInput {
                face: Some(face),
                vertices: [Some(near), Some(far)],
                curve: Some(Curve::from(crate::curve::line::Line::from_points(
                    p, end, 3,
                ))),
                uv_trim: Some(uv_trim),
                drop_fail: None,
                interval: Extent1d::from_min_max(0.0, 1.0),
                orientation: OrientType::Same,
                curve_zone_tol_3d: crate::geom::tol::zone_tol3d(k, 1e-7),
            },
            &mut env,
            &curve_ref,
        );
        if let Err(e) = made {
            // A dependency the success path needs may still be unported.
            assert!(matches!(e, SolidError::Unported { .. }), "{e:?}");
            return None;
        }
        Some((
            tolerance,
            vertex::tolerance(&b, vertex_of(&b, far)).unwrap(),
            gap,
        ))
    }

    /// WR-469: a new edge that ends `gap` from its vertex, above half the vertex's
    /// tolerance (steel-026: 5.44e-6 against 5.42e-6), leaves the vertex a tolerance of
    /// at least twice the gap. The tolerance it had (which `RefreshTolerance(FALSE)` keeps,
    /// as the pinned C++ leaves it) is under twice the gap: 0.7 of it doubled is 1.4 of it.
    #[test]
    fn new_edge_grows_its_vertices_tolerance_to_twice_the_end_gap() {
        let Some((before, grown, gap)) = diagonal_overshooting_its_corner() else {
            return;
        };
        assert!(
            before < 2.0 * gap,
            "tolerance {before} before, end gap {gap}"
        );
        assert!(
            grown >= 2.0 * gap * (1.0 - 1e-12),
            "tolerance {grown} for an end gap {gap}"
        );
    }

    #[test]
    fn extreme_parameters_do_not_panic_and_editing_refusal_clears_outputs() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let v0 = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let e = b.add_edge(v0, v1).unwrap();
        b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        // Endpoint outputs walk the primary/mate edge uses, as native does.
        for (vertex, orientation) in [(v0, OrientType::Same), (v1, OrientType::Opposite)] {
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(vertex),
                    ..Vertexuse::default()
                })
                .unwrap();
            let eu = b
                .add_edgeuse_record(crate::topology::Edgeuse {
                    edge: Some(e),
                    owner: crate::topology::EdgeuseOwner::Shell(None),
                    vertexuse: Some(vu),
                    orientation,
                    ..crate::topology::Edgeuse::default()
                })
                .unwrap();
            b.vertexuse_mut(vu).unwrap().owner = VertexuseOwner::Edgeuse(Some(eu));
            b.vertex_mut(vertex).unwrap().vertexuses.push(vu);
            b.edge_mut(e).unwrap().edgeuses.push(eu);
        }
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &|_| crate::geom::object::ObjectRef {
                key: crate::geom::attribute::ObjectKey(1),
                type_code: 16016,
            },
        };
        for (p, vertex) in [
            (f64::NAN, None),
            (f64::INFINITY, Some(v1)),
            (f64::NEG_INFINITY, Some(v0)),
        ] {
            b.set_editing_enabled(true);
            let result = make_vertex_split_edge(&mut k, &mut b, e, p, &mut env, &|_, kind| {
                crate::geom::object::ObjectRef {
                    key: crate::geom::attribute::ObjectKey(999),
                    type_code: kind,
                }
            })
            .unwrap();
            assert_eq!(
                (result.split, result.edges, result.vertex),
                (false, None, vertex)
            );
            b.set_editing_enabled(false);
            let disabled = make_vertex_split_edge(&mut k, &mut b, e, p, &mut env, &|_, kind| {
                crate::geom::object::ObjectRef {
                    key: crate::geom::attribute::ObjectKey(999),
                    type_code: kind,
                }
            })
            .unwrap();
            assert!(!disabled.split);
            assert_eq!((disabled.edges, disabled.vertex), (None, None));
        }
        assert!(!k.context.doing_boolean());
        k.context.set_doing_boolean(true);
        for p in [f64::MAX, -f64::MAX] {
            b.set_editing_enabled(true);
            let outside = make_vertex_split_edge(&mut k, &mut b, e, p, &mut env, &|_, kind| {
                crate::geom::object::ObjectRef {
                    key: crate::geom::attribute::ObjectKey(999),
                    type_code: kind,
                }
            })
            .unwrap();
            assert_eq!(
                (outside.split, outside.edges, outside.vertex),
                (false, None, None)
            );
            assert!(k.context.doing_boolean());
        }
        k.context.set_doing_boolean(false);
        b.edge_mut(e).unwrap().curve = Some(Curve::from(crate::curve::line::Line::from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            3,
        )));
        b.set_editing_enabled(true);
        let result = make_vertex_split_edge(&mut k, &mut b, e, 0.5, &mut env, &|edge, kind| {
            crate::geom::object::ObjectRef {
                key: crate::geom::attribute::ObjectKey(999 + u64::from(edge.index())),
                type_code: kind,
            }
        });
        // With parts 1 and 2 wired, a wire split completes, its final B-rep ADD
        // notification included.
        let out = result.unwrap();
        assert!(out.split);
        let edges = out.edges.unwrap();
        assert!(edges.contains(&e));
        assert!(out.vertex.is_some());
        assert_eq!(b.edge_list().len(), 2);
        assert_eq!(b.vertex_list().len(), 3);
        assert!(!k.context.doing_boolean());
    }

    /// A UV line trim from `a` to `b`, taken forwards, with its ends along u.
    fn line_trim(a: (f64, f64), b: (f64, f64)) -> LoopTrim {
        LoopTrim {
            curve: crate::blend::fillet_section::certificate::NurbsCurve {
                p: 1,
                n: 2,
                u: vec![0.0, 0.0, 1.0, 1.0],
                pw: vec![a.0, a.1, 0.0, 1.0, b.0, b.1, 0.0, 1.0],
            },
            forwards: true,
            start: a.0,
            end: b.0,
        }
    }

    /// The outer loop of a one-turn helical strip on a cylinder of u period 1 (#14453):
    /// helix `(0, 0)` to `(1, 1)`, the generator up at the seam, written at its other copy
    /// `u = 0`, helix back to `(0, 0.2)` and down. Its u span is the whole turn, but lifted
    /// (the generator shifted by one period) it closes with winding 0 round the
    /// parallelogram `(0,0), (1,1), (1,1.2), (0,0.2)`, of area +0.2: the face on its left.
    fn helical_strip() -> Vec<LoopTrim> {
        vec![
            line_trim((0.0, 0.0), (1.0, 1.0)),
            line_trim((0.0, 1.0), (0.0, 1.2)),
            line_trim((1.0, 1.2), (0.0, 0.2)),
            line_trim((0.0, 0.2), (0.0, 0.0)),
        ]
    }

    #[test]
    fn a_helical_strip_lifts_to_a_disk() {
        let k = Kernel::default();
        assert!(
            lifted_loop_bounds_disk_on_left(&k, &helical_strip(), 0, (0.0, 1.0), true).unwrap()
        );
    }

    #[test]
    fn a_strip_run_clockwise_bounds_its_complement_and_gets_no_box() {
        // the same loop the other way round: area -0.2, the face is the rest of the
        // cylinder, which the loop's box does not hold
        let k = Kernel::default();
        let mut trims = helical_strip();
        trims.reverse();
        for t in &mut trims {
            t.forwards = false;
            core::mem::swap(&mut t.start, &mut t.end);
        }
        assert!(!lifted_loop_bounds_disk_on_left(&k, &trims, 0, (0.0, 1.0), true).unwrap());
    }

    #[test]
    fn a_band_winding_once_gets_no_box() {
        // a seamless band's circle, u 0 to 1 back to its start: winding 1
        let k = Kernel::default();
        let band = [line_trim((0.0, 0.0), (1.0, 0.0))];
        assert!(!lifted_loop_bounds_disk_on_left(&k, &band, 0, (0.0, 1.0), true).unwrap());
        // on a surface not closed in u its unshifted closing joint is a whole period
        let band = [line_trim((0.0, 0.0), (1.0, 0.0))];
        assert!(!lifted_loop_bounds_disk_on_left(&k, &band, 0, (0.0, 1.0), false).unwrap());
    }

    #[test]
    fn gaps_of_half_a_period_get_no_box() {
        // a counter-clockwise loop whose two joints leave 0.3 each in u: 0.6 of the
        // period, past the half where rounding to whole periods is certain
        let k = Kernel::default();
        let gapped = [
            line_trim((0.0, 0.0), (0.2, 0.0)),
            line_trim((0.5, 0.0), (0.5, 1.0)),
            line_trim((0.2, 1.0), (0.0, 1.0)),
            line_trim((0.0, 1.0), (0.0, 0.0)),
        ];
        assert!(!lifted_loop_bounds_disk_on_left(&k, &gapped, 0, (0.0, 1.0), true).unwrap());
        // with one joint of 0.3 (under half) it passes
        let one_gap = [
            line_trim((0.0, 0.0), (0.2, 0.0)),
            line_trim((0.5, 0.0), (0.5, 1.0)),
            line_trim((0.5, 1.0), (0.0, 1.0)),
            line_trim((0.0, 1.0), (0.0, 0.0)),
        ];
        assert!(lifted_loop_bounds_disk_on_left(&k, &one_gap, 0, (0.0, 1.0), true).unwrap());
    }

    #[test]
    fn a_band_with_its_seam_lifts_to_a_rectangle_along_v() {
        // swept along v (axis 1, `swap_uv`): bottom circle v 0 to 1 at u = 0, the seam
        // across, top circle back, the seam's other copy back: winding 0, area +1
        let k = Kernel::default();
        let along_v = |a: (f64, f64), b: (f64, f64)| {
            let mut t = line_trim(a, b);
            t.start = a.1;
            t.end = b.1;
            t
        };
        let band = [
            along_v((1.0, 0.0), (1.0, 1.0)),
            along_v((1.0, 0.0), (0.0, 0.0)),
            along_v((0.0, 1.0), (0.0, 0.0)),
            along_v((0.0, 0.0), (1.0, 0.0)),
        ];
        assert!(lifted_loop_bounds_disk_on_left(&k, &band, 1, (0.0, 1.0), true).unwrap());
    }

    #[test]
    fn a_band_winding_once_with_area_gets_no_box_by_its_winding() {
        // a seamless band's bottom circle in two trims dipping in v, u 0 to 1: winding 1.
        // Closed straight back from (1, 0) to (0, 0) it has area +0.05, so only the
        // winding test refuses it (dropping that test makes this fail: the step's mutation)
        let k = Kernel::default();
        let band = [
            line_trim((0.0, 0.0), (0.5, -0.1)),
            line_trim((0.5, -0.1), (1.0, 0.0)),
        ];
        assert!(!lifted_loop_bounds_disk_on_left(&k, &band, 0, (0.0, 1.0), true).unwrap());
    }

    /// The side face of the primitive `b` on a cone kind (a cone or cylinder), its outer
    /// loop's UV trims made as `ComputeLoopOrientation` makes them, and its box from
    /// [`new_face_outer_box`] (the face standing for both faces of a split).
    fn side_face_box(k: &Kernel, b: &mut Brep) -> crate::geom::extent3d::Extent3d {
        use crate::surface::surface::SurfaceKind;
        let side = b
            .face_list()
            .iter()
            .copied()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        let outer = crate::topology::face::p2::outer_loops(b, side).unwrap();
        assert_eq!(outer.len(), 1);
        let orientation =
            crate::topology::face::p3::compute_loop_orientation(k, b, side, outer[0], None, false)
                .unwrap();
        assert_eq!(orientation, OrientType::Same);
        new_face_outer_box(k, b, side, side, false)
            .unwrap()
            .expect("the side face's outer loop lifts to a disk")
    }

    /// Asserts that `bx` holds the frustum's end circles and its mid-height circle (at 360
    /// points each) and is grown once, not twice: it lies within `[-r_max, r_max]^2 x [0, h]`
    /// grown by twice the largest edge or vertex tolerance `t` of `b`. The box is the union of
    /// the edges' curve boxes and the vertices' points, each grown by its own tolerance (at
    /// most `t`), so it reaches `t` past the frustum plus the curve boxes' rounding, a few
    /// ulps of the coordinates (measured: 1 ulp past 4 on the drum, 3 past 3 on the cone),
    /// which the second `t` (1e-5 here, ~10^10 ulps) holds; a box grown twice reaches `2t`
    /// plus that rounding and fails.
    fn holds_frustum(b: &Brep, bx: &crate::geom::extent3d::Extent3d, rs: (f64, f64), h: f64) {
        let mut slack = 0.0_f64;
        for &e in b.edge_list() {
            slack = slack.max(b.edge(e).unwrap().tolerance);
        }
        for &v in b.vertex_list() {
            slack = slack.max(b.vertex(v).unwrap().tolerance);
        }
        let r_max = rs.0.max(rs.1);
        for i in 0..360 {
            let a = f64::from(i).to_radians();
            for (r, z) in [(rs.0, 0.0), (0.5 * (rs.0 + rs.1), 0.5 * h), (rs.1, h)] {
                let p = Point3::new(r * det::cos(a), r * det::sin(a), z);
                assert!(bx.contains_point(p, 0.0), "{p:?} outside {bx:?}");
            }
        }
        assert!(slack > 0.0, "the primitive's edges carry a tolerance");
        let (lo, hi, g) = (bx.min(), bx.max(), 2.0 * slack);
        assert!(
            lo.x >= -r_max - g && lo.y >= -r_max - g && lo.z >= -g,
            "{bx:?}"
        );
        assert!(
            hi.x <= r_max + g && hi.y <= r_max + g && hi.z <= h + g,
            "{bx:?}"
        );
    }

    #[test]
    fn a_cone_side_face_gets_the_box_of_its_frustum() {
        // radius 2 at z 0 to radius 1 at z 3: the side lies in [-2, 2]^2 x [0, 3], and its
        // circles and mid-height circle (radius 1.5) lie in the box
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cone(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            2.0,
            1.0,
            3.0,
        )
        .unwrap();
        let bx = side_face_box(&k, &mut b);
        holds_frustum(&b, &bx, (2.0, 1.0), 3.0);
    }

    #[test]
    fn a_cylinder_side_face_gets_the_box_of_its_drum() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            4.0,
            7.5,
        )
        .unwrap();
        let bx = side_face_box(&k, &mut b);
        holds_frustum(&b, &bx, (4.0, 4.0), 7.5);
    }

    #[test]
    fn a_cone_whose_nurb_sweep_is_not_its_turn_gets_no_box() {
        // the cone of the frustum test, its own STEP sweep moved to [90, 450] degrees: still
        // 360 long (a full turn), but its NURB sweep converts to [0, 360], so that interval is
        // not shown to be one period, and the face gets no box (it had one before)
        use crate::surface::surface::SurfaceKind;
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_cone(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            2.0,
            1.0,
            3.0,
        )
        .unwrap();
        let _ = side_face_box(&k, &mut b);
        let side = b
            .face_list()
            .iter()
            .copied()
            .find(|&f| {
                matches!(
                    b.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        let surface = b.face_mut(side).unwrap().surface.as_mut().unwrap();
        let dom = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let SurfaceKind::Cone(cone) = surface.kind_mut() else {
            panic!("the side is a cone");
        };
        assert!(nurb_sweep_is_the_turn(&k, cone, &dom).unwrap());
        let turn = cone.rev.anal_uv_domain.u_interval();
        assert_eq!((turn.min(), turn.max()), (0.0, 360.0));
        let mut moved = cone.rev.anal_uv_domain;
        moved.set_u_min(90.0).unwrap();
        moved.set_u_max(450.0).unwrap();
        cone.rev.anal_uv_domain = moved;
        assert!(!nurb_sweep_is_the_turn(&k, cone, &dom).unwrap());
        assert!(new_face_outer_box(&k, &b, side, side, false)
            .unwrap()
            .is_none());
    }

    /// A face the caller gives without face uses is the caller's input, not a kernel
    /// defect, and is refused before any record is made (review of #21110).
    #[test]
    fn a_vertex_loop_on_a_face_without_face_uses_is_invalid_input() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        b.set_editing_enabled(true);
        let shell = b.shells().ids().next().unwrap();
        let face = b
            .add_face_record(crate::topology::Face::new(shell))
            .unwrap();
        let counts = |b: &Brep| {
            [
                b.loops().len(),
                b.loopuses().len(),
                b.vertices().len(),
                b.vertexuses().len(),
            ]
        };
        let before = counts(&b);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        let e = make_vertex_loop(&mut b, face, Point3::ZERO, OrientType::Opposite, &mut env)
            .unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::FaceWithoutUses)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.operation(), OP);
        assert_eq!(counts(&b), before);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
