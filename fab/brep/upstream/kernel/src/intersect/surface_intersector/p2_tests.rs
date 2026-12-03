
    use super::*;
    use crate::surface::plane::Plane;

    fn plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::from(Plane::new(
            Vec3::from_array(o),
            Vec3::from_array(x),
            Vec3::from_array(y),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn two_planes() -> (Surface, Surface) {
        (
            plane([0.0, -0.5, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0, 0.0, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        )
    }

    #[test]
    fn a_law_point_with_no_delta_step_keeps_the_last_tries_failure() {
        use crate::blend::fillet_standard_solver::p1::FilletLawKind;
        use crate::curve::line::Line;
        use crate::surface::offset_surface::OffsetSurface;
        let k = &Kernel::default();
        let (a, b) = two_planes();
        // a law intersection meets the offsets of its surfaces
        let a = Surface::from(OffsetSurface::new(k, 0.0, a, true, 0).unwrap());
        let b = Surface::from(OffsetSurface::new(k, 0.0, b, true, 0).unwrap());
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        // the planes' common line, y = 0, z = 0
        let line = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3));
        let law = LawPointOptions {
            law_orient: false,
            point_curve: &line,
            point_curve_interval: Extent1d::from_min_max(0.0, 1.0),
            normals: [Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, -1.0, 0.0)],
            average_normals: false,
            surface_orientations: [1.0, 1.0],
        };
        let mut p = TsectPnt::new();
        // the basic intersector has no delta-step values: every try fails
        let e = si
            .compute_law_point_values(
                k,
                0.5,
                Point2::new(0.5, 0.5),
                Point2::new(0.5, 0.5),
                1e-6,
                &law,
                &mut FilletLaw::new(FilletLawKind::Linear {
                    start_radius: 0.1,
                    end_radius: 0.1,
                }),
                false,
                &mut p,
            )
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::NoDeltaStep {
                tries: LAW_DELTA_TRIES
            }),
            "{e}"
        );
        let cause = e.cause().expect("the last try's failure is kept");
        assert_eq!(
            cause.intersect_failure(),
            Some(&IntersectFailure::DeltaStepUnsupported),
            "{cause}"
        );
        assert!(e.is_refusal() == cause.is_refusal() && e.is_defect() == cause.is_defect());
    }

    #[test]
    fn crossing_point_of_two_planes() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let mut p = TsectPnt::new();
        si.compute_point_values(
            &Kernel::default(),
            [Point2::new(0.3, 0.5), Point2::new(0.3, 0.5)],
            &mut p,
            None,
            None,
        )
        .unwrap();
        assert_eq!(p.point_type, IntersectionPointType::Crossing);
        assert_eq!(p.crv_pos(), Vec3::new(0.3, 0.0, 0.0));
        assert!((p.crv_deriv().length() - 1.0).abs() < 1e-15);
        assert!((p.crv_deriv().x.abs() - 1.0).abs() < 1e-15);
        assert!((p.tangent_plane_angle_rad - PI / 2.0).abs() < 1e-15);
        assert!(!si
            .classify_boundary_start_point_intersection(&Kernel::default(), &p)
            .unwrap());
    }

    #[test]
    fn parallel_planes_make_a_tangent_point() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let mut p = TsectPnt::new();
        // no previous point: the singularity handling is SM_ERR
        assert!(si
            .compute_point_values(
                &Kernel::default(),
                [Point2::new(0.3, 0.5), Point2::new(0.3, 0.5)],
                &mut p,
                None,
                None
            )
            .is_err());
        p.point_type = IntersectionPointType::TangentPoint;
        assert!(si
            .classify_boundary_start_point_intersection(&Kernel::default(), &p)
            .unwrap());
    }

    #[test]
    fn flush_single_and_traced_points() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let mut out = TsectCurves::default();
        si.flush_curve(k, &mut out).unwrap();
        assert!(out.curves_3d.is_empty());

        let mut ids = Vec::new();
        for i in 0..4 {
            let t = 0.25 * f64::from(i);
            let mut p = TsectPnt::new();
            si.compute_point_values(
                &Kernel::default(),
                [Point2::new(t, 0.5), Point2::new(t, 0.5)],
                &mut p,
                None,
                None,
            )
            .unwrap();
            p.curve_parameter = t;
            ids.push(si.alloc_point(p));
        }
        let first = ids[0];
        si.add_point_to_curve(first).unwrap();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        assert_eq!(out.curve_types, vec![TsectCurveType::Touching]);
        assert!(si.curve_points().is_empty());

        for &id in &ids {
            si.add_point_to_curve(id).unwrap();
        }
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 2);
        assert_eq!(out.uv_curves[0].len(), 2);
        assert_eq!(out.curve_types[1], TsectCurveType::Crossing);

        // the single point is no longer unique
        si.add_point_to_curve(first).unwrap();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 2);
    }

    #[test]
    fn unique_points() {
        let k = &Kernel::default();
        let p = TsectPnt::new();
        assert!(is_point_unique(k, Vec3::new(0.0, 0.0, 0.0), &[], &[], 1e-3).unwrap());
        let mut q = p.clone();
        q.curve_pv[0] = Vec3::new(0.0, 0.0, 1e-4);
        assert!(!is_point_unique(k, Vec3::new(0.0, 0.0, 0.0), &[&q], &[], 1e-3).unwrap());
    }

    #[test]
    fn plane_boundary_test_of_perpendicular_planes_is_unknown() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let k = Kernel::default();
        let mut p1 = PatchBoundaryBoundingPlanes::new(d);
        let mut p2 = PatchBoundaryBoundingPlanes::new(d);
        let mut out = TsectCurves::default();
        let bbox = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        let r = si.do_boundary_plane_test(&k, &mut p1, &mut p2, 1e-3, &bbox, &mut out);
        // (the bounding planes of a plane go through `SmPlane::CreateIsoParametricCurve`,
        // surface.plane_p1, ported): no pair of boundary planes has opposite normals
        assert_eq!(r.unwrap(), BoundaryPlaneTestResult::Unknown);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
