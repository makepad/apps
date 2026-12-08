
    use super::*;
    use crate::intersect::surface_intersector::p1::IntersectionPointType;
    use crate::nurbs::b_spline_surface::BSplineSurface;

    fn bilinear(p: [[f64; 3]; 4]) -> Surface {
        let [a, b, c, d] = p.map(Vec3::from);
        Surface::from(BSplineSurface::create_bilinear_surface(a, b, c, d).unwrap())
    }

    #[test]
    fn point_intersection_runs_the_fillet_driver_and_copies_back() {
        let k = Kernel::default();
        let surfaces = [
            bilinear([
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ]),
            bilinear([
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 1.0],
            ]),
        ];
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut fi: TraceIntersector<'_> =
            FilletIntersector::new(&k, &surfaces[0], &d, &surfaces[1], &d, None).unwrap();
        let mut solver = FilletSolver::new(1.0e-5, 0.01, 0.01);
        let mut target = Brep::new();
        let mut fillets = FilletBrep::new();
        let mut cx = Cx {
            k: &k,
            target: &mut target,
            fillets: &mut fillets,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let mut points = vec![TsectPnt::new(), TsectPnt::new()];
        points[0].curve_parameter = 5.0;
        points[0].point_type = IntersectionPointType::Crossing;
        let args = PointIntersectionArgs {
            extend_before: false,
            extend_after: false,
            start_dir: Some(Vec3::new(1.0, 0.0, 0.0)),
            approx_tol_3d: 1.0e-3,
            ang_tol_rad: 0.1,
        };
        let e =
            do_point_intersection(&mut fi, &mut solver, &mut cx, &mut points, args).unwrap_err();
        // the base solver cannot evaluate the first point (no surfaces / chunk C6),
        // which the fillet ComputePointValues reports; no dispatch gap any more
        assert!(!matches!(
            e,
            SolidError::Unported {
                unit: "intersect.surface_intersector_p4",
                ..
            }
        ));
        // DoPointIntersection's writes to the first point came back
        assert_eq!(points[0].curve_parameter, -1.0);
        assert_eq!(points[0].point_type, IntersectionPointType::Unknown);
        assert_eq!(points[1].curve_parameter, 0.0);
        assert_eq!(fi.base.base.this_approx_tol_3d, 1.0e-3);
        assert_eq!(fi.base.base.this_ang_tol_rad, 0.1);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
