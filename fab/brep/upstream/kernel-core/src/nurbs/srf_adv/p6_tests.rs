
    use super::*;
    use crate::nurbs::math::NOW;

    fn crv(pts: &[[f64; 3]], p: usize, u: Vec<f64>) -> Curve {
        Curve::new(
            pts.iter()
                .map(|q| CPoint::new(q[0], q[1], q[2], NOW))
                .collect(),
            p,
            u,
        )
        .unwrap()
    }

    fn arc_traj() -> Curve {
        crv(
            &[
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.5],
                [4.0, 2.0, 1.0],
                [5.0, 5.0, 1.5],
            ],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
    }

    fn section() -> Curve {
        crv(
            &[[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
    }

    #[test]
    fn sweep_along_curve_interpolates_the_sections() {
        let t = arc_traj();
        let c = section();
        let s = create_sweep_scale(
            &t,
            &c,
            Vec3::Z,
            &SweepScaleOptions {
                e: 1e-2,
                ..SweepScaleOptions::default()
            },
        )
        .unwrap();
        // Swept in v: the first row of the net is the placed cross section.
        let (p, _) = s.degrees();
        assert_eq!(p, 2);
        let p0 = s.cpt(0, 0).unwrap().to_euclid();
        assert!(p0.length().is_finite());
    }

    /// A piece along which the profile's end stays put (a horn bend: profile radius equal
    /// to the bend's, its seam on the bend's centre) is skinned at the path's parameters,
    /// including a nonzero origin and a nonunit range; any other piece keeps the chord-length
    /// parameters of G1 skinning. Either way the certificate compares the right points.
    #[test]
    fn only_a_fixed_profile_end_skins_at_the_path_parameter() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::geom::extent1d::Extent1d;
        use crate::math::Point2;
        use crate::nurbs::b_spline_curve::{BSplineCurve, NurbCircleParam};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::procedural_sweep::ProceduralSweep;

        let mut path = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::IDENTITY,
            10.0,
            0.0,
            90.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        path.edit_parameterization(&Extent1d::from_min_max(3.0, 11.0))
            .unwrap();
        // A circle of the bend's radius passes through the bend's centre (the origin);
        // only a seam there leaves the profile's end in place. Which seam that is follows
        // from the sweep's start frame, so read it from the net's own corners.
        let mut horns = 0;
        for (radius, start) in [
            (0.75, 0.0),
            (10.0, 0.0),
            (10.0, -90.0),
            (10.0, -180.0),
            (10.0, -270.0),
        ] {
            let profile = BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::new(Vec3::ZERO, Vec3::Y, Vec3::Z),
                radius,
                start,
                start + 360.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap();
            let (net, trace) = BSplineSurface::create_sweep_surface_traced(
                &profile, &path, None, false, 1e-6, None, None,
            )
            .unwrap();
            let trace = trace.unwrap();
            let domain = net.natural_uv_domain();
            let horn = [domain.min().x, domain.max().x].iter().all(|&u| {
                net.evaluate_point(Point2::new(u, domain.min().y))
                    .unwrap()
                    .length()
                    <= 1e-9
            });
            assert_eq!(trace.path_parameters, vec![horn]);
            if radius > 1.0 && !horn {
                // the profile's interior meets the centre: a pole the face builder splits at
                continue;
            }
            horns += usize::from(horn);
            let definition = ProceduralSweep::create_path(&profile, &path, &trace, &net).unwrap();
            let motion = definition.path().unwrap();
            if horn {
                assert_eq!(domain.u_interval(), path.natural_interval());
                assert!(motion.nodes().iter().all(|&(v, t)| v == t));
            } else {
                assert_eq!(domain.u_interval(), Extent1d::from_min_max(0.0, 1.0));
            }
            let mut radial_error = 0.0_f64;
            let mut definition_error = 0.0_f64;
            for i in 0..32 {
                let fraction = (f64::from(i) + 0.31) / 32.0;
                let t = path.natural_interval().evaluate(fraction);
                let u = domain.u_interval().evaluate(fraction);
                for j in 0..16 {
                    let v = profile
                        .natural_interval()
                        .evaluate((f64::from(j) + 0.27) / 16.0);
                    let point = net.evaluate_point(Point2::new(u, v)).unwrap();
                    if horn {
                        let center = path.evaluate_point(t).unwrap();
                        radial_error = radial_error.max((point.distance(center) - radius).abs());
                    }
                    definition_error = definition_error.max(
                        point.distance(
                            definition
                                .evaluate_definition_point(Point2::new(u, v))
                                .unwrap(),
                        ),
                    );
                }
            }
            assert!(radial_error < 2e-5 * radius, "{radial_error}");
            assert!(definition_error <= definition.bound(), "{definition_error}");
        }
        assert_eq!(horns, 1);
    }

    #[test]
    fn linear_trajectory_gives_ruled_surface() {
        let t = crv(
            &[[0.0, 0.0, 0.0], [0.0, 0.0, 5.0]],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        );
        let c = section();
        let s = create_sweep_scale(
            &t,
            &c,
            Vec3::X,
            &SweepScaleOptions {
                deg: 1,
                dir: Direction::U,
                ..SweepScaleOptions::default()
            },
        )
        .unwrap();
        // Swapped: u is the sweep direction, linear.
        assert_eq!(s.degrees(), (1, 2));
    }

    #[test]
    fn bent_linear_trajectory_is_rejected() {
        let t = crv(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        );
        let r = create_sweep_scale(&t, &section(), Vec3::Z, &SweepScaleOptions::default());
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::BentLinearTrajectory))
        ));
    }

    fn triangle() -> Vec<Curve> {
        let p = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [2.0, 3.5, 0.0]];
        (0..3)
            .map(|i| {
                let a = p[i];
                let b = p[(i + 1) % 3];
                let m = [
                    0.5 * (a[0] + b[0]),
                    0.5 * (a[1] + b[1]),
                    0.5 * (a[2] + b[2]) + 0.3,
                ];
                crv(&[a, m, b], 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
            })
            .collect()
    }

    #[test]
    fn fills_a_three_sided_hole() {
        let mut cur = triangle();
        let f = fill_n_sided_hole(&mut cur, None, 1.0, None).unwrap();
        assert_eq!(f.surfaces.len(), 3);
        assert!((f.normal.length() - 1.0).abs() < 1e-12);
        for s in &f.surfaces {
            let (p, q) = s.degrees();
            assert!(p >= 3 && q >= 3);
        }
    }

    #[test]
    fn too_few_or_open_boundaries_are_rejected() {
        let mut two: Vec<Curve> = triangle().into_iter().take(2).collect();
        assert!(fill_n_sided_hole(&mut two, None, 1.0, None).is_err());
        let mut cur = triangle();
        cur[1] = crv(
            &[[4.0, 0.5, 0.0], [3.0, 2.0, 0.0], [2.0, 3.5, 0.0]],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let r = fill_n_sided_hole(&mut cur, None, 1.0, None);
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn absurd_degrees_are_errors() {
        // fuzz (nlib.srf_adv_p6 fuzz00016, fuzz00101): degrees of i64::MAX reached the
        // curve tools and the cross tangent sampling.
        let t = arc_traj();
        let c = section();
        let opts = SweepScaleOptions {
            e: 1e-2,
            deg: i64::MAX as usize,
            ..SweepScaleOptions::default()
        };
        assert!(create_sweep_scale(&t, &c, Vec3::Z, &opts).is_err());
        let bad = Curve::new(c.cpts().to_vec(), i64::MAX as usize, c.knots().to_vec()).unwrap();
        let opts = SweepScaleOptions {
            e: 1e-2,
            ..SweepScaleOptions::default()
        };
        assert!(create_sweep_scale(&t, &bad, Vec3::Z, &opts).is_err());
        assert!(create_sweep_scale(&bad, &c, Vec3::Z, &opts).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
