
    use super::*;
    use crate::blend::fillet_geom::p1::FilletGeomId;
    use crate::primitive::api_primitives::create_box;
    use crate::Kernel;

    fn box_at(k: &mut Kernel, x: f64) -> Brep {
        let mut b = create_box(k, Point3::new(x, 0.0, 0.0), 10.0, 20.0, 30.0).unwrap();
        crate::topology::brep::p3::notify_serial(&mut k.context, &mut b).unwrap();
        b
    }

    #[test]
    fn actual_equal_local_ids_keep_body_and_geometry_identity() {
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        let face = FaceId::from_index(0);
        let a = view
            .capture_surface(&mut k.context, InsertionBody::Target, face)
            .unwrap();
        let b = view
            .capture_surface(&mut k.context, InsertionBody::Intermediate, face)
            .unwrap();
        assert_ne!(a, b);
        assert_ne!(a.identity(), b.identity());
        assert!(std::ptr::eq(
            view.bound_surface(a).unwrap(),
            view.target.face(face).unwrap().surface.as_ref().unwrap()
        ));
        let edge = view
            .target
            .edges()
            .ids()
            .find(|&id| view.target.edge(id).unwrap().curve.is_some())
            .unwrap();
        assert!(!std::ptr::eq(
            view.curve(FilletObject::Curve(FilletBody::Target, edge))
                .unwrap(),
            view.curve(FilletObject::IntermediateCurve(edge)).unwrap()
        ));
        let vertex = view.target.vertices().ids().next().unwrap();
        let target_edge = FilletObject::Topology(FilletBody::Target, EntityRef::Edge(edge));
        let start = view.edge_start_vertex(target_edge).unwrap().unwrap();
        assert!(matches!(
            start,
            FilletObject::Topology(FilletBody::Target, EntityRef::Vertex(_))
        ));
        assert!(view
            .edge_faces(target_edge)
            .unwrap()
            .iter()
            .all(|face| matches!(
                face,
                FilletObject::Topology(FilletBody::Target, EntityRef::Face(_))
            )));
        let faces = view.edge_faces(target_edge).unwrap();
        let actual_face = faces.first().copied().unwrap();
        assert!(view
            .edge_is_connected_to_face(target_edge, actual_face)
            .unwrap());
        assert!(view
            .edge_edgeuse_of_face(target_edge, actual_face)
            .unwrap()
            .is_some());
        let FilletObject::Topology(_, EntityRef::Face(face_id)) = actual_face else {
            panic!("actual Face expected")
        };
        let foreign_face = FilletObject::IntermediateTopology(EntityRef::Face(face_id));
        assert!(!view
            .edge_is_connected_to_face(target_edge, foreign_face)
            .unwrap());
        assert!(view
            .edge_edgeuse_of_face(target_edge, foreign_face)
            .unwrap()
            .is_none());
        let current = view.face_surface(actual_face).unwrap().unwrap();
        assert!(std::ptr::eq(
            view.surface(current).unwrap(),
            view.target.face(face_id).unwrap().surface.as_ref().unwrap()
        ));
        let foreign = FilletObject::Topology(FilletBody::Pseudo, EntityRef::Vertex(vertex));
        assert!(view.edge_other_vertex(target_edge, Some(foreign)).is_err());
        let inside_target = view
            .brep_point_3d_classify(
                &k,
                FilletObject::Body(FilletBody::Target),
                Point3::new(5.0, 10.0, 15.0),
                1e-5,
                false,
            )
            .unwrap();
        let inside_intermediate = view
            .brep_point_3d_classify(
                &k,
                FilletObject::IntermediateBrep,
                Point3::new(105.0, 10.0, 15.0),
                1e-5,
                false,
            )
            .unwrap();
        assert_eq!(
            inside_target.point_class(),
            crate::intersect::point_class::PointClassType::Region
        );
        assert_eq!(
            inside_intermediate.point_class(),
            crate::intersect::point_class::PointClassType::Region
        );
        assert!(matches!(
            inside_target.object(),
            Some(FilletObject::Topology(
                FilletBody::Target,
                EntityRef::Region(_)
            ))
        ));
        assert!(matches!(
            inside_intermediate.object(),
            Some(FilletObject::IntermediateTopology(EntityRef::Region(_)))
        ));
        let before = view.target.vertex(vertex).unwrap().point;
        let object = FilletObject::Topology(FilletBody::Pseudo, EntityRef::Vertex(vertex));
        let (body, _) = view.topology_entity_mut(object).unwrap();
        body.vertex_mut(vertex).unwrap().point.x += 7.0;
        assert_eq!(view.target.vertex(vertex).unwrap().point, before);
        assert_ne!(view.pseudo.brep().vertex(vertex).unwrap().point, before);
    }

    #[test]
    fn topology_solver_preserves_body_roles_and_does_not_infer_curve_ownership() {
        use crate::intersect::topology_solver::p1::TopologyObjects;
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let edge = target
            .edges()
            .ids()
            .find(|&e| target.edge(e).unwrap().curve.is_some())
            .unwrap();
        let vertex = target.vertices().ids().next().unwrap();
        let view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        let target_vertex = FilletObject::Topology(FilletBody::Target, EntityRef::Vertex(vertex));
        let other_vertex = FilletObject::IntermediateTopology(EntityRef::Vertex(vertex));
        let first = TopologyObjects::vertex_point(&view, target_vertex).unwrap();
        let second = TopologyObjects::vertex_point(&view, other_vertex).unwrap();
        assert_eq!(second.x - first.x, 100.0);
        let curve = FilletObject::Curve(FilletBody::Target, edge);
        view.target
            .edge_mut(edge)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .set_owner(None, None);
        assert_eq!(TopologyObjects::curve_edge(&view, curve).unwrap(), None);
        let foreign = ObjectRef {
            type_code: -123,
            key: ObjectKey(u64::MAX),
        };
        view.target
            .edge_mut(edge)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .set_owner(Some(foreign), None);
        // Not an edge, curve or edge use: SmCurve::GetEdge's walk stops (NULL).
        assert_eq!(TopologyObjects::curve_edge(&view, curve).unwrap(), None);
        assert_eq!(
            ClassGeometry::curve(&view, curve).unwrap().owner(),
            Some(foreign)
        );
        assert!(
            TopologyObjects::brep_cache(&view, FilletObject::Body(FilletBody::Target)).is_err()
        );
    }

    #[test]
    fn bound_surface_face_follows_upstream_get_face() {
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        let face = FaceId::from_index(0);
        let binding = view
            .capture_surface(&mut k.context, InsertionBody::Target, face)
            .unwrap();
        let serial = view.target.notify_serial().unwrap();
        let set_owner = |view: &mut InsertionGeometry<'_>, owner| {
            view.target
                .face_mut(face)
                .unwrap()
                .surface
                .as_mut()
                .unwrap()
                .set_owner(owner);
        };
        // Its own face.
        set_owner(&mut view, Some(topology_ref(serial, EntityRef::Face(face))));
        assert_eq!(
            view.surface_face(binding).unwrap(),
            Some(FilletObject::Topology(
                FilletBody::Target,
                EntityRef::Face(face)
            ))
        );
        // No owner, or an owner that is not a face: `GetFace()` is NULL.
        set_owner(&mut view, None);
        assert_eq!(view.surface_face(binding).unwrap(), None);
        let vertex = view.target.vertices().ids().next().unwrap();
        set_owner(
            &mut view,
            Some(topology_ref(serial, EntityRef::Vertex(vertex))),
        );
        assert_eq!(view.surface_face(binding).unwrap(), None);
        // An owner no insertion body holds is a broken binding, not a missing port.
        set_owner(
            &mut view,
            Some(ObjectRef {
                type_code: -123,
                key: ObjectKey(u64::MAX),
            }),
        );
        let error = view.surface_face(binding).unwrap_err();
        assert!(!error.is_unported());
    }

    #[test]
    fn actual_surface_replacement_cannot_reuse_captured_binding() {
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut replacement = box_at(&mut k, 300.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        let face = FaceId::from_index(0);
        let binding = view
            .capture_surface(&mut k.context, InsertionBody::Intermediate, face)
            .unwrap();
        let actual = replacement.face_mut(face).unwrap().surface.take();
        view.intermediate.face_mut(face).unwrap().surface = actual;
        assert!(view.bound_surface(binding).is_err());
        let current = view
            .face_surface(FilletObject::IntermediateTopology(EntityRef::Face(face)))
            .unwrap()
            .unwrap();
        assert!(std::ptr::eq(
            view.surface(current).unwrap(),
            view.intermediate
                .face(face)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
        ));
    }
    /// The caller's face error, at `face`: an `InvalidInput` cause, not a defect, keeping
    /// `SM_ERR_NULL_POINTER`.
    fn assert_callers_face_error(error: &SolidError, face: FaceId) {
        assert_eq!(
            error.kind(),
            crate::error::ErrorKind::InvalidInput,
            "{error:?}"
        );
        assert!(!error.is_defect(), "{error:?}");
        assert_eq!(error.entity(), Some(EntityRef::Face(face)), "{error:?}");
        assert_eq!(
            error.upstream_status(),
            Some(SM_ERR_NULL_POINTER),
            "{error:?}"
        );
    }

    /// #19824 review: `InsertionGeometry::new` takes the pseudo and intermediate bodies from
    /// its caller, so a face of theirs without a surface is the caller's input
    /// (`FaceHasNoSurface` at the face), through `capture_surface` and the topology
    /// solver's `face_surface` alike.
    #[test]
    fn a_face_without_a_surface_in_any_insertion_body_is_the_callers_input() {
        use crate::intersect::topology_solver::p1::TopologyObjects;
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let face = FaceId::from_index(1);
        pseudo.brep_mut().face_mut(face).unwrap().surface = None;
        intermediate.face_mut(face).unwrap().surface = None;
        let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        for role in [InsertionBody::Pseudo, InsertionBody::Intermediate] {
            let error = view
                .capture_surface(&mut k.context, role, face)
                .unwrap_err();
            assert_callers_face_error(&error, face);
        }
        for object in [
            FilletObject::Topology(FilletBody::Pseudo, EntityRef::Face(face)),
            FilletObject::IntermediateTopology(EntityRef::Face(face)),
        ] {
            let error = TopologyObjects::face_surface(&view, object).unwrap_err();
            assert_callers_face_error(&error, face);
        }
    }

    /// #19824 review: a `SurfaceBinding` is `Copy` and outlives the view's borrow, so the
    /// caller can remove the face's surface and then resolve the stale binding: the
    /// caller's input (`BoundSurfaceRemoved` at the face), not a defect.
    #[test]
    fn a_binding_resolved_after_its_surface_was_removed_is_the_callers_input() {
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let face = FaceId::from_index(0);
        let binding = {
            let mut view =
                InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
            view.capture_surface(&mut k.context, InsertionBody::Intermediate, face)
                .unwrap()
        };
        intermediate.face_mut(face).unwrap().surface = None;
        let view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        let error = view.bound_surface(binding).unwrap_err();
        assert_callers_face_error(&error, face);
        assert!(
            matches!(
                error.blend_failure(),
                Some(BlendFailure::BoundSurfaceRemoved)
            ),
            "{error:?}"
        );
    }

    #[test]
    fn retained_curves_and_lent_notifications_survive_partial_edit_failure() {
        use crate::geom::context::NotifyCallback;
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
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut source = box_at(&mut k, 300.0);
        let edge = source
            .edges()
            .ids()
            .find(|&id| source.edge(id).unwrap().curve.is_some())
            .unwrap();
        let curve = source.edge_mut(edge).unwrap().curve.take().unwrap();
        let owner = curve.owner();
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let vertex = target.vertices().ids().next().unwrap();
        let serial = target.notify_serial().unwrap();
        let caller = topology_ref(serial, EntityRef::Vertex(vertex));
        let changed = Point3::new(17.0, 18.0, 19.0);
        let mut curves = InsertionCurves::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(Capture(events.clone()))));
        let binding = crate::topology::brep::p3::with_lent_context(
            &mut k,
            |k, context| -> Result<FilletObject> {
                let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate)?
                    .with_notifications(
                        &mut curves,
                        InsertionNotifications {
                            records: &mut records,
                            attributes: &mut attributes,
                            context,
                        },
                    )?;
                let foreign = FilletObject::Topology(FilletBody::Pseudo, EntityRef::Vertex(vertex));
                let own = FilletObject::Topology(FilletBody::Target, EntityRef::Vertex(vertex));
                let rejected = crate::topology::proto_topology::p3::BrepGlue::glue_vertices(
                    &mut view,
                    k,
                    FilletObject::Body(FilletBody::Target),
                    own,
                    foreign,
                    None,
                );
                assert!(rejected.is_err());
                let binding = view.insert_curve_copy(curve)?;
                assert_eq!(view.curve(binding).unwrap().owner(), owner);
                assert!(ClassGeometryMut::curve_mut(&mut view, binding).is_some());
                let result: Result<()> = view.with_edit(InsertionBody::Target, |body, env| {
                    let vu_ref = |id| topology_ref(serial, EntityRef::Vertexuse(id));
                    crate::topology::vertex::set_point(
                        body,
                        vertex,
                        changed,
                        env.records,
                        env.attributes,
                        env.context.as_deref_mut(),
                        caller,
                        &vu_ref,
                    )?;
                    Err(invalid("deliberate failure after actual vertex edit"))
                });
                assert!(result.is_err());
                assert_eq!(view.target.vertex(vertex)?.point, changed);
                Ok(binding)
            },
        )
        .unwrap()
        .unwrap();
        let FilletObject::InsertionCurve(binding) = binding else {
            panic!("actual curve binding required")
        };
        assert_eq!(curves.checked(binding).unwrap().owner(), owner);
        assert!(InsertionCurves::default().get(binding).is_none());
        assert!(records.contains_key(&caller.key));
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|&(op, object)| op == NotifyOperation::ChangeGeometry && object == caller));
    }
    #[test]
    fn foreign_notification_domain_is_rejected_without_reissuing_body_identity() {
        let mut k = Kernel::default();
        let mut foreign = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let serials = [
            target.notify_serial(),
            pseudo.brep().notify_serial(),
            intermediate.notify_serial(),
        ];
        let mut curves = InsertionCurves::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let result = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate)
            .unwrap()
            .with_notifications(
                &mut curves,
                InsertionNotifications {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: &mut foreign.context,
                },
            );
        assert!(result.is_err());
        drop(result);
        assert_eq!(
            [
                target.notify_serial(),
                pseudo.brep().notify_serial(),
                intermediate.notify_serial()
            ],
            serials
        );
        assert!(records.is_empty());
    }
    #[test]
    fn actual_constructed_fillet_rail_classifies_on_its_original_face() {
        use crate::blend::fillet_executive::session::FilletSession;
        use crate::intersect::curve_class::CurveClassification;
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let edge = target.edges().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        session.create_fillet_brep(&mut k, None).unwrap();
        session.shrink_fillet_faces(&mut k).unwrap();
        session.set_fillet_brep_edge_map(&mut k).unwrap();
        session
            .with_insertion_geometry(&mut k, |k, _, geometry| {
                let rail = geometry.pseudo.geom(FilletGeomId(0))?.rail(0).unwrap();
                let record = geometry.pseudo.fillet_edge(rail)?;
                let face = record.original_face().unwrap();
                let managed = record.fillet_brep_edge().unwrap();
                let tolerance = geometry.intermediate.edge(managed)?.tolerance;
                let curve = FilletObject::Curve(FilletBody::Pseudo, rail);
                let interval = geometry.curve(curve).unwrap().natural_interval();
                let mut cc =
                    CurveClassification::with_curve_interval(k, curve, interval, tolerance);
                let face = FilletObject::Topology(FilletBody::Target, EntityRef::Face(face));
                cc.set_surface1(geometry.face_surface(face).unwrap());
                geometry.face_curve_on_classify_mut(k, face, true, &mut cc)?;
                assert!(cc.size() > 0);
                Ok(())
            })
            .unwrap();
    }
    #[test]
    fn actual_constructed_first_rail_merges_with_the_retained_intersector() {
        use crate::blend::fillet_executive::session::FilletSession;
        use crate::boolean::topology_intersector::p3::CurveOnSurfaces;
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let edge = target.edges().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        k.context.set_doing_boolean(true);
        session.executive.intersector.doing_fillets = true;
        session.create_fillet_brep(&mut k, None).unwrap();
        session.shrink_fillet_faces(&mut k).unwrap();
        session.set_fillet_brep_edge_map(&mut k).unwrap();
        let result = session.with_insertion_geometry(&mut k, |k, ti, geometry| {
            let rail = geometry.pseudo.geom(FilletGeomId(0))?.rail(0).unwrap();
            let record = geometry.pseudo.fillet_edge(rail)?;
            let face = record.original_face().unwrap();
            let managed = record.fillet_brep_edge().unwrap();
            let tolerance = geometry.intermediate.edge(managed)?.tolerance;
            let primary =
                crate::topology::edgeuse::p1::primary_edgeuse(geometry.pseudo.brep(), rail)?
                    .unwrap();
            let mate =
                crate::topology::edgeuse::p1::mate(geometry.pseudo.brep(), primary)?.unwrap();
            let uv = geometry
                .pseudo
                .original_uv_curve(rail)?
                .map(|_| FilletObject::UvCurve(FilletBody::Pseudo, mate));
            let face = FilletObject::Topology(FilletBody::Target, EntityRef::Face(face));
            ti.set_primary_brep(Some(FilletObject::Body(FilletBody::Target)));
            ti.set_other_brep(Some(FilletObject::IntermediateBrep));
            geometry.target.set_editing_enabled(true);
            let input = CurveOnSurfaces {
                surface: geometry.face_surface(face).unwrap(),
                other_surface: None,
                curve_tolerance: tolerance,
                curve: FilletObject::Curve(FilletBody::Pseudo, rail),
                uv_curve1: uv,
                uv_curve2: None,
                brep_edge: None,
                other_edge: Some(FilletObject::IntermediateTopology(EntityRef::Edge(managed))),
                ti: Some(FilletObject::Intersector),
                classifications: None,
            };
            let attempt = ti.merge_curve_on_surfaces_linked_attempt(k, geometry, &input);
            assert!(crate::topology::brep::p1::vertices(geometry.target, None)?.len() > 8);
            assert!(crate::topology::brep::p1::edges(geometry.target, None)?.len() > 12);
            assert!(crate::topology::brep::p1::faces(geometry.target, None)?.len() > 6);
            attempt.status?;
            assert!(!attempt.output.deleted_topology);
            assert_eq!(attempt.output.deleted_edges, Some(Vec::new()));
            assert_eq!(attempt.output.deleted_vertices, Some(Vec::new()));
            assert!(attempt.output.deleted_curves.is_empty());
            assert_eq!(
                ti.primary_brep(),
                Some(FilletObject::Body(FilletBody::Target))
            );
            assert_eq!(ti.other_brep(), Some(FilletObject::IntermediateBrep));
            Ok(())
        });
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn actual_face_uv_classification_preserves_complete_outputs() {
        use crate::boolean::topology_intersector::p1::IntersectorBrep;
        use crate::intersect::point_class::{PointClassType, PointClassification};
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let face = target.faces().ids().next().unwrap();
        for vertex in crate::topology::face::p4::vertices(&target, face, None, false, None).unwrap()
        {
            target.vertex_mut(vertex).unwrap().tolerance = 0.003;
        }
        let uv = target
            .face(face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .natural_uv_domain_if_built()
            .min();
        let face_handle = FilletObject::Topology(FilletBody::Target, EntityRef::Face(face));
        let mut geometry =
            InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        let mut pc = PointClassification::new(1e-7);
        let uvw = Point3::new(3.0, 4.0, 5.0);
        pc.set_uvw_param(uvw);
        IntersectorBrep::face_point_classify(&mut geometry, &k, face_handle, uv, &mut pc).unwrap();
        assert_eq!(pc.point_class(), PointClassType::Vertex);
        assert_eq!(pc.src_zone_tol_3d(), 0.003);
        assert_eq!(pc.uvw_param(), uvw);
        geometry.target.face_mut(face).unwrap().surface = None;
        let prior_source = pc.src_zone_tol_3d();
        assert!(
            IntersectorBrep::face_point_classify(&mut geometry, &k, face_handle, uv, &mut pc)
                .is_err()
        );
        assert_eq!(pc.src_zone_tol_3d(), prior_source);
        assert_eq!(pc.uvw_param(), uvw);
    }

    #[test]
    fn actual_point_imprint_split_issues_identity_on_the_retained_curve_objects() {
        use crate::intersect::curve_class::p6::merge_into_object_mut;
        use crate::intersect::point_class::{PointClassType, PointClassification};
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        target.set_editing_enabled(true);
        let edge = target
            .edges()
            .ids()
            .find(|&id| target.edge(id).unwrap().curve.is_some())
            .unwrap();
        let interval = crate::topology::edge::interval(&target, edge).unwrap();
        let parameter = interval.evaluate(0.5);
        let point = target
            .edge(edge)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .evaluate_point(&k, parameter)
            .unwrap();
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let mut curves = InsertionCurves::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        crate::topology::brep::p3::with_lent_context(&mut k, |k, context| -> Result<()> {
            let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate)?
                .with_notifications(
                    &mut curves,
                    InsertionNotifications {
                        records: &mut records,
                        attributes: &mut attributes,
                        context,
                    },
                )?;
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(
                PointClassType::Edge,
                Some(FilletObject::Topology(
                    FilletBody::Target,
                    EntityRef::Edge(edge),
                )),
            );
            pc.set_t_param(parameter, false);
            let output = merge_into_object_mut(k, &mut view, &mut pc, point)?;
            assert_eq!(output.new_edges.len(), 2);
            assert_eq!(output.new_vertices.len(), 1);
            let mut identities = Vec::new();
            for handle in output.new_edges {
                let FilletObject::Topology(FilletBody::Target, EntityRef::Edge(edge)) = handle
                else {
                    panic!("actual target Edge required")
                };
                let curve = view.target.edge(edge)?.curve.as_ref().unwrap();
                identities.push(curve.notify_key().unwrap());
            }
            assert_ne!(identities.first(), identities.get(1));
            let vertex = output.new_vertices.first().copied().unwrap();
            assert_eq!(view.point(vertex), Some(point));
            Ok(())
        })
        .unwrap()
        .unwrap();
    }

    #[test]
    fn vertex_update_edge_intervals_delegates_to_brep_p1() {
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let mut curves = InsertionCurves::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();

        crate::topology::brep::p3::with_lent_context(&mut k, |k, context| -> Result<()> {
            let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate)?
                .with_notifications(
                    &mut curves,
                    InsertionNotifications {
                        records: &mut records,
                        attributes: &mut attributes,
                        context,
                    },
                )?;

            // 1. Invalid handle returns error (not a vertex)
            let edge = view.target.edges().ids().next().unwrap();
            let edge_handle = FilletObject::Topology(FilletBody::Target, EntityRef::Edge(edge));
            assert!(
                crate::boolean::topology_intersector::p1::IntersectorBrep::vertex_update_edge_intervals(
                    &mut view,
                    k,
                    edge_handle,
                )
                .is_err()
            );

            // 2. Valid vertex handle updates edge intervals successfully without UNPORTED error
            let vertex = view.target.vertices().ids().next().unwrap();
            let vertex_handle = FilletObject::Topology(FilletBody::Target, EntityRef::Vertex(vertex));
            let res = crate::boolean::topology_intersector::p1::IntersectorBrep::vertex_update_edge_intervals(
                &mut view,
                k,
                vertex_handle,
            );
            assert!(res.is_ok(), "vertex_update_edge_intervals must succeed: {:?}", res.err());

            Ok(())
        })
        .unwrap()
        .unwrap();
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
