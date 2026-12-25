

    use super::*;

    #[test]
    fn cancellation_status_trimmed_curve_handler_preserves_control_errors() {
        let copy = || Curve::from(BSplineCurve::default());
        assert!(trimmed_nurbs_result(Ok(()), copy()).unwrap().is_some());
        assert!(
            trimmed_nurbs_result(Err(SolidError::sm_err("trim")), copy())
                .unwrap()
                .is_none()
        );
        for error in [
            SolidError::cancelled("trim"),
            SolidError::unported("trim", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "trim",
                entity: EntityRef::Face(FaceId::from_index(0)),
            },
        ] {
            assert_eq!(
                trimmed_nurbs_result(Err(error.clone()), copy()).unwrap_err(),
                error
            );
        }
    }

    #[test]
    fn cancellation_status_shell_step_off_handler_preserves_control_errors() {
        assert_eq!(shell_step_off_status(Ok(())), Ok(()));
        assert_eq!(
            shell_step_off_status(Err(SolidError::sm_err("step-off"))),
            Ok(())
        );
        for error in [
            SolidError::cancelled("step-off"),
            SolidError::unported("step-off", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "step-off",
                entity: EntityRef::Face(FaceId::from_index(0)),
            },
            SolidError::invalid_input("step-off", "invalid topology"),
            SolidError::NotFound {
                operation: "step-off",
                entity: EntityRef::Face(FaceId::from_index(0)),
            },
        ] {
            assert_eq!(shell_step_off_status(Err(error.clone())), Err(error));
        }
    }

    #[test]
    fn cancellation_status_failed_preserves_control_errors() {
        for error in [
            SolidError::cancelled("cancelled-callee"),
            SolidError::unported("callee", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "face-classification",
                entity: EntityRef::Face(FaceId::from_index(0)),
            },
        ] {
            assert_eq!(failed(error.clone()), Err(error));
        }
    }

    #[test]
    fn cancellation_status_survives_failed_radial_classification() {
        let cancelled = SolidError::cancelled("radial-sector-classification");
        assert_eq!(failed(cancelled.clone()), Err(cancelled));
        assert_eq!(
            failed(SolidError::sm_err("ordinary-classification-failure")),
            Ok(())
        );
        let unported = SolidError::unported("callee", "unit");
        assert_eq!(failed(unported.clone()), Err(unported));
    }
    use crate::curve::curve::Curve as C;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::topology::{EdgeuseOwner, Region, Shell, Vertex, Vertexuse, VertexuseOwner};

    #[test]
    fn retained_curve_replacement_invalidates_real_uv_and_uses_issued_body() {
        use crate::geom::attribute::{ids, Attribute, Behavior};
        use crate::topology::edge::notification_test_support as callbacks;

        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let legacy_key = b.key();
        let serial = b.notify_serial().unwrap();
        let key_of = |entity| crate::topology::brep::p3::topology_ref(serial, entity);
        let body = key_of(EntityRef::Brep(crate::topology::BrepId::from_index(0)));
        assert_ne!(legacy_key, body.key);
        let id = b.edge_list()[0];
        let uses = edgeuses(&b, id, None, None).unwrap();
        for &eu in &uses {
            eu3::get_or_create_uv_trim_curve(&k, &mut b, eu, false, false, true)
                .unwrap()
                .status
                .unwrap();
        }
        assert!(uses
            .iter()
            .any(|&eu| b.edgeuse(eu).unwrap().uv_trim_curve.is_some()));
        let curve = b.edge_mut(id).unwrap().curve.as_mut().unwrap();
        let old_ref = ObjectRef {
            type_code: curve.type_code(),
            key: k
                .context
                .geometry_key(curve.notify_identity_slot())
                .unwrap(),
        };
        let mut copy = b
            .edge(id)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .copy(&k)
            .unwrap();
        let interval = b.edge(id).unwrap().interval;
        let before = b
            .edge(id)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .evaluate_point(&k, interval.evaluate(0.37))
            .unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        crate::topology::brep::p3::seed_records(&mut records, &b, &key_of);
        let mut attributes = AttributeStore::default();
        let marker = attributes
            .insert(Attribute::long(ids::USER_1, 917, Behavior::Reference))
            .unwrap();
        attributes.add_attribute(body.key, marker).unwrap();
        let events = callbacks::install(&mut k.context);
        k.context.set_doing_boolean(true);
        let new_ref = Context::with_notification_context(&mut k, |_k, context| {
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: Some(context),
                key_of: &key_of,
            };
            assert!(env.context.as_deref().unwrap().doing_boolean());
            let new_ref = crate::topology::brep::p9::issue_curve_identity(id, &mut copy, &mut env)?;
            set_curve_with_body_identity(
                &mut b,
                id,
                Some(copy),
                SetCurveOptions {
                    delete_old_curve: true,
                    ..Default::default()
                },
                &mut env,
                [Some(new_ref), Some(old_ref)],
                body,
            )?;
            Ok::<_, SolidError>(new_ref)
        })
        .unwrap()
        .unwrap();
        assert!(k.context.doing_boolean());
        callbacks::assert_installed(&k.context, &events);
        assert_eq!(b.key(), legacy_key);
        assert_ne!(new_ref.key, old_ref.key);
        let installed = b.edge(id).unwrap().curve.as_ref().unwrap();
        assert_eq!(installed.notify_key(), Some(new_ref.key));
        assert_eq!(
            installed
                .evaluate_point(&k, interval.evaluate(0.37))
                .unwrap(),
            before
        );
        assert!(uses
            .iter()
            .all(|&eu| b.edgeuse(eu).unwrap().uv_trim_curve.is_none()));
        assert_eq!(attributes.users(marker).unwrap(), &[body.key]);
        let events = events.lock().unwrap();
        let body_events: Vec<_> = events
            .iter()
            .filter(|event| event.caller.type_code == BREP_TYPE)
            .collect();
        assert_eq!(body_events.len(), 8);
        for event in body_events {
            assert_eq!(event.caller, body);
            assert_eq!(event.data[1], Some(body));
        }
        assert!(events
            .iter()
            .any(|event| event.caller == key_of(EntityRef::Edge(id))
                && event.operation == NotifyOperation::ChangeGeometry
                && event.data == [Some(new_ref), None, Some(old_ref)]));
        assert!(!events.iter().any(|event| event.caller.key == legacy_key));
    }

    #[test]
    fn kernel_notification_state_rekeys_real_stores_and_restores_scopes() {
        use crate::geom::context::{with_mark_lock, MarkType, ALL_MARKS};
        use crate::topology::edge::notification_test_support as callbacks;

        for previous in [false, true] {
            let mut kernel = Kernel::default();
            kernel.context.set_doing_boolean(previous);
            let context_address = core::ptr::from_ref(&kernel.context);
            let events = callbacks::install(&mut kernel.context);
            let source_key = |entity| match entity {
                EntityRef::Edge(id) => ObjectRef {
                    key: ObjectKey(100 + u64::from(id.index())),
                    type_code: TYPE,
                },
                _ => panic!("unexpected entity"),
            };
            let result_key = |entity| {
                let mut object = source_key(entity);
                object.key.0 += 1000;
                object
            };
            let id = EdgeId::from_index(0);
            let original = source_key(EntityRef::Edge(id));
            let result = result_key(EntityRef::Edge(id));
            let mut source_record = Topology::default();
            source_record.set_user_index1(71);
            let mut records =
                crate::topology::topology::NotifyRecords::from(std::collections::BTreeMap::from([
                    (original.key, source_record),
                    (result.key, Topology::default()),
                ]));
            let mut attributes = AttributeStore::default();
            let mut stores = NotificationStores {
                records: &mut records,
                attributes: &mut attributes,
                key_of: &source_key,
            };
            let mut state = NotifyState::from_kernel_stores(&mut stores);
            let error: Result<()> = with_mark_lock(&mut kernel, ALL_MARKS, |kernel, mark| {
                let mark_value = kernel.context.current_mark(mark);
                state.with_doing_boolean(kernel, |kernel, state| {
                    assert!(kernel.context.doing_boolean());
                    state.with_env(kernel, |env| {
                        let context = env.context.as_deref_mut().unwrap();
                        assert_eq!(core::ptr::from_ref(&*context), context_address);
                        assert!(context.doing_boolean());
                        assert!(context.is_mark_locked(mark));
                        assert_eq!(context.current_mark(mark), mark_value);
                        topo::notify(
                            env.records,
                            env.attributes,
                            Some(context),
                            NotifyOperation::Copy,
                            original,
                            Some(result),
                            None,
                            None,
                        )
                    })?;
                    state.rekey(&result_key).with_env(kernel, |env| {
                        assert_eq!((env.key_of)(EntityRef::Edge(id)), result);
                        crate::geom::object::notify(
                            env.context.as_deref_mut(),
                            NotifyOperation::PreEdit,
                            result,
                            None,
                            None,
                            None,
                        );
                        Err(SolidError::sm_err(OP))
                    })
                })
            })
            .unwrap();
            assert_eq!(error, Err(SolidError::sm_err(OP)));
            assert_eq!(records.get(&original.key).unwrap().user_index1(), 71);
            assert_eq!(records.get(&result.key).unwrap().user_index1(), 71);
            assert_eq!(kernel.context.doing_boolean(), previous);
            assert!(!kernel.context.is_mark_locked(MarkType::Mark));
            callbacks::assert_installed(&kernel.context, &events);
            let events = events.lock().unwrap();
            assert_eq!(events.len(), 4);
            for pair in events.chunks_exact(2) {
                assert_eq!((pair[0].callback, pair[1].callback), ("user", "system"));
                assert_eq!(pair[0].operation, pair[1].operation);
                assert_eq!(pair[0].caller, pair[1].caller);
            }
            assert_eq!(events[0].operation, NotifyOperation::Copy);
            assert_eq!(events[2].caller, result);
        }
    }

    #[test]
    fn external_notification_state_preserves_null_and_distinct_contexts() {
        use crate::topology::edge::notification_test_support as callbacks;

        for previous_kernel in [false, true] {
            for external in [None, Some(false), Some(true)] {
                let mut kernel = Kernel::default();
                kernel.context.set_doing_boolean(previous_kernel);
                let kernel_events = callbacks::install(&mut kernel.context);
                let mut context = Context::default();
                let external_events = callbacks::install(&mut context);
                if let Some(previous) = external {
                    context.set_doing_boolean(previous);
                }
                let mut records = crate::topology::topology::NotifyRecords::new();
                let mut attributes = AttributeStore::default();
                let key = |_| ObjectRef {
                    key: ObjectKey(123),
                    type_code: TYPE,
                };
                let mut env = NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: external.map(|_| &mut context),
                    key_of: &key,
                };
                let mut state = NotifyState::from_env(&mut env);
                let status: Result<()> = state.with_doing_boolean(&mut kernel, |kernel, state| {
                    assert!(kernel.context.doing_boolean());
                    state.rekey(&key).with_env(kernel, |env| {
                        assert_eq!(env.context.is_some(), external.is_some());
                        if let Some(context) = env.context.as_deref() {
                            assert!(context.doing_boolean());
                        }
                        crate::geom::object::notify(
                            env.context.as_deref_mut(),
                            NotifyOperation::PreEdit,
                            key(EntityRef::Edge(EdgeId::from_index(0))),
                            None,
                            None,
                            None,
                        );
                        Err(SolidError::unported("SmBrep::Notify", "topology.brep_p2"))
                    })
                });
                assert!(status.unwrap_err().is_unported());
                assert_eq!(kernel.context.doing_boolean(), previous_kernel);
                assert_eq!(context.doing_boolean(), external.unwrap_or(false));
                assert!(kernel_events.lock().unwrap().is_empty());
                assert_eq!(
                    external_events.lock().unwrap().len(),
                    if external.is_some() { 2 } else { 0 }
                );
                callbacks::assert_installed(&kernel.context, &kernel_events);
                callbacks::assert_installed(&context, &external_events);
            }
        }
    }

    #[test]
    fn insert_manifold_end_appends_the_new_vertexuses_in_native_order() {
        let mut b = Brep::new();
        let v = b.add_vertex(Point3::ZERO).unwrap();
        let target = b
            .add_vertexuse_record(Vertexuse {
                vertex: Some(v),
                owner: VertexuseOwner::Loopuse(None),
                ..Vertexuse::default()
            })
            .unwrap();
        b.vertex_mut(v).unwrap().vertexuses.push(target);
        let edge = b.add_edge(v, v).unwrap();
        let mut uses = Vec::new();
        for _ in 0..4 {
            let vu = b.add_vertexuse_record(Vertexuse::default()).unwrap();
            let eu = b
                .add_edgeuse_record(crate::topology::Edgeuse {
                    edge: Some(edge),
                    vertexuse: Some(vu),
                    ..crate::topology::Edgeuse::default()
                })
                .unwrap();
            b.vertexuse_mut(vu).unwrap().owner = VertexuseOwner::Edgeuse(Some(eu));
            b.edge_mut(edge).unwrap().edgeuses.push(eu);
            uses.push(vu);
        }
        insert_manifold_edge_end(&mut b, edge, Some(target), true).unwrap();
        assert_eq!(
            b.vertex(v).unwrap().vertexuses,
            vec![target, uses[0], uses[2]]
        );
        assert_eq!(b.vertexuse(uses[0]).unwrap().vertex, Some(v));
        assert_eq!(b.vertexuse(uses[2]).unwrap().vertex, Some(v));
        insert_manifold_edge_end(&mut b, edge, Some(target), false).unwrap();
        assert_eq!(
            b.vertex(v).unwrap().vertexuses,
            vec![target, uses[0], uses[2], uses[3], uses[1]]
        );
    }

    /// A wire edge from (0,0,0) to (1,0,0) on a line B-spline: two shell edge uses and
    /// their vertex uses.
    fn wire() -> (Brep, EdgeId, [EdgeuseId; 2], [VertexId; 2]) {
        let mut b = Brep::new();
        let r = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        let s = b
            .add_shell_record(Shell {
                faces: Vec::new(),
                region: Some(r),
                ..Shell::default()
            })
            .unwrap();
        let v: Vec<VertexId> = (0..2)
            .map(|i| {
                b.add_vertex_record(Vertex {
                    point: Vec3::new(f64::from(i), 0.0, 0.0),
                    tolerance: 1e-5,
                    vertexuses: Vec::new(),
                    poly_vertex: None,
                })
                .unwrap()
            })
            .collect();
        let nl = NlCurve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 0.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let mut edge = Edge::new([v[0], v[1]]);
        edge.edgeuses = vec![EdgeuseId::from_index(0), EdgeuseId::from_index(1)];
        edge.interval = Extent1d::from_min_max(0.0, 1.0);
        edge.tolerance = 1e-5;
        edge.curve = Some(C::from(BSplineCurve::from_nurb(nl, 3, false)));
        let e = b.add_edge_record(edge).unwrap();
        let eus: Vec<EdgeuseId> = (0..2u32)
            .map(|i| {
                b.add_edgeuse_record(crate::topology::Edgeuse {
                    edge: Some(e),
                    owner: EdgeuseOwner::Shell(Some(s)),
                    vertexuse: Some(VertexuseId::from_index(i)),
                    orientation: if i == 0 {
                        OrientType::Same
                    } else {
                        OrientType::Opposite
                    },
                    ..crate::topology::Edgeuse::default()
                })
                .unwrap()
            })
            .collect();
        for i in 0..2 {
            b.add_vertexuse_record(Vertexuse {
                vertex: Some(v[i]),
                owner: VertexuseOwner::Edgeuse(Some(eus[i])),
                ..Vertexuse::default()
            })
            .unwrap();
        }
        (b, e, [eus[0], eus[1]], [v[0], v[1]])
    }

    #[test]
    fn a_spline_beside_a_spline_never_covers_under_cover_spline_by_analytic() {
        // [analytic, extendable] of each side: a plane or revolution, a planar B-spline,
        // a curved B-spline
        let analytic_surface = (true, true);
        let planar_spline = (false, true);
        let curved_spline = (false, false);
        let admits =
            |flag: bool, a: (bool, bool), b: (bool, bool)| may_cover(flag, [a.0, b.0], [a.1, b.1]);
        for flag in [false, true] {
            // as upstream: both extendable go on, whatever the flag
            assert!(admits(flag, analytic_surface, analytic_surface));
            assert!(admits(flag, analytic_surface, planar_spline));
            assert!(admits(flag, planar_spline, planar_spline));
            // two curved splines never
            assert!(!admits(flag, curved_spline, curved_spline));
        }
        // the corner pass: an analytic face covers a cove's refitted spline, either order
        assert!(admits(true, analytic_surface, curved_spline));
        assert!(admits(true, curved_spline, analytic_surface));
        assert!(!admits(false, analytic_surface, curved_spline));
        // a planar B-spline beside a curved one is extendable on one side only, but neither
        // is analytic, so neither would be the only covering surface
        assert!(!admits(true, planar_spline, curved_spline));
        assert!(!admits(true, curved_spline, planar_spline));
    }

    #[test]
    fn kind_and_constructor() {
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(owning_topology::TYPE));
        assert!(!is_kind_of(16005));
        let e = Edge::new([VertexId::from_index(0); 2]);
        assert_eq!(e.tolerance, 0.0);
        assert!(e.curve.is_none() && e.edgeuses.is_empty());
    }

    #[test]
    fn wire_queries() {
        let k = &Kernel::default();
        let (b, e, eus, v) = wire();
        assert_eq!(edgeuse_count(&b, e).unwrap(), 2);
        assert!(is_wire(&b, e).unwrap());
        assert!(!is_lamina(&b, e).unwrap());
        assert!(!is_manifold(&b, e).unwrap());
        assert!(!is_closed(&b, e).unwrap());
        assert_eq!(start_vertex(&b, e).unwrap(), Some(v[0]));
        assert_eq!(end_vertex(&b, e).unwrap(), Some(v[1]));
        assert_eq!(other_vertex(&b, e, Some(v[0])).unwrap(), Some(v[1]));
        assert_eq!(other_vertex(&b, e, None).unwrap(), None);
        assert_eq!(vertices(&b, e, None).unwrap(), vec![Some(v[0]), Some(v[1])]);
        assert_eq!(same_oriented_edgeuse(&b, e).unwrap(), Some(eus[0]));
        assert!(faces(&b, e, None).unwrap().is_empty());
        assert_eq!(shells(&b, e, None).unwrap().len(), 1);
        assert!(is_connected_to(&b, e, Some(EntityRef::Vertex(v[1]))).unwrap());
        assert!(is_connected_to(&b, e, None).unwrap());
        let t = end_tangent(k, &b, e, true).unwrap();
        assert_eq!(t, Vec3::new(1.0, 0.0, 0.0));
    }

    #[test]
    fn orientation_and_tolerance() {
        let (mut b, e, eus, vs) = wire();
        set_orientation(&mut b, e, OrientType::Opposite).unwrap();
        assert_eq!(b.edgeuse(eus[0]).unwrap().orientation, OrientType::Opposite);
        assert_eq!(b.edgeuse(eus[1]).unwrap().orientation, OrientType::Same);
        // shrinking is skipped, growing within the vertex tolerance is fine
        set_tolerance(&mut b, e, 1e-6, true, true).unwrap();
        assert_eq!(b.edge(e).unwrap().tolerance, 1e-5);
        set_tolerance(&mut b, e, 1e-6, false, true).unwrap();
        assert_eq!(b.edge(e).unwrap().tolerance, 1e-6);
        // growing past the vertex tolerances grows them too
        set_tolerance(&mut b, e, 1.0, true, true).unwrap();
        assert_eq!(b.edge(e).unwrap().tolerance, 1.0);
        for v in vs {
            assert_eq!(b.vertex(v).unwrap().tolerance, 1.0);
        }
    }

    #[test]
    fn issue_521_failed_reversal_preserves_edge_interval_uses_and_trims() {
        let k = Kernel::default();
        let (mut b, e, eus, _) = wire();
        let hermite = crate::curve::hermite_curve::HermiteCurve::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::X,
            Vec3::Y,
            3,
        );
        let mut curve = C::from(hermite);
        let old_ivl = b.edge(e).unwrap().interval;
        let expected = curve.reverse_parameterization(&k, &old_ivl).unwrap_err();
        b.edge_mut(e).unwrap().curve = Some(curve);
        for eu in eus {
            b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(C::from(BSplineCurve::from_nurb(
                NlCurve::new(
                    vec![
                        CPoint::new(0.0, 0.0, 0.0, NOW),
                        CPoint::new(1.0, 0.0, 0.0, NOW),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap(),
                3,
                false,
            )));
        }
        let before = format!("{b:?}");
        assert_eq!(reverse_orientation(&k, &mut b, e), Err(expected));
        assert_eq!(format!("{b:?}"), before);
    }

    /// WR-260 addendum (fork tangency-labs/smlib 47507b6): reversing an edge without
    /// curve keeps its interval, where upstream installs the default one.
    #[test]
    fn reversing_an_edge_without_curve_keeps_its_interval() {
        let k = Kernel::default();
        let (mut b, e, _, _) = wire();
        b.edge_mut(e).unwrap().curve = None;
        let ivl = b.edge(e).unwrap().interval;
        assert_ne!(ivl, Extent1d::new());
        reverse_orientation(&k, &mut b, e).unwrap();
        assert_eq!(b.edge(e).unwrap().interval, ivl);
    }

    #[test]
    fn reverse_and_reset_primary() {
        let (mut b, e, eus, _) = wire();
        reverse_orientation(&Kernel::default(), &mut b, e).unwrap();
        assert_eq!(b.edgeuse(eus[0]).unwrap().orientation, OrientType::Opposite);
        reset_primary_edgeuse(&mut b, e, Some(eus[1])).unwrap();
        assert_eq!(b.edge(e).unwrap().edgeuses, vec![eus[1], eus[0]]);
        assert!(reset_primary_edgeuse(&mut b, e, None).is_err());
    }

    #[test]
    fn ode_evaluate_needs_room() {
        let k = &Kernel::default();
        let (b, e, _, _) = wire();
        let c = b.edge(e).unwrap().curve.as_ref().unwrap();
        let ode = OdeEdgeLength::new(c, Vec3::new(0.0, 0.0, 0.0), 1.0);
        let mut short = vec![0.0; 10];
        assert!(ode.evaluate(k, 0.5, &mut short).is_err());
        let mut dydx = vec![1.0; 28];
        ode.evaluate(k, 0.5, &mut dydx).unwrap();
        assert_eq!(dydx[1], 1.0);
        assert_eq!(dydx[0], 0.0);
        assert!((dydx[2] - 2.0 * PI).abs() < 1e-15);
    }

    /// #30902: `create_trimmed_nurbs_curve` must build the lazy NURB of a `Line::from_points`
    /// edge instead of cloning an empty B-spline base and returning `None`.
    #[test]
    fn create_trimmed_nurbs_curve_materialises_lazy_line_nurb() {
        use crate::curve::line::Line;

        let k = Kernel::default();
        let p0 = Point3::new(1.0, 2.0, 3.0);
        let p1 = Point3::new(11.0, 2.0, 3.0);
        let line = Line::from_points(p0, p1, 3);
        assert!(line.base().gw_nurb().is_none());

        let (mut b, e, _, _) = wire();
        b.edge_mut(e).unwrap().curve = Some(C::from(line));
        b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);

        let full = create_trimmed_nurbs_curve(&k, &b, e)
            .unwrap()
            .expect("full trimmed NURBS curve for Line::from_points");
        let ivl = full.natural_interval();
        assert!(full.evaluate_point(&k, ivl.min()).unwrap().distance(p0) < 1e-12);
        assert!(full.evaluate_point(&k, ivl.max()).unwrap().distance(p1) < 1e-12);

        b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.25, 0.75);
        let sub = create_trimmed_nurbs_curve(&k, &b, e)
            .unwrap()
            .expect("sub-interval trimmed NURBS curve for Line::from_points");
        let sub_ivl = sub.natural_interval();
        let q0 = Point3::new(3.5, 2.0, 3.0);
        let q1 = Point3::new(8.5, 2.0, 3.0);
        assert!(sub.evaluate_point(&k, sub_ivl.min()).unwrap().distance(q0) < 1e-12);
        assert!(sub.evaluate_point(&k, sub_ivl.max()).unwrap().distance(q1) < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
