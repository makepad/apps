
    use super::*;
    use crate::error::SM_ERR;
    use crate::math::Vec2;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::surface::plane::Plane;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(ClassObjectKind, u32);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            self.0
        }
    }

    struct NoGeometry;

    impl ClassGeometry<H> for NoGeometry {
        fn curve(&self, _o: H) -> Option<&Curve> {
            None
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            Some(Point3::new(1.0, 2.0, 3.0))
        }
    }

    struct PointGeo(Point3);

    impl ClassGeometry<H> for PointGeo {
        fn curve(&self, _o: H) -> Option<&Curve> {
            None
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            Some(self.0)
        }
    }

    fn pc() -> PointClassification<H> {
        PointClassification::new(0.25)
    }

    #[test]
    fn new_resets() {
        let p = pc();
        assert_eq!(p.point_class(), PointClassType::Unknown);
        assert_eq!(p.object(), None);
        assert_eq!(p.src_zone_tol_3d(), 0.25);
        assert_eq!(p.pre_snap_param(), BIG_DOUBLE);
        assert!(!p.are_parameters_set());
    }

    #[test]
    fn set_class_object_rules() {
        let mut p = pc();
        p.set_class_object(PointClassType::Vertex, Some(H(ClassObjectKind::Vertex, 1)));
        assert!(p.are_parameters_set());
        assert_eq!(p.vertex_object(), Some(H(ClassObjectKind::Vertex, 1)));
        assert_eq!(p.edge_object(), None);
        p.set_class_object(PointClassType::Edge, None);
        assert_eq!(p.point_class(), PointClassType::Unknown);
        assert!(!p.are_parameters_set());
    }

    #[test]
    fn combine_prefers_lower_dimension() {
        let mut face = pc();
        face.set_class_object(PointClassType::Face, Some(H(ClassObjectKind::Face, 1)));
        let mut edge = pc();
        edge.set_class_object(PointClassType::Edge, Some(H(ClassObjectKind::Edge, 2)));
        assert_eq!(face.combine(&edge).ok(), Some(Precedence::Other));
        assert_eq!(edge.combine(&face).ok(), Some(Precedence::This));
    }

    #[test]
    fn combine_propagates_sss_point() {
        let mut edge = pc();
        edge.set_class_object(PointClassType::Edge, Some(H(ClassObjectKind::Edge, 2)));
        let mut face = pc();
        face.set_class_object(PointClassType::Face, Some(H(ClassObjectKind::Face, 1)));
        face.set_sss_point(Point3::new(4.0, 5.0, 6.0));
        assert_eq!(edge.combine(&face).ok(), Some(Precedence::This));
        assert!(edge.sss_point_flag());
        assert_eq!(edge.sss_point(), Point3::new(4.0, 5.0, 6.0));
    }

    #[test]
    fn find_point_and_errors() {
        let k = &Kernel::default();
        let mut p = pc();
        assert!(p.find_obj_point_3d(k, &NoGeometry).is_err());
        p.set_class_object(PointClassType::Point, Some(H(ClassObjectKind::Point, 3)));
        assert_eq!(
            p.find_obj_point_3d(k, &NoGeometry).ok(),
            Some(Point3::new(1.0, 2.0, 3.0))
        );
    }

    #[test]
    fn merge_rejects_geometry() {
        let mut p = pc();
        assert!(p
            .merge_into_object(&Kernel::default(), Point3::new(0.0, 0.0, 0.0))
            .is_err());
        p.set_class_object(PointClassType::Curve, Some(H(ClassObjectKind::Curve, 4)));
        let e = p.merge_into_object(&Kernel::default(), Point3::new(0.0, 0.0, 0.0));
        assert!(
            matches!(&e, Err(e) if e.intersect_failure().is_some() && e.sm_status() == Some(SM_ERR))
        );
    }

    #[test]
    fn merge_opaque_edge_defers_without_mutable_arena_context() {
        let mut p = pc();
        let object = H(ClassObjectKind::Edge, 2);
        p.set_class_object(PointClassType::Edge, Some(object));
        p.set_t_param(0.25, false);
        assert!(matches!(
            p.merge_into_object(&Kernel::default(), Point3::new(0.25, 0.0, 0.0)),
            Err(SolidError::Unported {
                upstream: "SmBrep mutable owning context",
                unit: "topology.brep_p1"
            })
        ));
        assert_eq!(p.object(), Some(object));
        assert_eq!(p.point_class(), PointClassType::Edge);
        assert_eq!(p.t_param(), 0.25);
    }

    #[test]
    fn merge_neighborhood_cases() {
        let o = Point3::new(0.0, 0.0, 0.0);
        let x = Point3::new(1.0, 0.0, 0.0);
        let m = merge_vertex_neighborhood(o, 0.1, o, 0.2, 1e-12);
        assert!(m.exact);
        assert_eq!(m.zone_tol_3d, 0.2);
        let m = merge_vertex_neighborhood(o, 3.0, x, 0.5, 1e-12);
        assert_eq!(m.position, o);
        let m = merge_vertex_neighborhood(o, 0.5, x, 3.0, 1e-12);
        assert_eq!(m.position, x);
        let m = merge_vertex_neighborhood(o, 0.5, x, 0.5, 1e-12);
        assert_eq!(m.position, Point3::new(0.5, 0.0, 0.0));
        assert_eq!(m.zone_tol_3d, 1.0);
    }

    #[test]
    fn load_from_intersection_kinds() {
        let mut p = pc();
        let mut end = SolutionEnd::new();
        end.solution_value = 0.5;
        end.parameters[0] = 1.0;
        end.parameters[1] = 2.0;
        assert!(p
            .load_from_intersection(0.1, H(ClassObjectKind::Surface, 1), &end, 0, 7.0)
            .is_ok());
        assert_eq!(p.point_class(), PointClassType::Surface);
        assert_eq!(p.uv_param(), Point2::new(1.0, 2.0));
        assert_eq!(p.pre_snap_param(), 7.0);
        assert!(p
            .load_from_intersection(0.3, H(ClassObjectKind::Region, 1), &end, 0, 7.0)
            .is_err());
        assert_eq!(p.tolerance(), 0.3);
    }

    #[test]
    fn space_bend_types() {
        assert!(space_bend_is_kind_of(SPACE_BEND_TYPE));
        assert!(space_unbend_is_kind_of(object::OBJECT_TYPE));
        assert!(!space_bend_is_kind_of(SPACE_UNBEND_TYPE));
    }

    fn bounded_unit_plane() -> Surface {
        Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn bounded_unit_bspline() -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            )
            .expect("bilinear unit patch"),
        )
    }

    fn classified_point() -> PointClassification<H> {
        let mut p = PointClassification::new(ZONE_TOL_3D);
        p.set_class_object(PointClassType::Point, Some(H(ClassObjectKind::Point, 1)));
        p
    }

    /// An object point with no single drop point on the surface, even within a hundred
    /// times its tolerance (WR-58), has no in-surface measure: the answer is the
    /// classification's stored gap, not `SM_ERR` read as a distance and not an error.
    #[test]
    fn wr58_gap_3d_without_a_drop_point_is_the_stored_gap() {
        let k = Kernel::default();
        let mut p = classified_point();
        p.set_gap_3d(0.375);
        let plane = bounded_unit_plane();
        let bspline = bounded_unit_bspline();

        for surface in [&plane, &bspline] {
            // far above the patch, and far beside it in its plane
            for pt in [Point3::new(0.0, 0.0, 50.0), Point3::new(50.0, 0.5, 0.0)] {
                let gap = p.gap_3d(&k, &PointGeo(pt), Some(surface)).unwrap();
                assert_eq!(gap.to_bits(), 0.375_f64.to_bits());
            }
        }

        // A B-spline surface without a NURB has no point for any object point to drop to.
        let empty_bspline = Surface::from(BSplineSurface::new());
        let geo = PointGeo(Point3::new(0.5, 0.5, 0.0));
        let gap = p.gap_3d(&k, &geo, Some(&empty_bspline)).unwrap();
        assert_eq!(gap.to_bits(), 0.375_f64.to_bits());
    }

    #[test]
    fn wr58_gap_3d_passes_on_object_point_errors() {
        let k = Kernel::default();
        let geo = PointGeo(Point3::new(0.5, 0.5, 0.0));

        // An unclassified point has no object point: no gap is made up from `Vec3::UNDEF`.
        let unset = pc();
        let obj_err = unset
            .gap_3d(&k, &geo, Some(&bounded_unit_plane()))
            .expect_err("a failing object-point lookup is passed on");
        assert_eq!(
            obj_err,
            SolidError::intersect(OP_FIND, IntersectFailure::ParametersNotSet)
        );
    }

    #[test]
    fn wr58_gap_3d_within_drop_range_and_without_surface() {
        let k = Kernel::default();
        let mut p = classified_point();
        // a stored gap unlike either in-surface measure: neither answer may come from it
        p.set_gap_3d(0.375);
        let plane = bounded_unit_plane();

        // Within 1x zone tolerance (5e-6 <= 1e-5): purely normal offset has zero tangential gap.
        let geo_1x = PointGeo(Point3::new(0.25, 0.75, 5.0e-6));
        assert_eq!(p.gap_3d(&k, &geo_1x, Some(&plane)).unwrap(), 0.0);

        // Outside 1x zone tolerance (~1.044e-4 > 1e-5) but within 100x retry (<= 1e-3):
        // clamps to (1.0, 0.5, 0.0) and strips normal z = 3e-5, leaving tangential gap 1e-4.
        let geo_100x = PointGeo(Point3::new(1.0 + 1.0e-4, 0.5, 3.0e-5));
        let g_100x = p.gap_3d(&k, &geo_100x, Some(&plane)).unwrap();
        assert!((g_100x - 1.0e-4).abs() < 1.0e-15);

        // Cached gap without an optional surface (`opt_surface = None`) returns stored gap.
        assert_eq!(p.gap_3d(&k, &geo_1x, None).unwrap(), 0.375);

        let mut unset = pc();
        unset.set_gap_3d(0.625);
        assert_eq!(unset.gap_3d(&k, &NoGeometry, None).unwrap(), 0.625);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
