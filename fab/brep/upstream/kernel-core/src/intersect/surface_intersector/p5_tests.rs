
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

    fn corner(u: f64, v: f64) -> Extent2d {
        Extent2d::from_bounds(u - 0.1, v - 0.1, u + 0.1, v + 0.1)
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
