
    use super::*;
    use crate::kernel::Kernel;
    use crate::primitive::api_primitives::create_box;

    #[test]
    fn equal_local_ids_keep_actual_body_and_geometry_identity() {
        let mut k = Kernel::default();
        let target = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 20.0, 30.0).unwrap();
        let pseudo = create_box(&mut k, Point3::new(100.0, 200.0, 300.0), 4.0, 5.0, 6.0).unwrap();
        let target_edge = target.edges().ids().next().unwrap();
        let pseudo_edge = pseudo.edges().ids().next().unwrap();
        assert_eq!(target_edge, pseudo_edge);
        let objects = Objects::new(&target, &pseudo);
        let source = FilletClassObject::Curve(FilletBody::Pseudo, pseudo_edge);
        let boundary = objects.edge_curve(target_edge);
        assert_ne!(source, boundary);
        assert!(std::ptr::eq(
            objects.curve(source).unwrap(),
            pseudo.edge(pseudo_edge).unwrap().curve.as_ref().unwrap()
        ));
        assert!(std::ptr::eq(
            objects.curve(boundary).unwrap(),
            target.edge(target_edge).unwrap().curve.as_ref().unwrap()
        ));
        assert!(!std::ptr::eq(
            objects.curve(source).unwrap(),
            objects.curve(boundary).unwrap()
        ));
        assert!(objects
            .curve(FilletClassObject::Legacy(EntityRef::Edge(target_edge)))
            .is_none());
        let target_entity = EntityRef::Edge(target_edge);
        let scoped = objects.topology_handle_in(&pseudo, target_entity).unwrap();
        assert_eq!(
            scoped,
            FilletClassObject::Topology(FilletBody::Pseudo, target_entity)
        );
        assert!(std::ptr::eq(
            objects.topology_entity(scoped).unwrap().0,
            &raw const pseudo
        ));
        assert_ne!(objects.brep_id(&target), objects.brep_id(&pseudo));
        let actual_owner = target
            .edge(target_edge)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .owner()
            .unwrap();
        // Primitive construction retains its supplied producer key. This provider
        // does not infer a canonical body identity from that opaque key.
        assert!(objects.owner_entity(actual_owner).is_none());
        let canonical =
            crate::topology::brep::p3::topology_ref(target.notify_serial().unwrap(), target_entity);
        let (body, entity) = objects.owner_entity(canonical).unwrap();
        assert!(std::ptr::eq(body, &raw const target));
        assert_eq!(entity, target_entity);
        let foreign = create_box(&mut k, Point3::new(-10.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let foreign_edge = foreign.edges().ids().next().unwrap();
        let foreign_owner = foreign
            .edge(foreign_edge)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .owner()
            .unwrap();
        assert!(objects.owner_entity(foreign_owner).is_none());
        let foreign_canonical = crate::topology::brep::p3::topology_ref(
            foreign.notify_serial().unwrap(),
            EntityRef::Edge(foreign_edge),
        );
        assert!(objects.owner_entity(foreign_canonical).is_none());
        assert!(objects
            .topology_handle_in(&foreign, EntityRef::Edge(foreign_edge))
            .is_none());
    }
    #[test]
    fn actual_box_rail_crossing_retains_concrete_solver_virtuals() {
        use super::super::{live_solver_ops, FilletObject, FilletSession};
        use crate::blend::fillet_geom::p1::{FilStatus, FilletVertexType};
        use crate::blend::fillet_solver::p3::{calc_rail_x_edge, calc_rail_x_edge_with_ops};
        use crate::topology::edgeuse::p1 as eu;

        let mut k = Kernel::default();
        let mut target = create_box(&mut k, Point3::ZERO, 10., 20., 30.).unwrap();
        let edge = target.edges().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        session.process_smooth_edge_sequences(&mut k).unwrap();
        session.create_corner_vertices(&mut k).unwrap();
        session.adjust_corner_topology(&mut k).unwrap();
        session.calculate_solver_geometry(&mut k).unwrap();
        let FilletObject::Solver(id) = session.executive.solvers[0] else {
            panic!("actual solver")
        };
        let objects = &mut session.objects;
        let vertex = objects.corners[0].vertices[0];
        assert_eq!(
            objects
                .pseudo
                .fillet_vertex(vertex)
                .unwrap()
                .fillet_vertex_type(),
            FilletVertexType::RailXEdgeuse
        );
        let Some(EntityRef::Edgeuse(side_use)) = objects
            .pseudo
            .fillet_vertex(vertex)
            .unwrap()
            .point_class_object()
        else {
            panic!("actual side use")
        };
        let side = eu::edge(objects.target, side_use).unwrap().unwrap();
        let solver = objects.solvers[id.0 as usize].as_mut().unwrap();
        let geom = solver.base().first_fillet_geom().unwrap();
        let which = solver
            .base()
            .find_index_of_rail_x_side_edgeuse(objects.target, side_use)
            .unwrap();
        let rail = objects.pseudo.geom(geom).unwrap().rail(which).unwrap();
        let expected = objects.pseudo.vertex_point(vertex).unwrap();
        let base = calc_rail_x_edge(
            solver.base_mut(),
            &k,
            objects.target,
            &mut objects.pseudo,
            vertex,
            geom,
            which,
            rail,
            side,
            None,
        )
        .unwrap_err();
        assert!(
            base.upstream_status() == Some(1001) && base.operation() == "blend::fillet_solver::p1",
            "{base:?}"
        );
        objects.pseudo.brep_mut().vertex_mut(vertex).unwrap().point = Point3::UNDEF;
        objects
            .pseudo
            .fillet_vertex_mut(vertex)
            .unwrap()
            .set_status(FilStatus::Unprocessed);
        calc_rail_x_edge_with_ops(
            live_solver_ops(solver),
            &k,
            objects.target,
            &mut objects.pseudo,
            vertex,
            geom,
            which,
            rail,
            side,
            None,
        )
        .unwrap();
        assert_eq!(
            objects.pseudo.fillet_vertex(vertex).unwrap().status(),
            FilStatus::Processed
        );
        let actual = objects.pseudo.vertex_point(vertex).unwrap();
        assert!(actual.distance(expected) < 1e-9, "{actual:?} {expected:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
