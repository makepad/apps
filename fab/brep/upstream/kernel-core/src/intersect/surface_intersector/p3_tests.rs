
    use super::*;
    use crate::geom::vector3d::Vec3;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;

    fn plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::from(Plane::new(
            Vec3::from_array(o),
            Vec3::from_array(x),
            Vec3::from_array(y),
            Point2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn two_planes() -> (Surface, Surface) {
        // z = 0 and y = 0.5: they meet along x
        (
            plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        )
    }

    /// The straight segment from `p` to `q`.
    fn line(p: [f64; 3], q: [f64; 3]) -> Curve {
        let segment =
            BSplineCurve::create_line_segment(3, Vec3::from_array(p), Vec3::from_array(q));
        Curve::from(segment.expect("line"))
    }

    fn intersector<'s>(k: &Kernel, a: &'s Surface, b: &'s Surface) -> SurfaceIntersector<'s> {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        SurfaceIntersector::new(k, a, &d, b, &d, false).expect("intersector")
    }

    /// A refined point on the boundary the singularity was tested on, but away from the
    /// tested corner, is not the pole where that boundary does not collapse: the first
    /// plane's boundary v = 1 is regular, so of the points on it only the corner (0, 1)
    /// itself is the corner's point. (Without the 3D check, `pole_reached` read only the
    /// coordinate across the boundary and took (0.5, 1) as the pole.)
    #[test]
    fn a_point_on_a_regular_boundary_away_from_the_corner_is_not_the_pole() {
        let k = Kernel::default();
        let (a, b) = two_planes();
        let si = intersector(&k, &a, &b);
        let corner = Point2::new(0.0, 1.0);
        let pole = PoleCorner {
            step: 1.0,
            srf: SrfIndex::First,
            on_v_boundary: true,
            bound: 1.0,
            uv_tol: EFF_ZERO * 2.0,
            pole: a.evaluate_point(&k, corner).expect("corner"),
        };
        let other = Point2::new(0.5, 0.5);
        assert!(si
            .pole_reached(&k, &pole, [corner, other])
            .expect("at the corner"));
        let along = [Point2::new(0.5, 1.0), other];
        assert!(pole.on_boundary(along), "on the boundary");
        assert!(
            !si.pole_reached(&k, &pole, along).expect("along"),
            "not the pole"
        );
        let off = [Point2::new(0.0, 0.9), other];
        assert!(
            !si.pole_reached(&k, &pole, off).expect("off"),
            "off the boundary"
        );
    }

    /// The crossing point of the two planes at `x`.
    fn crossing(si: &SurfaceIntersector<'_>, x: f64, param: f64) -> TsectPnt {
        let mut p = TsectPnt::new();
        si.compute_point_values(
            &Kernel::default(),
            [Point2::new(x, 0.5), Point2::new(x, 0.5)],
            &mut p,
            None,
            None,
        )
        .expect("cpv");
        p.curve_parameter = param;
        p
    }

    #[test]
    fn zeroed_point() {
        let p = TsectPnt::zeroed();
        assert_eq!(p.point_type, IntersectionPointType::Undefined);
        assert_eq!(p.uv_param_type, [[ExtentPointType::Start; 2]; 2]);
        assert_eq!(p.crv_pos(), Vec3::ZERO);
    }

    #[test]
    fn next_point_from_a_tangent_point_type_is_not_refined() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let mut prev = crossing(&si, 0.2, 0.0);
        prev.point_type = IntersectionPointType::Unknown;
        let p = si.alloc_point(prev);
        let n = si.alloc_point(TsectPnt::new());
        // an unknown type is not refined: no good point
        let r = si
            .compute_next_point(&Kernel::default(), p, 0.1, n)
            .expect("next");
        assert!(!r.found_good_point);
        assert!(!r.boundary_hit);
        assert!(si
            .compute_next_point(&Kernel::default(), p, 0.1, p)
            .is_err());
    }

    #[test]
    fn next_point_from_a_tangent_point_back_to_the_corner_is_good() {
        let k = &Kernel::default();
        // z = 0 and y = 0 meet along x; both planes' corner (0, 0) is the origin
        let a = plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = intersector(k, &a, &b);
        let mut prev = TsectPnt::new();
        si.compute_point_values(
            &Kernel::default(),
            [Point2::new(0.5, 0.0), Point2::new(0.5, 0.0)],
            &mut prev,
            None,
            None,
        )
        .expect("cpv");
        prev.point_type = IntersectionPointType::TangentPoint;
        prev.uv_curve_pv[0][1] = Vec2::new(-1.0, 0.0);
        prev.uv_curve_pv[1][1] = Vec2::new(-1.0, 0.0);
        prev.curve_pv[1] = Vec3::new(-1.0, 0.0, 0.0);
        let p = si.alloc_point(prev);
        let n = si.alloc_point(TsectPnt::new());
        // a tangent point is not refined: the next point is the corner
        let r = si
            .compute_next_point(&Kernel::default(), p, 0.1, n)
            .expect("next");
        assert!(r.found_good_point, "{r:?}");
        let next = si.point(n).expect("next");
        assert!(next.crv_pos().length() < 1e-12);
        assert!((next.curve_parameter - 0.5).abs() < 1e-12);
    }

    #[test]
    fn next_point_outside_the_domain_is_sm_err() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let mut prev = crossing(&si, 0.2, 0.0);
        prev.uv_curve_pv[0][0] = Point2::new(2.0, 0.5);
        let p = si.alloc_point(prev);
        let n = si.alloc_point(TsectPnt::new());
        assert!(si
            .compute_next_point(&Kernel::default(), p, 0.1, n)
            .is_err());
    }

    #[test]
    fn next_point_clipped_to_zero_is_a_boundary_hit() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let mut prev = crossing(&si, 1.0, 0.0);
        // heading out of both domains
        prev.uv_curve_pv[0][1] = Vec2::new(1.0, 0.0);
        prev.uv_curve_pv[1][1] = Vec2::new(1.0, 0.0);
        let p = si.alloc_point(prev);
        let n = si.alloc_point(TsectPnt::new());
        let r = si
            .compute_next_point(&Kernel::default(), p, 0.1, n)
            .expect("next");
        assert!(r.boundary_hit);
        assert!(r.clipped);
    }

    #[test]
    fn test_point_snaps_to_end_point() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let p0 = si.alloc_point(crossing(&si, 0.2, 0.0));
        let end = si.alloc_point(crossing(&si, 0.5, -1.0));
        let next = si.alloc_point(crossing(&si, 0.6, 0.4));
        si.add_point_to_curve(p0).expect("curve");
        si.end_point = Some(end);
        let done = si.test_point(&Kernel::default(), next).expect("test");
        assert_eq!(done, Some(true));
        let n = si.point(next).expect("next");
        assert!((n.crv_pos().x - 0.5).abs() < 1e-12);
        // the end point learns its parameter
        assert!(si.point(end).expect("end").curve_parameter >= 0.0);
    }

    #[test]
    fn test_point_through_point_leaves_done_unset() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let p0 = si.alloc_point(crossing(&si, 0.2, 0.0));
        let th = si.alloc_point(crossing(&si, 0.4, -1.0));
        let next = si.alloc_point(crossing(&si, 0.6, 0.4));
        si.add_point_to_curve(p0).expect("curve");
        si.add_through_point(th).expect("through");
        assert_eq!(si.test_point(&Kernel::default(), next).expect("test"), None);
        assert!(si.through_points().is_empty());
        assert!(si.clipped_by_through_point);
    }

    /// A through point at v 0.03 against a span at v 0.98..1.08: (matched, next v, stored v).
    fn through_point_one_period_away(period: Option<f64>) -> (bool, f64, f64) {
        through_point_one_period_away_on(period, [0.98, 1.08])
    }

    /// As [`through_point_one_period_away`], the span running from v `span[0]` to `span[1]`.
    fn through_point_one_period_away_on(period: Option<f64>, span: [f64; 2]) -> (bool, f64, f64) {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        si.uv_periods[1][1] = period;
        let with_v = |mut p: TsectPnt, u: f64, v: f64| {
            *p.uv_pos_mut(SrfIndex::Second) = Point2::new(u, v);
            p
        };
        let p0 = si.alloc_point(with_v(crossing(&si, 0.2, 0.0), 0.2, span[0]));
        let th = si.alloc_point(with_v(crossing(&si, 0.4, -1.0), 0.4, 0.03));
        let next = si.alloc_point(with_v(crossing(&si, 0.6, 0.4), 0.6, span[1]));
        si.add_point_to_curve(p0).expect("curve");
        si.add_through_point(th).expect("through");
        si.test_point(k, next).expect("test");
        let matched = si.through_points().is_empty();
        let next_v = si.point(next).expect("next").uv_pos(SrfIndex::Second).y;
        let through_v = si
            .point(th)
            .expect("through point")
            .uv_pos(SrfIndex::Second)
            .y;
        (matched, next_v, through_v)
    }

    /// #17218: a through point a period away in v matches once shifted; the stored one keeps its v.
    #[test]
    fn a_through_point_a_period_away_in_v_matches_once_shifted() {
        let (matched, next_v, through_v) = through_point_one_period_away(Some(1.0));
        assert!(matched, "the shifted through point lies on the span");
        assert!((next_v - 1.03).abs() < 1e-9, "next v {next_v}");
        assert!(
            (through_v - 0.03).abs() < 1e-12,
            "stored through v {through_v}"
        );
    }

    /// #18618: a span a period over running back towards the through point's own v (a trace
    /// that began past the seam and comes round into the period) does not take the copy a
    /// period over: it reaches the stored point there, as upstream.
    #[test]
    fn a_through_point_is_not_shifted_for_a_span_running_towards_it() {
        let (matched, next_v, through_v) =
            through_point_one_period_away_on(Some(1.0), [1.08, 0.98]);
        assert!(!matched, "the stored through point is ahead of the span");
        assert!((next_v - 0.98).abs() < 1e-12, "next v {next_v}");
        assert!((through_v - 0.03).abs() < 1e-12);
    }

    /// Without a period nothing is shifted, so the same through point is not matched.
    #[test]
    fn a_through_point_is_not_shifted_without_a_period() {
        let (matched, _, through_v) = through_point_one_period_away(None);
        assert!(!matched);
        assert!((through_v - 0.03).abs() < 1e-12);
    }

    #[test]
    fn test_point_needs_a_previous_point() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let next = si.alloc_point(crossing(&si, 0.6, 0.4));
        let end = si.alloc_point(crossing(&si, 0.5, 0.0));
        // nothing to test against: inside the domain, not done
        assert_eq!(
            si.test_point(&Kernel::default(), next).expect("test"),
            Some(false)
        );
        si.end_point = Some(end);
        assert!(si.test_point(&Kernel::default(), next).is_err());
    }

    #[test]
    fn test_point_on_boundary_is_done() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let p0 = si.alloc_point(crossing(&si, 0.8, 0.0));
        let s = si.alloc_point(crossing(&si, 1.0, 0.0));
        si.add_point_to_curve(p0).expect("curve");
        let next = si.alloc_point(crossing(&si, 1.0, 0.2));
        si.add_start_point(k, s).expect("start");
        assert_eq!(
            si.test_point(&Kernel::default(), next).expect("test"),
            Some(true)
        );
        assert!(si.start_points().is_empty());
    }

    #[test]
    fn update_rejects_alias() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let p0 = si.alloc_point(crossing(&si, 0.2, 0.0));
        assert!(si
            .update_tsect_point(&Kernel::default(), p0, p0, p0)
            .is_err());
    }

    /// WR-51: a touching point left out for a start point is added at the end only
    /// when its surface points are within the tolerance and no curve found covers it;
    /// a point too far apart, a NaN point and a covered point stay dropped.
    #[test]
    fn deferred_touching_points_are_added_only_as_uncovered_contacts() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let tol = si.this_approx_tol_3d;
        assert!(tol > 0.0 && tol < 0.01, "{tol}");
        let touching = |p: [f64; 3], gap: f64, uv: f64| {
            let mut t = TsectPnt::new();
            *t.srf_pos_mut(SrfIndex::First) = Vec3::from_array(p);
            *t.srf_pos_mut(SrfIndex::Second) = Vec3::from_array(p) + Vec3::new(0.0, 0.0, gap);
            *t.uv_pos_mut(SrfIndex::First) = Point2::new(uv, 0.5);
            *t.uv_pos_mut(SrfIndex::Second) = Point2::new(uv, 0.5);
            let point = (t.srf_pos(SrfIndex::First) + t.srf_pos(SrfIndex::Second)) / 2.0;
            let boundary = line([0.0, 0.5, 0.0], [1.0, 0.5, 0.0]);
            DeferredTouching {
                point,
                tsp: t,
                boundary,
            }
        };
        // a curve already found at q
        let q = Vec3::new(0.7, 0.5, 0.0);
        let mut out = TsectCurves::default();
        push_touching_curve(&mut out, q, &touching([0.7, 0.5, 0.0], 0.0, 0.7).tsp).unwrap();
        si.deferred_touching = vec![
            touching([0.2, 0.5, 0.0], 0.5 * tol, 0.2), // an uncovered contact
            touching([0.4, 0.5, 0.0], 2.0 * tol, 0.4), // not within the tolerance
            touching([f64::NAN, 0.5, 0.0], 0.0, 0.5),  // not a point
            touching([0.7, 0.5, 0.0], 0.0, 0.7),       // on the curve at q
        ];
        si.add_deferred_touching_points(k, &mut out).unwrap();
        assert!(si.deferred_touching.is_empty());
        assert_eq!(out.curves_3d.len(), 2);
        assert_eq!(out.curve_types, [TsectCurveType::Touching; 2]);
        let p = out.curves_3d[1].evaluate_point(k, 0.0).unwrap();
        assert_eq!(p, Vec3::new(0.2, 0.5, 0.25 * tol));
        assert_eq!(out.deviations[1], 0.5 * tol);
        let uv = out.uv_curves[0][1].evaluate_point(k, 0.0).unwrap();
        assert_eq!((uv.x, uv.y), (0.2, 0.5));
    }

    /// #11749: a crossing curve through a deferred contact that runs within the tolerance
    /// along the contact's boundary curve, either way round, is the contact and gives way
    /// to its touching point, a cubic of two pieces that wavers within half the tolerance
    /// too. A curve through it that leaves the boundary stays and covers it: by twice the
    /// tolerance at its far end, by 0.1, by 0.012 in its middle with both ends on the
    /// boundary, by 3 tolerances between the points it is on the boundary at, or along the
    /// boundary's line past its end. A tangent curve along the boundary stays too.
    #[test]
    fn a_crossing_curve_along_the_boundary_of_a_deferred_contact_gives_way_to_it() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let tol = si.this_approx_tol_3d;
        let at = [0.2, 0.5, 0.0];
        let mut tsp = TsectPnt::new();
        *tsp.srf_pos_mut(SrfIndex::First) = Vec3::from_array(at);
        *tsp.srf_pos_mut(SrfIndex::Second) = Vec3::from_array(at);
        *tsp.uv_pos_mut(SrfIndex::First) = Point2::new(0.2, 0.5);
        *tsp.uv_pos_mut(SrfIndex::Second) = Point2::new(0.2, 0.5);
        let contact = DeferredTouching {
            point: Vec3::from_array(at),
            tsp,
            boundary: line([0.0, 0.5, 0.0], [1.0, 0.5, 0.0]),
        };
        let mut run = |c: Curve, ty: TsectCurveType| {
            let mut out = TsectCurves::default();
            out.curves_3d.push(c);
            for uv in &mut out.uv_curves {
                uv.push(line([0.2, 0.5, 0.0], [0.3, 0.5, 0.0]));
            }
            out.curve_types.push(ty);
            out.deviations.push(0.0);
            si.deferred_touching = vec![contact.clone()];
            si.add_deferred_touching_points(k, &mut out).unwrap();
            assert!(si.deferred_touching.is_empty());
            out
        };
        // at most half the tolerance from the boundary, either way round: the point
        for c in [
            line(at, [0.3, 0.5, 0.5 * tol]),
            line([0.3, 0.5, 0.5 * tol], at),
        ] {
            let out = run(c, TsectCurveType::Crossing);
            assert_eq!(out.curve_types, [TsectCurveType::Touching]);
            assert_eq!(out.uv_curves.map(|uv| uv.len()), [1, 1]);
            let p = out.curves_3d[0].evaluate_point(k, 0.0).unwrap();
            assert_eq!(p, Vec3::from_array(at));
        }
        let out = run(line(at, [0.3, 0.5, 0.5 * tol]), TsectCurveType::NearTangent);
        assert_eq!(out.curve_types, [TsectCurveType::Touching]);
        let cubic = |zs: [f64; 5], knots: Vec<f64>| {
            let pw = [0.0, 0.25, 0.5, 0.75, 1.0]
                .iter()
                .zip(zs)
                .map(|(&s, z)| CPoint::new(0.2 + 0.1 * s, 0.5, z * tol, NOW))
                .collect();
            let c = NurbCurve::new(pw, 3, knots).expect("cubic");
            Curve::from(BSplineCurve::from_nurb(c, 3, false))
        };
        let two = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let waver = cubic([0.0, 0.4, 0.1, 0.45, 0.3], two);
        let out = run(waver, TsectCurveType::Crossing);
        assert_eq!(out.curve_types, [TsectCurveType::Touching]);
        // leaving the boundary: the curve stays and covers the point
        for far in [2.0 * tol, 0.1] {
            let out = run(line(at, [0.3, 0.5, far]), TsectCurveType::Crossing);
            assert_eq!(out.curve_types, [TsectCurveType::Crossing], "{far}");
        }
        // both ends on the boundary, the middle 0.0118 off it
        let bulge = BSplineCurve::create_arc_from_points(
            Vec3::new(0.25, 0.5, -0.1),
            Vec3::from_array(at),
            Vec3::new(0.3, 0.5, 0.0),
            crate::nurbs::b_spline_curve::p1::NurbCircleParam::Quadratic,
        )
        .unwrap();
        let out = run(Curve::from(bulge), TsectCurveType::Crossing);
        assert_eq!(out.curve_types, [TsectCurveType::Crossing]);
        // a cubic on the boundary at its ends and its middle, 3 tol off it at a quarter:
        // z = 64 tol t (t - 1/2) (t - 1), Bernstein coefficients 64 tol (0, 1/6, -1/6, 0)
        let z = 64.0 * tol / 6.0;
        let pw = [(0.0, 0.0), (1.0 / 3.0, z), (2.0 / 3.0, -z), (1.0, 0.0)]
            .iter()
            .map(|&(s, z)| CPoint::new(0.2 + 0.1 * s, 0.5, z, NOW))
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let wave = NurbCurve::new(pw, 3, knots).expect("cubic");
        let wave = Curve::from(BSplineCurve::from_nurb(wave, 3, false));
        let off = wave.evaluate_point(k, 0.25).unwrap().z;
        assert!((off - 3.0 * tol).abs() < 1e-3 * tol, "{off}");
        let out = run(wave, TsectCurveType::Crossing);
        assert_eq!(out.curve_types, [TsectCurveType::Crossing]);
        // along the boundary's line past its end at x = 1
        let out = run(line(at, [1.2, 0.5, 0.0]), TsectCurveType::Crossing);
        assert_eq!(out.curve_types, [TsectCurveType::Crossing]);
        // a tangent curve along the boundary is no crossing
        let out = run(line(at, [0.3, 0.5, 0.5 * tol]), TsectCurveType::Tangent);
        assert_eq!(out.curve_types, [TsectCurveType::Tangent]);
    }

    #[test]
    fn find_boundary_start_points_with_a_far_box_finds_nothing() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        si.set_use_surface_edges(false, false);
        let k = Kernel::default();
        let mut out = TsectCurves::default();
        let far = Extent3d::from_bounds(50.0, 50.0, 50.0, 51.0, 51.0, 51.0);
        // (the surface cache tree build is not ported: no fetched cache)
        let mut caches = vec![SurfaceCache::<()>::new(
            a.clone(),
            a.natural_uv_domain_if_built(),
            crate::surface::surface_cache::SurfaceCacheOptions::default(),
        )];
        si.find_boundary_start_points_with_caches(&k, &mut caches, &far, &mut out)
            .expect("fbsp");
        assert!(si
            .find_boundary_start_points_with_caches::<()>(&k, &mut [], &far, &mut out)
            .is_err());
        assert!(out.curves_3d.is_empty());
        assert!(si.start_points().is_empty());
    }

    /// The boundary solves run in the modes the caller gives, not in the caches' flags,
    /// and leave the caches' flags as built: overriding caches with point testing on and
    /// boundary curve processing off finds what caches holding the override do.
    #[test]
    fn boundary_solves_run_in_the_given_modes_and_leave_the_cache_flags() {
        let k = Kernel::default();
        let (a, b) = two_planes();
        let all = Extent3d::from_bounds(-10.0, -10.0, -10.0, 10.0, 10.0, 10.0);
        let caches_with = |modes: SolveModes| {
            [(&a, SrfIndex::First), (&b, SrfIndex::Second)]
                .map(|(s, i)| {
                    let mut c = surface_cache::<SrfIndex>(&k, s, Some(i)).expect("cache");
                    c.point_test_enabled = modes.point_test_enabled;
                    c.process_boundary_curves = modes.process_boundary_curves;
                    c
                })
                .to_vec()
        };
        let found = |si: &SurfaceIntersector<'_>, out: &TsectCurves| {
            let points: Vec<String> = si
                .start_points()
                .iter()
                .map(|&id| format!("{:?}", si.point(id).expect("point")))
                .collect();
            (points, format!("{out:?}"))
        };
        let built = SolveModes {
            point_test_enabled: true,
            process_boundary_curves: false,
        };
        let boundary = SolveModes {
            point_test_enabled: false,
            process_boundary_curves: true,
        };

        // the override, over caches built with other flags
        let mut caches = caches_with(built);
        let mut si = intersector(&k, &a, &b);
        let mut out = TsectCurves::default();
        si.find_boundary_start_points_under(&k, &mut caches, [boundary; 2], &all, &mut out, None)
            .expect("boundary start points");
        assert!(caches.iter().all(|c| c.solve_modes() == built));
        let overridden = found(&si, &out);
        assert!(!overridden.0.is_empty());

        // the same solves on caches that hold the override's flags themselves
        let mut caches = caches_with(boundary);
        let mut si = intersector(&k, &a, &b);
        let mut out = TsectCurves::default();
        si.find_boundary_start_points_with_caches(&k, &mut caches, &all, &mut out)
            .expect("boundary start points");
        assert!(caches.iter().all(|c| c.solve_modes() == boundary));
        assert_eq!(found(&si, &out), overridden);

        // and the public entry turns boundary curve processing on for its solves only
        let mut caches = caches_with(built);
        let mut si = intersector(&k, &a, &b);
        let mut out = TsectCurves::default();
        si.find_boundary_start_points_with_caches(&k, &mut caches, &all, &mut out)
            .expect("boundary start points");
        assert!(caches.iter().all(|c| c.solve_modes() == built));
    }

    /// A boundary curve whose trim to the domain ends at a knot just inside it is
    /// intersected over its own interval (#17450). The first surface is the unit square
    /// of the plane z = 0 as a rational B-spline with a double knot at u = 0.5, and its
    /// domain starts a hundredth of the zone tolerance before that knot: the trim of its
    /// v = 1 boundary curve keeps no span that short and starts at the knot. That curve
    /// lies in the plane y = 1, a coincident range up to that plane's edge. Solved over
    /// the domain's interval, the range started before the curve, and trimming the
    /// curve to it failed.
    #[test]
    fn a_boundary_curve_ending_at_a_knot_inside_the_domain_is_intersected_over_its_interval() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();
        let net = [0.0, 0.25, 0.5, 0.75, 1.0]
            .iter()
            .map(|&x| vec![CPoint::new(x, 0.0, 0.0, 1.0), CPoint::new(x, 1.0, 0.0, 1.0)])
            .collect();
        let square = Surface::from(BSplineSurface::from_nurb(
            NurbSurface::new(
                net,
                2,
                1,
                vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .expect("net"),
            false,
        ));
        // the plane y = 1 over x in [-2, 0.75] and z in [-2, 2]: the range ends inside
        // the curve, so the curve is trimmed to it
        let wall = Surface::from(Plane::new(
            Vec3::new(-2.0, 1.0, -2.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Point2::new(2.75, 4.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let short = ZONE_TOL_3D / 100.0;
        let domain = Extent2d::from_bounds(0.5 - short, 0.0, 1.0, 1.0);
        let whole = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(&k, &square, &domain, &wall, &whole, false)
            .expect("intersector");
        let mut out = TsectCurves::default();
        let all = Extent3d::from_bounds(-10.0, -10.0, -10.0, 10.0, 10.0, 10.0);
        si.find_boundary_start_points(&k, &all, &mut out)
            .expect("boundary start points");
        // the boundary curve from the knot to the wall's edge
        let found: Vec<Extent1d> = out.curves_3d.iter().map(Curve::natural_interval).collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found.iter().all(|ivl| ivl.min() == 0.5 && ivl.max() < 1.0),
            "{found:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
