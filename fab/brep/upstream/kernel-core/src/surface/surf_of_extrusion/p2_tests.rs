
    use super::*;
    use crate::curve::line::Line;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::topology::database_io::DatabaseReader;

    fn k() -> Kernel {
        Kernel::default()
    }

    /// A quarter-circle-like quadratic B-spline in the XY plane.
    fn arc_gen() -> Curve {
        let pw = vec![
            CPoint::new(1.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
            CPoint::new(0.0, 1.0, 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    fn extrusion() -> SurfOfExtrusion {
        let k = k();
        SurfOfExtrusion::create_canonical(&k, arc_gen(), Vec3::new(0.0, 0.0, 2.0)).unwrap()
    }

    #[test]
    fn surface_wrapped_cone_takes_the_cone_special_case() {
        let k = k();
        // a line along X swept along Z, against a vertical SmCone_TYPE cylinder shape
        let pw = vec![
            CPoint::new(-2.0, 0.0, 0.0, NOW),
            CPoint::new(2.0, 0.0, 0.0, NOW),
        ];
        let line = NurbCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let s = SurfOfExtrusion::create_canonical(
            &k,
            Curve::from(BSplineCurve::from_nurb(line, 3, false)),
            Vec3::new(0.0, 0.0, 2.0),
        )
        .unwrap();
        let cone =
            Cone::create_canonical(&k, &Axis2Placement::IDENTITY, 1.0, 1.0, 3.0, false, false)
                .unwrap();
        assert_eq!(cone.type_code(), CONE_TYPE);
        let wrapped = Surface::from(cone.clone());
        let d = s.base().natural_uv_domain();
        let od = cone.rev().base().natural_uv_domain();
        let run = |target| {
            s.global_surface_intersect(&k, &d, target, &od, [true, true], None, None)
                .unwrap()
        };
        let direct = run(IntersectTarget::Cone(&cone));
        let via_surface = run(IntersectTarget::Surface(&wrapped));
        // the direct cone takes the special case: curves, no UV curves (NULL upstream)
        assert!(!direct.curves_3d.is_empty());
        assert!(direct.surface1_uv_curves.iter().all(Option::is_none));
        // upstream switches on the other surface's type (SmSurfOfExtrusion.cpp:1677-1695
        // at c9c5979: SmPlane_TYPE, SmCone_TYPE, SmSurfOfExtrusion_TYPE), so the wrapped
        // cone takes the same special case
        assert_eq!(direct.curves_3d.len(), via_surface.curves_3d.len());
        assert_eq!(direct.curve_types, via_surface.curve_types);
        let none = |r: &ExtrusionIntersection| {
            r.surface1_uv_curves
                .iter()
                .map(Option::is_none)
                .collect::<Vec<_>>()
        };
        assert_eq!(none(&direct), none(&via_surface));
    }

    #[test]
    fn nurb_of_an_extrusion_is_recognised() {
        let k = k();
        let s = extrusion();
        let mut found = SurfOfExtrusion::is_nurb_surface_surf_of_extrusion(&k, s.base(), 1.0)
            .unwrap()
            .unwrap();
        // (the domains already agree: Reparameterize leaves the NURB to be made)
        assert!(found.base().gw_nurb().is_none());
        found.make_nurb(&k).unwrap();
        let p = found.base().evaluate_point(Point2::new(0.5, 0.25)).unwrap();
        let q = s.base().evaluate_point(Point2::new(0.5, 0.25)).unwrap();
        assert!(p.distance(q) < 1e-12);
    }

    #[test]
    fn plane_parallel_to_the_extrusion_gives_directrices() {
        let k = k();
        let s = extrusion();
        // the plane x = 0.5 (normal along X) cuts the arc once
        let plane = Plane::from_normal(Point3::new(0.5, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        let mut plane = plane;
        plane.make_nurb().unwrap();
        let r = s
            .intersect_with_plane(
                &k,
                &s.base().natural_uv_domain(),
                &plane,
                &plane.natural_uv_domain(),
                None,
            )
            .unwrap();
        assert!(!r.needs_more_intersections);
        assert_eq!(r.curves_3d.len(), 1);
        assert_eq!(r.curve_types, vec![TsectCurveType::Crossing]);
        assert_eq!(r.deviations.len(), r.curves_3d.len());
        for (curve, &deviation) in r.curves_3d.iter().zip(&r.deviations) {
            assert!(deviation <= EFF_ZERO_SQRT);
            let net = gen_base(curve).unwrap().canonical().unwrap();
            assert_eq!(net.degree, 1);
            for p in net.control_points {
                assert!((p.x - 0.5).abs() <= deviation);
            }
        }
    }

    /// A directrix at plane u = 0 misses a caller domain beginning at u = 0.25.
    /// When it is included, the caller's v bounds clip its endpoints as well.
    #[test]
    fn parallel_directrix_respects_the_requested_plane_domain() {
        let k = k();
        let surfaces = [
            line_extrusion(&k),
            swept(
                &k,
                &[(0.0, 1.0, 0.0), (0.5, -1.0, 0.0), (1.0, 1.0, 0.0)],
                Some(1.0),
                Vec3::Z,
            ),
        ];
        let natural = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(0.5, 0.0, 0.0),
            Vec3::Y,
            Vec3::Z,
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &natural,
        );
        for s in surfaces {
            for (umin, expected) in [(0.25, 0), (-0.25, 1)] {
                let domain = Extent2d::from_bounds(umin, 0.25, 1.0, 0.75);
                let r = s
                    .intersect_with_plane(&k, &s.base().natural_uv_domain(), &plane, &domain, None)
                    .unwrap();
                assert!(!r.needs_more_intersections);
                assert_eq!(r.curves_3d.len(), expected);
                for curve in &r.curves_3d {
                    let points = gen_base(curve).unwrap().canonical().unwrap();
                    let mut heights: Vec<f64> = points
                        .control_points
                        .iter()
                        .map(|p| {
                            assert!((p.x - 0.5).abs() < 1e-12);
                            assert!(p.y.abs() < 1e-12);
                            p.z
                        })
                        .collect();
                    heights.sort_by(f64::total_cmp);
                    assert_eq!(heights.len(), 2);
                    // The directrix is built at the infinite marker endpoints before
                    // clipping, so allow their interpolation's rounding error.
                    let roundoff = gamma(16) * crate::math::INFINITE_PARAMETER;
                    assert!((heights[0] - 0.25).abs() <= roundoff);
                    assert!((heights[1] - 0.75).abs() <= roundoff);
                }
            }
        }
    }

    /// A rotated parabolic cylinder has a plane crossing at s ~= 3.38834,
    /// for every v in [0,1]. A failed zero-tolerance trace must not claim empty.
    #[test]
    fn zero_tolerance_plane_fallback_does_not_claim_empty() {
        let k = k();
        let interval = Extent1d::from_min_max(0.8356207714308481, 4.420145634594439);
        let generator = crate::curve::parabola::Parabola::new(
            Point3::ZERO,
            Vec3::new(-0.5222483795623447, -0.5164133560594942, 0.6786559332444352),
            Vec3::new(0.7920279342718203, -0.588734748734649, 0.16150277695898263),
            interval,
            0.23681154935845689,
            3,
        );
        let domain = Extent2d::from_bounds(interval.min(), 0.0, interval.max(), 1.0);
        let mut s = SurfOfExtrusion::new(
            &k,
            Curve::from(generator),
            Point3::ZERO,
            Vec3::new(
                -0.3291151918968259,
                -0.6473691290951337,
                -0.7458712366999675,
            ),
            domain,
            false,
        )
        .unwrap();
        s.make_nurb(&k).unwrap();
        let plane = Plane::from_normal(
            Point3::new(-0.3132374718803482, -2.289191366692601, 2.0336234358415344),
            Vec3::new(-0.4900887030536102, -0.539591788730856, 0.6845829129283505),
        );
        let od = plane.natural_uv_domain();
        let d = s.base().natural_uv_domain();
        // Endpoint signs hold at both sweep ends; affine dependence on v keeps
        // them opposite throughout [0,1], so continuity proves a root in every slice.
        let n = plane.position().z_axis();
        let o = plane.position().origin();
        for v in [0.0, 1.0] {
            let low = s
                .evaluate_step_point(&k, Point2::new(interval.min(), v))
                .unwrap();
            let high = s
                .evaluate_step_point(&k, Point2::new(interval.max(), v))
                .unwrap();
            assert!(n.dot(low - o) < -2.0);
            assert!(n.dot(high - o) > 1.0);
        }
        let special = s
            .intersect_with_plane(&k, &d, &plane, &od, Some(0.0))
            .unwrap();
        assert!(special.needs_more_intersections);
        let wrapped_plane = Surface::from(plane.clone());
        let check_error = |error: SolidError| {
            assert_eq!(error.operation(), OP_GLOBAL);
            assert!(matches!(
                error.surface_failure(),
                Some(SurfaceFailure::Defect { why })
                    if why.contains("end signs prove it crosses the plane")
            ));
            assert!(error.is_defect());
        };
        for target in [
            IntersectTarget::Plane(&plane),
            IntersectTarget::Surface(&wrapped_plane),
        ] {
            match s.global_surface_intersect(&k, &d, target, &od, [true, true], Some(0.0), None) {
                Ok(result) => assert!(
                    !result.curves_3d.is_empty(),
                    "a crossing is not an empty intersection"
                ),
                Err(error) => check_error(error),
            }
        }
        // A disjoint plane still gives a successful empty result at zero tolerance.
        let missed = Plane::from_normal(o + 100.0 * n, n);
        let empty = s
            .global_surface_intersect(
                &k,
                &d,
                IntersectTarget::Plane(&missed),
                &missed.natural_uv_domain(),
                [true, true],
                Some(0.0),
                None,
            )
            .unwrap();
        assert!(empty.curves_3d.is_empty());
        let wrapped_s = Surface::from(s);
        match wrapped_s.global_surface_intersect(
            &k,
            &d,
            &wrapped_plane,
            &od,
            [true, true],
            Some(0.0),
            None,
        ) {
            Ok(result) => assert!(
                !result.curves_3d.is_empty(),
                "surface dispatch must retain the unresolved result"
            ),
            Err(error) => check_error(error),
        }
    }

    /// Opposite endpoint signs may jump across the plane at a full-multiplicity knot.
    #[test]
    fn discontinuous_generator_does_not_certify_a_plane_crossing() {
        // Each linear piece has constant x=-1 or x=1, so neither meets x=0.
        let net = NurbCurve::new(
            vec![
                CPoint::new(-1.0, 0.0, 0.0, NOW),
                CPoint::new(-1.0, 1.0, 0.0, NOW),
                CPoint::new(1.0, 2.0, 0.0, NOW),
                CPoint::new(1.0, 3.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0, 2.0, 2.0],
        )
        .unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(net, 3, false));
        let plane = Plane::from_normal(Point3::ZERO, Vec3::X);
        assert!(!generator_crosses_plane(
            &curve,
            Vec3::Z,
            &plane,
            &plane.natural_uv_domain()
        ));
    }

    /// Two generator roots sweep the same line where z = 0 meets x = 0.
    /// The intersection is their union, a single segment along the Y axis.
    #[test]
    fn parallel_coplanar_sweep_intersection_is_not_duplicated() {
        let k = k();
        for (finite, drift) in [(false, 0.0), (true, 0.0), (true, det::powi(2.0_f64, -44))] {
            let mut s = swept(
                &k,
                &[(-1.0, -1.0, 0.0), (1.0, 0.0, 0.0), (-1.0, 1.0, 0.0)],
                None,
                Vec3::new(drift, if finite { 2.0 } else { 1.0 }, 0.0),
            );
            if finite {
                s.trim_with_domain(&k, &Extent2d::from_bounds(0.0, 0.0, 2.0, 1.0))
                    .unwrap();
            }
            let bound = if finite { 3.0 } else { 2.0 };
            let domain = Extent2d::from_bounds(-bound, -1.0, bound, 1.0);
            let plane = Plane::new(
                Point3::ZERO,
                Vec3::Y,
                Vec3::Z,
                crate::geom::vector2d::Vec2::new(1.0, 1.0),
                &domain,
            );
            let r = s
                .intersect_with_plane(&k, &s.base().natural_uv_domain(), &plane, &domain, None)
                .unwrap();
            assert!(!r.needs_more_intersections);
            assert!(!r.curves_3d.is_empty());
            assert!(r.curve_types.iter().all(|&t| t == TsectCurveType::Crossing));
            // This classification route also retains the full sweep-drift bound.
            assert!(r.deviations.iter().all(|&d| d >= drift));
            let mut intervals: Vec<_> = r
                .curves_3d
                .iter()
                .map(|curve| {
                    let interval = curve.natural_interval();
                    let a = curve.evaluate_point(&k, interval.min()).unwrap();
                    let b = curve.evaluate_point(&k, interval.max()).unwrap();
                    assert!(a.x.abs() < 1e-9 && a.z.abs() < 1e-9);
                    assert!(b.x.abs() < 1e-9 && b.z.abs() < 1e-9);
                    (a.y.min(b.y), a.y.max(b.y))
                })
                .collect();
            intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
            // In the finite case, [-0.5, 1.5] union [0.5, 2.5] is [-0.5, 2.5].
            let (start, finish) = if finite { (-0.5, 2.5) } else { (-2.0, 2.0) };
            let mut end = start;
            for (lo, hi) in intervals {
                // Adjacent pieces may partition the answer, but never overlap.
                assert!((lo - end).abs() < 1e-9);
                assert!(hi > lo);
                end = hi;
            }
            assert!((end - finish).abs() < 1e-9);
        }
    }

    /// Caller NURB sweep bounds must be converted before testing STEP fibers.
    #[test]
    fn parallel_coplanar_sweep_respects_reparameterized_source_domain() {
        let k = k();
        let drift = det::powi(2.0_f64, -44);
        let mut s = swept(
            &k,
            &[(-1.0, -1.0, 0.0), (1.0, 0.0, 0.0), (-1.0, 1.0, 0.0)],
            None,
            Vec3::new(drift, 2.0, 0.0),
        );
        s.trim_with_domain(&k, &Extent2d::from_bounds(0.0, 0.0, 2.0, 1.0))
            .unwrap();
        s.reparameterize(&k, &Extent2d::from_bounds(0.0, 10.0, 2.0, 20.0))
            .unwrap();
        let source_domain = Extent2d::from_bounds(0.0, 11.0, 2.0, 12.0);
        let domain = Extent2d::from_bounds(-3.0, -1.0, 3.0, 1.0);
        let plane = Plane::new(
            Point3::ZERO,
            Vec3::Y,
            Vec3::Z,
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &domain,
        );
        let bound = s
            .plane_sweep_displacement(&k, &source_domain, Vec3::X)
            .unwrap();
        assert!(bound >= drift && bound <= drift * (1.0 + 1e-10));
        let r = s
            .intersect_with_plane(&k, &source_domain, &plane, &domain, None)
            .unwrap();
        assert!(!r.needs_more_intersections);
        let mut intervals: Vec<_> = r
            .curves_3d
            .iter()
            .map(|curve| {
                let interval = curve.natural_interval();
                let a = curve.evaluate_point(&k, interval.min()).unwrap().y;
                let b = curve.evaluate_point(&k, interval.max()).unwrap().y;
                (a.min(b), a.max(b))
            })
            .collect();
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(intervals.len(), 2);
        // v=[.1,.2] sweeps roots y=-.5,+.5 by [.2,.4].
        for (actual, expected) in intervals.iter().zip([(-0.3, -0.1), (0.7, 0.9)]) {
            assert!((actual.0 - expected.0).abs() < 1e-9, "{intervals:?}");
            assert!((actual.1 - expected.1).abs() < 1e-9, "{intervals:?}");
        }
    }

    #[test]
    fn parallel_flat_generator_range_declines_without_partial_coverage() {
        let k = k();
        let s = swept(
            &k,
            &[
                (-1.0, 0.0, 0.0),
                (0.0, 0.0, 0.0),
                (0.0, 10.0, 0.0),
                (1.0, 10.0, 0.0),
            ],
            None,
            Vec3::Y,
        );
        let plane = Plane::from_normal(Point3::ZERO, Vec3::X);
        let result = s
            .intersect_with_plane(
                &k,
                &Extent2d::from_bounds(0.0, 0.0, 3.0, 1.0),
                &plane,
                &plane.natural_uv_domain(),
                None,
            )
            .unwrap();
        // The complete coincident generator span sweeps Y=[0,11]. Keeping
        // only either endpoint's fiber would lose its middle.
        assert!(result.needs_more_intersections);
        assert!(result.curves_3d.is_empty());
    }

    #[test]
    fn parallel_rational_sweep_keeps_both_far_tails() {
        let k = k();
        let a = 2.6732068221646728;
        let b = 6.494791779629098;
        let net = NurbCurve::new(
            vec![
                CPoint::new(
                    0.7787532160592693,
                    0.41516730641944366,
                    0.0,
                    1.058369559093775,
                ),
                CPoint::new(
                    1.6449735124840872,
                    -1.639375175700008,
                    0.0,
                    0.9771324625698774,
                ),
                CPoint::new(
                    3.095321822027647,
                    -1.6984076619721575,
                    0.0,
                    1.255089018424894,
                ),
                CPoint::new(
                    5.598401909924472,
                    -1.2735666915485684,
                    0.0,
                    1.9935203457971689,
                ),
            ],
            3,
            vec![a, a, a, a, b, b, b, b],
        )
        .unwrap();
        let s = SurfOfExtrusion::create_canonical(
            &k,
            Curve::from(BSplineCurve::from_nurb(net, 3, false)),
            Vec3::new(0.6300223112498824, 0.0, 0.0),
        )
        .unwrap();
        let plane = Plane::from_normal(
            Point3::new(
                2.5943748446032284,
                -0.8692503151488464,
                5.923072763725463e-09,
            ),
            Vec3::new(0.0, -0.08134453898884497, 0.9966860418289665),
        );
        let result = s
            .intersect_with_plane(
                &k,
                &s.base().natural_uv_domain(),
                &plane,
                &plane.natural_uv_domain(),
                Some(1e-6),
            )
            .unwrap();
        assert!(!result.needs_more_intersections);
        let mut intervals = Vec::new();
        for curve in &result.curves_3d {
            let ivl = curve.natural_interval();
            let p = curve.evaluate_point(&k, ivl.min()).unwrap();
            let q = curve.evaluate_point(&k, ivl.max()).unwrap();
            intervals.push((p.x.min(q.x), p.x.max(q.x)));
        }
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Independent cubic roots give C.x=1.601203589467039 and
        // 2.663509647870795. Their sweeps overlap; retain both outside tails.
        assert!(!intervals.is_empty());
        assert!((intervals[0].0 + 777803.1535292441).abs() < 1e-6);
        assert!((intervals.last().unwrap().1 - 777807.4182424814).abs() < 1e-6);
        for pair in intervals.windows(2) {
            assert!((pair[0].1 - pair[1].0).abs() < 1e-8, "{intervals:?}");
        }
    }

    #[test]
    fn parallel_line_deviation_covers_bounded_source_endpoints() {
        let k = k();
        let a = Point3::new(1.6424282115340212, 4.191812055542643, -4.002740938533824);
        let b = Point3::new(a.x, 5.734466112976998, -4.320040760290739);
        let sweep = Extent1d::from_min_max(2.736341766260848, 8.229820056406474);
        let mut line = Line::from_points(a, b, 3);
        line.make_nurb().unwrap();
        let mut s = SurfOfExtrusion::new(
            &k,
            Curve::from(line),
            Point3::new(2.1834703041803483, 4.7236608744811885, -4.159176543571766),
            Vec3::new(0.001, 0.0, 0.0),
            Extent2d::from_bounds(0.0, sweep.min(), 1.0, sweep.max()),
            true,
        )
        .unwrap();
        s.make_nurb(&k).unwrap();
        s.set_out_of_bounds_enabled(true);
        let plane = Plane::from_normal(
            Point3::new(1.645727841106027, b.y, b.z),
            Vec3::new(0.0, -0.8238675923367362, -0.5667823129714524),
        );
        let r = s
            .intersect_with_plane(
                &k,
                &s.base().natural_uv_domain(),
                &plane,
                &plane.natural_uv_domain(),
                Some(0.0),
            )
            .unwrap();
        assert!(!r.needs_more_intersections);
        assert_eq!(r.curves_3d.len(), 1);
        let curve = &r.curves_3d[0];
        let ivl = curve.natural_interval();
        let p = curve.evaluate_point(&k, ivl.min()).unwrap();
        let q = curve.evaluate_point(&k, ivl.max()).unwrap();
        let expected_min = b.x + 0.001 * sweep.min();
        let expected_max = b.x + 0.001 * sweep.max();
        // Plane incidence alone cannot bound tangential endpoint error.
        let deviation = r.deviations[0];
        assert!((p.x.min(q.x) - expected_min).abs() <= deviation);
        assert!((p.x.max(q.x) - expected_max).abs() <= deviation);
        assert!(deviation < EFF_ZERO_SQRT);
    }

    #[test]
    fn oblique_plane_needs_more() {
        let k = k();
        let s = extrusion();
        let plane = Plane::from_normal(Point3::ZERO, Vec3::new(1.0, 0.0, 1.0));
        let r = s
            .intersect_with_plane(
                &k,
                &s.base().natural_uv_domain(),
                &plane,
                &plane.step_uv_domain(),
                None,
            )
            .unwrap();
        assert!(r.needs_more_intersections);
    }

    /// A line along X extruded along Z: its swept plane is `y = 0`.
    fn line_extrusion(k: &Kernel) -> SurfOfExtrusion {
        let mut line = Line::from_points(Point3::ZERO, Point3::new(1.0, 0.0, 0.0), 3);
        line.make_nurb().unwrap();
        SurfOfExtrusion::create_canonical(k, Curve::from(line), Vec3::new(0.0, 0.0, 1.0)).unwrap()
    }

    #[test]
    fn linear_generator_and_missed_bounded_plane_give_nothing() {
        let k = k();
        let s = line_extrusion(&k);
        // a bounded plane x = 0 over y in [49, 51]: the swept plane misses it
        let dom = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let mut plane = Plane::new(
            Point3::new(0.0, 50.0, 0.0),
            Vec3::Y,
            Vec3::Z,
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &dom,
        );
        plane.make_nurb().unwrap();
        let r = s
            .intersect_with_plane(
                &k,
                &s.base().natural_uv_domain(),
                &plane,
                &plane.step_uv_domain(),
                None,
            )
            .unwrap();
        assert!(!r.needs_more_intersections);
        assert!(r.curves_3d.is_empty());
    }

    #[test]
    fn linear_generator_line_is_classified_on_the_surface() {
        let k = k();
        let s = line_extrusion(&k);
        let plane = Plane::from_normal(Point3::new(0.5, 0.0, 0.0), Vec3::X);
        let r = s
            .intersect_with_plane(
                &k,
                &s.base().natural_uv_domain(),
                &plane,
                &plane.step_uv_domain(),
                None,
            )
            .unwrap();
        assert!(!r.needs_more_intersections);
        assert!(!r.curves_3d.is_empty());
        assert_eq!(r.curves_3d.len(), r.curve_types.len());
        assert!(r.curve_types.iter().all(|t| *t == TsectCurveType::Crossing));
        assert_eq!(r.surface1_uv_curves.len(), r.curves_3d.len());
    }

    /// A curve through `pts` (degree 1), or a rational quadratic arc through
    /// `pts` with middle weight `w`, swept along `e`.
    fn swept(k: &Kernel, pts: &[(f64, f64, f64)], w: Option<f64>, e: Vec3) -> SurfOfExtrusion {
        let pw: Vec<CPoint> = pts
            .iter()
            .enumerate()
            .map(|(i, &(x, y, z))| {
                match w {
                    // homogeneous coordinates, end weights 1
                    Some(w) => {
                        let wi = if i == 1 { w } else { 1.0 };
                        CPoint::new(x * wi, y * wi, z * wi, wi)
                    }
                    None => CPoint::new(x, y, z, NOW),
                }
            })
            .collect();
        let cur = if w.is_some() {
            NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
        } else {
            let n = pts.len();
            let mut kv = vec![0.0];
            kv.extend((0..n).map(|i| i as f64));
            kv.push((n - 1) as f64);
            NurbCurve::new(pw, 1, kv).unwrap()
        };
        SurfOfExtrusion::create_canonical(k, Curve::from(BSplineCurve::from_nurb(cur, 3, false)), e)
            .unwrap()
    }

    /// Checks the coincident patch answer of `s` and the plane `z = 0` over `od`:
    /// answered, curves in the plane and its domain, closed `RegionBoundary` loops.
    /// Returns the answer.
    fn patch_in_xy_plane(k: &Kernel, s: &SurfOfExtrusion, plane: &Plane) -> ExtrusionIntersection {
        let od = plane.natural_uv_domain();
        let r = s
            .intersect_with_plane(k, &s.base().natural_uv_domain(), plane, &od, None)
            .unwrap();
        assert!(!r.needs_more_intersections);
        assert_eq!(r.curve_types.len(), r.curves_3d.len());
        assert_eq!(r.deviations.len(), r.curves_3d.len());
        assert!(r.curve_types.contains(&TsectCurveType::RegionBoundary));
        let mut ends = Vec::new();
        for (c, t) in r.curves_3d.iter().zip(&r.curve_types) {
            let ivl = c.natural_interval();
            for i in 0..=8 {
                let p = c
                    .evaluate(
                        k,
                        ivl.min() + ivl.length() * f64::from(i) / 8.0,
                        0,
                        true,
                        true,
                    )
                    .unwrap()[0];
                let uv = plane.project_point_to_uv_domain(p);
                if *t == TsectCurveType::RegionBoundary {
                    assert!(p.z.abs() <= 1e-12, "in the plane: {p:?}");
                }
                assert!(
                    od.u_interval().min() - 1e-12 <= uv.x
                        && uv.x <= od.u_interval().max() + 1e-12
                        && od.v_interval().min() - 1e-12 <= uv.y
                        && uv.y <= od.v_interval().max() + 1e-12,
                    "inside the plane's domain: {p:?}"
                );
            }
            if *t == TsectCurveType::RegionBoundary {
                for t in [ivl.min(), ivl.max()] {
                    ends.push(c.evaluate(k, t, 0, true, true).unwrap()[0]);
                }
            }
        }
        for (i, p) in ends.iter().enumerate() {
            let met = ends
                .iter()
                .enumerate()
                .any(|(j, q)| j != i && p.distance(*q) <= 1e-12);
            assert!(met, "open boundary end {p:?}");
        }
        r
    }

    /// The plane `z = 0` over the UV box `dom` (unit scale).
    fn xy_plane(dom: Extent2d) -> Plane {
        let mut plane = Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &dom,
        );
        plane.make_nurb().unwrap();
        plane
    }

    /// Asserts the answer is exactly the segments `expected` (each once, either
    /// orientation, ends within `1e-9` relative): the boundary is complete, and no
    /// curve repeats or overlaps another.
    fn assert_segments(k: &Kernel, r: &ExtrusionIntersection, expected: &[[(f64, f64); 2]]) {
        let got: Vec<(Point3, Point3)> = r
            .curves_3d
            .iter()
            .map(|c| {
                let ivl = c.natural_interval();
                let a = c.evaluate(k, ivl.min(), 0, true, true).unwrap()[0];
                let b = c.evaluate(k, ivl.max(), 0, true, true).unwrap()[0];
                // a straight segment: its middle is the ends' midpoint
                let m = c.evaluate(k, ivl.mid(), 0, true, true).unwrap()[0];
                assert!(m.distance((a + b) / 2.0) <= 1e-9 * (1.0 + a.max_dimension()));
                (a, b)
            })
            .collect();
        let near = |p: Point3, q: (f64, f64)| {
            let q = Point3::new(q.0, q.1, 0.0);
            p.distance(q) <= 1e-9 * (1.0 + q.max_dimension())
        };
        assert_eq!(got.len(), expected.len(), "{got:?}");
        let mut used = vec![false; got.len()];
        for [p, q] in expected {
            let hit = got.iter().enumerate().position(|(i, &(a, b))| {
                !used[i] && ((near(a, *p) && near(b, *q)) || (near(a, *q) && near(b, *p)))
            });
            let Some(i) = hit else {
                panic!("missing {p:?}-{q:?} in {got:?}");
            };
            used[i] = true;
        }
    }

    /// A bounded plane covering part of an in-plane extrusion (`mu = x` monotone):
    /// the region `0.5 <= x <= 2` of the box, closed by the domain's side `x = 0.5`.
    #[test]
    fn extrusion_in_a_bounded_plane_gives_the_clipped_patch() {
        let k = k();
        let s = swept(
            &k,
            &[(0.0, 0.0, 0.0), (1.0, 0.5, 0.0), (2.0, 0.0, 0.0)],
            None,
            Vec3::Y,
        );
        let plane = xy_plane(Extent2d::from_bounds(0.5, -5.0, 5.0, 5.0));
        let r = patch_in_xy_plane(&k, &s, &plane);
        assert_segments(
            &k,
            &r,
            &[
                [(0.5, -5.0), (0.5, 5.0)],
                [(2.0, -5.0), (2.0, 5.0)],
                [(0.5, -5.0), (2.0, -5.0)],
                [(0.5, 5.0), (2.0, 5.0)],
            ],
        );
    }

    /// A generator folding back across the sweep (`y`: 0, 1, 0.5, swept along `x`):
    /// the region is the strip `0 <= y <= 1` of the domain, bounded by the fold's
    /// directrix at `y = 1`, not by the end's at `y = 0.5` (inside the strip).
    #[test]
    fn folded_generator_gives_its_strip() {
        let k = k();
        let s = swept(
            &k,
            &[(0.0, 0.0, 0.0), (1.0, 1.0, 0.0), (2.0, 0.5, 0.0)],
            None,
            Vec3::X,
        );
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        let r = patch_in_xy_plane(&k, &s, &plane);
        assert_segments(
            &k,
            &r,
            &[
                [(-5.0, 0.0), (5.0, 0.0)],
                [(-5.0, 1.0), (5.0, 1.0)],
                [(-5.0, 0.0), (-5.0, 1.0)],
                [(5.0, 0.0), (5.0, 1.0)],
            ],
        );
    }

    /// An infinite extrusion in an unbounded plane whose copies lie on the domain's
    /// sides: each boundary piece once (no copy and side both).
    #[test]
    fn copies_on_the_domain_sides_are_not_repeated() {
        let k = k();
        let s = swept(&k, &[(0.0, 0.0, 0.0), (0.0, 1.0, 0.0)], None, Vec3::X);
        let plane = Plane::from_normal(Point3::ZERO, Vec3::Z);
        let r = patch_in_xy_plane(&k, &s, &plane);
        let big = plane.natural_uv_domain().u_interval().max();
        let v = s.base().natural_uv_domain().v_interval();
        assert_eq!(v.max(), big, "the copies lie on the sides");
        assert_segments(
            &k,
            &r,
            &[
                [(-big, 0.0), (big, 0.0)],
                [(-big, 1.0), (big, 1.0)],
                [(-big, 0.0), (-big, 1.0)],
                [(big, 0.0), (big, 1.0)],
            ],
        );
    }

    /// Two ranges in the plane apart across the sweep: two regions, each closed once.
    #[test]
    fn two_ranges_give_two_regions() {
        let k = k();
        let s = swept(
            &k,
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (2.0, 0.0, 1.0),
                (3.0, 0.0, 0.0),
                (4.0, 0.0, 0.0),
            ],
            None,
            Vec3::Y,
        );
        let plane = xy_plane(Extent2d::from_bounds(-1.0, -5.0, 5.0, 5.0));
        let r = patch_in_xy_plane(&k, &s, &plane);
        let rb: Vec<_> = r
            .curve_types
            .iter()
            .filter(|t| **t == TsectCurveType::RegionBoundary)
            .collect();
        assert_eq!(rb.len(), r.curves_3d.len(), "{:?}", r.curve_types);
        assert_segments(
            &k,
            &r,
            &[
                [(0.0, -5.0), (0.0, 5.0)],
                [(1.0, -5.0), (1.0, 5.0)],
                [(0.0, -5.0), (1.0, -5.0)],
                [(0.0, 5.0), (1.0, 5.0)],
                [(3.0, -5.0), (3.0, 5.0)],
                [(4.0, -5.0), (4.0, 5.0)],
                [(3.0, -5.0), (4.0, -5.0)],
                [(3.0, 5.0), (4.0, 5.0)],
            ],
        );
    }

    /// A finite sweep of a folded generator whose copies lie inside the domain: no
    /// certificate covers the region (its slices need not be one interval), so the
    /// general intersection, as upstream.
    #[test]
    fn folded_generator_with_a_short_sweep_declines() {
        let k = k();
        let gen = swept(
            &k,
            &[(0.0, 0.0, 0.0), (1.0, 1.0, 0.0), (3.0, 0.5, 0.0)],
            None,
            Vec3::X,
        );
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        let dom = Extent2d::from_bounds(0.0, 0.0, 2.0, 1.0);
        let r = gen
            .intersect_with_plane(&k, &dom, &plane, &plane.natural_uv_domain(), None)
            .unwrap();
        assert!(r.needs_more_intersections);
        assert!(r.curves_3d.is_empty());
    }

    /// The general intersection's request (upstream's answer whenever a range exists):
    /// `needs_more` with no curve.
    fn assert_declines(k: &Kernel, s: &SurfOfExtrusion, dom: &Extent2d, plane: &Plane) {
        let r = s
            .intersect_with_plane(k, dom, plane, &plane.natural_uv_domain(), None)
            .unwrap();
        assert!(r.needs_more_intersections, "{:?}", r.curve_types);
        assert!(r.curves_3d.is_empty());
    }

    /// Review r2 B1: a generator in the plane over `0 <= x <= 1` that leaves it and
    /// crosses back at `x = 0.75`; the crossing's directrix would run through the
    /// region, so the region declines.
    #[test]
    fn crossing_directrix_through_the_region_declines() {
        let k = k();
        let s = swept(
            &k,
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.0, 0.0, 1.0),
                (0.5, 0.0, -1.0),
            ],
            None,
            Vec3::Y,
        );
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        assert_declines(&k, &s, &s.base().natural_uv_domain(), &plane);
    }

    /// Review r2 B1: a generator in the plane over `0 <= x <= 1` that comes back to
    /// touch it at `x = 1`; the touching directrix would repeat the region's end edge,
    /// so the region declines.
    #[test]
    fn touching_directrix_on_the_region_edge_declines() {
        let k = k();
        let s = swept(
            &k,
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.5, 0.0, 1.0),
                (1.0, 0.0, 0.0),
                (0.5, 0.0, 1.0),
            ],
            None,
            Vec3::Y,
        );
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        assert_declines(&k, &s, &s.base().natural_uv_domain(), &plane);
    }

    /// Review r2 B2: a domain side parallel to the sweep at (or within the slack of)
    /// the generator's end bounds the region there, whichever side of the end it lies;
    /// the boundary keeps four edges.
    #[test]
    fn side_at_a_range_end_keeps_its_edge() {
        let k = k();
        let s = swept(&k, &[(0.0, 0.0, 0.0), (2.0, 0.0, 0.0)], None, Vec3::Y);
        for umin in [0.0, 1e-13, -1e-13, 1e-11] {
            let plane = xy_plane(Extent2d::from_bounds(umin, -5.0, 5.0, 5.0));
            let r = patch_in_xy_plane(&k, &s, &plane);
            let x0 = umin.max(0.0);
            assert_segments(
                &k,
                &r,
                &[
                    [(x0, -5.0), (x0, 5.0)],
                    [(2.0, -5.0), (2.0, 5.0)],
                    [(x0, -5.0), (2.0, -5.0)],
                    [(x0, 5.0), (2.0, 5.0)],
                ],
            );
        }
    }

    /// Review r2 B3: a monotone generator with a stretch along the sweep longer than
    /// the sweep: its two copies would overlap along the stretch, so the region
    /// declines (no slab covers it either).
    #[test]
    fn flat_stretch_longer_than_the_sweep_declines() {
        let k = k();
        let s = swept(
            &k,
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.0, 3.0, 0.0),
                (2.0, 3.0, 0.0),
            ],
            None,
            Vec3::Y,
        );
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        assert_declines(&k, &s, &Extent2d::from_bounds(0.0, 0.0, 3.0, 1.0), &plane);
    }

    /// The same stretch shorter than the sweep: its copies bound the region on
    /// either side of the stretch, without overlap.
    #[test]
    fn flat_stretch_shorter_than_the_sweep_gives_its_copies() {
        let k = k();
        let s = swept(
            &k,
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.0, 0.5, 0.0),
                (2.0, 0.5, 0.0),
            ],
            None,
            Vec3::Y,
        );
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        let r = s
            .intersect_with_plane(
                &k,
                &Extent2d::from_bounds(0.0, 0.0, 3.0, 1.0),
                &plane,
                &plane.natural_uv_domain(),
                None,
            )
            .unwrap();
        assert!(!r.needs_more_intersections);
        // the copies at v = 0 and 1 (each the polyline) and the end directrices
        let mut got: Vec<Vec<(f64, f64)>> = r
            .curves_3d
            .iter()
            .map(|c| {
                let canon = gen_base(c).unwrap().canonical().unwrap();
                canon.control_points.iter().map(|p| (p.x, p.y)).collect()
            })
            .collect();
        got.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(
            got,
            vec![
                vec![(0.0, 0.0), (0.0, 1.0)],
                vec![(0.0, 0.0), (1.0, 0.0), (1.0, 0.5), (2.0, 0.5)],
                vec![(0.0, 1.0), (1.0, 1.0), (1.0, 1.5), (2.0, 1.5)],
                vec![(2.0, 0.5), (2.0, 1.5)],
            ]
        );
    }

    /// A generator part in the plane and part crossing it: the patch for the part,
    /// and the crossing's directrix outside it as before.
    #[test]
    fn partly_coincident_generator_keeps_its_crossing_directrix() {
        let k = k();
        let s = swept(
            &k,
            &[
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.0, 0.0, 1.0),
                (2.0, 0.0, -1.0),
            ],
            None,
            Vec3::Y,
        );
        let plane = Plane::from_normal(Point3::ZERO, Vec3::Z);
        let r = patch_in_xy_plane(&k, &s, &plane);
        let crossing = r
            .curves_3d
            .iter()
            .zip(&r.curve_types)
            .filter(|(_, t)| **t != TsectCurveType::RegionBoundary)
            .any(|(c, _)| {
                let ivl = c.natural_interval();
                let a = c.evaluate(&k, ivl.min(), 0, true, true).unwrap()[0];
                (a.x - 1.5).abs() <= 1e-9 && a.z.abs() <= 1e-12
            });
        assert!(crossing, "the directrix at x = 1.5: {:?}", r.curve_types);
        assert_eq!(
            r.curve_types
                .iter()
                .filter(|t| **t == TsectCurveType::RegionBoundary)
                .count(),
            4,
            "{:?}",
            r.curve_types
        );
    }

    /// A rational (circular) profile in the plane, monotone across the sweep: the
    /// certificate takes the weights; the boundary is its two copies (arcs) and the
    /// two end directrices, in a bounded plane holding them.
    #[test]
    fn rational_profile_in_the_plane_gives_its_patch() {
        let k = k();
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let s = swept(
            &k,
            &[(1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0)],
            Some(w),
            Vec3::new(2.0, 0.0, 0.0),
        );
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let r = s
            .intersect_with_plane(&k, &dom, &plane, &plane.natural_uv_domain(), None)
            .unwrap();
        assert!(!r.needs_more_intersections);
        assert_eq!(r.curves_3d.len(), 4, "{:?}", r.curve_types);
        // the copies: the arc at x and at x + 2; the directrices at y = 0 and y = 1
        let mut arcs = 0;
        for c in &r.curves_3d {
            let ivl = c.natural_interval();
            let a = c.evaluate(&k, ivl.min(), 0, true, true).unwrap()[0];
            let m = c.evaluate(&k, ivl.mid(), 0, true, true).unwrap()[0];
            if m.distance((a + c.evaluate(&k, ivl.max(), 0, true, true).unwrap()[0]) / 2.0) > 0.1 {
                // on the circle of radius 1 about (0, 0) or (2, 0)
                let centre = if m.x > 1.5 {
                    Point3::new(2.0, 0.0, 0.0)
                } else {
                    Point3::ZERO
                };
                assert!((m.distance(centre) - 1.0).abs() <= 1e-12, "{m:?}");
                arcs += 1;
            }
        }
        assert_eq!(arcs, 2);
    }

    /// A profile 1e-9 off the plane (within the analysis tolerance, so a range,
    /// but not within the certificate's bound): the general intersection, as before.
    #[test]
    fn uncertified_range_falls_back_to_the_general_intersection() {
        let k = k();
        let s = swept(
            &k,
            &[(0.0, 0.0, 0.0), (1.0, 0.5, 1e-9), (2.0, 0.0, 0.0)],
            None,
            Vec3::Y,
        );
        let plane = Plane::from_normal(Point3::ZERO, Vec3::Z);
        let r = s
            .intersect_with_plane(
                &k,
                &s.base().natural_uv_domain(),
                &plane,
                &plane.natural_uv_domain(),
                None,
            )
            .unwrap();
        assert!(r.needs_more_intersections);
        assert!(r.curves_3d.is_empty());
    }

    /// The plane of the review's rotated probes: origin `(0.3, -1.7, 2.2)`, axes in
    /// general position, UV scale `(2, 0.5)`, over the UV box `dom`.
    fn rotated_plane(dom: Extent2d) -> Plane {
        let x = Vec3::new(1.0, 2.0, 3.0);
        let x = x / x.length();
        let t = Vec3::new(-2.0, 1.0, 0.5);
        let y = t - x * x.dot(t);
        let y = y / y.length();
        let mut plane = Plane::new(
            Point3::new(0.3, -1.7, 2.2),
            x,
            y,
            crate::geom::vector2d::Vec2::new(2.0, 0.5),
            &dom,
        );
        plane.make_nurb().unwrap();
        plane
    }

    /// A polyline generator through the plane's UV points `uv` swept along the UV
    /// direction `euv` (its 3D vector `E`), over the extrusion interval `v`.
    fn uv_polyline(
        k: &Kernel,
        plane: &Plane,
        uv: &[(f64, f64)],
        euv: (f64, f64),
        v: (f64, f64),
    ) -> ExtrusionIntersection {
        let o = plane.evaluate_point_fast(Point2::new(0.0, 0.0));
        let e = plane.evaluate_point_fast(Point2::new(euv.0, euv.1)) - o;
        let pts: Vec<(f64, f64, f64)> = uv
            .iter()
            .map(|&(u, w)| {
                let p = plane.evaluate_point_fast(Point2::new(u, w));
                (p.x, p.y, p.z)
            })
            .collect();
        let s = swept(k, &pts, None, e);
        let dom = Extent2d::from_bounds(0.0, v.0, (uv.len() - 1) as f64, v.1);
        s.intersect_with_plane(k, &dom, plane, &plane.natural_uv_domain(), None)
            .unwrap()
    }

    /// The UV polygon `poly` cut to the half-plane `f >= 0` (Sutherland-Hodgman).
    fn cut(poly: &[Point2], f: &dyn Fn(Point2) -> f64) -> Vec<Point2> {
        let mut out = Vec::new();
        for (&p, &q) in poly.iter().zip(poly.iter().cycle().skip(1)) {
            let (fp, fq) = (f(p), f(q));
            if fp >= 0.0 {
                out.push(p);
            }
            if (fp >= 0.0) != (fq >= 0.0) {
                let t = fp / (fp - fq);
                out.push(Point2::new(p.x + t * (q.x - p.x), p.y + t * (q.y - p.y)));
            }
        }
        out
    }

    /// The UV polygon `poly` cut to the box `dom`.
    fn cut_to_box(poly: &[Point2], dom: &Extent2d) -> Vec<Point2> {
        let (u0, u1) = (dom.u_interval().min(), dom.u_interval().max());
        let (w0, w1) = (dom.v_interval().min(), dom.v_interval().max());
        let p = cut(poly, &|p| p.x - u0);
        let p = cut(&p, &|p| u1 - p.x);
        let p = cut(&p, &|p| p.y - w0);
        cut(&p, &|p| w1 - p.y)
    }

    /// The signed area of a UV polygon (shoelace).
    fn uv_area(poly: &[Point2]) -> f64 {
        let Some(&origin) = poly.first() else {
            return 0.0;
        };
        poly.iter()
            .zip(poly.iter().cycle().skip(1))
            .map(|(p, q)| {
                let (p, q) = (*p - origin, *q - origin);
                p.x * q.y - q.x * p.y
            })
            .sum::<f64>()
            / 2.0
    }

    /// Asserts the answer is the boundary of the UV region of area `want` in `plane`
    /// (UV scale at least `1/2`): every curve `RegionBoundary` and of degree 1 (its
    /// control polygon is the curve), each end meeting exactly one other end within
    /// `gap = 16 eps m` in space for the largest coordinate `m` (closed, no curve
    /// repeated or overlapping another: the corners close to rounding), the loops
    /// walked end to end without revisiting, and their total area `want` within
    /// `2 gap` times the perimeter. A corner is one point
    /// computed twice (a copy's end and a directrix's end: a plane evaluation and a
    /// translation, a few roundings of `m` each), and every boundary point is off its
    /// exact place by as much (the generator's points are plane evaluations), which
    /// moves the area by at most the perimeter times that in UV (`2 gap`).
    fn assert_region(r: &ExtrusionIntersection, plane: &Plane, want: f64) {
        assert_region_closing_to(r, plane, want, 16.0 * f64::EPSILON);
    }

    /// `assert_region` with the closing gap `rel m` (`16 eps` there).
    fn assert_region_closing_to(r: &ExtrusionIntersection, plane: &Plane, want: f64, rel: f64) {
        assert!(!r.needs_more_intersections);
        assert!(!r.curves_3d.is_empty());
        assert!(
            r.curve_types
                .iter()
                .all(|t| *t == TsectCurveType::RegionBoundary),
            "{:?}",
            r.curve_types
        );
        let nets: Vec<Vec<Point3>> = r
            .curves_3d
            .iter()
            .map(|c| {
                let canon = gen_base(c).unwrap().canonical().unwrap();
                assert_eq!(canon.degree, 1);
                canon.control_points.clone()
            })
            .collect();
        let ends: Vec<(usize, Point3)> = nets
            .iter()
            .enumerate()
            .flat_map(|(i, n)| [(i, n[0]), (i, *n.last().unwrap())])
            .collect();
        let m = nets
            .iter()
            .flatten()
            .map(|p| p.max_dimension())
            .fold(0.0, f64::max);
        let gap = rel * m;
        let mut mate = vec![0; ends.len()];
        for (a, &(_, p)) in ends.iter().enumerate() {
            let near: Vec<usize> = (0..ends.len())
                .filter(|&b| b != a && ends[b].1.distance(p) <= gap)
                .collect();
            assert_eq!(near.len(), 1, "end {p:?} meets {} ends", near.len());
            mate[a] = near[0];
        }
        let mut used = vec![false; nets.len()];
        let (mut total, mut perimeter) = (0.0, 0.0);
        for start in 0..nets.len() {
            if used[start] {
                continue;
            }
            let mut loop_uv: Vec<Point2> = Vec::new();
            let (mut cur, mut reversed) = (start, false);
            loop {
                assert!(!used[cur], "a loop revisits a curve");
                used[cur] = true;
                let mut pts: Vec<Point3> = nets[cur].clone();
                if reversed {
                    pts.reverse();
                }
                loop_uv.extend(
                    pts.iter()
                        .skip(1)
                        .map(|&p| plane.project_point_to_uv_domain(p)),
                );
                let exit = 2 * cur + usize::from(!reversed);
                let next = mate[exit];
                let (nc, at_end) = (next / 2, next % 2 == 1);
                if nc == start {
                    break;
                }
                cur = nc;
                reversed = at_end;
            }
            total += uv_area(&loop_uv).abs();
            perimeter += loop_uv
                .iter()
                .zip(loop_uv.iter().cycle().skip(1))
                .map(|(p, q)| (*q - *p).length())
                .sum::<f64>();
        }
        assert!(
            (total - want).abs() <= 2.0 * gap * perimeter,
            "area {total:e}, want {want:e}"
        );
    }

    /// Review r3 B4: a generator in the plane over `0 <= x <= 1`, leaving it by `d`
    /// over the next span (shape 0: then parallel to it; 1: back to it; 2: across it
    /// and sideways), swept along `Y`. At `d = 1e-12` the whole generator is within
    /// the in-plane bound: the solver's ranges extend over the spans between them and
    /// the region is the whole sweep, with its point solutions absorbed. Beyond, the
    /// generator stays within the in-plane bound past the range end for longer than
    /// the tolerance (a slow departure): the general intersection, as before, never a
    /// region mixed with the departure's tangent directrices.
    #[test]
    fn slow_departure_extends_the_range_or_declines() {
        let k = k();
        let plane = xy_plane(Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0));
        for d in [1e-12, 1e-11, 1e-10, 1e-9, 1e-8, 1e-7, 5e-7, 2e-6] {
            for shape in 0..3 {
                let pts = match shape {
                    0 => [
                        (0.0, 0.0, 0.0),
                        (1.0, 0.0, 0.0),
                        (2.0, 0.0, d),
                        (3.0, 0.0, d),
                    ],
                    1 => [
                        (0.0, 0.0, 0.0),
                        (1.0, 0.0, 0.0),
                        (2.0, 0.0, d),
                        (3.0, 0.0, 0.0),
                    ],
                    _ => [
                        (0.0, 0.0, 0.0),
                        (1.0, 0.0, 0.0),
                        (2.0, 0.5, d),
                        (3.0, 0.0, -d),
                    ],
                };
                let s = swept(&k, &pts, None, Vec3::Y);
                for tol in [None, Some(1e-9)] {
                    let dom = Extent2d::from_bounds(0.0, -1.0, 3.0, 1.0);
                    let r = s
                        .intersect_with_plane(&k, &dom, &plane, &plane.natural_uv_domain(), tol)
                        .unwrap();
                    if d > 1e-12 {
                        assert!(r.needs_more_intersections, "d {d:e} shape {shape}");
                        assert!(r.curves_3d.is_empty());
                        continue;
                    }
                    // Each copy reaches |z| = d at a generator control point.
                    // A reported deviation must enclose that distance, including
                    // the rounding of computing the control-net bound.
                    assert_eq!(r.deviations.len(), r.curves_3d.len());
                    assert!(r.deviations.iter().all(|&v| v.is_finite() && v >= d));
                    for (curve, &deviation) in r.curves_3d.iter().zip(&r.deviations) {
                        let ivl = curve.natural_interval();
                        for t in [ivl.min(), ivl.mid(), ivl.max()] {
                            let distance = curve.evaluate_point(&k, t).unwrap().z.abs();
                            assert!(
                                distance <= deviation,
                                "d {d:e} shape {shape}: distance {distance:e} exceeds deviation {deviation:e}"
                            );
                        }
                    }
                    // the sweep (length 2 along Y) of a generator 3 long in X
                    assert_region(&r, &plane, 6.0);
                    if shape < 2 {
                        assert_segments(
                            &k,
                            &r,
                            &[
                                [(0.0, -1.0), (3.0, -1.0)],
                                [(0.0, 1.0), (3.0, 1.0)],
                                [(0.0, -1.0), (0.0, 1.0)],
                                [(3.0, -1.0), (3.0, 1.0)],
                            ],
                        );
                    }
                }
            }
        }
    }

    /// Positive rational weights keep the generator at z = d. Clipping the
    /// sweep to the plane's domain returns plane-made sides at z = 0, whose
    /// deviation must still cover their distance d from the extrusion.
    #[test]
    fn clipped_rational_patch_reports_the_generator_offset() {
        let k = k();
        for scale in [1e-3, 1.0, 1e3] {
            let d = 1e-12 * scale;
            let s = swept(
                &k,
                &[(0.0, 0.0, d), (scale, 0.0, d), (2.0 * scale, 0.0, d)],
                Some(0.5),
                Vec3::Y * scale,
            );
            let plane = xy_plane(Extent2d::from_bounds(
                0.5 * scale,
                -0.5 * scale,
                1.5 * scale,
                0.5 * scale,
            ));
            let dom = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
            let r = s
                .intersect_with_plane(&k, &dom, &plane, &plane.natural_uv_domain(), None)
                .unwrap();
            assert!(!r.needs_more_intersections, "scale {scale:e}");
            assert_eq!(r.curves_3d.len(), 4);
            assert_eq!(r.surface1_uv_curves.len(), r.curves_3d.len());
            assert_eq!(r.surface2_uv_curves.len(), r.curves_3d.len());
            assert_eq!(r.curve_types.len(), r.curves_3d.len());
            assert_eq!(r.deviations.len(), r.curves_3d.len());
            for ((curve, kind), &deviation) in
                r.curves_3d.iter().zip(&r.curve_types).zip(&r.deviations)
            {
                assert_eq!(*kind, TsectCurveType::RegionBoundary);
                assert!(deviation.is_finite() && deviation >= d);
                let ivl = curve.natural_interval();
                for t in [ivl.min(), ivl.mid(), ivl.max()] {
                    assert_eq!(curve.evaluate_point(&k, t).unwrap().z, 0.0);
                }
            }
        }
    }

    /// Review r4 M1: a quadratic generator in the plane over `[0, 1]` that leaves it
    /// tangentially over `[1, 2]` (control values `0, 0, h`: a fillet's foot), swept
    /// along `Y`. Its distance off the plane grows as `t^2` past the range end, so
    /// the departure's Bernstein bound takes the power 2; with power 1 the end point
    /// would pass as within the tolerance of the point where the generator certainly
    /// leaves, and the region would be cut short by about `sqrt(B / h)`. The
    /// generator stays within the in-plane bound past the end for longer than the
    /// tolerance: the general intersection.
    #[test]
    fn tangential_departure_declines() {
        let k = k();
        let plane = xy_plane(Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0));
        for h in [1e-3, 1.0, 1e3] {
            let pw: Vec<CPoint> = [
                (0.0, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.5, 0.0, 0.0),
                (2.0, 0.0, h),
            ]
            .iter()
            .map(|&(x, y, z)| CPoint::new(x, y, z, NOW))
            .collect();
            let cur = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0]).unwrap();
            let s = SurfOfExtrusion::create_canonical(
                &k,
                Curve::from(BSplineCurve::from_nurb(cur, 3, false)),
                Vec3::Y,
            )
            .unwrap();
            let dom = Extent2d::from_bounds(0.0, -1.0, 2.0, 1.0);
            for tol in [None, Some(1e-6)] {
                let r = s
                    .intersect_with_plane(&k, &dom, &plane, &plane.natural_uv_domain(), tol)
                    .unwrap();
                assert!(
                    r.needs_more_intersections,
                    "h {h:e} tol {tol:?}: {:?}",
                    r.curve_types
                );
                assert!(r.curves_3d.is_empty());
            }
        }
    }

    /// Review r4 M2: a generator in the plane over `[0, 1]` that leaves it by `h`
    /// (below the tolerance) over the next span, `dx` along `X`, and then crosses it
    /// steeply. The departure is certified (it leaves the in-plane bound within the
    /// tolerance of the range end) but never gets farther than the tolerance over
    /// that span, so its zone runs on past it. The solver reports point solutions in
    /// the zone (touches along the span, then the crossing) whose directrices lie off
    /// the region, at `x` from about `1 + dx / 4` to just past `1 + dx`: without the zone's
    /// decline they would be answered next to the region, with the tolerance-close
    /// stretch between them given only as tangent lines. The general intersection.
    #[test]
    fn point_solutions_in_a_departure_zone_decline() {
        let k = k();
        let plane = xy_plane(Extent2d::from_bounds(-50.0, -50.0, 50.0, 50.0));
        for h in [1e-7, 5e-7, 9e-7] {
            for dx in [1e-3, 1e-2] {
                let s = swept(
                    &k,
                    &[
                        (0.0, 0.0, 0.0),
                        (1.0, 0.0, 0.0),
                        (1.0 + dx, 0.0, h),
                        (5.0, 0.0, -1.0),
                    ],
                    None,
                    Vec3::Y,
                );
                let dom = Extent2d::from_bounds(0.0, -1.0, 3.0, 1.0);
                for tol in [None, Some(1e-6)] {
                    let r = s
                        .intersect_with_plane(&k, &dom, &plane, &plane.natural_uv_domain(), tol)
                        .unwrap();
                    assert!(
                        r.needs_more_intersections,
                        "h {h:e} dx {dx:e} tol {tol:?}: {:?}",
                        r.curve_types
                    );
                    assert!(r.curves_3d.is_empty());
                }
            }
        }
    }

    /// Review r3 B4, the rotated fuzz at scale `1e6` (seed 7, cases 9, 263 and 295):
    /// a monotone polyline in a plane in general position, a sweep oblique to the UV
    /// axes. The region was cut short at a range end with tangent directrices after
    /// it; now it is the whole clipped sweep, closed, with the exact area.
    #[test]
    fn far_rotated_regions_are_whole() {
        type Case = (&'static [(f64, f64)], (f64, f64), (f64, f64), [f64; 4]);
        let k = k();
        let cases: [Case; 3] = [
            (
                &[
                    (562688.465356203, 142952.31039695354),
                    (-667267.8924107907, -412543.76405498874),
                    (-162335.81507902325, -739602.3145067472),
                    (286749.2593539145, -1034862.3717900242),
                ],
                (-0.9996072490739965, -0.02802405393081653),
                (481030.0799755236, 2118761.057265442),
                [
                    -1787116.426513385,
                    -1155947.2023147312,
                    -268241.6221215105,
                    1472542.7257044706,
                ],
            ),
            (
                &[
                    (198301.87075739048, -979548.7612060617),
                    (16164.094044531841, 360873.9146343507),
                    (258988.53315406173, 180662.42693427886),
                    (1187720.5897254841, -513446.0198680909),
                    (1404052.4932117404, -468659.68286636716),
                ],
                (0.32641331590522, -0.9452271405327711),
                (-743923.2371680021, 414544.6994434725),
                [
                    -1730936.9026290602,
                    57869.12514012022,
                    439369.71942081506,
                    2215342.4406051408,
                ],
            ),
            (
                &[
                    (-196740.74656389002, 626253.4783405891),
                    (-541820.6501602847, 79968.19499988858),
                    (-659768.832935693, -107521.40912442948),
                    (-934369.5466458122, -261140.02759837),
                    (-787099.2292372237, -481367.9300678842),
                ],
                (-0.7702605656069884, 0.6377293007780044),
                (481397.686141372, 2147538.1813933733),
                [
                    -1113501.2017365587,
                    -1205839.219819479,
                    -572033.279387745,
                    1748459.2408306338,
                ],
            ),
        ];
        for (uv, euv, v, [u0, w0, u1, w1]) in cases {
            let dom = Extent2d::from_bounds(u0, w0, u1, w1);
            let plane = rotated_plane(dom);
            let r = uv_polyline(&k, &plane, uv, euv, v);
            let mut sweep: Vec<Point2> = uv
                .iter()
                .map(|&(a, b)| Point2::new(a + euv.0 * v.0, b + euv.1 * v.0))
                .collect();
            sweep.extend(
                uv.iter()
                    .rev()
                    .map(|&(a, b)| Point2::new(a + euv.0 * v.1, b + euv.1 * v.1)),
            );
            let want = uv_area(&cut_to_box(&sweep, &dom)).abs();
            assert_region(&r, &plane, want);
        }
    }

    /// Review r3 B5: the fuzz's case 117 (axis-aligned plane) and rotated case 280
    /// (seed 7) and slab case 19 (seed 11, an infinite sweep) at scales `1e-3`, `1e-5`
    /// and `1e-6`. Every bound is relative to the magnitudes it compares, and every
    /// generator piece is split exactly (no zone tolerance dropping a short end span
    /// and cutting a corner of the copies): each region is closed, without overlaps,
    /// with the exact area. (The copies cut a corner at `1e-3`; at `1e-5` the sweep's
    /// slack, relative to the infinite sweep, dropped whole runs.)
    #[test]
    fn tiny_regions_are_exact() {
        let k = k();
        let case_117: &[(f64, f64)] = &[
            (1.0327866959632181, 0.26703211727930065),
            (-0.05926350971526267, -0.3611441030101076),
            (0.17752993222538088, -0.7155730224847894),
            (-0.947039949845586, -1.1766257639222346),
            (0.16758925544507486, -1.7908016065640358),
        ];
        let case_280: &[(f64, f64)] = &[
            (-0.3046276560209673, 0.7163869347209829),
            (-0.04831049147074139, -0.2309458413693064),
            (0.27154988620888476, 0.24380258684344763),
        ];
        let slab_19: &[(f64, f64)] = &[
            (0.3195513055574201, -0.9605401256962343),
            (0.9090117337835634, -0.1849036346823752),
            (0.45791172581877326, -0.2617570663046048),
            (0.34217941953255465, 0.9142898701673123),
            (-0.7398659000072707, 0.4908003779576198),
        ];
        for scale in [1e-3, 1e-5, 1e-6] {
            let sc = |p: &[(f64, f64)]| -> Vec<(f64, f64)> {
                p.iter().map(|&(a, b)| (a * scale, b * scale)).collect()
            };
            // (generator, sweep, V, box, rotated)
            let monotone = [
                (
                    sc(case_117),
                    (-0.9891847911799043, 0.14667463617943338),
                    (-0.8991957428959085 * scale, -0.5440694482425046 * scale),
                    [
                        -0.6721708812185043,
                        -1.3713910036936614,
                        1.3113552358355924,
                        -0.48806237109542194,
                    ],
                    false,
                ),
                (
                    sc(case_280),
                    (-1.8369701987210297e-16, -1.0),
                    (-0.7619615177941612 * scale, 0.4513821250947778 * scale),
                    [
                        -0.051955980183495454,
                        -1.06544553462776,
                        2.764494625867272,
                        1.5073483367603193,
                    ],
                    true,
                ),
            ];
            for (uv, euv, v, b, rot) in monotone {
                let dom =
                    Extent2d::from_bounds(b[0] * scale, b[1] * scale, b[2] * scale, b[3] * scale);
                let plane = if rot {
                    rotated_plane(dom)
                } else {
                    xy_plane(dom)
                };
                let r = uv_polyline(&k, &plane, &uv, euv, v);
                let mut sweep: Vec<Point2> = uv
                    .iter()
                    .map(|&(a, b)| Point2::new(a + euv.0 * v.0, b + euv.1 * v.0))
                    .collect();
                sweep.extend(
                    uv.iter()
                        .rev()
                        .map(|&(a, b)| Point2::new(a + euv.0 * v.1, b + euv.1 * v.1)),
                );
                let want = uv_area(&cut_to_box(&sweep, &dom)).abs();
                assert_region(&r, &plane, want);
            }
            // the slab case: an infinite sweep (ten times the UV direction) over a
            // monotone polyline, so the region is the box cut to the polyline's mu range
            let euv = (-0.6432384559040851, -0.765665912030912);
            let uv = sc(slab_19);
            let dom = Extent2d::from_bounds(
                -0.057647689489415566 * scale,
                -1.6318337630541604 * scale,
                1.2209494150168338 * scale,
                -0.925508607302209 * scale,
            );
            let plane = xy_plane(dom);
            let r = uv_polyline(
                &k,
                &plane,
                &uv,
                (euv.0 * 10.0, euv.1 * 10.0),
                (-1234567.0, 1234567.0),
            );
            let mu = |p: Point2| -euv.1 * p.x + euv.0 * p.y;
            let mus: Vec<f64> = uv.iter().map(|&(a, b)| mu(Point2::new(a, b))).collect();
            let (lo, hi) = mus
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &m| {
                    (l.min(m), h.max(m))
                });
            let (u0, u1) = (dom.u_interval().min(), dom.u_interval().max());
            let (w0, w1) = (dom.v_interval().min(), dom.v_interval().max());
            let corners = [
                Point2::new(u0, w0),
                Point2::new(u1, w0),
                Point2::new(u1, w1),
                Point2::new(u0, w1),
            ];
            let slab = cut(&cut(&corners, &|p| mu(p) - lo), &|p| hi - mu(p));
            let want = uv_area(&slab).abs();
            assert_region(&r, &plane, want);
        }
    }

    /// The supplied plane contains the generator and sweep, but the normal inferred
    /// from this thin generator triangle differs by more than the dispatch's angular
    /// tolerance at UV coordinates near 1e6. It must still give the slab boundary.
    #[test]
    fn far_origin_corner_slab_has_a_closed_boundary() {
        let k = k();
        let o = 1e6;
        let dom = Extent2d::from_bounds(o, o, o + 10.0, o + 10.0);
        let plane = rotated_plane(dom);
        let th: f64 = 2.68865247675069297;
        let euv = (det::cos(th), det::sin(th));
        // Work relative to the box origin so the expected area does not lose
        // precision by subtracting products of coordinates near 1e6.
        let mu = |p: Point2| -euv.1 * (p.x - o) + euv.0 * (p.y - o);
        let corners = [
            Point2::new(o, o),
            Point2::new(o + 10.0, o),
            Point2::new(o + 10.0, o + 10.0),
            Point2::new(o, o + 10.0),
        ];
        let c = *corners
            .iter()
            .min_by(|&&p, &&q| mu(p).total_cmp(&mu(q)))
            .unwrap();
        let f = (0.399576720803022, 0.21708714905902105, 0.5446327714186807);
        let inner = |a, b| Point2::new(o + (1.0 + 8.0 * a), o + (1.0 + 8.0 * b));
        let (a, b) = (inner(f.0, f.1), inner(f.2, f.0));
        let uv = [(a.x, a.y), (c.x, c.y), (b.x, b.y)];
        let r = uv_polyline(&k, &plane, &uv, euv, (-1e4, 1e4));
        let beta = mu(a).max(mu(b));
        let want = uv_area(&cut(&corners, &|p| beta - mu(p))).abs();
        assert_region(&r, &plane, want);
    }

    /// An angularly parallel sweep can drift 1e-3 off the plane over its extent.
    /// Both a generator in the plane and one crossing it must give curves on the
    /// plane within their reported deviation, or decline. A short interval far
    /// from zero still has the same drift from the generator.
    #[test]
    fn nearly_parallel_long_sweep_respects_reported_plane_deviation() {
        let k = k();
        for offset in [0.0, 1e6] {
            let origin = Point3::new(offset, offset, offset);
            let plane = Plane::from_normal(origin, Vec3::X);
            for generator_direction in [Vec3::Y, Vec3::X] {
                for (vmin, vmax) in [(-1e6, 1e6), (1e6, 1e6 + 1.0)] {
                    let a = origin - generator_direction;
                    let b = origin + generator_direction;
                    let mut s = swept(
                        &k,
                        &[(a.x, a.y, a.z), (b.x, b.y, b.z)],
                        None,
                        Vec3::new(1e-9, 0.0, 1.0),
                    );
                    let domain = Extent2d::from_bounds(0.0, vmin, 1.0, vmax);
                    s.trim_with_domain(&k, &domain).unwrap();
                    let r = s
                        .intersect_with_plane(&k, &domain, &plane, &plane.step_uv_domain(), None)
                        .unwrap();
                    if r.needs_more_intersections {
                        assert!(r.curves_3d.is_empty());
                        continue;
                    }
                    assert!(!r.curves_3d.is_empty());
                    assert_eq!(r.curves_3d.len(), r.deviations.len());
                    for (curve, &deviation) in r.curves_3d.iter().zip(&r.deviations) {
                        let net = gen_base(curve).unwrap().canonical().unwrap();
                        // Degree-one curves lie on their control segments, so this
                        // checks every point of every output curve, not samples.
                        assert_eq!(net.degree, 1);
                        for &p in &net.control_points {
                            let distance = plane.position().z_axis().dot(p - origin).abs();
                            assert!(
                                distance <= deviation,
                                "offset {offset}, generator {generator_direction:?}, sweep \
                                 [{vmin}, {vmax}]: distance {distance} exceeds {deviation}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A directrix tilted off x = 0 drifts 1e-7 over [-100, 100], below tol.
    /// A smaller tilt also passes the patch certificate; both must report the drift.
    #[test]
    fn below_threshold_sweep_reports_plane_deviation() {
        let k = k();
        let plane = Plane::from_normal(Point3::ZERO, Vec3::X);
        for (generator_direction, tilt) in [(Vec3::X, 1e-9), (Vec3::Y, 1e-13)] {
            let a = -generator_direction;
            let b = generator_direction;
            let mut s = swept(
                &k,
                &[(a.x, a.y, a.z), (b.x, b.y, b.z)],
                None,
                Vec3::new(tilt, 0.0, 1.0),
            );
            let domain = Extent2d::from_bounds(0.0, -100.0, 1.0, 100.0);
            s.trim_with_domain(&k, &domain).unwrap();
            let r = s
                .intersect_with_plane(&k, &domain, &plane, &plane.step_uv_domain(), None)
                .unwrap();
            assert!(!r.needs_more_intersections);
            assert!(!r.curves_3d.is_empty());
            assert_eq!(r.curves_3d.len(), r.deviations.len());
            for (curve, &deviation) in r.curves_3d.iter().zip(&r.deviations) {
                assert!(deviation > 0.0 && deviation <= EFF_ZERO_SQRT);
                assert!(
                    deviation >= tilt * 100.0,
                    "the full sweep drift must be covered"
                );
                let net = gen_base(curve).unwrap().canonical().unwrap();
                // Degree-one curves lie on their control segments, so this checks
                // every output point, including the endpoints at maximum drift.
                assert_eq!(net.degree, 1);
                for &p in &net.control_points {
                    let distance = plane.position().z_axis().dot(p).abs();
                    assert!(
                        distance <= deviation,
                        "generator {generator_direction:?}: distance {distance} exceeds {deviation}"
                    );
                }
            }
        }
    }

    /// The profile residual and sweep drift add. Plane-domain sides also retain
    /// the profile residual, even when clipping constructs them exactly on x = 0.
    #[test]
    fn parallel_patch_deviation_covers_profile_and_sweep() {
        let k = k();
        let residual = det::powi(2.0_f64, -44);
        for (e, vmin, domain, expected) in [
            (
                Vec3::new(residual, 0.0, 1.0),
                0.0,
                Extent2d::from_bounds(-2.0, -2.0, 2.0, 2.0),
                2.0 * residual,
            ),
            (
                Vec3::Z,
                -1.0,
                Extent2d::from_bounds(-0.25, -0.25, 0.25, 0.25),
                residual,
            ),
        ] {
            let mut s = swept(&k, &[(residual, -1.0, 0.0), (residual, 1.0, 0.0)], None, e);
            let sweep = Extent2d::from_bounds(0.0, vmin, 1.0, 1.0);
            s.trim_with_domain(&k, &sweep).unwrap();
            let plane = Plane::new(
                Point3::ZERO,
                Vec3::Y,
                Vec3::Z,
                crate::geom::vector2d::Vec2::new(1.0, 1.0),
                &domain,
            );
            let r = s
                .intersect_with_plane(&k, &sweep, &plane, &domain, None)
                .unwrap();
            assert!(!r.needs_more_intersections);
            assert!(!r.curves_3d.is_empty());
            assert_eq!(r.curves_3d.len(), r.deviations.len());
            for (curve, &deviation) in r.curves_3d.iter().zip(&r.deviations) {
                assert!(deviation >= expected && deviation <= EFF_ZERO_SQRT);
                let net = gen_base(curve).unwrap().canonical().unwrap();
                assert_eq!(net.degree, 1);
                for p in net.control_points {
                    assert!(p.x.abs() <= deviation);
                    if e == Vec3::Z {
                        assert!((p.x - residual).abs() <= deviation);
                    }
                }
            }
        }
    }

    /// #18903 (a review comment on #18771): the unit UV box of a plane whose origin
    /// is at `x0`, swept along `(1, -1)` by the fold `(3, 0)`-`(d, 0)`-`(2, 1)`
    /// (`d = 2^-10`) over a long interval: the slab `mu = u + w >= d` cuts the corner
    /// off the box, a pentagon of area `1 - d^2 / 2` with a `d sqrt 2` edge. At
    /// `x0 = 0` the boundary is that pentagon. At `x0 = 1e12` its two cut vertices,
    /// `(d, 0)` and `(0, d)`, are one point to their bounds (about `2e-2`) and merge;
    /// keeping one of them turned the other's side into a chord across the box (a
    /// quadrilateral of area about `1 - d / 2`, an area error `d / 2`). They merge into
    /// the corner `(0, 0)` where their sides meet: the boundary is the box itself,
    /// every edge on a side of it, its area `1` within `d^2 / 2` of the exact one.
    /// The answer's ends are then the plane points of the box corners, bit for bit,
    /// and each curve's deviation covers the corner's `d / sqrt 2` from the region
    /// the extrusion covers.
    #[test]
    fn slab_merges_a_far_cut_corner_into_the_corner() {
        let k = k();
        let d = det::powi(2f64, -10);
        for x0 in [0.0, 1e12] {
            let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            let mut plane = Plane::new(
                Point3::new(x0, 0.0, 0.0),
                Vec3::X,
                Vec3::Y,
                crate::geom::vector2d::Vec2::new(1.0, 1.0),
                &dom,
            );
            plane.make_nurb().unwrap();
            let gen = [(3.0, 0.0), (d, 0.0), (2.0, 1.0)];
            let r = uv_polyline(&k, &plane, &gen, (1.0, -1.0), (-10.0, 10.0));
            if x0 == 0.0 {
                assert_eq!(r.curves_3d.len(), 5);
                let short = shortest_curve(&r);
                assert!(short > d && short < 2.0 * d, "{short:e}");
                assert_region_closing_to(&r, &plane, 1.0 - d * d / 2.0, 2.0 * f64::EPSILON);
                continue;
            }
            assert_eq!(r.curves_3d.len(), 4);
            let corners: Vec<Point3> = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
                .iter()
                .map(|&(u, w)| plane.evaluate_point_fast(Point2::new(u, w)))
                .collect();
            for c in &r.curves_3d {
                let canon = gen_base(c).unwrap().canonical().unwrap();
                assert_eq!(canon.degree, 1);
                for end in [
                    canon.control_points[0],
                    *canon.control_points.last().unwrap(),
                ] {
                    assert!(corners.contains(&end), "end {end:?} is no box corner");
                }
            }
            assert_region_closing_to(&r, &plane, 1.0, 2.0 * f64::EPSILON);
            // The corner `(0, 0)` is off the region the extrusion covers (`u + w >= d`)
            // by `d / sqrt 2` in the plane: every curve's deviation bounds it.
            assert_eq!(r.deviations.len(), 4);
            for &dev in &r.deviations {
                assert!(dev >= d / 2f64.sqrt(), "deviation {dev:e}");
            }
        }
    }

    /// Review r5: a `0.5 x 0.5` swept square at `x = 1e12`, swept
    /// along `x` and along `y`. Its directrices (`0.5` long) are below `SM_EFF_ZERO`
    /// of their coordinates (`1.0`) but are real edges: the boundary is the whole
    /// closed square, as at the origin, not its two copies alone.
    #[test]
    fn small_regions_far_from_the_origin_are_closed() {
        let k = k();
        for x0 in [0.0, 1e12] {
            for euv in [(1.0, 0.0), (0.0, 1.0)] {
                let dom = Extent2d::from_bounds(x0 - 10.0, -10.0, x0 + 10.0, 10.0);
                let plane = xy_plane(dom);
                let gen: &[(f64, f64)] = if euv.0 == 1.0 {
                    &[(x0, 0.0), (x0, 0.5)]
                } else {
                    &[(x0, 0.0), (x0 + 0.5, 0.0)]
                };
                let r = uv_polyline(&k, &plane, gen, euv, (0.0, 0.5));
                assert_eq!(r.curves_3d.len(), 4, "x0 {x0:e}, sweep {euv:?}");
                assert_region(&r, &plane, 0.25);
            }
        }
    }

    /// The review r1 corner probes of #18771: the UV box `[o, o + 10 s]^2` of the
    /// plane (`rotated_plane` or `xy_plane`), swept along the UV direction at angle
    /// `th`, with `c` the box corner of least `mu` (`-sin th u + cos th w`) and
    /// `inner(a, b) = o + (1 + 8 (a, b)) s`, `f = (f0, f1, f2)`:
    /// - kind 0: the generator `c`-`inner(f0, f1)` over `v` in `[-30 s, 30 s]` (its
    ///   directrix at `c` touches the box only there): the box cut to
    ///   `mu <= mu(inner(f0, f1))`;
    /// - kind 1: the fold `inner(f0, f1)`-`c`-`inner(f2, f0)` over `[-1e4 s, 1e4 s]`
    ///   (the slab, its `alpha` line touching the box at `c`): the box cut to `mu`
    ///   at most the larger of the two inner points';
    /// - kind 2: the line through `c` along `d = inner(f0, f1) - c`, from `c - d/2` to
    ///   `c + d`, over `[0, 3 s]` (its copy at `v = 0` crosses both sides at `c`): the
    ///   parallelogram cut to the box.
    ///
    /// The answer and the region's UV area.
    fn corner_probe(
        k: &Kernel,
        kind: usize,
        rot: bool,
        o: f64,
        s: f64,
        th: f64,
        f: (f64, f64, f64),
    ) -> (ExtrusionIntersection, Plane, f64) {
        type Probe = (Vec<(f64, f64)>, (f64, f64), Vec<Point2>);
        let dom = Extent2d::from_bounds(o, o, o + 10.0 * s, o + 10.0 * s);
        let plane = if rot {
            rotated_plane(dom)
        } else {
            xy_plane(dom)
        };
        let euv = (det::cos(th), det::sin(th));
        let mu = |p: (f64, f64)| -euv.1 * p.0 + euv.0 * p.1;
        let corners = [
            (o, o),
            (o + 10.0 * s, o),
            (o + 10.0 * s, o + 10.0 * s),
            (o, o + 10.0 * s),
        ];
        let c = corners
            .iter()
            .copied()
            .min_by(|a, b| mu(*a).total_cmp(&mu(*b)))
            .unwrap();
        let inner = |a: f64, b: f64| (o + (1.0 + 8.0 * a) * s, o + (1.0 + 8.0 * b) * s);
        let pt = |p: (f64, f64)| Point2::new(p.0, p.1);
        let boxp: Vec<Point2> = corners.iter().map(|&p| pt(p)).collect();
        let below = |top: f64| cut(&boxp, &|p: Point2| top - mu((p.x, p.y)));
        let (gen, v, region): Probe = match kind {
            0 => {
                let a = inner(f.0, f.1);
                (vec![c, a], (-30.0 * s, 30.0 * s), below(mu(a)))
            }
            1 => {
                let (a, b) = (inner(f.0, f.1), inner(f.2, f.0));
                (vec![a, c, b], (-1e4 * s, 1e4 * s), below(mu(a).max(mu(b))))
            }
            _ => {
                let a = inner(f.0, f.1);
                let d = (a.0 - c.0, a.1 - c.1);
                let (p0, p1) = ((c.0 - 0.5 * d.0, c.1 - 0.5 * d.1), (c.0 + d.0, c.1 + d.1));
                let h = (3.0 * s * euv.0, 3.0 * s * euv.1);
                let par = [p0, p1, (p1.0 + h.0, p1.1 + h.1), (p0.0 + h.0, p0.1 + h.1)];
                let par: Vec<Point2> = par.iter().map(|&p| pt(p)).collect();
                (vec![p0, p1], (0.0, 3.0 * s), cut_to_box(&par, &dom))
            }
        };
        let r = uv_polyline(k, &plane, &gen, euv, v);
        (r, plane, uv_area(&region).abs())
    }

    /// The length of the shortest answer curve (end to end).
    fn shortest_curve(r: &ExtrusionIntersection) -> f64 {
        r.curves_3d
            .iter()
            .map(|c| {
                let n = gen_base(c)
                    .unwrap()
                    .canonical()
                    .unwrap()
                    .control_points
                    .clone();
                n[0].distance(*n.last().unwrap())
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Review r1 of #18771, items 2 and 4: at unit scale a directrix or slab line
    /// through a domain corner, the sweep near a side, gives two computed points
    /// `1e-13` apart that are one point of the region. They are one point to their
    /// computed errors (a `mu` error over the sweep's component along the side), so
    /// the region builds, closed and of the right area, as on main; the head of
    /// #18771 declined each (the gap above `16 eps m`, below `SM_EFF_ZERO`).
    #[test]
    fn corner_coincident_regions_at_unit_scale_build() {
        let k = k();
        let cases = [
            (
                0,
                4.714_068_012_625_690_86,
                (
                    0.784_676_612_296_307_9,
                    0.082_079_752_251_084_21,
                    0.121_534_392_499_686_12,
                ),
            ),
            (
                1,
                -1.153_269_977_747_679e-3,
                (
                    0.848_373_173_117_043_3,
                    0.887_478_476_998_965_9,
                    0.135_842_471_966_865_72,
                ),
            ),
            (
                1,
                4.714_645_337_743_938_57,
                (
                    0.907_369_364_922_563_3,
                    0.338_473_897_099_659_25,
                    0.037_817_098_211_816_56,
                ),
            ),
            (
                2,
                3.563_739_902_634_357_03,
                (
                    0.716_500_464_656_385,
                    0.904_557_459_929_209,
                    0.726_036_532_991_460_3,
                ),
            ),
        ];
        for (i, &(kind, th, f)) in cases.iter().enumerate() {
            let o = if i == 3 { 0.0 } else { 1.0 };
            let (r, plane, area) = corner_probe(&k, kind, true, o, 1.0, th, f);
            assert_region(&r, &plane, area);
        }
    }

    /// Review r1 of #18771, item 3: far from the origin the same coincidences leave
    /// two computed points of rounding noise apart (`6e-9` at `1e6` with `s = 1e3`,
    /// `2e-12` at `37`), above `16 eps m`: the head of #18771 emitted each as a tiny
    /// boundary edge. Within their computed errors and `SM_EFF_ZERO m` they are no
    /// edge: every curve is longer than `1e-3 s` and the boundary closes (to rounding
    /// at `37`, to the dropped noise below `SM_EFF_ZERO m` at `1e6`) around the
    /// region's area.
    #[test]
    fn corner_noise_far_from_the_origin_gives_no_tiny_edge() {
        let k = k();
        let (r, plane, area) = corner_probe(
            &k,
            0,
            true,
            1e6,
            1e3,
            4.689_916_370_853_183_03,
            (
                0.831_315_404_509_208_6,
                0.327_520_607_221_003_6,
                0.206_703_038_557_221_83,
            ),
        );
        assert!(shortest_curve(&r) > 1.0, "{}", shortest_curve(&r));
        assert_region_closing_to(&r, &plane, area, EFF_ZERO);
        let (r, plane, area) = corner_probe(
            &k,
            2,
            false,
            37.0,
            1.0,
            3.469_142_466_323_665_16e-3,
            (
                0.677_557_068_372_655_4,
                0.888_683_823_425_455_3,
                0.834_298_343_197_838_4,
            ),
        );
        assert!(shortest_curve(&r) > 1e-3, "{}", shortest_curve(&r));
        assert_region(&r, &plane, area);
    }

    /// Review r2 of #18771, B1: a slab in the box `[0, 1e-3]^2` of `z = 0`, swept at
    /// 30 degrees, from the fold `a`-`c`-`b` whose generator then leaves the plane to
    /// `z = 1e5`. The slab's `beta` line passes `1e-10` in `mu` above the corner
    /// `(0, 0)`, so the polygon has a real edge `1.15e-10` long there (above
    /// `SM_EFF_ZERO` and far above `SM_EFF_ZERO m`, `m = 1e-3`). The far control
    /// point (read by the evaluations at `b`) makes the error bound of the
    /// generator's evaluations about `2e-10`, which puts the two ends within their
    /// bounds: at a8f0d30cd the slab merged them (without the `SM_EFF_ZERO m` cap)
    /// and lost the edge. The edge stays, with the region's five sides and exact area.
    #[test]
    fn slab_keeps_a_real_short_edge_beside_a_far_generator() {
        let k = k();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1e-3, 1e-3);
        let plane = xy_plane(dom);
        let th = std::f64::consts::FRAC_PI_6;
        let (sn, cs) = det::sin_cos(th);
        let mu = |p: (f64, f64)| -sn * p.0 + cs * p.1;
        let at_mu = |u: f64, m: f64| (u, (m + sn * u) / cs);
        let (a, c, b) = (at_mu(5e-4, 1e-10), at_mu(6e-4, -2e-4), at_mu(3e-4, -1e-4));
        let far = (b.0, b.1, 1e5);
        let pts = [(a.0, a.1, 0.0), (c.0, c.1, 0.0), (b.0, b.1, 0.0), far];
        let s = swept(&k, &pts, None, Vec3::new(cs, sn, 0.0));
        let gdom = Extent2d::from_bounds(0.0, -1.0, 3.0, 1.0);
        let r = s
            .intersect_with_plane(&k, &gdom, &plane, &plane.natural_uv_domain(), None)
            .unwrap();
        let (alpha, beta) = (mu(c), mu(a).max(mu(b)));
        let boxp = [
            Point2::new(0.0, 0.0),
            Point2::new(1e-3, 0.0),
            Point2::new(1e-3, 1e-3),
            Point2::new(0.0, 1e-3),
        ];
        let region = cut(&boxp, &|p: Point2| mu((p.x, p.y)) - alpha);
        let region = cut(&region, &|p: Point2| beta - mu((p.x, p.y)));
        assert_eq!(region.len(), 5);
        assert_eq!(r.curves_3d.len(), 5, "{:?}", r.curves_3d.len());
        let short = shortest_curve(&r);
        assert!(short > 1e-10 && short < 2e-10, "{short:e}");
        assert_region(&r, &plane, uv_area(&region).abs());
    }

    #[test]
    fn non_parallel_extrusions_need_more() {
        let k = k();
        let a = extrusion();
        let mut line = Line::from_points(Point3::ZERO, Point3::new(1.0, 1.0, 0.0), 3);
        line.make_nurb().unwrap();
        let b = SurfOfExtrusion::create_canonical(&k, Curve::from(line), Vec3::new(1.0, 0.0, 1.0))
            .unwrap();
        let r = a.intersect_with_surf_of_extrusion(&k, &b, None).unwrap();
        assert!(r.needs_more_intersections);
        assert!(r.curves_3d.is_empty());
    }

    /// tangency-labs/solidcraft#18488: a V-shaped degree-1 profile `(-1, 0) -> (0, 1) ->
    /// (1, 0)` swept 2 along z, cut by the plane `z = 1 + 0.3 x + 0.2 y` (a bilinear
    /// B-spline, so the general intersection runs). Over the profile point `(x, y)` the
    /// plane is at that height, so the intersection is the polyline `(-1, 0, 0.7) ->
    /// (0, 1, 1.2) -> (1, 0, 1.3)`: one component, with a corner where it crosses the
    /// profile's knot line `u = 1`. It is one crossing curve from one end to the other,
    /// with a point at the corner, on that line.
    #[test]
    fn a_corner_on_a_degree_1_knot_line_stays_one_curve() {
        let k = k();
        let s = swept(
            &k,
            &[(-1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (1.0, 0.0, 0.0)],
            None,
            Vec3::new(0.0, 0.0, 2.0),
        );
        let z = |x: f64, y: f64| 1.0 + 0.3 * x + 0.2 * y;
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(-2.0, -1.0, z(-2.0, -1.0)),
                Vec3::new(2.0, -1.0, z(2.0, -1.0)),
                Vec3::new(-2.0, 2.0, z(-2.0, 2.0)),
                Vec3::new(2.0, 2.0, z(2.0, 2.0)),
            )
            .unwrap(),
        );
        let d = s.base().natural_uv_domain();
        let od = plane.natural_uv_domain_with_nurb(&k).unwrap();
        let tol = 1e-6;
        let r = s
            .global_surface_intersect(
                &k,
                &d,
                IntersectTarget::Surface(&plane),
                &od,
                [true, true],
                Some(tol),
                None,
            )
            .unwrap();
        assert_eq!(r.curves_3d.len(), 1, "{:?}", r.curve_types);
        assert_eq!(r.curve_types, [TsectCurveType::Crossing]);
        // the trace's points are Newton roots within its approximation tolerance
        let c = &r.curves_3d[0];
        let ivl = c.natural_interval();
        let ends = [ivl.min(), ivl.max()].map(|t| c.evaluate_point(&k, t).unwrap());
        let (a, b) = (Vec3::new(-1.0, 0.0, 0.7), Vec3::new(1.0, 0.0, 1.3));
        let ends_ok = |p: Vec3, q: Vec3| ends[0].distance(p) < tol && ends[1].distance(q) < tol;
        assert!(ends_ok(a, b) || ends_ok(b, a), "{ends:?}");
        // a knot of the curve at the corner, where its UV curve on the extrusion is on the
        // profile's knot line
        let corner = Vec3::new(0.0, 1.0, 1.2);
        let CurveKind::BSpline(bc) = c.kind() else {
            panic!("a traced curve is a B-spline");
        };
        // (the nearest: the trace's steps shrink as it nears the corner, so knots before it
        // can lie within the tolerance of it too)
        let (at, gap) = bc
            .knots(None)
            .unwrap()
            .0
            .into_iter()
            .map(|t| (t, c.evaluate_point(&k, t).unwrap().distance(corner)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert!(gap < tol, "no curve knot at the corner: {gap:e}");
        let uv = r.surface1_uv_curves[0]
            .as_ref()
            .unwrap()
            .evaluate_point(&k, at)
            .unwrap();
        assert_eq!(uv.x, 1.0, "{uv:?}");
        // the sweep is 2 long over v in [0, 1]: the corner's height 1.2 is v = 0.6, within
        // the tolerance over |S_v| = 2
        assert!((uv.y - 0.6).abs() < tol / 2.0, "{uv:?}");
        // Each leg of the polyline is a straight line, and every span's ends are roots
        // within the tolerance with tangents along their leg (n1 x n2), so its control
        // points lie within the tolerance of that leg: a tangent from the wrong side of the
        // corner bends a span away from it. Every control point is checked, so no span is
        // missed however short it is
        let to_leg = |p: Vec3, a: Vec3, b: Vec3| {
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
            p.distance(a + ab * t)
        };
        let (cpts, _) = bc.control_polygon().unwrap();
        for p in cpts {
            let d = to_leg(p, a, corner).min(to_leg(p, corner, b));
            assert!(d < tol, "control point {p:?} is {d:e} from the polyline");
        }
    }

    #[test]
    fn trim_rejects_a_larger_domain() {
        let k = k();
        let mut s = extrusion();
        let d = s.base().natural_uv_domain();
        let mut big = d;
        big.expand_absolute(1.0);
        let e = s.trim_with_domain(&k, &big).unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::TrimDomainOutside)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::OutsideDomain);
        assert!(s.trim_with_domain(&k, &d).is_ok());
    }

    #[test]
    fn truncated_binary_record_fails() {
        let k = k();
        let mut db = DatabaseReader::new();
        db.open_for_read(vec![0u8; 20], FileType::Binary);
        assert!(SurfOfExtrusion::read_from_db(&k, &mut db, 30).is_err());
    }

    #[test]
    fn orientation_codes() {
        assert_eq!(orientation_from_code(4).unwrap(), CurveOrientType::Linear);
        assert!(orientation_from_code(6).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
