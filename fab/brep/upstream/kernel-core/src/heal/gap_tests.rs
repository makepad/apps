
    use super::*;
    use crate::curve::line::Line;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::CPoint;
    use crate::surface::curve_bounded_surface::CurveBoundedSurface;

    // A piecewise linear gap with a peak of 10 at t=15, on [10,16].
    fn wr89_curve() -> Curve {
        let points: Vec<_> = [0.0, 0.0, 0.0, 0.0, 0.0, 10.0, 0.0]
            .into_iter()
            .map(|z| CPoint::from_point(Vec3::new(0.0, 0.0, z)))
            .collect();
        Curve::from(
            BSplineCurve::from_data(
                3,
                6,
                8,
                1,
                &points,
                &[10.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 16.0],
            )
            .unwrap(),
        )
    }

    fn assert_wr89_params(f: &GapFunction<'_>, us: &[f64], vs: &[f64]) {
        assert_eq!((f.sample_cnt_u(), f.sample_cnt_v()), (us.len(), vs.len()));
        let expected = vs.iter().flat_map(|&v| us.iter().map(move |&u| (u, v)));
        assert_eq!(f.samples().len(), us.len() * vs.len());
        for (sample, (u, v)) in f.samples().iter().zip(expected) {
            assert!((sample.this_param.x - u).abs() < 1e-12, "{sample:?} u={u}");
            assert!((sample.this_param.y - v).abs() < 1e-12, "{sample:?} v={v}");
        }
    }

    #[test]
    fn wr89_trimmed_curve_finds_the_missed_gap_peak() {
        let curve = wr89_curve();
        let interval = Extent1d::from_raw(14.0, 16.0);
        let k = Kernel::default();
        let mut fixed = GapFunction::crv_pt(1.0, &curve, &interval, Vec3::ZERO, 3);
        let max = *fixed.max_gap_sample(&k, false).unwrap();
        assert_eq!(max.this_param.x, 15.0);
        assert_eq!(max.length(), 10.0);
        assert_wr89_params(&fixed, &[14.0, 14.5, 15.0, 15.5, 16.0], &[0.0]);
        let lengths: Vec<_> = fixed.samples().iter().map(GapSample::length).collect();
        assert_eq!(lengths, [0.0, 5.0, 10.0, 5.0, 0.0]);
        assert_eq!(fixed.samples_state(), SamplesState::Set);
        assert_eq!(fixed.all_normal_gaps(), Some(true));

        let mut stop = GapFunction::crv_pt(1.0, &curve, &interval, Vec3::ZERO, 3);
        let first_big = *stop.max_gap_sample(&k, true).unwrap();
        assert_eq!(first_big.this_param.x, 14.5);
        assert_eq!(first_big.length(), 5.0);
        assert_eq!(stop.samples_state(), SamplesState::UntilBigGap);
    }

    /// Not upstream: a curve/surface gap to a procedural blend is its definition's, each drop
    /// searched on the blend's net and solved on the definition from there ([`blend_drop`]). The round is the cylinder of
    /// radius 2 about (x, 2, 2) between y = 0 and z = 0, so a point 2 + g from that axis
    /// along (0, -1, -1) is g from it, its foot the middle of the arc.
    #[test]
    fn a_gap_to_a_procedural_blend_is_its_definitions_from_the_nets_foot() {
        use crate::surface::procedural_blend::BlendCounts;
        let (k, pb) = crate::surface::extend::test_support::round_blend(1, true);
        let round = Surface::from(pb);
        let at = |x: f64, g: f64| {
            let d = (2.0 + g) / det::sqrt(2.0);
            Point3::new(x, 2.0 - d, 2.0 - d)
        };
        // 1e-4 from the round at x = 1, 3e-4 at x = 9, in between linear in x
        let curve = Curve::from(
            BSplineCurve::create_line_segment(3, at(1.0, 1e-4), at(9.0, 3e-4)).unwrap(),
        );
        let ivl = curve.natural_interval();
        k.blend_counts.set(BlendCounts::default());
        let mut f = GapFunction::crv_srf(1e-3, &curve, &ivl, &round, 20);
        let max = *f.max_gap_sample(&k, false).unwrap();
        assert!((max.length() - 3e-4).abs() < 1e-10, "{max:?}");
        assert_eq!(max.this_param.x, ivl.max());
        assert_eq!(max.drop_type(), GapDropType::Normal);
        for sample in f.samples() {
            let x = curve.evaluate_point(&k, sample.this_param.x).unwrap().x;
            let g = 1e-4 + 2e-4 * (x - 1.0) / 8.0;
            assert!((sample.length() - g).abs() < 1e-10, "{sample:?}: {g}");
        }
        // the net placed the drops' starts; the definition answered them
        let counts = k.blend_counts.get();
        assert!(counts.net_evaluations > 0, "{counts:?}");
        assert!(counts.solves > 0, "{counts:?}");
        // a single drop takes the net's path, not upstream's: its foot is the middle of the
        // arc at x = 5, (5, 2 - sqrt 2, 2 - sqrt 2), 2e-4 from the point 2.0002 from the axis
        let domain = round.natural_uv_domain_with_nurb(&k).unwrap();
        let (found, uv, dist) = blend_drop(&k, &round, at(5.0, 2e-4), &domain, None)
            .unwrap()
            .unwrap();
        assert!(found);
        assert!((dist - 2e-4).abs() < 1e-10, "{dist}");
        let foot = round.evaluate_point(&k, uv).unwrap();
        let mid = Point3::new(5.0, 2.0 - det::sqrt(2.0), 2.0 - det::sqrt(2.0));
        assert!(foot.distance(mid) < 1e-9, "{foot:?}");
        // inside a scope its net answers, the drop is upstream's
        let _net = NetScope::new(&k);
        assert!(blend_drop(&k, &round, at(5.0, 2e-4), &domain, None)
            .unwrap()
            .is_none());
    }

    #[test]
    fn wr89_curve_surface_gap_finds_the_peak_with_the_edge_face_sample_count() {
        let curve = wr89_curve();
        let plane = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
        ));
        let interval = Extent1d::from_raw(14.0, 16.0);
        let k = Kernel::default();
        // CalcMaxEdgeFaceGap uses this gap function with 20 requested samples.
        let mut f = GapFunction::crv_srf(1.0, &curve, &interval, &plane, 20);
        let max = *f.max_gap_sample(&k, false).unwrap();
        assert!((max.length() - 10.0).abs() < 1e-12);
        assert_eq!(max.drop_type(), GapDropType::Normal);
        assert!((max.this_param.x - 15.0).abs() < 1e-12);
        assert_eq!(max.other_pos, Vec3::ZERO);
    }

    #[test]
    fn wr89_curve_samples_include_trim_ends_and_span_centers() {
        let curve = wr89_curve();
        let k = Kernel::default();
        for (interval, count, expected) in [
            ((14.25, 15.75), 3, vec![14.25, 14.625, 15.0, 15.375, 15.75]),
            ((14.0, 15.0), 1, vec![14.0, 14.5, 15.0]),
            (
                (14.0, 16.0),
                8,
                vec![14.0, 14.25, 14.5, 14.75, 15.0, 15.25, 15.5, 15.75, 16.0],
            ),
            ((10.0, 12.0), 3, vec![10.0, 10.5, 11.0, 11.5, 12.0]),
            (
                (14.0 + 1e-10, 16.0 - 1e-10),
                3,
                vec![14.0 + 1e-10, 14.5 + 5e-11, 15.0, 15.5 - 5e-11, 16.0 - 1e-10],
            ),
        ] {
            let interval = Extent1d::from_raw(interval.0, interval.1);
            let mut f = GapFunction::crv_pt(1.0, &curve, &interval, Vec3::ZERO, count);
            f.build_sample_set(&k, false).unwrap();
            assert_wr89_params(&f, &expected, &[0.0]);
            assert_eq!(f.samples().first().unwrap().this_param.x, interval.min());
            assert_eq!(f.samples().last().unwrap().this_param.x, interval.max());
        }
    }

    #[test]
    fn wr89_surface_grid_uses_both_trimmed_knot_ranges() {
        let points: Vec<Vec<_>> = [10.0, 11.0, 13.0, 16.0]
            .into_iter()
            .map(|u| {
                [-4.0, -2.0, 1.0, 2.0]
                    .into_iter()
                    .map(|v| CPoint::from_point(Vec3::new(u, v, 2.0)))
                    .collect()
            })
            .collect();
        let surface = Surface::from(
            BSplineSurface::from_data(
                3,
                3,
                1,
                1,
                5,
                5,
                &points,
                &[10.0, 10.0, 11.0, 13.0, 16.0, 16.0],
                &[-4.0, -4.0, -2.0, 1.0, 2.0, 2.0],
            )
            .unwrap(),
        );
        let domain = Extent2d::from_bounds(11.5, -3.0, 15.0, 1.5);
        let k = Kernel::default();
        let mut f = GapFunction::srf_pt(1.0, &surface, &domain, Vec3::ZERO, 3);
        f.set_sample_cnt(3, 3);
        f.build_sample_set(&k, false).unwrap();
        assert_wr89_params(
            &f,
            &[11.5, 12.25, 13.0, 14.0, 15.0],
            &[-3.0, -2.5, -2.0, -0.5, 1.0, 1.25, 1.5],
        );
        for sample in f.samples() {
            let expected = (sample.this_param.x * sample.this_param.x
                + sample.this_param.y * sample.this_param.y
                + 4.0)
                .sqrt();
            assert!((sample.length() - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn collapsed_gap_domains_sample_curves_and_surfaces_once() {
        let k = Kernel::default();
        let curve = wr89_curve();
        let line = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3));
        for (curve, u, gap) in [(&curve, 14.0, 0.0), (&curve, 14.5, 5.0), (&line, 0.5, 0.5)] {
            for width in [0.0, eff_zero_param() / 2.0] {
                let interval = Extent1d::from_raw(u, u + width);
                let mut f = GapFunction::crv_pt(1.0, curve, &interval, Vec3::ZERO, 3);
                f.build_sample_set(&k, false).unwrap();
                assert_wr89_params(&f, &[u], &[0.0]);
                assert_eq!(f.samples()[0].length(), gap);
            }
        }

        let spline = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::new(1.0, 0.0, 2.0),
                Vec3::new(0.0, 1.0, 2.0),
                Vec3::new(1.0, 1.0, 2.0),
            )
            .unwrap(),
        );
        let bounded = Surface::from(
            CurveBoundedSurface::new(spline.clone(), Vec::new(), Vec::new(), true).unwrap(),
        );
        let plane = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::Z,
        ));
        for surface in [&spline, &bounded, &plane] {
            for width in [0.0, eff_zero_param() / 2.0] {
                for (domain, us, vs) in [
                    (
                        Extent2d::from_bounds(0.5, 0.0, 0.5 + width, 1.0),
                        vec![0.5],
                        vec![0.0, 0.5, 1.0],
                    ),
                    (
                        Extent2d::from_bounds(0.0, 0.5, 1.0, 0.5 + width),
                        vec![0.0, 0.5, 1.0],
                        vec![0.5],
                    ),
                    (
                        Extent2d::from_bounds(0.5, 0.5, 0.5 + width, 0.5 + width),
                        vec![0.5],
                        vec![0.5],
                    ),
                ] {
                    let mut f = GapFunction::srf_pt(1.0, surface, &domain, Vec3::ZERO, 3);
                    f.set_sample_cnt(3, 3);
                    f.build_sample_set(&k, false).unwrap();
                    assert_wr89_params(&f, &us, &vs);
                    for sample in f.samples() {
                        let uv = sample.this_param;
                        assert!(
                            (sample.length() - (uv.x * uv.x + uv.y * uv.y + 4.0).sqrt()).abs()
                                < 1e-12
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_narrow_gap_interval_keeps_the_knot_between_its_ends() {
        let curve = wr89_curve();
        let tol = eff_zero_param();
        let interval = Extent1d::from_raw(15.0 - 0.8 * tol, 15.0 + 0.4 * tol);
        let mut f = GapFunction::crv_pt(1.0, &curve, &interval, Vec3::ZERO, 3);
        f.build_sample_set(&Kernel::default(), false).unwrap();
        assert_wr89_params(
            &f,
            &[
                interval.min(),
                (interval.min() + 15.0) / 2.0,
                15.0,
                (15.0 + interval.max()) / 2.0,
                interval.max(),
            ],
            &[0.0],
        );
        assert_eq!(
            f.max_gap_sample(&Kernel::default(), false)
                .unwrap()
                .length(),
            10.0
        );
    }

    #[test]
    fn a_narrow_gap_interval_keeps_every_interior_knot() {
        let tol = eff_zero_param();
        let peak = 15.0 + 0.1 * tol;
        let points: Vec<_> = [0.0, 0.0, 10.0, 0.0]
            .into_iter()
            .map(|z| CPoint::from_point(Vec3::new(0.0, 0.0, z)))
            .collect();
        let curve = Curve::from(
            BSplineCurve::from_data(3, 3, 5, 1, &points, &[14.0, 14.0, 15.0, peak, 16.0, 16.0])
                .unwrap(),
        );
        let interval = Extent1d::from_raw(15.0 - 0.8 * tol, 15.0 + 0.4 * tol);
        let mut f = GapFunction::crv_pt(1.0, &curve, &interval, Vec3::ZERO, 3);
        f.build_sample_set(&Kernel::default(), false).unwrap();
        assert_wr89_params(
            &f,
            &[
                interval.min(),
                (interval.min() + 15.0) / 2.0,
                15.0,
                (15.0 + peak) / 2.0,
                peak,
                (peak + interval.max()) / 2.0,
                interval.max(),
            ],
            &[0.0],
        );
        assert_eq!(
            f.max_gap_sample(&Kernel::default(), false)
                .unwrap()
                .length(),
            10.0
        );
    }

    #[test]
    fn an_iso_line_keeps_the_gap_peak_at_a_knot() {
        // S(u,v) = (u, v, z(v)); z has its unique peak of 10 at the crease v=1/4.
        let points: Vec<Vec<_>> = [0.0, 1.0]
            .into_iter()
            .map(|u| {
                [(0.0, 0.0), (0.25, 10.0), (1.0, 0.0)]
                    .into_iter()
                    .map(|(v, z)| CPoint::from_point(Vec3::new(u, v, z)))
                    .collect()
            })
            .collect();
        let surface = Surface::from(
            BSplineSurface::from_data(
                1,
                2,
                1,
                1,
                3,
                4,
                &points,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 0.25, 1.0, 1.0],
            )
            .unwrap(),
        );
        let domain = Extent2d::from_bounds(0.5, 0.0, 0.5, 1.0);
        let plane = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::Z,
        ));
        let mut f = GapFunction::srf_srf(1.0, &surface, &domain, &plane, 3, 3);
        f.build_sample_set(&Kernel::default(), false).unwrap();
        assert_wr89_params(&f, &[0.5], &[0.0, 0.125, 0.25, 0.625, 1.0]);
        assert!(
            (f.max_gap_sample(&Kernel::default(), false)
                .unwrap()
                .length()
                - 10.0)
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn invalid_gap_domains_are_refused_for_every_geometry_kind() {
        let k = Kernel::default();
        let spline = wr89_curve();
        let line = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3));
        let surface = wr88_non_bspline_surface(0.0);
        for interval in [
            Extent1d::new(),
            Extent1d::from_raw(1.0, 0.0),
            Extent1d::from_raw(f64::NAN, 1.0),
            Extent1d::from_raw(0.0, f64::INFINITY),
            Extent1d::from_raw(-f64::MAX, f64::MAX),
        ] {
            for curve in [&spline, &line] {
                let mut f = GapFunction::crv_pt(1.0, curve, &interval, Vec3::ZERO, 3);
                assert!(f.build_sample_set(&k, false).is_err(), "{interval:?}");
            }
            for use_v in [false, true] {
                let mut domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
                if use_v {
                    domain.set_v_interval(&interval);
                } else {
                    domain.set_u_interval(&interval);
                }
                let mut f = GapFunction::srf_pt(1.0, &surface, &domain, Vec3::ZERO, 3);
                assert!(f.build_sample_set(&k, false).is_err(), "{domain:?}");
            }
        }
    }

    #[test]
    fn wr89_unsupported_inputs_are_errors() {
        let curve = wr89_curve();
        let k = Kernel::default();
        let interval = curve.natural_interval();
        for (interval, count) in [(interval, 0), (interval, usize::MAX)] {
            let mut f = GapFunction::crv_pt(1.0, &curve, &interval, Vec3::ZERO, count);
            assert!(f.build_sample_set(&k, false).is_err());
        }
    }

    /// Creates a non-B-spline `CurveBoundedSurface` with bilinear basis.
    /// The basis surface interpolates `(0,0,0)` -> `(1,0,0)` -> `(0,1,z_max)` -> `(1,1,z_max)`.
    /// Natural domain is `[0, 1] x [0, 1]`, and `z(u, v) = z_max * v`.
    fn wr88_non_bspline_surface(z_max: f64) -> Surface {
        let basis = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, z_max),
                Point3::new(1.0, 1.0, z_max),
            )
            .unwrap(),
        );
        Surface::from(CurveBoundedSurface::new(basis, Vec::new(), Vec::new(), true).unwrap())
    }

    /// Asserts that all samples in `f` match the Cartesian product of `us` and `vs` in row-major order.
    fn assert_wr88_params(f: &GapFunction<'_>, us: &[f64], vs: &[f64]) {
        assert_eq!((f.sample_cnt_u(), f.sample_cnt_v()), (us.len(), vs.len()));
        let expected = vs.iter().flat_map(|&v| us.iter().map(move |&u| (u, v)));
        assert_eq!(f.samples().len(), us.len() * vs.len());
        for (sample, (u, v)) in f.samples().iter().zip(expected) {
            assert!(
                (sample.this_param.x - u).abs() < 1e-12,
                "u mismatch: sample={sample:?} expected_u={u}"
            );
            assert!(
                (sample.this_param.y - v).abs() < 1e-12,
                "v mismatch: sample={sample:?} expected_v={v}"
            );
        }
    }

    #[test]
    fn wr88_non_bspline_surface_v_stride_normalizes_within_unit_domain() {
        let surface = wr88_non_bspline_surface(0.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let k = Kernel::default();

        // Case A: cu = 5, cv = 4 -> V stride is (jj - cu) / (cv - 1) = 1/3, 2/3
        let mut f1 = GapFunction::srf_pt(1.0, &surface, &domain, Point3::ZERO, 5);
        f1.set_sample_cnt(5, 4);
        f1.build_sample_set(&k, false).unwrap();
        let expected_us1 = [0.0, 0.25, 0.5, 0.75, 1.0];
        let expected_vs1 = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
        assert_wr88_params(&f1, &expected_us1, &expected_vs1);
        for sample in f1.samples() {
            assert!((0.0..=1.0).contains(&sample.this_param.y));
        }

        // Case B: cu = 3, cv = 3 -> V stride is (4 - 3) / 2 = 0.5
        let mut f2 = GapFunction::srf_pt(1.0, &surface, &domain, Point3::ZERO, 3);
        f2.set_sample_cnt(3, 3);
        f2.build_sample_set(&k, false).unwrap();
        let expected_us2 = [0.0, 0.5, 1.0];
        let expected_vs2 = [0.0, 0.5, 1.0];
        assert_wr88_params(&f2, &expected_us2, &expected_vs2);
        for sample in f2.samples() {
            assert!((0.0..=1.0).contains(&sample.this_param.y));
        }
    }

    #[test]
    fn wr88_boundary_conditions_cv_counts_and_cu_independence() {
        let surface = wr88_non_bspline_surface(0.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);

        let k = Kernel::default();

        // Boundary 1: cv = 1 (default from srf_pt, no V stride)
        let mut f = GapFunction::srf_pt(1.0, &surface, &domain, Point3::ZERO, 4);
        f.build_sample_set(&k, false).unwrap();
        assert_wr88_params(&f, &[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0], &[0.0]);

        // Boundary 2: cv = 2 (endpoints only; internal loop does not execute)
        let mut f = GapFunction::srf_pt(1.0, &surface, &domain, Point3::ZERO, 3);
        f.set_sample_cnt(3, 2);
        f.build_sample_set(&k, false).unwrap();
        assert_wr88_params(&f, &[0.0, 0.5, 1.0], &[0.0, 1.0]);

        // Independence of cu: with cv = 4 and cu = 2, 4, 10, the V values are always
        // [0.0, 1/3, 2/3, 1.0].

        for cu in [2, 4, 10] {
            let mut f_opt = GapFunction::srf_pt(1.0, &surface, &domain, Point3::ZERO, cu);
            f_opt.set_sample_cnt(cu, 4);
            f_opt.build_sample_set(&k, false).unwrap();
            let opt_vs: Vec<f64> = (0..4)
                .map(|jj| f_opt.samples()[jj * cu].this_param.y)
                .collect();
            assert_eq!(opt_vs.len(), 4);
            assert!((opt_vs[0] - 0.0).abs() < 1e-12);
            assert!((opt_vs[1] - 1.0 / 3.0).abs() < 1e-12);
            assert!((opt_vs[2] - 2.0 / 3.0).abs() < 1e-12);
            assert!((opt_vs[3] - 1.0).abs() < 1e-12);
        }
    }

    #[test]
    fn wr88_non_unit_domain_and_gap_evaluation() {
        // Bilinear patch where z = 10 * v over [0, 1] x [0, 1].
        // Gap evaluated to origin Point3::ZERO.
        let surface = wr88_non_bspline_surface(10.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);

        // With cu = 5, cv = 3 the interior V is (jj - cu) / (cv - 1) = (6 - 5) / 2 = 0.5.
        // The maximum gap occurs on the boundary at v = 1.0, u = 1.0:
        // Point is (1.0, 1.0, 10.0), length = sqrt(1 + 1 + 100) = sqrt(102) ~ 10.0995.
        let k_opt = Kernel::default();
        let mut f_opt = GapFunction::srf_pt(1.0, &surface, &domain, Point3::ZERO, 5);
        f_opt.set_sample_cnt(5, 3);
        let max_opt = *f_opt.max_gap_sample(&k_opt, false).unwrap();
        assert_eq!(max_opt.this_param.y, 1.0);
        assert!((max_opt.this_pos.z - 10.0).abs() < 1e-12);
        assert!((max_opt.length() - (102.0_f64).sqrt()).abs() < 1e-12);

        // Verify all sample positions have z in [0.0, 10.0]
        for sample in f_opt.samples() {
            assert!((0.0..=10.0).contains(&sample.this_pos.z));
            assert!((0.0..=1.0).contains(&sample.this_param.y));
        }
    }

    #[test]
    fn reset_states() {
        let mut g = EdgeFaceGap::new();
        assert!(!g.is_init());
        g.set_edgeuse(Some(EdgeuseId::from_index(3)));
        g.gap_3d = 1.0;
        assert!(g.is_init());
        g.reset();
        assert_eq!(g, EdgeFaceGap::default());

        let mut e = EdgeEdgeGap::new();
        e.edgeuse0 = Some(EdgeuseId::from_index(0));
        assert!(!e.is_init());
        e.set_edgeuse(Some(EdgeuseId::from_index(1)), 1);
        assert!(e.is_init());
        e.reset();
        assert!(!e.is_init());

        let mut v = VertexFaceGap::new();
        v.vertexuse = Some(VertexuseId::from_index(2));
        assert!(v.is_init());
        v.reset();
        assert_eq!(v, VertexFaceGap::default());

        let mut ve = VertexEdgeGap::new();
        ve.vertexuse = Some(VertexuseId::from_index(1));
        ve.edge_t = 0.5;
        assert!(ve.is_init());
        ve.reset();
        assert_eq!(ve, VertexEdgeGap::default());
    }

    #[test]
    fn ordered_index() {
        let mut a = Vec::new();
        assert_eq!(add_unique_get_ordered_index(&mut a, 1.0), 0);
        assert_eq!(add_unique_get_ordered_index(&mut a, 0.0), 0);
        assert_eq!(add_unique_get_ordered_index(&mut a, 3.0), 2);
        assert_eq!(add_unique_get_ordered_index(&mut a, 2.0), 2);
        assert_eq!(add_unique_get_ordered_index(&mut a, 2.0 + 1e-9), 2);
        assert_eq!(add_unique_get_ordered_index(&mut a, 3.0 - 1e-9), 3);
        assert_eq!(a, vec![0.0, 1.0, 2.0, 3.0]);
        assert_eq!(add_unique_get_ordered_index(&mut a, f64::NAN), 0);
    }

    #[test]
    fn tol_point() {
        let mut s = GapSample::default();
        s.set_canonical(
            Vec3::ZERO,
            0.0,
            0.0,
            Vec3::new(1.0, 0.0, 0.0),
            0.0,
            0.0,
            GapDropType::Normal,
            0.25,
        );
        assert!(!s.is_in_tol());
        assert!((s.tol_point().x - 0.25).abs() < 1e-15);
        assert_eq!(s.length(), 1.0);
        s.set_canonical(
            Vec3::ZERO,
            0.0,
            0.0,
            Vec3::ZERO,
            0.0,
            0.0,
            GapDropType::Normal,
            0.0,
        );
        assert!(s.is_in_tol());
        assert_eq!(s.xsect_tol_3d(), XSECT_TOL_3D);
        assert!(!s.tol_point().is_initialized());
    }

    #[test]
    fn gap_array_tracks_longest_added() {
        let g = |l: f64| {
            Gap::from(VertexEdgeGap {
                gap_3d: l,
                ..VertexEdgeGap::new()
            })
        };
        let mut a = GapArray::new();
        assert_eq!(a.max_gap_length(), 0.0);
        a.add(g(1.0));
        a.add(g(3.0));
        a.add(g(2.0));
        assert_eq!(a.max_gap_index(), Some(1));
        let mut b = GapArray::new();
        b.add(g(0.5));
        b.append(&a);
        assert_eq!(b.len(), 4);
        assert_eq!(b.max_gap_index(), Some(2));
        b.reset();
        assert!(b.is_empty());
        assert!(g(1.0).is_less(&g(2.0)));
        let mut x = g(1.0);
        x.assign(&Gap::from(EdgeFaceGap::new()));
        assert_eq!(x.length(), -UNDEF_DOUBLE);
        assert!(x.is_kind_of(types::GAP) && x.is_kind_of(types::VERTEX_EDGE_GAP));
    }

    #[test]
    fn curve_point_samples() {
        let k = Kernel::default();
        let line = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3));
        let ivl = line.natural_interval();
        let mut f = GapFunction::crv_pt(1e-3, &line, &ivl, Vec3::new(0.0, 1.0, 0.0), 5);
        let max = *f.max_gap_sample(&k, false).unwrap();
        assert_eq!(f.samples_state(), SamplesState::Set);
        assert!(f.samples().len() >= 5);
        assert!(max.length() >= 1.0);
        assert_eq!(f.all_normal_gaps(), Some(true));
    }

    #[test]
    fn vertex_edge_gap_on_a_wire() {
        let mut b = Brep::new();
        let v0 = b.add_vertex(Vec3::new(0.0, 0.0, 1e-3)).unwrap();
        let v1 = b.add_vertex(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let e = b.add_edge(v0, v1).unwrap();
        b.edge_mut(e).unwrap().curve = Some(Curve::from(Line::from_points(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            3,
        )));
        let eu = b
            .add_edgeuse_record(crate::topology::Edgeuse::default())
            .unwrap();
        b.edgeuse_mut(eu).unwrap().edge = Some(e);
        let vu = b
            .add_vertexuse_record(crate::topology::Vertexuse {
                vertex: Some(v0),
                owner: crate::topology::VertexuseOwner::Edgeuse(Some(eu)),
                ..crate::topology::Vertexuse::default()
            })
            .unwrap();
        let k = Kernel::default();
        let g = VertexEdgeGap::with(&k, &mut b, Some(vu), 0.0).unwrap();
        assert!((g.gap_3d - 1e-3).abs() < 1e-15);
        let (p, q) = Gap::from(g).gap_end_points(&k, &mut b).unwrap();
        assert_eq!(p, Vec3::new(0.0, 0.0, 1e-3));
        assert_eq!(q, Vec3::ZERO);
        // a gap record that leaves its edge parameter undefined has one end point
        let open = VertexEdgeGap {
            edge_t: UNDEF_DOUBLE,
            ..g
        };
        let e = Gap::from(open).gap_end_points(&k, &mut b).unwrap_err();
        assert_eq!(e.heal_failure(), Some(&HealFailure::GapWithoutTwoEnds));
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    /// Checks finite append maxima, record order, ties and chained appends.
    #[test]
    fn wr90_default_append_matches_scanned_maximum() {
        /// Builds an input through the ordinary insertion API, without appending.
        fn array(lengths: &[f64]) -> GapArray {
            let mut result = GapArray::new();
            for &length in lengths {
                result.add(Gap::from(VertexEdgeGap {
                    gap_3d: length,
                    ..VertexEdgeGap::new()
                }));
            }
            result
        }
        /// Independently scans stored records rather than trusting their maximum cache.
        fn check(array: &GapArray, expected: &[f64]) {
            let lengths: Vec<_> = (0..array.len())
                .map(|i| array.get(i).unwrap().length())
                .collect();
            assert_eq!(lengths, expected);
            let mut max = None;
            for (index, &length) in lengths.iter().enumerate() {
                assert!(length.is_finite() && length >= 0.0);
                if max.is_none_or(|(_, previous)| length > previous) {
                    max = Some((index, length));
                }
            }
            assert_eq!(array.max_gap_index(), max.map(|(index, _)| index));
            assert_eq!(
                array.max_gap_length(),
                max.map_or(0.0, |(_, length)| length)
            );
        }

        let mut dst = array(&[0.5]);
        let src = array(&[1.0, 3.0, 2.0]);
        dst.append(&src);
        check(&dst, &[0.5, 1.0, 3.0, 2.0]);
        assert_eq!(dst.max_gap_index(), Some(2));
        let mut empty = array(&[]);
        empty.append(&src);
        check(&empty, &[1.0, 3.0, 2.0]);
        dst.append(&array(&[]));
        check(&dst, &[0.5, 1.0, 3.0, 2.0]);
        let mut ties = array(&[0.0, 1e-300, 1e300]);
        ties.append(&array(&[1e300, 0.0]));
        check(&ties, &[0.0, 1e-300, 1e300, 1e300, 0.0]);
        let mut chain_source = array(&[0.0]);
        chain_source.append(&array(&[1e-300, 1e300]));
        let mut chain_target = array(&[1.0]);
        chain_target.append(&chain_source);
        check(&chain_target, &[1.0, 0.0, 1e-300, 1e300]);
    }

    /// Checks preserved float bits and IEEE-comparison selection against an independent fold.
    #[test]
    fn wr90_append_matches_sequential_add_for_all_float_classes() {
        /// Constructs a gap carrying the exact requested length.
        fn gap(length: f64) -> Gap {
            Gap::from(VertexEdgeGap {
                gap_3d: length,
                ..VertexEdgeGap::new()
            })
        }
        /// Builds each source array without depending on append's cached-summary behavior.
        fn array(lengths: &[f64]) -> GapArray {
            let mut array = GapArray::new();
            for &length in lengths {
                array.add(gap(length));
            }
            array
        }
        let cases: &[(&[f64], &[f64])] = &[
            (&[1.0], &[f64::NAN, 3.0]),
            (&[f64::NAN], &[1.0, 3.0]),
            (&[], &[f64::NAN, 3.0]),
            (&[1.0], &[f64::NAN, f64::NAN]),
            (&[f64::NEG_INFINITY], &[f64::NAN, f64::INFINITY, 3.0]),
            (&[f64::INFINITY], &[f64::NEG_INFINITY, f64::INFINITY]),
            (&[-4.0], &[-2.0, -3.0]),
            (&[], &[]),
        ];
        for &(dst, src) in cases {
            let mut actual = array(dst);
            actual.append(&array(src));
            let lengths: Vec<_> = dst.iter().chain(src).copied().collect();
            let expected = lengths.iter().copied().enumerate().fold(
                None,
                |max: Option<(usize, f64)>, (index, length)| match max {
                    None => Some((index, length)),
                    Some((_, current)) if length > current => Some((index, length)),
                    _ => max,
                },
            );
            assert_eq!(actual.len(), lengths.len());
            for (index, length) in lengths.iter().enumerate() {
                assert_eq!(
                    actual.get(index).unwrap().length().to_bits(),
                    length.to_bits()
                );
            }
            assert_eq!(actual.max_gap_index(), expected.map(|(index, _)| index));
            assert_eq!(
                actual.max_gap_length().to_bits(),
                expected.map_or(0.0, |(_, length)| length).to_bits()
            );
        }
    }

    /// Checks that an empty destination takes the appended array's maximum.
    #[test]
    fn wr90_gap_array_append_to_empty_array() {
        let g = |l: f64| {
            Gap::from(VertexEdgeGap {
                gap_3d: l,
                ..VertexEdgeGap::new()
            })
        };
        let mut a = GapArray::new();
        a.add(g(1.0));
        a.add(g(4.0));
        a.add(g(2.0));
        assert_eq!(a.max_gap_index(), Some(1));

        let mut b = GapArray::new();
        b.append(&a);
        assert_eq!(b.len(), 3);
        assert_eq!(b.max_gap_index(), Some(1));
        assert_eq!(b.max_gap_length(), 4.0);
    }

    /// Checks that smaller and equal appended maxima retain the earlier selected gap.
    #[test]
    fn wr90_gap_array_append_smaller_or_equal_retains_existing_max() {
        let g = |l: f64| {
            Gap::from(VertexEdgeGap {
                gap_3d: l,
                ..VertexEdgeGap::new()
            })
        };
        let mut a = GapArray::new();
        a.add(g(10.0));
        a.add(g(5.0));
        assert_eq!(a.max_gap_index(), Some(0));

        // Appending an array with strictly smaller gaps preserves a's max index
        let mut b = GapArray::new();
        b.add(g(2.0));
        b.add(g(8.0));
        b.add(g(3.0));
        a.append(&b);
        assert_eq!(a.len(), 5);
        assert_eq!(a.max_gap_index(), Some(0));
        assert_eq!(a.max_gap_length(), 10.0);

        // Appending an array with an equal max gap preserves existing earlier max index
        let mut c = GapArray::new();
        c.add(g(10.0));
        a.append(&c);
        assert_eq!(a.len(), 6);
        assert_eq!(a.max_gap_index(), Some(0));
        assert_eq!(a.max_gap_length(), 10.0);
    }

    /// Checks that an empty source preserves both populated and empty destinations.
    #[test]
    fn wr90_gap_array_append_empty_array() {
        let g = |l: f64| {
            Gap::from(VertexEdgeGap {
                gap_3d: l,
                ..VertexEdgeGap::new()
            })
        };
        let mut a = GapArray::new();
        a.add(g(1.0));
        a.add(g(2.0));
        assert_eq!(a.max_gap_index(), Some(1));

        let empty = GapArray::new();
        a.append(&empty);
        assert_eq!(a.len(), 2);
        assert_eq!(a.max_gap_index(), Some(1));
        assert_eq!(a.max_gap_length(), 2.0);

        let mut empty_target = GapArray::new();
        empty_target.append(&empty);
        assert!(empty_target.is_empty());
        assert_eq!(empty_target.max_gap_index(), None);
        assert_eq!(empty_target.max_gap_length(), 0.0);
    }

    #[test]
    fn certified_triangle_upper_includes_outward_rounding_and_rejects_nan() {
        let shift = Vec3::new(1.0e6, -2.0e6, 5.0e5);
        let a = Point3::new(0.0, 0.0, 0.0) + shift;
        let b = Point3::new(3.0, 4.0, 0.0) + shift;
        let bound = 1.0e-5;
        let hi = certified_triangle_upper(a, b, bound).unwrap();
        assert!(
            hi > 5.0 + bound && hi < 5.0 + bound + 1.0e-9,
            "certified_triangle_upper = {hi} should strictly exceed 5 + bound in own frame"
        );
        assert!(certified_triangle_upper(a, b, f64::NAN).is_none());
        assert!(certified_triangle_upper(a, b, -1.0).is_none());
        assert!(certified_triangle_upper(a, b, f64::INFINITY).is_none());
    }

    /// A helical band (#22991): a quadratic rail of radius 10, 100 degrees and 0.5 / 3.6 mm of
    /// rise a control point, and the rail moved 0.125 along the axis; its turns lie closer
    /// together than its control net's cells are wide.
    fn helical_band() -> Surface {
        let rail: Vec<Point3> = (0..36)
            .map(|i| {
                let a = f64::from(i) * 100f64.to_radians();
                Point3::new(
                    10.0 * det::cos(a),
                    10.0 * det::sin(a),
                    0.5 * a / std::f64::consts::TAU,
                )
            })
            .collect();
        let rows: Vec<Vec<CPoint>> = [0.0, 0.125]
            .into_iter()
            .map(|w| {
                rail.iter()
                    .map(|p| CPoint::from_point(Point3::new(p.x, p.y, p.z + w)))
                    .collect()
            })
            .collect();
        let v: Vec<f64> = [
            vec![0.0; 3],
            (1..34).map(f64::from).collect(),
            vec![34.0; 3],
        ]
        .concat();
        Surface::from(
            BSplineSurface::from_data(
                1,
                35,
                1,
                2,
                3,
                v.len() - 1,
                &rows,
                &[0.0, 0.0, 1.0, 1.0],
                &v,
            )
            .unwrap(),
        )
    }

    #[test]
    fn a_ruling_of_a_helical_band_has_no_gap_to_it() {
        let k = Kernel::default();
        let s = helical_band();
        for v in [15.0, 16.0, 16.5, 17.3] {
            let a = s.evaluate_point(&k, Point2::new(0.0, v)).unwrap();
            let b = s.evaluate_point(&k, Point2::new(1.0, v)).unwrap();
            let line = Curve::from(Line::from_points(a, b, 3));
            let mut f = GapFunction::crv_srf(1e-5, &line, &line.natural_interval(), &s, 20);
            let gap = f.max_gap_sample(&k, false).unwrap().length();
            assert!(gap < 1e-9, "v {v}: {gap}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
