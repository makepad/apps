
    use super::*;
    use crate::math::EFF_ZERO;
    use crate::surface::cone::Cone;
    use crate::surface::offset_surface::OffsetSurface;

    fn kernel() -> Kernel {
        Kernel::default()
    }

    fn bilinear() -> BSplineSurface {
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.2),
            Point3::new(1.0, 0.0, 0.1),
            Point3::new(1.0, 1.0, 0.0),
        ];
        BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap()
    }

    #[test]
    fn copies_b_splines_when_asked() {
        let k = kernel();
        let s = Surface::from(bilinear());
        let r = s.approximate_surface(&k, 1e-3, 3, true).unwrap();
        assert_eq!(r.achieved_tol, 0.0);
        assert!(r.surface.is_some());
    }

    #[test]
    fn approximates_a_b_spline_exactly() {
        // a bilinear patch elevated to bicubic is reproduced by its Hermite data
        let k = kernel();
        let s = Surface::from(bilinear());
        let r = s.approximate_surface(&k, 1e-6, 3, false).unwrap();
        assert!(
            r.achieved_tol >= 0.0 && r.achieved_tol < 1e-12,
            "{}",
            r.achieved_tol
        );
        assert!(r.surface.is_some());
    }

    #[test]
    fn approximates_an_offset_quarter_cylinder() {
        // issue #1441: the offset of a quarter cylinder of radius 5
        let k = kernel();
        let cyl = Surface::from(Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            5.0,
            0.0,
            90.0,
            10.0,
            false,
            false,
            false,
        ));
        let off = Surface::from(OffsetSurface::new(&k, 2.0, cyl, true, 0).unwrap());
        let tol = 1e-3;
        let r = off.approximate_surface(&k, tol, 3, false).unwrap();
        assert!(r.failure.is_none());
        assert!(
            r.achieved_tol >= 0.0 && r.achieved_tol <= tol,
            "{}",
            r.achieved_tol
        );
        let s = r.surface.unwrap();
        let uv = off.natural_uv_domain_with_nurb(&k).unwrap().mid();
        let p = s.evaluate_point(&k, uv).unwrap();
        let q = off.evaluate_point(&k, uv).unwrap();
        assert!(p.distance(q) <= 2.0 * tol, "{}", p.distance(q));
    }

    #[test]
    fn a_rational_offset_fit_converts_weights_once_per_round() {
        let k = kernel();
        let cylinder = Surface::from(Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            4.0,
            0.0,
            60.0,
            8.0,
            false,
            false,
            false,
        ));
        let offset = Surface::from(OffsetSurface::new(&k, 0.2, cylinder, true, 0).unwrap());
        let tolerance = 1e-3;
        let subdivision_level = 3;
        let fit = offset
            .approximate_surface(&k, tolerance, subdivision_level, false)
            .unwrap();
        assert!(fit.failure.is_none());
        assert!(
            (0.0..=tolerance).contains(&fit.achieved_tol),
            "{}",
            fit.achieved_tol
        );
        let surface = fit.surface.unwrap();
        let SurfaceKind::BSpline(spline) = surface.kind() else {
            panic!("expected a B-spline fit");
        };
        assert!(spline.is_rational());
        let net = spline.control_point_net().unwrap();
        assert!(net.u_count >= 4 && net.v_count >= 4);
        assert_eq!(net.points.len(), net.u_count * net.v_count);
        assert_eq!(net.weights.len(), net.points.len());
        assert!(net
            .weights
            .iter()
            .all(|&weight| (weight - 1.0).abs() <= EFF_ZERO));

        let domain = offset.natural_uv_domain_with_nurb(&k).unwrap();
        for (u, v) in [(0.15, 0.8), (0.50, 0.5), (0.85, 0.2)] {
            let uv = domain.evaluate(u, v);
            let fitted = surface.evaluate_point(&k, uv).unwrap();
            let exact = offset.evaluate_point(&k, uv).unwrap();
            let distance = fitted.distance(exact);
            let radius = Point3::new(fitted.x, fitted.y, 0.0).length();
            assert!(distance <= 2.0 * tolerance, "{uv:?}: {distance}");
            assert!((radius - 4.2).abs() <= tolerance, "{uv:?}: {radius}");
        }

        // Two rounds per subdivision level, plus the initial u and v rounds.
        let max_rounds = 2 * subdivision_level as u64 + 2;
        let rounds = k.work_counters.rational_surface_approximation_rounds();
        assert!(rounds > 0 && rounds <= max_rounds, "{rounds} rounds");
        assert_eq!(k.work_counters.surface_control_net_weight_passes(), rounds);
    }

    /// Issue #1501 (WR-573): the offset 0.5 of a sheet on a cubic wave of 6 control
    /// points with simple inner knots (0 0 0 0 1/3 2/3 1 1 1 1), extruded 10 along y.
    fn offset_wave() -> Surface {
        let xz = [
            (0.0, 0.0),
            (2.0, 0.4),
            (4.0, -0.4),
            (6.0, 0.4),
            (8.0, -0.4),
            (10.0, 0.0),
        ];
        let pts: Vec<Point3> = xz
            .iter()
            .flat_map(|&(x, z)| [Point3::new(x, 0.0, z), Point3::new(x, 10.0, z)])
            .collect();
        let wave = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 3,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[4, 1, 1, 4],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        let k = kernel();
        Surface::from(OffsetSurface::new(&k, 0.5, Surface::from(wave), true, 0).unwrap())
    }

    #[test]
    fn wr726_every_row_checked_keeps_the_fit_within_the_tolerance() {
        // WR-573: the starter's simple inner knots are raised to full multiplicity, so
        // its patches stay on its control net and a surface comes back (upstream:
        // success with no surface). #2507 (WR-726): upstream accepts the pass at
        // 1.62e-3 for 1e-3 because only its last row is within `tol`; with every row
        // checked it is subdivided further
        let k = kernel();
        let off = offset_wave();
        let tol = 1e-3;
        let r = off.approximate_surface(&k, tol, 3, false).unwrap();
        let s = r.surface.unwrap();
        // pinned (the kernel is deterministic): a finer pass than the 1.62e-3 one
        let want = 0.000_918_397_590_365_747_8;
        assert!(
            (r.achieved_tol - want).abs() <= 1e-12 * want,
            "{}",
            r.achieved_tol
        );
        assert!(r.achieved_tol <= tol);
        let SurfaceKind::BSpline(b) = s.kind() else {
            panic!("not a B-spline");
        };
        assert_eq!(b.number_control_points(SurfParamType::U), 13);
        assert_eq!(b.number_control_points(SurfParamType::V), 4);
        let dom = off.natural_uv_domain_with_nurb(&k).unwrap();
        for (fu, fv) in [(0.1, 0.2), (0.5, 0.5), (0.83, 0.9)] {
            let uv = dom.evaluate(fu, fv);
            let p = s.evaluate_point(&k, uv).unwrap();
            let q = off.evaluate_point(&k, uv).unwrap();
            assert!(p.distance(q) <= 2.0 * tol, "{fu} {fv}: {}", p.distance(q));
        }
    }

    #[test]
    fn wr726_every_row_checked_refuses_when_the_last_subdivision_misses() {
        // subdivision level 0 (one pass in each direction) leaves the fit outside
        // `tol`: a failure the caller sees, with the achieved tolerance of the last
        // pass, above `tol`
        let k = kernel();
        let tol = 1e-3;
        let r = offset_wave()
            .approximate_surface_ignoring_status(&k, tol, 0, false)
            .unwrap();
        assert!(r.surface.is_none());
        assert_eq!(
            r.failure,
            Some(SolidError::surface(
                OP_APPROX,
                SurfaceFailure::ApproximationNotConverged {
                    achieved: r.achieved_tol,
                    tolerance: tol,
                }
            ))
        );
        assert!(r.achieved_tol > tol, "{}", r.achieved_tol);
    }

    #[test]
    fn a_starter_given_with_simple_end_knots_is_clamped_and_fits() {
        // a cubic whose end knots are simple too (0 1 .. 7, 4 control points): its NURB
        // is clamped to the valid span [3, 4], so with its inner knots raised to full
        // multiplicity its net has three points per span and one more, and no Bezier
        // patch runs past it (the overrun check is a guard)
        let pts: Vec<Point3> = (0..4)
            .flat_map(|i| {
                let x = f64::from(i);
                [
                    Point3::new(x, 0.0, 0.1 * x * x),
                    Point3::new(x, 1.0, 0.1 * x * x),
                ]
            })
            .collect();
        let s = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 3,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[1; 8],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        let r = Surface::from(s)
            .approximate_surface(&kernel(), 1e-3, 3, false)
            .unwrap();
        // the cubic is reproduced by its Hermite data
        assert!(r.achieved_tol < 1e-12, "{}", r.achieved_tol);
        let s = r.surface.unwrap();
        let SurfaceKind::BSpline(b) = s.kind() else {
            panic!("not a B-spline");
        };
        assert_eq!(b.number_control_points(SurfParamType::U), 4);
    }

    #[test]
    fn degree_elevate_and_insert_keep_the_shape() {
        let mut s = bilinear();
        let before = s.evaluate_point(Point2::new(0.3, 0.7)).unwrap();
        s.degree_elevate(SurfParamType::U, 3).unwrap();
        s.degree_elevate(SurfParamType::V, 3).unwrap();
        assert_eq!(s.degree(SurfParamType::U), 3);
        s.insert_knots(SurfParamType::U, &[0.5, 0.5, 0.5]).unwrap();
        assert_eq!(s.number_control_points(SurfParamType::U), 7);
        let after = s.evaluate_point(Point2::new(0.3, 0.7)).unwrap();
        assert!(before.distance(after) < 1e-12);
        s.remove_knots(1e-9, true, true, None, None).unwrap();
        assert_eq!(s.number_control_points(SurfParamType::U), 4);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
