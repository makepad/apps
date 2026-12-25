
    use super::*;
    use crate::error::SM_ERR_NULL_POINTER;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::intersect::adv_surface_intersector::NoSurfaceHandle;
    use crate::intersect::surface_intersector::p4::MAX_START_LOOP_TRACE_STEPS;
    use crate::math::det;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::surface::plane::Plane;
    use crate::surface::sphere::Sphere;

    fn plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::from(Plane::new(
            Vec3::from_array(o),
            Vec3::from_array(x),
            Vec3::from_array(y),
            Point2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn unit() -> Extent2d {
        Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
    }

    #[test]
    fn ordering_cylinder_starts_stops_on_cancellation() {
        use crate::kernel::CancelToken;
        use crate::surface::cone::Cone;

        let mut k = Kernel::default();
        let cylinder = Surface::from(
            Cone::create_canonical_cylinder(&k, &Axis2Placement::IDENTITY, 2.0).unwrap(),
        );
        let mut intersector =
            SurfaceIntersector::new(&k, &cylinder, &unit(), &cylinder, &unit(), false).unwrap();
        let first = intersector.alloc_point(TsectPnt::new());
        let second = intersector.alloc_point(TsectPnt::new());
        intersector.start_points.extend([first, second]);
        k.set_cancel_token(CancelToken::after_polls(2));

        let error = prioritize_grazing_cylinder_starts(&k, &mut intersector).unwrap_err();

        assert!(error.is_cancelled());
        assert_eq!(intersector.start_points(), &[first, second]);
    }

    fn corner(u: f64, v: f64) -> Extent2d {
        Extent2d::from_bounds(u - 0.1, v - 0.1, u + 0.1, v + 0.1)
    }

    /// The cut of fuzz seed 141 (SolidCraft's boolean regression): a R10 sphere about
    /// (22.5, -10, -12.5) against a R22.5 cylinder about z whose seam is at +x. They meet in a
    /// closed curve that touches the seam at (22.5, 0, -12.5) and stays inside the domain. Its
    /// trace starts there, at a boundary point, and the step that comes back round lands on it
    /// exactly. The trace never tested for that and went round until it stopped at 5,000
    /// points, which then began the curve the interior trace flushed. Now it closes there: one
    /// curve, once round (about 60.2 long), on a trace of about 150 points.
    #[test]
    fn a_closed_curve_touching_the_seam_is_traced_once_round() {
        let k = &Kernel::default();
        let mut c = crate::surface::cone::Cone::new_cylinder_bounded(
            Vec3::new(0.0, 0.0, -27.5),
            Vec3::X,
            Vec3::Y,
            22.5,
            0.0,
            360.0,
            27.5,
            false,
            false,
            false,
        );
        c.make_nurb(k).unwrap();
        let cylinder = Surface::from(c);
        let sphere = Surface::from(
            Sphere::new(
                k,
                Vec3::new(22.5, -10.0, -12.5),
                Vec3::X,
                Vec3::Y,
                Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
                10.0,
                crate::surface::sphere::SphereOptions::default(),
            )
            .unwrap(),
        );
        let d1 = cylinder.natural_uv_domain_with_nurb(k).unwrap();
        let d2 = sphere.natural_uv_domain_with_nurb(k).unwrap();
        let out =
            do_intersection(k, &cylinder, &d1, &sphere, &d2, [true, true], None, None).unwrap();
        let lengths: Vec<(f64, usize)> = out
            .curves_3d
            .iter()
            .map(|c| {
                let i = c.natural_interval();
                let n = 20_000;
                let at = |j: usize| {
                    c.evaluate_point(k, i.min() + (i.max() - i.min()) * j as f64 / n as f64)
                        .unwrap()
                };
                ((0..n).map(|j| at(j).distance(at(j + 1))).sum(), n)
            })
            .collect();
        let long: Vec<f64> = lengths
            .iter()
            .map(|&(l, _)| l)
            .filter(|&l| l > 1.0)
            .collect();
        assert_eq!(long.len(), 1, "one closed curve: {lengths:?}");
        assert!(
            (long[0] - 60.2).abs() < 0.1,
            "once round, about 60.2 long: {lengths:?}"
        );
    }

    #[test]
    fn grazing_corner_leaving_the_other_surface_is_a_touching_point() {
        let k = &Kernel::default();
        // B starts at A's corner (1, 1, 0) and leaves A (along (1, 1, 0) and z)
        let s = 0.5_f64.sqrt();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([1.0, 1.0, 0.0], [s, s, 0.0], [0.0, 0.0, 1.0]);
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let (more, touching) = si
            .grazing_box_process(k, &corner(1.0, 1.0), &corner(0.0, 0.0))
            .unwrap();
        assert!(!more);
        let g = touching.unwrap();
        assert_eq!(g.curve_type, TsectCurveType::Touching);
        assert_eq!(g.deviation, 0.0);
        let p = g.curve_3d.evaluate_point(k, 0.5).unwrap();
        assert!(p.distance(Vec3::new(1.0, 1.0, 0.0)) < 1e-15);
        let uv2 = g.uv_curves[1].evaluate_point(k, 0.0).unwrap();
        assert!(uv2.distance(Vec3::ZERO) < 1e-15);
    }

    #[test]
    fn grazing_corner_entering_the_other_surface_needs_more_work() {
        let k = &Kernel::default();
        // B's u axis runs back over A from its corner
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([1.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let (more, touching) = si
            .grazing_box_process(k, &corner(1.0, 1.0), &corner(0.0, 0.0))
            .unwrap();
        assert!(more);
        assert!(touching.is_none());
    }

    #[test]
    fn grazing_without_coincident_corners_needs_more_work() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        // corners in both domains, 1 apart
        let (more, touching) = si.grazing_box_process(k, &unit(), &unit()).unwrap();
        assert!(more);
        assert!(touching.is_none());
        // no corner inside the intersection domains
        let inner = Extent2d::from_bounds(0.4, 0.4, 0.6, 0.6);
        let (more, _) = si.grazing_box_process(k, &inner, &inner).unwrap();
        assert!(more);
    }

    /// Two plane patches whose corners pass 9.9 apart (they do not cross: the line
    /// where their planes meet leaves A at t = -23158.91 and enters B only up to
    /// t = -23169.29), intersected with a tolerance of 2785 (goldens
    /// `intersect.surface_intersector_p5` gen0236). The boundary search finds a
    /// touching point at A's corner and a start point within the tolerance of it,
    /// which traces no curve. The touching point used to be dropped for that start
    /// point, leaving no answer; it is now added at the end, since no curve found
    /// covers it (WR-51 made the start point test a real distance of the tolerance,
    /// which reaches this start point).
    /// A touching point left for a start point is checked against the curves that
    /// remain once the degenerate curves lying on other curves are removed. Here the
    /// touching point P is covered only by a degenerate curve D (within 4 tol of it).
    /// D lies on the line C (0.9 tol past its end) and is removed. P, on the planes'
    /// meet 3 tol past C's end, is on no curve left (its surface gaps are all zero, so
    /// the mid-gap test does not join it to C) and is the contact's only report.
    /// Checked against the curves before the removal, P was dropped together with D.
    #[test]
    fn a_touching_point_covered_only_by_a_removed_degenerate_curve_is_kept() {
        use super::super::p3::{push_touching_curve, DeferredTouching};
        let k = &Kernel::default();
        // z = 0 and y = 0.5: they meet along x
        let a = plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let tol = si.this_approx_tol_3d();
        assert!(tol > 0.0 && tol < 0.01, "{tol}");
        let touching = |p: Point3, uv: [f64; 2]| {
            let mut t = TsectPnt::new();
            *t.srf_pos_mut(SrfIndex::First) = p;
            *t.srf_pos_mut(SrfIndex::Second) = p;
            *t.uv_pos_mut(SrfIndex::First) = Point2::new(uv[0], uv[1]);
            *t.uv_pos_mut(SrfIndex::Second) = Point2::new(uv[0], uv[1]);
            t
        };
        let c_end = Vec3::new(0.5, 0.5, 0.0);
        let dp = c_end + Vec3::new(0.9 * tol, 0.0, 0.0);
        let pp = c_end + Vec3::new(3.0 * tol, 0.0, 0.0);
        let mut found = TsectCurves::default();
        let line = |dim, p: Point3, q: Point3| {
            Curve::from(BSplineCurve::create_line_segment(dim, p, q).unwrap())
        };
        found
            .curves_3d
            .push(line(3, Vec3::new(0.1, 0.5, 0.0), c_end));
        found.uv_curves[0].push(line(2, Vec3::new(0.1, 0.5, 0.0), Vec3::new(0.5, 0.5, 0.0)));
        found.uv_curves[1].push(line(2, Vec3::new(0.1, 0.5, 0.0), Vec3::new(0.5, 0.5, 0.0)));
        found.curve_types.push(TsectCurveType::Crossing);
        found.deviations.push(0.0);
        push_touching_curve(&mut found, dp, &touching(dp, [dp.x, dp.y])).unwrap();
        // P's boundary curve: A's iso line u = P.x across C, which C does not run
        // along, so only the removal of D decides P (not the #11749 crossing rule)
        let boundary = line(3, Vec3::new(pp.x, 0.0, 0.0), Vec3::new(pp.x, 1.0, 0.0));
        si.deferred_touching = vec![DeferredTouching::new(
            pp,
            touching(pp, [pp.x, pp.y]),
            boundary,
        )];
        // the premises: D is on C, P is on D and not on C
        assert!(si
            .is_point_on_curve(k, dp, &found.curves_3d[..1], None)
            .unwrap());
        assert!(pp.distance(dp) < 4.0 * tol);
        assert!(!si
            .is_point_on_curve(k, pp, &found.curves_3d[..1], None)
            .unwrap());
        assert!(si.is_point_on_curve(k, pp, &found.curves_3d, None).unwrap());

        remove_covered_degenerate_curves_then_add_touching(&mut si, k, &mut found).unwrap();
        assert!(si.deferred_touching.is_empty());
        assert_eq!(found.curves_3d.len(), 2);
        assert_eq!(
            found.curve_types,
            [TsectCurveType::Crossing, TsectCurveType::Touching]
        );
        assert_eq!(found.curves_3d[1].evaluate_point(k, 0.0).unwrap(), pp);
        assert_eq!(found.uv_curves[0].len(), 2);
        assert_eq!(found.uv_curves[1].len(), 2);
        assert_eq!(found.deviations, [0.0, 0.0]);
    }

    #[test]
    fn a_touching_point_no_curve_covers_is_kept() {
        let k = &Kernel::default();
        let la = 17_328.120_691_213_055;
        let lb = 11_527.965_487_154_615;
        let oa = [
            -534.257_546_242_803_1,
            3_609.235_629_132_970_6,
            14_227.419_314_424_104,
        ];
        let xa = [
            -0.996_769_538_633_399_7,
            -0.073_244_498_176_162_2,
            -0.032_950_422_447_696_89,
        ];
        let ya = [
            -0.073_610_447_371_212_76,
            0.669_038_560_874_377_2,
            0.739_573_462_274_676_4,
        ];
        let ob = [
            -27_685.723_579_420_985,
            102.485_228_779_159_39,
            26_996.495_008_515_747,
        ];
        let xb = [
            0.967_335_014_604_463_7,
            0.228_281_315_927_273_74,
            -0.110_229_806_852_292_79,
        ];
        let yb = [
            -0.222_193_158_638_955_42,
            0.972_844_457_931_221_4,
            0.064_837_187_836_549_17,
        ];
        let patch = |o, x, y, l: f64| {
            Surface::from(Plane::new(
                Vec3::from_array(o),
                Vec3::from_array(x),
                Vec3::from_array(y),
                Point2::new(1.0, 1.0),
                &Extent2d::from_bounds(0.0, 0.0, l, l),
            ))
        };
        let (a, b) = (patch(oa, xa, ya, la), patch(ob, xb, yb, lb));
        let (da, db) = (
            Extent2d::from_bounds(0.0, 0.0, la, la),
            Extent2d::from_bounds(0.0, 0.0, lb, lb),
        );
        let tol = 2_785.330_913_332_592_4;
        let r = do_intersection(k, &a, &da, &b, &db, [false, true], Some(tol), None).unwrap();

        assert_eq!(r.curves_3d.len(), 1, "{r:?}");
        assert_eq!(r.curve_types, vec![TsectCurveType::Touching]);
        let c3 = r.curves_3d.first().unwrap();
        assert!(c3.is_degenerate(k, EFF_ZERO, None).unwrap());
        let p = c3.evaluate_point(k, 0.0).unwrap();
        let uv1 = r.surface1_uv_curves[0]
            .as_ref()
            .unwrap()
            .evaluate_point(k, 0.0)
            .unwrap();
        let uv2 = r.surface2_uv_curves[0]
            .as_ref()
            .unwrap()
            .evaluate_point(k, 0.0)
            .unwrap();
        // A's corner (la, la), on B's edge u = lb, inside B's v range
        assert_eq!((uv1.x, uv1.y), (la, la));
        assert_eq!(uv2.x, lb);
        assert!(uv2.y > 0.0 && uv2.y < lb);
        // The point is midway between its two surface points, which are its UV
        // points on A and B; its deviation is their distance, and it lies within
        // the tolerance of both patches.
        let on = |o: [f64; 3], x: [f64; 3], y: [f64; 3], uv: Vec3| {
            Vec3::from_array(o) + Vec3::from_array(x) * uv.x + Vec3::from_array(y) * uv.y
        };
        let (pa, pb) = (on(oa, xa, ya, uv1), on(ob, xb, yb, uv2));
        let dev = *r.deviations.first().unwrap();
        assert!((dev - pa.distance(pb)).abs() <= 1e-9 * dev);
        // never closer than the patches' 9.9 separation, and far inside the tolerance
        assert!(dev > 9.9 && dev < 11.0, "{dev}");
        assert!(p.distance(pa) <= 0.5 * dev * (1.0 + 1e-9));
        assert!(p.distance(pb) <= 0.5 * dev * (1.0 + 1e-9));
        assert!(p.distance(pa) < tol && p.distance(pb) < tol);
    }

    #[test]
    fn no_cache_is_a_null_pointer() {
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let k = Kernel::default();
        let mut ssi: AdvSurfaceIntersector<'_, '_, NoSurfaceHandle> =
            AdvSurfaceIntersector::new(&k, &a, &unit(), &b, &unit(), false).unwrap();
        let mut caches: Vec<SurfaceCache<NoSurfaceHandle>> = Vec::new();
        let e = ssi
            .do_intersection_with_caches(&k, &mut caches, Some(0.5), Some(0.1))
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::NoSurfaceCaches)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        // the tolerances are set first
        assert_eq!(ssi.base.this_approx_tol_3d, 0.5);
        assert_eq!(ssi.base.this_ang_tol_rad, 0.1);
    }

    /// [`do_intersection`] of a unit sphere with the plane z = 0.5 (the surfaces of
    /// `tangent_tracer`'s tests), the start-point loop bounded to `steps` trace steps.
    fn sphere_cut_with_trace_steps(k: &Kernel, steps: u64) -> Result<SurfaceIntersection> {
        let sphere =
            Surface::from(Sphere::create_canonical(k, &Axis2Placement::default(), 1.0).unwrap());
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(-1.0, -1.0, 0.5),
                Vec3::new(1.0, -1.0, 0.5),
                Vec3::new(-1.0, 1.0, 0.5),
                Vec3::new(1.0, 1.0, 0.5),
            )
            .unwrap(),
        );
        let d1 = sphere.natural_uv_domain_with_nurb(k).unwrap();
        let d2 = plane.natural_uv_domain_with_nurb(k).unwrap();
        // as `do_intersection`, with the bound lowered
        let mut caches: Vec<SurfaceCache<IntersectionSurface>>;
        let mut ssi: AdvSurfaceIntersector<'_, '_, IntersectionSurface> =
            AdvSurfaceIntersector::new(k, &sphere, &d1, &plane, &d2, false).unwrap();
        ssi.base.start_loop_trace_steps = steps;
        caches = intersection_surface_caches(
            k,
            &ssi.base,
            [IntersectionSurface::First, IntersectionSurface::Second],
        )
        .unwrap();
        ssi.do_intersection_with_caches(k, &mut caches, None, None)
    }

    /// The passed-on statuses (WR-662 addendum, fork bcc6f01): with no failing status
    /// the passed-on sites (the boundary intervals and trims, the box intersection, the
    /// start and through points, the degenerate-curve point) refuse nothing. Coverage
    /// only: a sphere cut inside the plane's domain and two planes crossing at their
    /// domains' boundaries give curves.
    #[test]
    fn intersections_are_the_same_with_statuses_passed_on() {
        let sphere_k = Kernel::default();
        let sphere = Surface::from(
            Sphere::create_canonical(&sphere_k, &Axis2Placement::default(), 1.0).unwrap(),
        );
        let cut = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(-1.0, -1.0, 0.5),
                Vec3::new(1.0, -1.0, 0.5),
                Vec3::new(-1.0, 1.0, 0.5),
                Vec3::new(1.0, 1.0, 0.5),
            )
            .unwrap(),
        );
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let run = |s1: &Surface, s2: &Surface| {
            let k = Kernel::default();
            let d1 = s1.natural_uv_domain_with_nurb(&k).unwrap();
            let d2 = s2.natural_uv_domain_with_nurb(&k).unwrap();
            let r = do_intersection(&k, s1, &d1, s2, &d2, [true, true], None, None).unwrap();
            r.curves_3d
                .iter()
                .map(|c| {
                    let ivl = c.natural_interval();
                    (
                        c.evaluate_point(&k, ivl.min()).unwrap(),
                        c.evaluate_point(&k, ivl.max()).unwrap(),
                    )
                })
                .collect::<Vec<_>>()
        };
        for (s1, s2) in [(&sphere, &cut), (&a, &b)] {
            assert!(!run(s1, s2).is_empty());
        }
    }

    /// A curve lies on the surfaces where its points are within the tolerance of both
    /// surfaces' points along its UV curves; one farther off, or one without a UV curve,
    /// is not shown to.
    #[test]
    fn a_curve_off_a_surface_by_more_than_the_tolerance_is_not_on_it() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let k = Kernel::default();
        let flat = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let line = |a: [f64; 3], b: [f64; 3]| {
            Curve::from(
                BSplineCurve::create_line_segment(3, Point3::from(a), Point3::from(b)).unwrap(),
            )
        };
        let tol = 1e-5;
        let at = |z: f64, uv: bool| SurfaceIntersection {
            curves_3d: vec![line([0.2, 0.5, z], [0.8, 0.5, z])],
            surface1_uv_curves: vec![uv.then(|| line([0.2, 0.5, 0.0], [0.8, 0.5, 0.0]))],
            surface2_uv_curves: vec![uv.then(|| line([0.2, 0.5, 0.0], [0.8, 0.5, 0.0]))],
            curve_types: vec![TsectCurveType::default()],
            deviations: vec![z],
        };
        let on = |found: &SurfaceIntersection| {
            curves_on_surfaces(&k, [&flat, &flat], found, tol).unwrap()
        };
        assert!(on(&at(0.5 * tol, true)));
        assert!(!on(&at(2.0 * tol, true)));
        assert!(!on(&at(0.0, false)));
    }

    /// The net's answer is kept only when it holds curves on the definitions: an empty one
    /// is run again with the definitions (outside any scope), a cancellation passes
    /// through, and a round whose bound is past the tolerance is run once, exactly.
    #[test]
    fn a_net_answer_that_shows_nothing_is_run_again_on_the_definition() {
        let (k, round) = crate::surface::extend::test_support::round_blend(1, true);
        let bound = round.definition().bound;
        let round = Surface::from(round);
        let tolerances = std::cell::RefCell::new(Vec::new());
        let run = |answer: fn() -> Result<SurfaceIntersection>| {
            tolerances.borrow_mut().clear();
            let r = on_nets_within_tolerance(&k, [&round, &round], 2.0 * bound, || {
                tolerances.borrow_mut().push(NetScope::tolerance(&k));
                if tolerances.borrow().len() == 1 {
                    answer()
                } else {
                    Ok(SurfaceIntersection::default())
                }
            });
            (r, tolerances.borrow().clone())
        };
        let (r, asked) = run(|| Ok(SurfaceIntersection::default()));
        assert!(r.is_ok());
        assert_eq!(asked, [2.0 * bound, 0.0]);
        // a curve the net found, its deviation past the tolerance: run again exactly
        let (r, asked) = run(|| {
            use crate::nurbs::b_spline_curve::BSplineCurve;
            let line = |a: Point3, b: Point3| {
                Curve::from(BSplineCurve::create_line_segment(3, a, b).unwrap())
            };
            let (a, b) = (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0));
            Ok(SurfaceIntersection {
                curves_3d: vec![line(a, b)],
                surface1_uv_curves: vec![Some(line(a, b))],
                surface2_uv_curves: vec![Some(line(a, b))],
                curve_types: vec![TsectCurveType::default()],
                deviations: vec![f64::INFINITY],
            })
        });
        assert!(r.is_ok_and(|found| found.curves_3d.is_empty()));
        assert_eq!(asked, [2.0 * bound, 0.0]);
        let (r, asked) = run(|| Err(SolidError::cancelled("test")));
        assert!(r.is_err_and(|e| e.is_cancelled()));
        assert_eq!(asked, [2.0 * bound]);
        tolerances.borrow_mut().clear();
        let r = on_nets_within_tolerance(&k, [&round, &round], 0.5 * bound, || {
            tolerances.borrow_mut().push(NetScope::tolerance(&k));
            Ok(SurfaceIntersection::default())
        });
        assert!(r.is_ok());
        assert_eq!(*tolerances.borrow(), [0.0]);
    }

    /// A round whose net lies within the intersection's tolerance is intersected on its
    /// net (the definition is evaluated less), and the section across it found there lies on
    /// the round's definition: the same curves, ends within the tolerance, as the
    /// definition's own intersection, which runs where the tolerance is below the net's
    /// bound.
    #[test]
    fn a_round_within_the_tolerance_is_intersected_on_its_net() {
        let (k, round) = crate::surface::extend::test_support::round_blend(1, true);
        let bound = round.definition().bound;
        let round = Surface::from(round);
        let across = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(5.0, -1.0, -1.0),
                Vec3::new(5.0, 11.0, -1.0),
                Vec3::new(5.0, -1.0, 11.0),
                Vec3::new(5.0, 11.0, 11.0),
            )
            .unwrap(),
        );
        let d1 = round.natural_uv_domain_with_nurb(&k).unwrap();
        let d2 = across.natural_uv_domain_with_nurb(&k).unwrap();
        let solves = || k.blend_counts.get().evaluations;
        let ends = |tol: f64| {
            let r = do_intersection(&k, &round, &d1, &across, &d2, [true, true], Some(tol), None)
                .unwrap();
            assert!(curves_on_surfaces(&k, [&round, &across], &r, tol).unwrap());
            r.curves_3d
                .iter()
                .map(|c| {
                    let ivl = c.natural_interval();
                    let a = c.evaluate_point(&k, ivl.min()).unwrap();
                    let b = c.evaluate_point(&k, ivl.max()).unwrap();
                    if (a.x, a.y, a.z) <= (b.x, b.y, b.z) {
                        (a, b)
                    } else {
                        (b, a)
                    }
                })
                .collect::<Vec<_>>()
        };
        let tol = 1e-5;
        assert!(bound <= tol, "{bound}");
        let before = solves();
        let on_net = ends(tol);
        let on_net_solves = solves() - before;
        let before = solves();
        let exact = ends(0.5 * bound);
        let exact_solves = solves() - before;
        // the net answered the trace: the definition was solved only to check its curves
        assert!(
            on_net_solves < exact_solves,
            "{on_net_solves} {exact_solves}"
        );
        assert_eq!(on_net.len(), exact.len());
        assert!(!on_net.is_empty());
        for ((a, b), (c, d)) in on_net.iter().zip(&exact) {
            assert!(
                a.distance(*c) <= tol && b.distance(*d) <= tol,
                "{a:?} {b:?} {c:?} {d:?}"
            );
        }
    }

    /// HANG-52 through `DoIntersection`: the start-point loop's traces are bounded, the
    /// bound's refusal fails the intersection with the too-many error, and the real
    /// bound changes no curve.
    #[test]
    fn do_intersection_bounds_its_start_point_loop_traces() {
        let k = Kernel::default();
        let on = sphere_cut_with_trace_steps(&k, MAX_START_LOOP_TRACE_STEPS).unwrap();
        assert!(!on.curves_3d.is_empty());

        assert!(matches!(
            sphere_cut_with_trace_steps(&k, 1),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// A cache context whose cache preparation fails (as a caller's identity
    /// resolution can).
    struct FailingContext;

    impl SurfaceSolveContext<NoSurfaceHandle> for FailingContext {
        fn build_surface_cache(
            &mut self,
            _k: &Kernel,
            _surface: &Surface,
            _handle: Option<NoSurfaceHandle>,
        ) -> Result<SurfaceCache<NoSurfaceHandle>> {
            Err(SolidError::invalid_input("test::identity", "no such face"))
        }
        fn face_queries(&self) -> Option<&dyn FaceQueries<NoSurfaceHandle>> {
            None
        }
    }

    #[test]
    fn intersection_caches_keep_the_context_error_as_their_cause() {
        let k = Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let si = SurfaceIntersector::new(&k, &a, &unit(), &b, &unit(), false).unwrap();
        let e = intersection_surface_caches_with_context(
            &k,
            &si,
            [Some(NoSurfaceHandle), Some(NoSurfaceHandle)],
            &mut FailingContext,
        )
        .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::SurfaceCacheNotBuilt)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(
            e.cause(),
            Some(&SolidError::invalid_input("test::identity", "no such face"))
        );
    }

    #[test]
    fn do_intersection_keeps_the_tree_build_error_as_its_cause() {
        let k = Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let mut ssi: AdvSurfaceIntersector<'_, '_, NoSurfaceHandle> =
            AdvSurfaceIntersector::new(&k, &a, &unit(), &b, &unit(), false).unwrap();
        // a B-spline surface with no NURB: its tree cannot be built
        let empty = Surface::from(BSplineSurface::new());
        let mut cache: SurfaceCache<NoSurfaceHandle> = SurfaceCache::new(
            empty.clone(),
            unit(),
            crate::surface::surface_cache::SurfaceCacheOptions::default(),
        );
        let built = cache.get_tree(&k).map(|_| ()).unwrap_err();
        let mut caches = vec![
            SurfaceCache::new(
                empty.clone(),
                unit(),
                crate::surface::surface_cache::SurfaceCacheOptions::default(),
            ),
            SurfaceCache::new(
                empty,
                unit(),
                crate::surface::surface_cache::SurfaceCacheOptions::default(),
            ),
        ];
        let e = ssi
            .do_intersection_with_caches(&k, &mut caches, Some(0.5), Some(0.1))
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::SurfaceCacheNotBuilt)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.cause(), Some(&built));
    }

    /// A ribbon closed round a figure eight (#18117): a vertical segment of height 2 swept
    /// along the curve (10 sin t, 10 sin t cos t) from `t = start` round once, closed on a seam
    /// at that point; the eight crosses itself at the origin.
    fn figure_eight_ribbon(start: f64) -> Surface {
        use crate::nurbs::crv_fit::p1::ParamMethod;
        let mut points: Vec<Point3> = (0..16)
            .map(|i| {
                let t = start + std::f64::consts::TAU * f64::from(i) / 16.0;
                Point3::new(10.0 * det::sin(t), 10.0 * det::sin(t) * det::cos(t), 0.0)
            })
            .collect();
        let first = points.first().copied().unwrap();
        points.push(first);
        let path = BSplineCurve::interpolate_points(
            &points,
            None,
            3,
            None,
            None,
            true,
            ParamMethod::ChordLength,
        )
        .unwrap();
        let segment = BSplineCurve::interpolate_points(
            &[Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 2.0)],
            None,
            1,
            None,
            None,
            false,
            ParamMethod::ChordLength,
        )
        .unwrap();
        Surface::from(
            BSplineSurface::create_sweep_surface(&segment, &path, None, true, 1e-4).unwrap(),
        )
    }

    /// Whether `c` is a vertical line (one x and y along it) through a point within `r` of
    /// the axis.
    fn vertical_line_near_axis(k: &Kernel, c: &Curve, r: f64) -> bool {
        let iv = c.natural_interval();
        let p: Vec<Point3> = [0.0, 0.5, 1.0]
            .iter()
            .map(|&f| c.evaluate_point(k, iv.evaluate(f)).unwrap())
            .collect();
        let first = p.first().copied().unwrap();
        p.iter()
            .all(|q| (q.x - first.x).abs() < 1e-3 && (q.y - first.y).abs() < 1e-3)
            && det::hypot(first.x, first.y) < r
    }

    /// A closed ribbon (#18117): the offset by 0.5 of the figure-eight ribbon closed a quarter
    /// turn from its crossing. Its self intersection is the one vertical line where the ribbon
    /// crosses itself; the seam, where it meets itself by being closed, is no self
    /// intersection.
    #[test]
    fn a_closed_ribbon_crosses_itself_once_and_its_seam_is_no_crossing() {
        use crate::nurbs::b_spline_surface::p1::SurfParamType;
        let k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Default::default()
        };
        // seam at (10, 0), a quarter turn from the crossing at the origin
        let swept = figure_eight_ribbon(std::f64::consts::FRAC_PI_2);
        // (an offset surface: the kind whose validity test asks its self intersection)
        let ribbon = swept.create_offset_surface(&k, 0.5, 1e-4).unwrap().unwrap();
        assert!(matches!(ribbon.kind(), SurfaceKind::OffsetSurface(_)));
        let dom = ribbon.natural_uv_domain_with_nurb(&k).unwrap();
        let closed = |p| ribbon.is_closed(&k, &dom, p, None, false).unwrap().0;
        assert!(
            closed(SurfParamType::U) || closed(SurfParamType::V),
            "the ribbon closes"
        );
        let x = ribbon
            .global_surface_intersect(&k, &dom, &ribbon, &dom, [false, false], None, None)
            .unwrap();
        assert_eq!(x.curves_3d.len(), 1, "{:?}", x.curve_types);
        assert_eq!(x.curve_types.first(), Some(&TsectCurveType::Crossing));
        assert!(
            vertical_line_near_axis(&k, x.curves_3d.first().unwrap(), 5.0),
            "the one curve is the crossing"
        );
    }

    /// The figure-eight ribbon closed at its crossing (#18117): there the ribbon's two
    /// branches cross on the seam line itself, so every point of the crossing is a point of the
    /// seam in space. It is still a crossing (one branch on the seam, the other halfway round)
    /// and is kept; only the seam's two sides meeting is no self intersection.
    #[test]
    fn a_crossing_on_the_seam_line_is_kept() {
        let k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Default::default()
        };
        let ribbon = figure_eight_ribbon(0.0);
        let dom = ribbon.natural_uv_domain_with_nurb(&k).unwrap();
        let x = ribbon
            .global_surface_intersect(&k, &dom, &ribbon, &dom, [false, false], None, None)
            .unwrap();
        assert!(!x.curves_3d.is_empty(), "the crossing is kept");
        for (c, t) in x.curves_3d.iter().zip(&x.curve_types) {
            assert_eq!(*t, TsectCurveType::Crossing);
            assert!(
                vertical_line_near_axis(&k, c, 1e-3),
                "the crossing at the origin"
            );
        }
    }

    /// A curve that touches the seam only at some points is no closure (#18117): its first
    /// UV curve is on the seam's low side at its ends and at a quarter, half and three
    /// quarters along, and off it between; its second runs along the seam's high side.
    #[test]
    fn a_curve_touching_the_seam_at_points_is_no_closure() {
        use crate::nurbs::crv_fit::p1::ParamMethod;
        let k = Kernel::default();
        let ribbon = figure_eight_ribbon(std::f64::consts::FRAC_PI_2);
        let dom = ribbon.natural_uv_domain_with_nurb(&k).unwrap();
        let si = SurfaceIntersector::new(&k, &ribbon, &dom, &ribbon, &dom, false).unwrap();
        assert!(si.doing_self_intersection);
        assert!(si.closed_v[0] && !si.closed_u[0], "the ribbon closes in v");
        let (lo, hi) = (dom.v_min(), dom.v_max());
        // polylines through equally spaced points (uniform parameters): along u, the first
        // at v = lo on every other point and 0.05 above it between
        let polyline = |v: &dyn Fn(u32) -> f64| {
            let points: Vec<Point3> = (0..9u32)
                .map(|i| {
                    let u = dom.u_min() + (dom.u_max() - dom.u_min()) * f64::from(i) / 8.0;
                    Point3::new(u, v(i), 0.0)
                })
                .collect();
            Curve::from(
                BSplineCurve::interpolate_points(
                    &points,
                    None,
                    1,
                    None,
                    None,
                    false,
                    ParamMethod::Uniform,
                )
                .unwrap(),
            )
        };
        let touching = polyline(&|i| if i % 2 == 0 { lo } else { lo + 0.05 });
        let along_seam = polyline(&|_| hi);
        let seam = polyline(&|_| lo);
        // at the five points the UV curves are the seam's two sides
        let iv = touching.natural_interval();
        for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let p = touching.evaluate_point(&k, iv.evaluate(f)).unwrap();
            assert!((p.y - lo).abs() < 1e-12, "{f}: {p:?}");
        }
        assert!(!is_closure_curve(&si, &touching, &along_seam).unwrap());
        // the seam itself is the closure
        assert!(is_closure_curve(&si, &seam, &along_seam).unwrap());
    }

    /// A ribbon folded back on itself (#18930): a vertical segment of height 2 swept along the
    /// offset by 2 towards its centres of curvature of the parabola y = x^2 / 2 over
    /// [-2, 2] (101 points), a swallowtail: past the apex's radius 1 the offset has two cusps
    /// and crosses itself where 1 + x^2 = 4, at (0, 2.5).
    fn swallowtail_ribbon() -> Surface {
        use crate::nurbs::crv_fit::p1::ParamMethod;
        let points: Vec<Point3> = (0..101)
            .map(|i| {
                let x = -2.0 + 4.0 * f64::from(i) / 100.0;
                let l = (1.0 + x * x).sqrt();
                Point3::new(x - 2.0 * x / l, x * x / 2.0 + 2.0 / l, 0.0)
            })
            .collect();
        let path = BSplineCurve::interpolate_points(
            &points,
            None,
            3,
            None,
            None,
            false,
            ParamMethod::ChordLength,
        )
        .unwrap();
        let segment = BSplineCurve::interpolate_points(
            &[Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 2.0)],
            None,
            1,
            None,
            None,
            false,
            ParamMethod::ChordLength,
        )
        .unwrap();
        Surface::from(
            BSplineSurface::create_sweep_surface(&segment, &path, None, false, 1e-4).unwrap(),
        )
    }

    /// A surface folded back on itself (#18930): the swallowtail ribbon's self intersection is
    /// the one vertical line where it crosses itself, at (0, 2.5), over the ribbon's height
    /// 0..2. A self intersection once also returned six tangent curves: seeded beside the two
    /// cusp lines, where the ribbon turns back and its sheets meet at equal parameters, the
    /// tangential curve pass traced the surface against itself.
    #[test]
    fn a_folded_ribbon_crosses_itself_once_with_the_tangent_curve_tracer() {
        let ribbon = swallowtail_ribbon();
        let k = Kernel::default();
        let dom = ribbon.natural_uv_domain_with_nurb(&k).unwrap();
        let x = ribbon
            .global_surface_intersect(&k, &dom, &ribbon, &dom, [false, false], None, None)
            .unwrap();
        assert_eq!(x.curve_types, [TsectCurveType::Crossing]);
        let c = x.curves_3d.first().unwrap();
        let iv = c.natural_interval();
        let mut z = Vec::new();
        for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let p = c.evaluate_point(&k, iv.evaluate(f)).unwrap();
            assert!(p.x.abs() < 1e-3 && (p.y - 2.5).abs() < 1e-3, "{f}: {p:?}");
            z.push(p.z);
        }
        // end to end over the height, monotone
        let (z0, z1) = (*z.first().unwrap(), *z.last().unwrap());
        assert!(
            z0.min(z1).abs() < 1e-4 && (z0.max(z1) - 2.0).abs() < 1e-4,
            "{z:?}"
        );
        assert!(
            z.windows(2)
                .all(|w| matches!(w, [a, b] if (b - a) * (z1 - z0) > 0.0)),
            "{z:?}"
        );
    }

    /// Where a self intersection's trivial solution lies (#18930): two domains of one surface
    /// that are the same, overlap or touch both hold the points the surface shares with itself
    /// at equal parameters, so the tangential curve pass does not run; two disjoint domains of
    /// one surface, and two surfaces over the same domain, hold none, so it runs.
    #[test]
    fn a_self_intersection_meets_its_trivial_solution_where_its_domains_overlap_or_touch() {
        let k = Kernel::default();
        let ribbon = swallowtail_ribbon();
        let copy = swallowtail_ribbon();
        let dom = ribbon.natural_uv_domain_with_nurb(&k).unwrap();
        let (u0, u1, v0, v1) = (dom.u_min(), dom.u_max(), dom.v_min(), dom.v_max());
        let part =
            |a: f64, b: f64| Extent2d::from_bounds(u0 + a * (u1 - u0), v0, u0 + b * (u1 - u0), v1);
        let meets = |other: &Surface, d1: &Extent2d, d2: &Extent2d| {
            AdvSurfaceIntersector::<'_, '_, NoSurfaceHandle>::new(&k, &ribbon, d1, other, d2, false)
                .unwrap()
                .trivial_solution_in_both_domains()
        };
        assert!(meets(&ribbon, &dom, &dom), "the same domain");
        assert!(
            meets(&ribbon, &part(0.0, 0.6), &part(0.4, 1.0)),
            "overlapping"
        );
        assert!(meets(&ribbon, &part(0.0, 0.5), &part(0.5, 1.0)), "touching");
        assert!(
            !meets(&ribbon, &part(0.0, 0.4), &part(0.6, 1.0)),
            "disjoint"
        );
        assert!(!meets(&copy, &dom, &dom), "two surfaces");
    }

    /// #27461's case in small: one large curved patch, `z = f(y)` with `f` a parabola
    /// rising 8 mm over its 100 mm width (degree 1 by 2, one Bezier patch), as a lofted
    /// side is.
    fn curved_band() -> Surface {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let net = [0.0, 100.0]
            .iter()
            .map(|&x| {
                vec![
                    CPoint::new(x, 0.0, 0.0, 1.0),
                    CPoint::new(x, 50.0, 16.0, 1.0),
                    CPoint::new(x, 100.0, 0.0, 1.0),
                ]
            })
            .collect();
        let nurb = NurbSurface::new(
            net,
            1,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("net");
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The band's height at `y`: `32 t (1 - t)` with `t = y / 100`.
    fn band_height(y: f64) -> f64 {
        let t = y / 100.0;
        32.0 * t * (1.0 - t)
    }

    /// A 20 by 20 grid of 5 mm bilinear patches over the band's square at the heights
    /// `height(x, y)`: many small patches, as a shell's dense offset net has.
    fn grid_of(height: impl Fn(f64, f64) -> f64) -> Surface {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let at = |i: usize| 5.0 * f64::from(u32::try_from(i).expect("small"));
        let net = (0..=20)
            .map(|i| {
                (0..=20)
                    .map(|j| CPoint::new(at(i), at(j), height(at(i), at(j)), 1.0))
                    .collect()
            })
            .collect();
        let knots = || {
            let mut k = vec![0.0];
            k.extend((0..=20).map(|i| at(i) / 100.0));
            k.push(1.0);
            k
        };
        let nurb = NurbSurface::new(net, 1, 1, knots(), knots()).expect("net");
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// #27461: a large curved patch and a dense grid 2 mm below it, as a lofted face and its
    /// shell's offset are. The large patch's pseudo box (8 mm thick) meets the boxes of the
    /// grid's patches across the gap, and before the hull test each such pair started a
    /// local solve and a tangent search that found nothing. Now every pair is proved apart
    /// (counted by `ssi_leaf_pairs_apart`; none without the test), so the start points are
    /// not solved (`ssi_starts_skipped`), and the intersection is still empty. The tolerance
    /// is 0.01 mm, as a Boolean's is of this size order (the default, a thousandth of the
    /// surfaces' scale, would be 0.1 mm here): the grid's chords lie below the parabola they sample, so the surfaces are
    /// at least 2 mm apart everywhere.
    #[test]
    fn a_dense_surface_parallel_to_a_large_curved_patch_is_proved_apart_pair_by_pair() {
        let k = Kernel::default();
        let band = curved_band();
        let below = grid_of(|_, y| band_height(y) - 2.0);
        let d1 = band.natural_uv_domain_with_nurb(&k).unwrap();
        let d2 = below.natural_uv_domain_with_nurb(&k).unwrap();
        let r =
            do_intersection(&k, &band, &d1, &below, &d2, [true, true], Some(0.01), None).unwrap();
        assert!(r.curves_3d.is_empty(), "{} curves", r.curves_3d.len());
        let apart = k.work_counters.ssi_leaf_pairs_apart();
        assert!(apart > 0, "no leaf pair proved apart");
        // every pair is apart, so no start point is solved
        let skipped = k.work_counters.ssi_starts_skipped();
        assert!(skipped > 0, "no start point skipped");
    }

    /// #27461: the hull test drops no real intersection. The band cut by a dense flat grid at
    /// height 4 meets it along the two lines where `f(y) = 4`, `y = 50 (1 -+ 1 / sqrt 2)`
    /// (`32 t (1 - t) = 4`), across the whole width. The surfaces meet, so no start point is
    /// skipped: each is solved as before the hull test. The bounds are loose on
    /// purpose: the curves' ends at the band's x = 100 side lie up to 0.04 mm off the grid and
    /// 0.35 mm off the line, with and without the hull test alike (the same on `main`), so
    /// the test checks that both crossings are found, not how closely their ends are fitted.
    #[test]
    fn the_hull_test_keeps_every_crossing_of_a_large_curved_patch() {
        let k = Kernel::default();
        let band = curved_band();
        let flat = grid_of(|_, _| 4.0);
        let d1 = band.natural_uv_domain_with_nurb(&k).unwrap();
        let d2 = flat.natural_uv_domain_with_nurb(&k).unwrap();
        let r = do_intersection(&k, &band, &d1, &flat, &d2, [true, true], None, None).unwrap();
        let half = 50.0 * (1.0 - 1.0 / 2.0_f64.sqrt());
        let lines = [half, 100.0 - half];
        let mut found = [false; 2];
        for c in &r.curves_3d {
            let ivl = c.natural_interval();
            let ends = [ivl.min(), ivl.max()].map(|t| c.evaluate_point(&k, t).unwrap());
            for p in ends {
                assert!((p.z - 4.0).abs() < 0.1, "end {p:?} off the grid's height");
            }
            let line = lines
                .iter()
                .position(|&y| ends.iter().all(|p| (p.y - y).abs() < 1.0))
                .unwrap_or_else(|| panic!("a curve {ends:?} on neither line"));
            // across the band's whole width
            let (x0, x1) = (ends[0].x.min(ends[1].x), ends[0].x.max(ends[1].x));
            assert!(x0 < 1e-6 && x1 > 100.0 - 1e-6, "curve spans {x0}..{x1}");
            found[line] = true;
        }
        assert_eq!(found, [true, true], "{} curves", r.curves_3d.len());
        // the surfaces meet, so every start point is solved, as before the hull test
        assert_eq!(k.work_counters.ssi_starts_skipped(), 0);
    }

    /// #27461: where the surfaces cross in part of their range, the hull test proves the pairs
    /// far from the crossing apart, but no start point is dropped, so the intersection is bit
    /// for bit the one without the test. The grid is tilted (`0.04 x`), so it lies 2 mm below
    /// the band at x = 0 and crosses it near x = 50. The first version of this change dropped
    /// the start points of the pairs proved apart and kept the rest. A dropped start point can
    /// lead Newton to the crossing elsewhere, so the same curve was traced from another start
    /// and its knots moved (5 golden units differed). Dropped start points show here in the
    /// count of start points solved, which must equal the count without the test. The curves
    /// themselves are the same on this small case even with the dropped starts (checked on 20
    /// tilts and offsets): the goldens are where a moved knot shows.
    #[test]
    fn a_partial_crossing_gives_the_same_curves_with_and_without_the_hull_test() {
        use crate::intersect::adv_surface_intersector::HULL_TEST_OFF;
        let run = |off: bool| {
            HULL_TEST_OFF.with(|c| c.set(off));
            let k = Kernel::default();
            let band = curved_band();
            let tilted = grid_of(|x, y| band_height(y) - 2.0 + 0.04 * x);
            let d1 = band.natural_uv_domain_with_nurb(&k).unwrap();
            let d2 = tilted.natural_uv_domain_with_nurb(&k).unwrap();
            let r = do_intersection(&k, &band, &d1, &tilted, &d2, [true, true], Some(0.01), None);
            HULL_TEST_OFF.with(|c| c.set(false));
            let apart = k.work_counters.ssi_leaf_pairs_apart();
            let skipped = k.work_counters.ssi_starts_skipped();
            let solved = k.work_counters.ssi_starts_solved();
            (r.unwrap(), apart, skipped, solved)
        };
        let (with, apart, skipped, solved) = run(false);
        let (without, apart_off, _, solved_off) = run(true);
        assert!(
            !with.curves_3d.is_empty(),
            "the tilted grid crosses the band"
        );
        // the case reaches the mixed path: pairs were proved apart, yet none was skipped
        assert!(apart > 0, "no leaf pair proved apart");
        assert_eq!(apart_off, 0, "the switch turns the hull test off");
        assert_eq!(
            skipped, 0,
            "the surfaces cross, so every start point is solved"
        );
        assert!(solved > 0, "no start point solved");
        assert_eq!(solved, solved_off, "start points dropped by the hull test");
        assert_eq!(
            format!("{with:?}"),
            format!("{without:?}"),
            "the curves differ with the hull test"
        );
    }

    #[test]
    fn two_transverse_crossings_do_not_generate_a_spurious_curve() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = Kernel::default();
        let band = {
            let net = [0.0, 100.0]
                .iter()
                .map(|&x| {
                    vec![
                        CPoint::new(x, 0.0, 0.0, 1.0),
                        CPoint::new(x, 50.0, 16.0, 1.0),
                        CPoint::new(x, 100.0, 0.0, 1.0),
                    ]
                })
                .collect();
            Surface::from(BSplineSurface::from_nurb(
                NurbSurface::new(
                    net,
                    1,
                    2,
                    vec![0.0, 0.0, 1.0, 1.0],
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
                .unwrap(),
                false,
            ))
        };
        let grid = {
            let at = |i: usize| 5.0 * i as f64;
            let net = (0..=20)
                .map(|i| {
                    (0..=20)
                        .map(|j| CPoint::new(at(i), at(j), 4.0, 1.0))
                        .collect()
                })
                .collect();
            let knots = || {
                let mut k = vec![0.0];
                k.extend((0..=20).map(|i| at(i) / 100.0));
                k.push(1.0);
                k
            };
            Surface::from(BSplineSurface::from_nurb(
                NurbSurface::new(net, 1, 1, knots(), knots()).unwrap(),
                false,
            ))
        };
        let d1 = band.natural_uv_domain_with_nurb(&k).unwrap();
        let d2 = grid.natural_uv_domain_with_nurb(&k).unwrap();
        let ys = [
            50.0 * (1.0 - std::f64::consts::FRAC_1_SQRT_2),
            50.0 * (1.0 + std::f64::consts::FRAC_1_SQRT_2),
        ];
        for tol in [None, Some(0.10)] {
            for (order, (a, da, b, db)) in [(&band, &d1, &grid, &d2), (&grid, &d2, &band, &d1)]
                .into_iter()
                .enumerate()
            {
                let result = do_intersection(&k, a, da, b, db, [true, true], tol, None)
                    .unwrap_or_else(|err| panic!("tol={tol:?}, order={order}: {err:?}"));
                let mut counts = [0; 2];
                let mut full_span = true;
                let mut max_residual = 0.0_f64;
                for (curve, kind) in result.curves_3d.iter().zip(&result.curve_types) {
                    if *kind != TsectCurveType::Crossing {
                        continue;
                    }
                    let ivl = curve.natural_interval();
                    let at = |f: f64| {
                        curve
                            .evaluate_point(&k, ivl.min() + f * (ivl.max() - ivl.min()))
                            .unwrap()
                    };
                    let (start, end) = (at(0.0), at(1.0));
                    full_span &= (start.x.min(end.x)).abs() <= 1e-4
                        && (start.x.max(end.x) - 100.0).abs() <= 1e-4;
                    let line = usize::from(at(0.5).y > 50.0);
                    counts[line] += 1;
                    for n in 0..=20 {
                        let p = at(f64::from(n) / 20.0);
                        let t = p.y / 100.0;
                        max_residual = max_residual
                            .max((p.z - 4.0).abs())
                            .max((p.z - 32.0 * t * (1.0 - t)).abs())
                            .max((p.y - ys[line]).abs());
                    }
                }
                assert_eq!(counts, [1, 1], "tol={tol:?}, order={order}");
                assert!(
                    full_span && max_residual < 1e-6,
                    "tol={tol:?}, order={order}"
                );
            }
        }
    }

    #[test]
    fn nearby_transverse_crossings_remain_separate() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();
        let linear_knots = || vec![0.0, 0.0, 1.0, 1.0];
        let length = 10.0_f64;
        // A quadratic arch z = 0.32*t*(1-t) intersected at z = 0.04.
        // The roots are independent of the intersector and stay distinct at either width.
        for width in [0.4_f64, 0.08] {
            let net = [0.0, length]
                .into_iter()
                .map(|x| {
                    vec![
                        CPoint::new(x, 0.0, 0.0, 1.0),
                        CPoint::new(x, width / 2.0, 0.16, 1.0),
                        CPoint::new(x, width, 0.0, 1.0),
                    ]
                })
                .collect();
            let arch = NurbSurface::new(
                net,
                1,
                2,
                linear_knots(),
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap();
            let net = [0.0, length]
                .into_iter()
                .map(|x| {
                    vec![
                        CPoint::new(x, 0.0, 0.04, 1.0),
                        CPoint::new(x, width, 0.04, 1.0),
                    ]
                })
                .collect();
            let plane = NurbSurface::new(net, 1, 1, linear_knots(), linear_knots()).unwrap();
            let [a, b] = [arch, plane].map(|s| Surface::from(BSplineSurface::from_nurb(s, false)));
            let da = a.natural_uv_domain_with_nurb(&k).unwrap();
            let db = b.natural_uv_domain_with_nurb(&k).unwrap();
            let eps = 1e-5_f64;
            let delta = std::f64::consts::FRAC_1_SQRT_2;
            let expected = [width / 2.0 * (1.0 - delta), width / 2.0 * (1.0 + delta)];

            for tol in [None, Some(0.01)] {
                for (order, (s0, d0, s1, d1)) in [(&a, &da, &b, &db), (&b, &db, &a, &da)]
                    .into_iter()
                    .enumerate()
                {
                    let r = do_intersection(&k, s0, d0, s1, d1, [true, true], tol, None).unwrap();
                    assert_eq!(
                        r.curve_types,
                        [TsectCurveType::Crossing; 2],
                        "width={width} tol={tol:?} order={order}"
                    );
                    let mut lines = [0; 2];
                    for c in &r.curves_3d {
                        let iv = c.natural_interval();
                        let p = |t| c.evaluate_point(&k, iv.evaluate(t)).unwrap();
                        let (start, mid, end) = (p(0.0), p(0.5), p(1.0));
                        assert!(start.x.min(end.x).abs() < eps);
                        assert!((start.x.max(end.x) - length).abs() < eps);
                        let line = usize::from(mid.y > width / 2.0);
                        lines[line] += 1;
                        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                            let s = p(t);
                            assert!((s.y - expected[line]).abs() < eps, "{s:?}");
                            assert!((s.z - 0.04).abs() < eps, "{s:?}");
                        }
                    }
                    assert_eq!(lines, [1, 1], "separate analytic roots");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
