
    use super::*;

    #[test]
    fn scene_geometry_names_its_brep() {
        // `PointClassification::GetBrep` of a vertex and an edge point reaches the
        // scene's (constant) B-rep id; the skipped B-rep gives none
        let mut k = Kernel::default();
        let scene = crate::primitive::api_primitives::create_box(
            &mut k,
            Vec3::new(0.0, 0.0, 0.0),
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        let geometry = Geometry { brep: &scene };
        let v = crate::topology::brep::p1::vertices(&scene, None).unwrap()[0];
        let e = crate::topology::brep::p1::edges(&scene, None).unwrap()[0];
        let mut pc = PointClassification::<HcrObject>::new(1e-6);
        pc.set_class_object(PointClassType::Vertex, Some(HcrObject::Vertex(v)));
        assert_eq!(
            pc.brep(&geometry, None).unwrap(),
            Some(BrepId::from_index(0))
        );
        assert_eq!(
            pc.brep(&geometry, Some(BrepId::from_index(0))).unwrap(),
            None
        );
        pc.set_class_object(PointClassType::Edge, Some(HcrObject::Edge(e)));
        assert_eq!(
            pc.brep(&geometry, None).unwrap(),
            Some(BrepId::from_index(0))
        );
        // another B-rep has no id here
        let other = scene.clone_standing_for_self().unwrap();
        assert_eq!(geometry.brep_id(&other), None);
    }

    #[test]
    fn view_transform_maps_view_to_z() {
        let t = view_transform_for_vector(Vec3::new(1.0, 2.0, 3.0)).unwrap();
        let v = Vec3::new(1.0, 2.0, 3.0).unitize().unwrap();
        let z = t.transform_vector(v);
        assert!((z.z - 1.0).abs() < 1e-12);
        assert!(view_transform_for_vector(Vec3::new(0.0, 0.0, 0.0)).is_err());
    }

    #[test]
    fn silhouette_query_with_two_vertices_and_one_edge_completes() {
        let mut k = Kernel::default();
        let scene = crate::primitive::api_primitives::create_box(
            &mut k,
            Vec3::new(0.0, 0.0, 0.0),
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        let e = crate::topology::brep::p1::edges(&scene, None).unwrap()[0];
        let ivl = edge::interval(&scene, e).unwrap();
        let tol = edge::tolerance(&scene, e).unwrap();
        let bbox = Extent3d::from_points(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 1.0));
        let opts = HcrOptions {
            approx_tol_3d: 1e-3,
            ang_tol_rad: 0.1,
            display_seams: true,
            display_smooth_edges: true,
        };
        let mut h = Hcr::from_scene(&k, scene, &Axis2Placement::default(), bbox, opts);
        h.add_silhouette_edge(&k, e).unwrap();
        assert_eq!(h.sil_vertex_tree.objects_in_box(&bbox).unwrap().len(), 2);
        assert_eq!(h.sil_edge_tree.objects_in_box(&bbox).unwrap().len(), 1);
        let mut cc = new_curve_classification(&k, HcrObject::Curve(e), ivl, tol);
        h.intersect_curve_with_silhouettes(&k, &mut cc).unwrap();
    }

    #[test]
    fn silhouette_query_with_more_vertices_splits_at_the_available_edge() {
        use crate::primitive::api_curves::create_line_segment;
        use crate::topology::brep::p5::create_wire_edge_from_curve;

        let mut k = Kernel::default();
        let mut scene = Brep::new();
        let region = scene
            .add_region_record(crate::topology::Region::default())
            .unwrap();
        scene.set_infinite_region(Some(region));
        let target = Curve::from(
            create_line_segment(Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 0.0)).unwrap(),
        );
        let ivl = target.natural_interval();
        let e = create_wire_edge_from_curve(&mut k, &mut scene, target, ivl).unwrap();
        let silhouette = Curve::from(
            create_line_segment(Vec3::new(-1.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 1.0)).unwrap(),
        );
        let sil_ivl = silhouette.natural_interval();
        let sil = create_wire_edge_from_curve(&mut k, &mut scene, silhouette, sil_ivl).unwrap();
        let tol = edge::tolerance(&scene, e).unwrap();
        let bbox = Extent3d::from_points(Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 1.0));
        let mut h = Hcr::from_scene(
            &k,
            scene,
            &Axis2Placement::default(),
            bbox,
            HcrOptions {
                approx_tol_3d: 1e-3,
                ang_tol_rad: 0.1,
                display_seams: true,
                display_smooth_edges: true,
            },
        );
        h.add_silhouette_edge(&k, sil).unwrap();
        assert_eq!(h.sil_vertex_tree.objects_in_box(&bbox).unwrap().len(), 2);
        assert_eq!(h.sil_edge_tree.objects_in_box(&bbox).unwrap().len(), 1);
        let mut cc = new_curve_classification(&k, HcrObject::Curve(e), ivl, tol);
        h.intersect_curve_with_silhouettes(&k, &mut cc).unwrap();

        // Only the edge crosses the target in projection. The two silhouette
        // endpoints do not, so skipping the available edge would leave one interval.
        assert_eq!(cc.size(), 2);
        let crossing = &cc.at(0).unwrap().end;
        assert_eq!(crossing.point_class(), PointClassType::Edge);
        assert_eq!(crossing.object(), Some(HcrObject::Edge(sil)));
        let midpoint = (ivl.min() + ivl.max()) / 2.0;
        assert!((crossing.t_param() - midpoint).abs() < 1e-12);
        assert_eq!(cc.at(1).unwrap().start.object(), crossing.object());
    }

    #[test]
    fn from_scene_sets_tolerances() {
        let k = Kernel::default();
        let bbox = Extent3d::from_points(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 2.0, 3.0));
        let opts = HcrOptions {
            approx_tol_3d: 1e-3,
            ang_tol_rad: 0.1,
            display_seams: true,
            display_smooth_edges: true,
        };
        let h = Hcr::from_scene(&k, Brep::new(), &Axis2Placement::default(), bbox, opts);
        assert!((h.ray_offset_tolerance() - 0.004).abs() < 1e-15);
        assert_eq!(h.proj_bbox().max().z, 6.0);
        assert!(h.silhouette_edges().is_empty());
    }

    fn face_with_surface(b: &mut Brep, owner: Option<ObjectRef>) -> FaceId {
        let shell = b
            .add_shell_record(crate::topology::Shell::default())
            .unwrap();
        let f = b.add_face(shell).unwrap();
        let mut s = Surface::new(SurfaceKind::Plane(
            crate::surface::plane::Plane::from_normal(
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ),
        ));
        *s.owner_mut() = owner;
        b.face_mut(f).unwrap().surface = Some(s);
        f
    }

    #[test]
    fn new_curve_classification_converts_the_zone_tolerance() {
        use crate::geom::tol::{USE_DEFAULT, ZONE_TOL_3D};
        let k = Kernel::default();
        let make = |t: f64| {
            new_curve_classification(
                &k,
                HcrObject::Curve(EdgeId::from_index(0)),
                Extent1d::from_min_max(0.0, 1.0),
                t,
            )
        };
        // (given, source zone tolerance, tolerance of the interval's point classes)
        for (given, src, pts) in [
            (1e-4, 1e-4, 1e-4),
            (-1e-4, 1e-4, 1e-4),
            (USE_DEFAULT, ZONE_TOL_3D, ZONE_TOL_3D),
            (0.0, UNINIT_TOL, 0.0),
            (f64::NAN, UNINIT_TOL, f64::NAN),
        ] {
            let cc = make(given);
            assert_eq!(cc.src_zone_tol_3d().to_bits(), src.to_bits(), "{given}");
            let ivl = cc.at(0).unwrap();
            for pc in [&ivl.start, &ivl.mid, &ivl.end] {
                assert_eq!(pc.src_zone_tol_3d().to_bits(), pts.to_bits(), "{given}");
            }
        }
    }

    #[test]
    fn same_surface_is_object_identity() {
        let o = |n: u64| {
            Some(ObjectRef {
                type_code: 0,
                key: ObjectKey(n),
            })
        };
        let mut b = Brep::new();
        let shared1 = face_with_surface(&mut b, o(1));
        let shared2 = face_with_surface(&mut b, o(1));
        let other = face_with_surface(&mut b, o(2));
        let unowned1 = face_with_surface(&mut b, None);
        let unowned2 = face_with_surface(&mut b, None);
        assert!(same_surface(&b, shared1, shared2).unwrap());
        assert!(same_surface(&b, shared1, shared1).unwrap());
        // equal data (all are the default plane), different objects
        assert!(!same_surface(&b, shared1, other).unwrap());
        assert!(!same_surface(&b, unowned1, unowned2).unwrap());
        assert!(!same_surface(&b, unowned1, shared1).unwrap());
        assert!(same_surface(&b, unowned1, unowned1).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
