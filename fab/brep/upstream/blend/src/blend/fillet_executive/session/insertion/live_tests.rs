
    use super::*;
    use crate::math::Point3;
    #[test]
    fn filleting_context_restores_boolean_on_component_error() {
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        let result: Result<()> = session.with_filleting_context(&mut k, |session, k| {
            assert!(k.context.doing_boolean());
            assert!(session.executive.intersector.doing_fillets);
            Err(SolidError::sm_err("actual component control"))
        });
        assert!(result.is_err());
        assert!(!k.context.doing_boolean());
        assert!(session.executive.intersector.doing_fillets);
    }
    #[test]
    fn actual_edit_loan_preserves_boolean_metadata_callbacks_and_failure_prefix() {
        use crate::geom::context::{with_mark_lock, MarkType, NotifyCallback, ALL_MARKS};
        use crate::geom::object::NotifyOperation;
        use std::sync::{Arc, Mutex};
        #[derive(Debug)]
        struct Capture(Arc<Mutex<Vec<(NotifyOperation, ObjectRef)>>>);
        impl NotifyCallback for Capture {
            fn execute(
                &mut self,
                op: NotifyOperation,
                caller: ObjectRef,
                _one: Option<ObjectRef>,
                _two: Option<ObjectRef>,
                _three: Option<ObjectRef>,
            ) -> Result<()> {
                self.0.lock().unwrap().push((op, caller));
                Ok(())
            }
        }
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let vertex = target.vertices().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        session.create_fillet_brep(&mut k, None).unwrap();
        k.context.set_this_model_size_estimate(1234.5);
        k.context.set_this_large_small_size_ratio(37.0);
        with_mark_lock(&mut k, ALL_MARKS, |_k, _mark| {}).unwrap();
        let mark = k.context.current_mark(MarkType::Mark);
        let zone = k.context.this_zone_tol_3d();
        let events = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(Capture(events.clone()))));
        let caller = session.target_identity(EntityRef::Vertex(vertex));
        let changed = Point3::new(17.0, 18.0, 19.0);
        let result: Result<()> = session.with_filleting_context(&mut k, |session, k| {
            session.with_insertion_geometry(k, |_k, _ti, geometry| {
                geometry.with_edit(InsertionBody::Target, |body, env| {
                    let context = env.context.as_deref().unwrap();
                    assert!(context.doing_boolean());
                    assert_eq!(context.stored_model_size_estimate(), 1234.5);
                    assert_eq!(context.stored_large_small_size_ratio(), 37.0);
                    assert_eq!(context.this_zone_tol_3d(), zone);
                    assert_eq!(context.current_mark(MarkType::Mark), mark);
                    let key_of = env.key_of;
                    crate::topology::vertex::set_point(
                        body,
                        vertex,
                        changed,
                        env.records,
                        env.attributes,
                        env.context.as_deref_mut(),
                        caller,
                        &|vu| key_of(EntityRef::Vertexuse(vu)),
                    )?;
                    Err(SolidError::sm_err("ordinary failure after actual edit"))
                })
            })
        });
        assert!(result.is_err());
        assert_eq!(session.target().vertex(vertex).unwrap().point, changed);
        assert!(!k.context.doing_boolean());
        assert_eq!(k.context.stored_model_size_estimate(), 1234.5);
        assert_eq!(k.context.stored_large_small_size_ratio(), 37.0);
        assert_eq!(k.context.current_mark(MarkType::Mark), mark);
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|&(op, object)| op == NotifyOperation::ChangeGeometry && object == caller));
        assert!(k.context.user_notify_callback().is_some());
        let mut later = crate::curve::curve::Curve::from(crate::curve::line::Line::from_points(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            3,
        ));
        assert!(k.context.geometry_key(later.notify_identity_slot()).is_ok());
    }

    #[test]
    fn actual_box_insertion_runs_the_shared_geometry_and_corner_stage() {
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        let result = session.with_filleting_context(&mut k, |session, k| {
            session.create_fillet_brep(k, None)?;
            session.shrink_fillet_faces(k)?;
            let editing = session.target().editing_enabled();
            let result = session.insert_fillet_intersection_topology(k);
            assert_eq!(session.target().editing_enabled(), editing);
            result
        });
        assert!(result.is_ok(), "{result:?}");
        assert!(!k.context.doing_boolean());
        assert!(session.executive.intersector.doing_fillets);
        assert_eq!(
            crate::topology::brep::p1::vertices(session.target(), None)
                .unwrap()
                .len(),
            12
        );
        assert_eq!(
            crate::topology::brep::p1::edges(session.target(), None)
                .unwrap()
                .len(),
            20
        );
        assert_eq!(
            crate::topology::brep::p1::faces(session.target(), None)
                .unwrap()
                .len(),
            10
        );
        let owned_edges = crate::topology::brep::p1::edges(session.target(), None).unwrap();
        for edge in owned_edges.iter().skip(18) {
            assert!(
                session
                    .target()
                    .edge(*edge)
                    .unwrap()
                    .edgeuses
                    .iter()
                    .all(|&eu| session
                        .target()
                        .edgeuse(eu)
                        .unwrap()
                        .uv_trim_curve
                        .is_none()),
                "native endrib edge has no owned UV trims: {edge:?}"
            );
        }
    }
    #[test]
    fn geometry_owned_fillet_surface_is_registered_under_its_own_handle() {
        // `GetFilletSurface()` names the geometry's surface whoever owns it; one no
        // face took over is registered with each base face and never matched.
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        let result = session.with_filleting_context(&mut k, |session, k| {
            session.create_fillet_brep(k, None)?;
            session.shrink_fillet_faces(k)?;
            let g = FilletGeomId(0);
            let Some(FilletSurfaceStorage::ManagedFace { face, .. }) =
                session.objects.pseudo.geom(g)?.fillet_surface
            else {
                panic!("the fillet face took over the surface");
            };
            let intermediate = session.objects.intermediate.as_ref().unwrap();
            let copy = intermediate.face(face)?.surface.clone().unwrap();
            session.objects.pseudo.geom_mut(g)?.fillet_surface =
                Some(FilletSurfaceStorage::Owned(Box::new(copy)));
            session.insert_fillet_intersection_topology(k)?;
            Ok(g)
        });
        let g = result.unwrap();
        let owned = FilletObject::SolverError(SolverErrorObject::FilletSurface(g));
        let table = session.executive.intersector.intersection_table().unwrap();
        assert!(table.other_surfaces.contains(&Some(owned)));
    }
    #[test]
    fn shrink_resolves_the_fillet_surface_owner_face_in_the_fillet_brep() {
        use crate::blend::fillet_executive::p3::FaceShrinkAccess;
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        session
            .with_filleting_context(&mut k, |session, k| session.create_fillet_brep(k, None))
            .unwrap();
        let g = FilletGeomId(0);
        let Some(FilletSurfaceStorage::ManagedFace { face, .. }) =
            session.objects.pseudo.geom(g).unwrap().fillet_surface
        else {
            panic!("the fillet face took over the surface");
        };
        let geom = FilletObject::Geometry(g);
        let own = Some(FilletObject::IntermediateTopology(EntityRef::Face(face)));
        assert_eq!(session.objects.shrink_geometry_face(geom).unwrap(), own);
        // A surface the geometry holds whose owner is a fillet B-rep face (not the
        // geometry's managed one) resolves to that face, as `GetFace()` does.
        let intermediate = session.objects.intermediate.as_ref().unwrap();
        let mut copy = intermediate.face(face).unwrap().surface.clone().unwrap();
        let owner = session
            .objects
            .intermediate_identity(EntityRef::Face(face))
            .unwrap();
        copy.set_owner(Some(owner));
        session.objects.pseudo.geom_mut(g).unwrap().fillet_surface =
            Some(FilletSurfaceStorage::Owned(Box::new(copy)));
        assert_eq!(session.objects.shrink_geometry_face(geom).unwrap(), own);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
