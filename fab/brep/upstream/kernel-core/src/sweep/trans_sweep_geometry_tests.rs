
    use super::*;

    #[test]
    fn vertex_tolerance_threshold_is_inclusive() {
        let mut b = Brep::new();
        let v = b.add_vertex(Vec3::new(3.0, -2.0, 1.0)).unwrap();
        b.vertex_mut(v).unwrap().tolerance = 0.5;
        let short = TranslationalSweepGeometry::new(Vec3::new(0.0, 0.0, 1.0 - 1e-12));
        assert!(short.vertex_sweep_same(&b, v).is_err());
        let exact = TranslationalSweepGeometry::new(Vec3::Z);
        assert_eq!(
            exact.vertex_sweep_same(&b, v).unwrap(),
            (Vec3::new(3.0, -2.0, 2.0), 0.5)
        );
        let (line, tolerance) = exact.vertex_sweep_higher(&b, v).unwrap();
        assert_eq!(line.evaluate(0.0, 0)[0], b.vertex(v).unwrap().point);
        assert_eq!(line.evaluate(1.0, 0)[0], Vec3::new(3.0, -2.0, 2.0));
        assert_eq!(tolerance, 0.5);
    }

    #[test]
    fn zero_sweep_transforms_but_cannot_define_a_frame() {
        let sweep = TranslationalSweepGeometry::new(Vec3::ZERO);
        assert!(sweep.start_coord_system(Vec3::ZERO).is_err());
        assert!(sweep.end_coord_system(Vec3::ZERO).is_err());
        assert_eq!(sweep.sweep_transform(), Axis2Placement::IDENTITY);
    }

    #[test]
    fn incomplete_topology_and_unknown_ids_return_errors() {
        let k = Kernel::default();
        let sweep = TranslationalSweepGeometry::new(Vec3::Z);
        let mut b = Brep::new();
        let v = b.add_vertex(Vec3::ZERO).unwrap();
        let z = b.add_vertex(Vec3::X).unwrap();
        let e = b.add_edge(v, z).unwrap();
        assert!(sweep.edge_sweep_same(&k, &b, e).is_err());
        assert!(sweep.edge_sweep_higher(&k, &b, e).is_err());
        b.edge_mut(e).unwrap().curve = Some(Curve::from(
            Line::create_line_segment(3, Vec3::ZERO, Vec3::X, None).unwrap(),
        ));
        b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        // Geometry exists, but there are no edgeuses / vertexuses to traverse.
        assert!(sweep.edge_sweep_higher(&k, &b, e).is_err());
        let shell = b.add_shell().unwrap();
        let f = b.add_face(shell).unwrap();
        assert!(sweep.face_sweep_same(&k, &b, f).is_err());
        let bad_vertex = VertexId::from_index(u32::MAX);
        assert!(sweep.vertex_sweep_same(&b, bad_vertex).is_err());
        assert!(sweep.vertex_sweep_higher(&b, bad_vertex).is_err());
        let bad_edge = EdgeId::from_index(u32::MAX);
        assert!(sweep.edge_sweep_same(&k, &b, bad_edge).is_err());
        assert!(sweep.edge_sweep_higher(&k, &b, bad_edge).is_err());
        assert!(sweep
            .face_sweep_same(&k, &b, FaceId::from_index(u32::MAX))
            .is_err());
    }

    #[test]
    fn copy_retains_configuration_and_frames_translate() {
        let mut sweep = TranslationalSweepGeometry::new(Vec3::new(-1.0, 2.0, -3.0));
        sweep.base.make_analytics = false;
        sweep.base.eps = 2e-7;
        let copied = sweep.clone();
        assert!(!copied.base.make_analytics);
        assert_eq!(copied.base.eps, 2e-7);
        let origin = Vec3::new(3.0, 4.0, 5.0);
        let a = copied.start_coord_system(origin).unwrap();
        let z = copied.end_coord_system(origin).unwrap();
        assert_eq!(z.origin(), origin + sweep.sweep_vector);
        assert_eq!(a.x_axis(), z.x_axis());
        assert_eq!(a.y_axis(), z.y_axis());
        assert!(a.z_axis().dot(sweep.sweep_vector) > 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
