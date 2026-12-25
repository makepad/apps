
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

    /// The intersection is the straight line x = y, z = 0. Its first surface parameter
    /// changes speed at v = 1/2, where y = 1/4. The arriving Hermite span must end at that
    /// line so it uses the tangent from the arriving side at both ends.
    #[test]
    fn a_crossing_step_lands_on_a_smooth_surface_knot() {
        trace_across_a_smooth_surface_knot(None);
    }

    #[test]
    fn a_through_point_on_a_smooth_knot_preserves_the_incoming_trim() {
        trace_across_a_smooth_surface_knot(Some(0.0));
    }

    #[test]
    fn a_rounded_through_point_on_a_smooth_knot_keeps_the_departure() {
        trace_across_a_smooth_surface_knot(Some(EFF_ZERO / 8.0));
    }

    fn trace_across_a_smooth_surface_knot(snap: Option<f64>) {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_surface::BSplineSurface;

        let k = Kernel::default();
        let net = [0.0, 1.0].map(|x| {
            [0.0, 0.25, 1.0]
                .map(|y| CPoint::new(x, y, 0.0, NOW))
                .to_vec()
        });
        let surface = Surface::from(
            BSplineSurface::from_data(
                1,
                2,
                1,
                1,
                3,
                4,
                &net,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 0.5, 1.0, 1.0],
            )
            .expect("surface"),
        );
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        let z = if snap.is_some() { -1.0 } else { 1.0 };
        let cutter = plane(
            [0.0, 0.0, -0.5 * z],
            [diagonal, diagonal, 0.0],
            [0.0, 0.0, z],
        );
        let mut si = intersector(&k, &surface, &cutter);
        si.this_approx_tol_3d = 1e-5;
        let mut direction = TsectPnt::new();
        direction.curve_pv[1] = Vec3::new(1.0, 1.0, 0.0);
        let mut start = TsectPnt::new();
        si.compute_point_values(
            &k,
            [Point2::new(0.2, 0.4), Point2::new(0.2 / diagonal, 0.5)],
            &mut start,
            Some(&direction),
            None,
        )
        .expect("start");
        assert!(start.crv_deriv().x > 0.0);
        let exactly_on_knot = [Point2::new(0.25, 0.5), Point2::new(0.25 / diagonal, 0.5)];
        assert!(si
            .crossing_at_smooth_knot(&k, &start, exactly_on_knot)
            .expect("step ending on the line")
            .is_some());

        let prev = si.alloc_point(start);
        let next = si.alloc_point(TsectPnt::new());
        let step = si.compute_next_point(&k, prev, 0.15, next).expect("step");
        assert!(step.found_good_point, "{step:?}");
        let end = si.point(next).expect("arrival point");
        assert_eq!(end.uv_pos(SrfIndex::First).y, 0.5);
        assert!(end.crv_pos().distance(Vec3::new(0.25, 0.25, 0.0)) < 1e-12);
        let arriving = end.uv_deriv(SrfIndex::First);
        assert!((arriving.y - 2.0 * arriving.x).abs() < 1e-12);

        let through = snap.map(|roundoff| {
            let mut uvs = exactly_on_knot;
            uvs[1].x -= roundoff;
            let mut point = TsectPnt::new();
            si.compute_point_values(&k, uvs, &mut point, None, None)
                .expect("through point");
            assert!(point.crv_deriv().x < 0.0);
            let id = si.alloc_point(point);
            if roundoff > 0.0 {
                let station = si.point(next).unwrap().curve_parameter;
                assert!(snap_trace_point(&mut si, &k, prev, next, id, None).unwrap());
                assert_eq!(
                    si.point(next).unwrap().curve_parameter,
                    station,
                    "rounding in the other chart must leave the solved station in place"
                );
            }
            si.add_through_point(id).expect("register through point");
            id
        });
        si.trace_curve(&k, prev, &[])
            .expect("trace across the line");
        if let Some(id) = through {
            assert!(
                !si.through_points.contains(&id),
                "trace must snap to the through point"
            );
        }
        let mut curves = TsectCurves::default();
        si.flush_curve(&k, &mut curves).expect("flush the trace");
        assert_eq!(curves.curves_3d.len(), 1);
        let uv = &curves.uv_curves[0][0];
        let CurveKind::BSpline(spline) = uv.kind() else {
            panic!("expected a B-spline trim");
        };
        let (knots, _) = spline.knots(None).expect("trim knots");
        let stations: Vec<_> = knots
            .iter()
            .copied()
            .filter(|&t| {
                uv.evaluate_point(&k, t)
                    .expect("trim point")
                    .distance(Vec3::new(0.25, 0.5, 0.0))
                    < 1e-12
            })
            .collect();
        let [station] = stations.as_slice() else {
            panic!("expected one knot station, got {stations:?}");
        };
        let before_knot = knots.iter().rev().copied().find(|t| t < station).unwrap();
        let t = (before_knot + station) / 2.0;
        let spatial = curves.curves_3d[0].evaluate_point(&k, t).unwrap();
        for (support, trims) in [&surface, &cutter].into_iter().zip(&curves.uv_curves) {
            let trim = &trims[0];
            let trim = trim.evaluate_point(&k, t).unwrap();
            let image = support
                .evaluate_point(&k, Point2::new(trim.x, trim.y))
                .unwrap();
            let error = image.distance(spatial);
            assert!(
                error <= si.this_approx_tol_3d,
                "incoming trim error {error}"
            );
        }
        let before = uv.evaluate(&k, *station, 1, false, false).unwrap()[1];
        let after = uv.evaluate(&k, *station, 1, true, false).unwrap()[1];
        assert!(before.x > 0.0 && after.x > 0.0);
        assert!((before.y / before.x - 2.0).abs() < 1e-10);
        assert!((after.y / after.x - 2.0 / 3.0).abs() < 1e-10);
        assert!(
            curves.curves_3d[0]
                .evaluate_point(&k, *station)
                .unwrap()
                .distance(Vec3::new(0.25, 0.25, 0.0))
                < 1e-12
        );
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

    /// A trace is on its extension once it has no given point left to reach (#30537): past
    /// its last through point with no end point, or running back from its start.
    #[test]
    fn a_trace_is_on_its_extension_past_its_last_given_point() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let p0 = si.alloc_point(crossing(&si, 0.2, 0.0));
        let th = si.alloc_point(crossing(&si, 0.4, -1.0));
        let end = si.alloc_point(crossing(&si, 0.9, -1.0));
        let next = si.alloc_point(crossing(&si, 0.6, 0.4));
        si.add_point_to_curve(p0).expect("curve");
        si.add_through_point(th).expect("through");
        assert!(!si.on_extension(), "a through point ahead");
        assert_eq!(si.test_point(&Kernel::default(), next).expect("test"), None);
        assert!(si.on_extension(), "past the last through point");
        si.end_point = Some(end);
        assert!(!si.on_extension(), "an end point ahead");
        si.extending_back = true;
        assert!(si.on_extension(), "back from the start");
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

    /// Issue #36044: a trace step still within boundary tolerance of a domain side it is
    /// strictly entering (`bi_norm * d > ang_tol`, such as the first step leaving a grazing
    /// boundary start) must keep tracing rather than stopping as if leaving the domain.
    #[test]
    fn test_point_on_boundary_entering_domain_is_not_done() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let mut si = intersector(k, &a, &b);
        let p0 = si.alloc_point(crossing(&si, 0.0, 0.0));
        si.add_point_to_curve(p0).expect("curve");
        // Still within boundary tolerance of u = 0.0 (bi_norm.x = +1), heading strictly
        // inward (`d.x = +1 > ang_tol`) after stepping inward past `EFF_ZERO`.
        let next = si.alloc_point(crossing(&si, 1.0e-10, 1.0e-10));
        assert_eq!(si.test_point(k, next).expect("test"), Some(false));

        // Staying pinned at `delta = 0.0` when `prev` already pointed strictly inward
        // (`pderiv.x = +1 > ang_tol`) means refinement clamped an exterior root to the
        // boundary and must stop.
        let mut pinned = crossing(&si, 0.0, 1.0e-4);
        pinned.uv_pos_mut(SrfIndex::First).x = 0.0;
        let next_pinned = si.alloc_point(pinned);
        assert_eq!(si.test_point(k, next_pinned).expect("test"), Some(true));

        // When `prev` was tangent to the boundary (`pderiv.x = 0.0 <= ang_tol`), a first
        // grazing step still clamped at `delta = 0.0` whose tangent turns strictly inward
        // must keep tracing.
        let mut si_grazing = intersector(k, &a, &b);
        let mut p0_tan = crossing(&si_grazing, 0.0, 0.0);
        p0_tan.uv_deriv_mut(SrfIndex::First).x = 0.0;
        p0_tan.uv_deriv_mut(SrfIndex::Second).x = 0.0;
        let p0_tan_id = si_grazing.alloc_point(p0_tan);
        si_grazing.add_point_to_curve(p0_tan_id).expect("curve");
        let mut at_boundary = crossing(&si_grazing, 0.0, 1.0e-4);
        at_boundary.uv_pos_mut(SrfIndex::First).x = 0.0;
        let next_zero_delta = si_grazing.alloc_point(at_boundary);
        assert_eq!(
            si_grazing.test_point(k, next_zero_delta).expect("test"),
            Some(false)
        );

        // Flipping the tangent so it leaves u = 0.0 (`bi_norm.x * d.x = -1 < -ang_tol`)
        // must still stop on the boundary.
        let mut leaving = crossing(&si, 1.0e-10, 1.0e-10);
        *leaving.uv_deriv_mut(SrfIndex::First) = -leaving.uv_deriv(SrfIndex::First);
        let next_out = si.alloc_point(leaving);
        assert_eq!(si.test_point(k, next_out).expect("test"), Some(true));

        // Arriving at u = 0.0 with an inward tangent from the opposite boundary (like a
        // periodic seam wrap from u = 1.0 to u = 0.0) or from the interior must still stop.
        for prev_u in [1.0, 0.5] {
            let mut si_wrap = intersector(k, &a, &b);
            let prev = si_wrap.alloc_point(crossing(&si_wrap, prev_u, 0.0));
            si_wrap.add_point_to_curve(prev).expect("curve");
            let wrapped = si_wrap.alloc_point(crossing(&si_wrap, 1.0e-10, 1.0e-10));
            assert_eq!(si_wrap.test_point(k, wrapped).expect("test"), Some(true));
        }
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
        read_caches(&mut caches, |caches| {
            si.find_boundary_start_points_under(&k, caches, [boundary; 2], &all, &mut out, None)
        })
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

    /// The boundary search on the caches themselves finds what it finds on exact copies of
    /// them, to the last bit (`{:?}` prints a number so that it reads back the same), and
    /// leaves the caches as they were. A wavy spline sheet meets a plane, and a level one
    /// that carries one of its edges, whose drop onto the sheets reads the kept edge curves.
    #[test]
    fn boundary_solves_read_the_caches_as_they_read_copies_of_them() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = Kernel::default();
        let sheet = |lift: fn(f64, f64) -> f64| {
            let net = (0..6_i32)
                .map(|i| {
                    (0..6_i32)
                        .map(|j| {
                            let (x, y) = (f64::from(i) / 5.0, f64::from(j) / 5.0);
                            CPoint::new(x, y, lift(x, y), NOW)
                        })
                        .collect()
                })
                .collect();
            let knots = vec![0.0, 0.0, 0.0, 0.0, 0.4, 0.7, 1.0, 1.0, 1.0, 1.0];
            let nurb = NurbSurface::new(net, 3, 3, knots.clone(), knots).unwrap();
            Surface::from(BSplineSurface::from_nurb(nurb, false))
        };
        let wavy = sheet(|x, y| 0.3 * (x - 0.5) + 0.4 * y * (y - 0.45) * (1.0 - y));
        let level = sheet(|x, y| 0.2 * (x - 0.3) * y);
        let flat = plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let all = Extent3d::from_bounds(-10.0, -10.0, -10.0, 10.0, 10.0, 10.0);
        let modes = SolveModes {
            point_test_enabled: false,
            process_boundary_curves: true,
        };
        for (a, b) in [
            (&wavy, &flat),
            (&flat, &wavy),
            (&level, &flat),
            (&wavy, &level),
        ] {
            let caches: Vec<_> = [(a, SrfIndex::First), (b, SrfIndex::Second)]
                .map(|(s, i)| surface_cache::<SrfIndex>(&k, s, Some(i)).expect("cache"))
                .into();
            let before = format!("{caches:?}");
            let found = |readers: &mut [CacheReader<'_, SrfIndex>]| {
                let mut si = intersector(&k, a, b);
                let mut out = TsectCurves::default();
                si.find_boundary_start_points_under(&k, readers, [modes; 2], &all, &mut out, None)
                    .expect("boundary start points");
                let points: Vec<String> = si
                    .start_points()
                    .iter()
                    .map(|&id| format!("{:?}", si.point(id).expect("point")))
                    .collect();
                assert!(!points.is_empty() || !out.curves_3d.is_empty());
                format!("{points:?} {out:?}")
            };
            let mut in_place: Vec<_> = caches
                .iter()
                .map(|c| {
                    CacheReader::in_place_of_a_copy(c)
                        .unwrap()
                        .expect("no copy")
                })
                .collect();
            let read = found(&mut in_place);
            let copies: Vec<_> = caches
                .iter()
                .map(|c| c.clone_for_evaluation().unwrap())
                .collect();
            let mut on_copies: Vec<_> = copies.iter().map(CacheReader::of).collect();
            assert_eq!(read, found(&mut on_copies));
            assert_eq!(before, format!("{caches:?}"));
        }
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

    /// A plane whose top boundary is tangent to a torus's flat top circle meets the torus
    /// along a curve that approaches that boundary quartically (`z = 25 - (y - 15)^4 / 2000`).
    /// The trace must step cleanly through the tangency without stalling short and leaving an
    /// open gap (#30927).
    #[test]
    fn grazing_plane_torus_intersection_traces_across_tangent_boundary() {
        use crate::surface::torus::{Torus, TorusOptions};

        let k = &Kernel::default();
        let torus = Surface::from(
            Torus::new(
                k,
                Point3::new(10.0, 15.0, 22.5),
                Vec3::X,
                Vec3::Y,
                Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
                10.0,
                2.5,
                TorusOptions::default(),
            )
            .expect("torus"),
        );
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 15.0),
            Vec3::Y,
            Vec3::Z,
            Point2::new(20.0, 10.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let tdom = torus.natural_uv_domain_with_nurb(k).expect("tdom");
        let pdom = plane.natural_uv_domain_with_nurb(k).expect("pdom");
        let sols = torus
            .global_surface_intersect(k, &tdom, &plane, &pdom, [true, true], Some(1e-5), None)
            .expect("ssi");
        let crossing: Vec<_> = sols
            .curves_3d
            .iter()
            .zip(&sols.curve_types)
            .filter(|(_, &ty)| ty == TsectCurveType::Crossing)
            .map(|(c, _)| c)
            .collect();
        assert!(!crossing.is_empty(), "expected crossing curves");
        // Every interior crossing endpoint (away from the plane exit boundary y = 20) must
        // pair up cleanly, leaving zero gap near the quartic tangency (0, 15, 25).
        let mut interior_endpoints = Vec::new();
        for c in &crossing {
            let ivl = c.natural_interval();
            for t in [ivl.min(), ivl.max()] {
                let p = c.evaluate_point(k, t).expect("endpoint");
                if (p.y - 20.0).abs() > 1e-5 {
                    interior_endpoints.push(p);
                }
            }
        }
        let mut used = vec![false; interior_endpoints.len()];
        for i in 0..interior_endpoints.len() {
            if used[i] {
                continue;
            }
            let mate = (i + 1..interior_endpoints.len()).find(|&j| {
                !used[j] && interior_endpoints[i].distance(interior_endpoints[j]) <= 1e-5
            });
            assert!(
                mate.is_some(),
                "unpaired interior crossing endpoint {:?}; all interior endpoints: {interior_endpoints:?}",
                interior_endpoints[i]
            );
            used[i] = true;
            used[mate.expect("checked")] = true;
        }
        // The traced intersection must pass right through the quartic tangency (0, 15, 25).
        let contact = Point3::new(0.0, 15.0, 25.0);
        let min_dist = crossing
            .iter()
            .map(|c| {
                let ivl = c.natural_interval();
                let n: u32 = 200;
                let best_i = (0..=n)
                    .min_by(|&a, &b| {
                        let ta =
                            ivl.min() + (ivl.max() - ivl.min()) * (f64::from(a) / f64::from(n));
                        let tb =
                            ivl.min() + (ivl.max() - ivl.min()) * (f64::from(b) / f64::from(n));
                        let da = c.evaluate_point(k, ta).expect("eval").distance(contact);
                        let db = c.evaluate_point(k, tb).expect("eval").distance(contact);
                        da.total_cmp(&db)
                    })
                    .expect("non-empty");
                let mut lo = ivl.min()
                    + (ivl.max() - ivl.min())
                        * (f64::from(best_i.saturating_sub(1)) / f64::from(n));
                let mut hi = ivl.min()
                    + (ivl.max() - ivl.min()) * (f64::from((best_i + 1).min(n)) / f64::from(n));
                for _ in 0..40 {
                    let m1 = lo + (hi - lo) / 3.0;
                    let m2 = hi - (hi - lo) / 3.0;
                    let d1 = c.evaluate_point(k, m1).expect("eval").distance(contact);
                    let d2 = c.evaluate_point(k, m2).expect("eval").distance(contact);
                    if d1 < d2 {
                        hi = m2;
                    } else {
                        lo = m1;
                    }
                }
                c.evaluate_point(k, 0.5 * (lo + hi))
                    .expect("eval")
                    .distance(contact)
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            min_dist <= 1e-5,
            "expected crossing curve to pass through tangency {contact:?}, min distance {min_dist}"
        );
    }

    /// A perpendicular-axis cylinder whose extreme generator is internally tangent to a
    /// torus's flat top or bottom circle (`r_c != r_t`) forms a tacnode where two smooth
    /// crossing branches meet tangentially at `P*`. Both bottom-circle (`r_c > r_t`) and
    /// top-circle (`r_c < r_t`) configurations must trace every branch cleanly into `P*`
    /// without stalling short (#30927).
    #[test]
    fn torus_cylinder_tacnode_branches_meet_at_exact_contact() {
        use crate::surface::cone::Cone;
        use crate::surface::torus::{Torus, TorusOptions};

        let k = &Kernel::default();
        let cases = [
            // Bottom-circle tangency with r_c > r_t (contact at (30, 0, 12.5))
            (
                "bottom r_c > r_t",
                Point3::new(30.0, 12.5, 15.0),
                12.5,
                2.5,
                Point3::new(17.5, 0.0, 20.0),
                7.5,
                22.5,
                Point3::new(30.0, 0.0, 12.5),
            ),
            // Top-circle tangency with r_c < r_t (contact at (0, -10, 3))
            (
                "top r_c < r_t",
                Point3::new(0.0, 0.0, 0.0),
                10.0,
                3.0,
                Point3::new(-12.0, -10.0, 2.0),
                1.0,
                24.0,
                Point3::new(0.0, -10.0, 3.0),
            ),
        ];
        for (label, t_center, major, r_t, c_origin, r_c, c_height, contact) in cases {
            let torus = Surface::from(
                Torus::new(
                    k,
                    t_center,
                    Vec3::X,
                    Vec3::Y,
                    Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
                    major,
                    r_t,
                    TorusOptions::default(),
                )
                .expect("torus"),
            );
            let mut cyl = Cone::new_cylinder_bounded(
                c_origin,
                Vec3::Y,
                Vec3::Z,
                r_c,
                0.0,
                360.0,
                c_height,
                false,
                false,
                false,
            );
            cyl.make_nurb(k).expect("cyl nurb");
            let cyl = Surface::from(cyl);
            let tdom = torus.natural_uv_domain_with_nurb(k).expect("tdom");
            let cdom = cyl.natural_uv_domain_with_nurb(k).expect("cdom");
            let sols = torus
                .global_surface_intersect(k, &tdom, &cyl, &cdom, [true, true], Some(1e-5), None)
                .expect("ssi");
            let mut endpoints = Vec::new();
            let mut contact_branches = std::collections::BTreeSet::new();
            for (c, &ty) in sols.curves_3d.iter().zip(&sols.curve_types) {
                if ty != TsectCurveType::Crossing {
                    continue;
                }
                let ivl = c.natural_interval();
                let p_start = c.evaluate_point(k, ivl.min()).expect("start");
                let p_end = c.evaluate_point(k, ivl.max()).expect("end");
                endpoints.push(p_start);
                endpoints.push(p_end);
                // Classify which of the four distinct half-branches meets `contact` using an
                // interior sample near the contact end (axial sign + radial/lateral sign).
                let sample_t = if p_start.distance(contact) <= 1e-5 {
                    Some(ivl.min() + 0.1 * (ivl.max() - ivl.min()))
                } else if p_end.distance(contact) <= 1e-5 {
                    Some(ivl.max() - 0.1 * (ivl.max() - ivl.min()))
                } else {
                    None
                };
                if let Some(t) = sample_t {
                    let pt = c.evaluate_point(k, t).expect("branch sample");
                    let ax_sign = pt.x >= contact.x;
                    // For r_c > r_t, the two crossing branches differ in rho vs major;
                    // for r_c < r_t, they differ in y vs contact.y.
                    let branch_sign = if r_c > r_t {
                        let dx = pt.x - t_center.x;
                        let dy = pt.y - t_center.y;
                        (dx * dx + dy * dy) >= major * major
                    } else {
                        pt.y >= contact.y
                    };
                    contact_branches.insert((ax_sign, branch_sign));
                }
            }
            let at_contact = endpoints
                .iter()
                .filter(|p| p.distance(contact) <= 1e-5)
                .count();
            assert_eq!(
                at_contact, 4,
                "{label}: expected 4 branch ends meeting at tacnode {contact:?}, got {at_contact}; endpoints: {endpoints:?}"
            );
            assert_eq!(
                contact_branches.len(),
                4,
                "{label}: expected all 4 distinct half-branches meeting at {contact:?}, got {contact_branches:?}"
            );
            // Every remaining interior endpoint (away from the cylinder's axial end caps)
            // must pair up (seam splits) with zero dangling truncated branch ends.
            let x_min = c_origin.x;
            let x_max = c_origin.x + c_height;
            let rest: Vec<Point3> = endpoints
                .into_iter()
                .filter(|p| {
                    p.distance(contact) > 1e-5
                        && (p.x - x_min).abs() > 1e-5
                        && (p.x - x_max).abs() > 1e-5
                })
                .collect();
            let mut used = vec![false; rest.len()];
            for i in 0..rest.len() {
                if used[i] {
                    continue;
                }
                let mate =
                    (i + 1..rest.len()).find(|&j| !used[j] && rest[i].distance(rest[j]) <= 1e-5);
                assert!(
                    mate.is_some(),
                    "{label}: dangling crossing endpoint {:?}; rest: {rest:?}",
                    rest[i]
                );
                used[i] = true;
                used[mate.expect("checked")] = true;
            }
        }
    }

    /// #32914: crossing an interior `C0` knot line of a B-spline surface where `S_v` jumps
    /// (smooth normal, 5x speed jump at `v = 1`) must end a span on `v = 1` and turn the UV
    /// corner there instead of bending smoothly across it, while a `C1` knot line with
    /// matching derivatives inserts no corner.
    #[test]
    fn crossing_a_c0_knot_line_turns_a_corner_without_notching_the_uv_trim() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let make_sheet = |y_mid: f64| -> Surface {
            // Degree (2, 2) B-spline on u in [0, 10], v in [0, 2] with an interior double
            // knot at v = 1 (multiplicity 2 = degree). z = 0.05 * (u - 5)^2 is quadratic in u;
            // y is piecewise linear in v: [0, y_mid] on v in [0, 1], [y_mid, 12] on v in [1, 2].
            let u_vals = [0.0, 5.0, 10.0];
            let z_vals = [1.25, -1.25, 1.25];
            let y_vals = [0.0, 0.5 * y_mid, y_mid, 0.5 * (y_mid + 12.0), 12.0];
            let rows: Vec<Vec<CPoint>> = u_vals
                .iter()
                .zip(z_vals)
                .map(|(&u, z)| y_vals.iter().map(|&y| CPoint::new(u, y, z, 1.0)).collect())
                .collect();
            let net = NlSurface::new(
                rows,
                2,
                2,
                vec![0.0, 0.0, 0.0, 10.0, 10.0, 10.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
            )
            .expect("sheet net");
            Surface::from(BSplineSurface::from_nurb(net, false))
        };

        // Oblique plane x = y, normal (1, -1, 0) / sqrt(2), spanning x = y in [-1, 13], z in [-5, 5].
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0).unitize().expect("u"),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-2.0, -5.0, 20.0, 5.0),
        ));

        // Case 1: 5x speed jump across v = 1 (y in [0, 2] then [2, 12]).
        let c0_sheet = make_sheet(2.0);
        let d0 = c0_sheet.natural_uv_domain_with_nurb(&k).expect("d0");
        let d1 = plane.natural_uv_domain_with_nurb(&k).expect("d1");
        let sols = c0_sheet
            .global_surface_intersect(&k, &d0, &plane, &d1, [true, true], Some(1e-5), None)
            .expect("intersect");
        assert_eq!(sols.curves_3d.len(), 1, "expected one intersection curve");
        let uv_curve = sols.surface1_uv_curves[0].as_ref().expect("uv1");
        let CurveKind::BSpline(uv_trim) = uv_curve.kind() else {
            panic!("expected B-spline UV trim");
        };
        let (knots, _) = uv_trim.knots(None).expect("knots");
        let mut found_corner_at_v1 = false;
        for &knot in &knots {
            if knot > knots[0] && knot < *knots.last().expect("last") {
                let pt = uv_trim.evaluate_point(knot).expect("eval knot");
                if (pt.y - 1.0).abs() < 1e-9 && (pt.x - 2.0).abs() < 1e-6 {
                    let left = uv_trim.evaluate(knot, 1, false, false).expect("left")[1]
                        .unitize()
                        .expect("u_left");
                    let right = uv_trim.evaluate(knot, 1, true, false).expect("right")[1]
                        .unitize()
                        .expect("u_right");
                    // Exact slopes du/dv = 2 and du/dv = 10 have cosine (2*10 + 1) / sqrt(5 * 101) ~ 0.934.
                    assert!(
                        left.dot(right) < 0.95,
                        "expected sharp UV tangent turn at (u=2, v=1), got dot={}",
                        left.dot(right)
                    );
                    found_corner_at_v1 = true;
                }
            }
        }
        assert!(
            found_corner_at_v1,
            "expected knot with sharp UV corner at (u=2, v=1); knots={knots:?}"
        );
        // Verify the UV trim tracks the exact piecewise-linear locus u = 2v (v<=1) and
        // u = 2 + 10(v-1) (v>=1) with zero smoothing notch across v = 1.
        let ivl = uv_trim.natural_interval();
        for i in 0..=200 {
            let t = ivl.min() + (f64::from(i) / 200.0) * ivl.length();
            let uv = uv_trim.evaluate_point(t).expect("sample");
            let expected_u = if uv.y <= 1.0 {
                2.0 * uv.y
            } else {
                2.0 + 10.0 * (uv.y - 1.0)
            };
            assert!(
                (uv.x - expected_u).abs() < 1e-5,
                "at t={t} uv=({},{}) expected u={expected_u}",
                uv.x,
                uv.y
            );
        }

        // Without the stops the same curve is found with no corner there, and only a run that
        // stopped says so (#37198).
        let run = || {
            c0_sheet
                .global_surface_intersect(&k, &d0, &plane, &d1, [true, true], Some(1e-5), None)
                .expect("intersect")
        };
        assert!(noting_knot_stops(run).1);
        let (over, stopped) = noting_knot_stops(|| without_knot_stops(run));
        assert!(!stopped);
        assert_eq!(over.curves_3d.len(), 1);
        assert!(noting_knot_stops(run).1, "the stops are back");

        // Case 2: C1 double knot at v = 1 (y_mid = 6 -> constant speed 6 on both sides).
        let c1_sheet = make_sheet(6.0);
        let d0_c1 = c1_sheet.natural_uv_domain_with_nurb(&k).expect("d0_c1");
        let sols_c1 = c1_sheet
            .global_surface_intersect(&k, &d0_c1, &plane, &d1, [true, true], Some(1e-5), None)
            .expect("intersect c1");
        assert_eq!(sols_c1.curves_3d.len(), 1);
        let uv_c1_curve = sols_c1.surface1_uv_curves[0].as_ref().expect("uv1 c1");
        let CurveKind::BSpline(uv_c1) = uv_c1_curve.kind() else {
            panic!("expected B-spline UV trim");
        };
        let (knots_c1, _) = uv_c1.knots(None).expect("knots c1");
        for &knot in &knots_c1 {
            if knot > knots_c1[0] && knot < *knots_c1.last().expect("last") {
                let left = uv_c1.evaluate(knot, 1, false, false).expect("left c1")[1]
                    .unitize()
                    .expect("u_left c1");
                let right = uv_c1.evaluate(knot, 1, true, false).expect("right c1")[1]
                    .unitize()
                    .expect("u_right c1");
                assert!(
                    left.dot(right) > 1.0 - 1e-9,
                    "C1 double knot should keep smooth UV tangents at knot {knot}, got dot={}",
                    left.dot(right)
                );
            }
        }
    }

    /// #36862: a spline side runs flush with a plane, rises off it by about 1.6e-4 and dips
    /// through it, all in one span. The solve of its edges with the plane reached the contact at
    /// x = 0 and lost the crossing beside it, so the two surfaces did not cross at all where the
    /// plane reaches past the side at both ends (nothing else gave the curve a start). The
    /// crossings' places are the ones the plane's own edge gives where it lies on the side.
    #[test]
    fn a_flush_side_that_dips_through_a_plane_crosses_it() {
        for (y3, x) in [
            (0.04, 1.057_762_087_264_62),
            (0.05, 1.219_570_725_610_172),
            (0.06, 1.358_879_251_921_654),
        ] {
            for (z, top) in [([-1.0, 3.0], 2.0), ([-1.0, 1.5], 1.5)] {
                for swapped in [false, true] {
                    let crossings = flush_side_that_dips(y3, z, swapped);
                    let what = format!("y {y3}, z {z:?}, swapped {swapped}: {crossings:?}");
                    let [ends] = crossings.as_slice() else {
                        panic!("one crossing: {what}");
                    };
                    let (low, high) = (ends[0].z.min(ends[1].z), ends[0].z.max(ends[1].z));
                    assert!(low.abs() < 1e-6 && (high - top).abs() < 1e-6, "{what}");
                    for end in ends {
                        assert!((end.x - x).abs() < 1e-6 && end.y.abs() < 1e-9, "{what}");
                    }
                }
            }
        }
    }

    /// The spline side of #36862 (control points (i, y), degree 5, simple knots, heights 0 but
    /// the fourth, `y3`, and the fifth, -1) swept 2 up, and the plane y = 0 over -1 <= x <= 16 and `z`: the
    /// ends of the curves they cross in.
    fn flush_side_that_dips(y3: f64, z: [f64; 2], swapped: bool) -> Vec<[Point3; 2]> {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let net: Vec<Vec<CPoint>> = (0..16)
            .map(|i| {
                let y = match i {
                    3 => y3,
                    4 => -1.0,
                    _ => 0.0,
                };
                [0.0, 2.0]
                    .iter()
                    .map(|&z| CPoint::new(f64::from(i), y, z, 1.0))
                    .collect()
            })
            .collect();
        let mut knots = vec![0.0; 6];
        knots.extend((1..11).map(f64::from));
        knots.extend([11.0; 6]);
        let net = NlSurface::new(net, 5, 1, knots, vec![0.0, 0.0, 2.0, 2.0]).expect("net");
        let sheet = Surface::from(BSplineSurface::from_nurb(net, false));
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-1.0, z[0], 16.0, z[1]),
        ));
        let (d0, d1) = (
            sheet.natural_uv_domain_with_nurb(&k).expect("d0"),
            plane.natural_uv_domain_with_nurb(&k).expect("d1"),
        );
        let (a, da, b, db) = if swapped {
            (&plane, &d1, &sheet, &d0)
        } else {
            (&sheet, &d0, &plane, &d1)
        };
        let r = a
            .global_surface_intersect(&k, da, b, db, [true, true], Some(1e-5), Some(0.35))
            .expect("intersect");
        r.curves_3d
            .iter()
            .zip(&r.curve_types)
            .filter(|(_, &kind)| {
                matches!(kind, TsectCurveType::Crossing | TsectCurveType::NearTangent)
            })
            .map(|(c, _)| {
                let i = c.natural_interval();
                [i.min(), i.max()].map(|t| c.evaluate_point(&k, t).expect("end"))
            })
            .collect()
    }

    /// #37162: two `C0` knot lines so close together that the curve between them would be a point.
    /// Where the strip between them is as fast as the sheet after it, the curve turns one corner
    /// there, not two with a span of coincident control points between them. Where it is not, the
    /// one corner would be a kink of the trim's image on the sheet, and the two stay. The trim
    /// follows the locus on both sides either way. The sheet is flat, `x = u`, with
    /// `y = 2 v` before the first line and `y = y_2 + 10 (v - v_2)` after the second, so the plane
    /// `x = y` meets it in `u = y(v)`.
    #[test]
    fn two_c0_knot_lines_a_hair_apart_turn_one_corner_unless_it_kinks() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0).unitize().expect("u"),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-2.0, -5.0, 20.0, 5.0),
        ));
        // the lines are farther apart than the parameter zero (2.4e-8 here), as an import leaves
        // them. `y` rises by `rise / gap` per `v` between them: 10 as after them, 2 as before them
        // (the sheet does not turn at the first line, so there is only the second's corner), and
        // speeds that are neither
        for (gap, rise, one) in [
            (3e-8, 3e-7, true),
            (6e-8, 6e-7, true),
            (2e-7, 4e-7, true),
            (6e-8, 6e-8, false),
            (1e-7, 2e-8, false),
            (2e-7, 2e-7, false),
        ] {
            let (v2, y2) = (1.0 + gap, 2.0 + rise);
            let y_vals = [0.0, 1.0, 2.0, 2.0 + 0.5 * rise, y2, 0.5 * (y2 + 12.0), 12.0];
            let rows: Vec<Vec<CPoint>> = [0.0, 5.0, 10.0]
                .iter()
                .map(|&x| {
                    y_vals
                        .iter()
                        .map(|&y| CPoint::new(x, y, 0.0, 1.0))
                        .collect()
                })
                .collect();
            let net = NlSurface::new(
                rows,
                2,
                2,
                vec![0.0, 0.0, 0.0, 10.0, 10.0, 10.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, v2, v2, 2.0, 2.0, 2.0],
            )
            .expect("sheet net");
            let sheet = Surface::from(BSplineSurface::from_nurb(net, false));
            let d0 = sheet.natural_uv_domain_with_nurb(&k).expect("d0");
            let d1 = plane.natural_uv_domain_with_nurb(&k).expect("d1");
            assert_eq!(
                KnotLines::of_trace(&k, &sheet, &d0)
                    .expect("lines")
                    .crossed_sorted(Point2::new(1.0, 0.5), Point2::new(3.0, 1.5))
                    .len(),
                2
            );
            for swapped in [false, true] {
                let sols = if swapped {
                    plane.global_surface_intersect(
                        &k,
                        &d1,
                        &sheet,
                        &d0,
                        [true, true],
                        Some(1e-5),
                        None,
                    )
                } else {
                    sheet.global_surface_intersect(
                        &k,
                        &d0,
                        &plane,
                        &d1,
                        [true, true],
                        Some(1e-5),
                        None,
                    )
                }
                .expect("intersect");
                assert_eq!(sols.curves_3d.len(), 1, "gap {gap}");
                let CurveKind::BSpline(curve) = sols.curves_3d[0].kind() else {
                    panic!("expected a B-spline curve");
                };
                assert_eq!(
                    curve
                        .has_internal_pole(&k, ZONE_TOL_3D / 10.0)
                        .expect("pole"),
                    !one,
                    "gap {gap}, rise {rise}: control points coincide between the two lines"
                );
                let trims = if swapped {
                    &sols.surface2_uv_curves
                } else {
                    &sols.surface1_uv_curves
                };
                let CurveKind::BSpline(trim) = trims[0].as_ref().expect("trim").kind() else {
                    panic!("expected a B-spline trim");
                };
                let ivl = trim.natural_interval();
                for i in 0..=400 {
                    let t = ivl.min() + f64::from(i) / 400.0 * ivl.length();
                    let uv = trim.evaluate_point(t).expect("trim point");
                    let at = curve.evaluate_point(t).expect("curve point");
                    let y = if uv.y <= 1.0 {
                        2.0 * uv.y
                    } else {
                        y2 + 10.0 * (uv.y - v2)
                    };
                    assert!((uv.x - y).abs() < 1e-5, "gap {gap}, t {t}: {uv:?}");
                    assert!((at.x - uv.x).abs() < 1e-5 && (at.y - y).abs() < 1e-5);
                }
            }
        }
    }

    /// A crease is not a corner: where the sheet itself turns by 3 degrees at its `C0` knot line
    /// `v = 1`, the plane across it gives one curve with no kink the curve's check refuses, held to
    /// the tolerance of the exact broken line. A jump in speed alone still turns the trim's corner
    /// (`crossing_a_c0_knot_line_turns_a_corner_without_notching_the_uv_trim`). The sheet is
    /// `x = u`, `y = 6 v`, flat before the line and rising by `6 tan 3 degrees` over it.
    #[test]
    fn a_crease_of_the_surface_leaves_no_kink_in_the_curve() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_curve::p3::COSINE_TOL;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let slope = 0.0524; // tan 3 degrees
        let rows: Vec<Vec<CPoint>> = [0.0, 5.0, 10.0]
            .iter()
            .map(|&u| {
                [0.0f64, 3.0, 6.0, 9.0, 12.0]
                    .iter()
                    .map(|&y| CPoint::new(u, y, (y - 6.0).max(0.0) * slope, 1.0))
                    .collect()
            })
            .collect();
        let net = NlSurface::new(
            rows,
            2,
            2,
            vec![0.0, 0.0, 0.0, 10.0, 10.0, 10.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
        )
        .expect("sheet net");
        let sheet = Surface::from(BSplineSurface::from_nurb(net, false));
        // the plane y = 2 x + 1, upright
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0).unitize().expect("u"),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-2.0, -5.0, 20.0, 5.0),
        ));
        let d0 = sheet.natural_uv_domain_with_nurb(&k).expect("d0");
        let d1 = plane.natural_uv_domain_with_nurb(&k).expect("d1");
        for swapped in [false, true] {
            let ((a, da), (b, db)) = if swapped {
                ((&plane, &d1), (&sheet, &d0))
            } else {
                ((&sheet, &d0), (&plane, &d1))
            };
            let sols = a
                .global_surface_intersect(&k, da, b, db, [true, true], Some(1e-5), None)
                .expect("intersect");
            assert_eq!(sols.curves_3d.len(), 1, "swapped {swapped}");
            let CurveKind::BSpline(curve) = sols.curves_3d[0].kind() else {
                panic!("expected a B-spline curve");
            };
            let (knots, _) = curve.knots(None).expect("knots");
            let ivl = curve.natural_interval();
            for &knot in knots.iter().filter(|&&t| t > ivl.min() && t < ivl.max()) {
                let left = curve.evaluate(knot, 1, false, false).expect("left")[1]
                    .unitize()
                    .expect("left tangent");
                let right = curve.evaluate(knot, 1, true, false).expect("right")[1]
                    .unitize()
                    .expect("right tangent");
                assert!(
                    left.dot(right) > COSINE_TOL,
                    "a kink at {knot}, swapped {swapped}"
                );
            }
            for i in 0..=2000 {
                let t = ivl.min() + f64::from(i) / 2000.0 * ivl.length();
                let p = curve.evaluate_point(t).expect("sample");
                let off = (p.y - 2.0 * p.x - 1.0)
                    .abs()
                    .max((p.z - (p.y - 6.0).max(0.0) * slope).abs());
                assert!(off < 2e-5, "{off:e} from the broken line at {t}");
            }
        }
    }

    /// Regression for #32914 follow-ups:
    /// 1. A step starting within parameter zero of a `C0` knot line is leaving that line, not
    ///    crossing it, so `crossed_sorted` must not clip it back onto the knot.
    /// 2. At the intersection of two `C0` knot lines (`u = 1` and `v = 1`), touching `v = 1`
    ///    tangentially while crossing `u = 1` must still turn the corner across `u = 1`.
    #[test]
    fn touched_knot_line_does_not_cancel_crossed_corner_and_starting_on_knot_leaves() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;

        let k = Kernel::default();
        // Flat B-spline sheet on u, v in [0, 2] with C0 double knots at u = 1 and v = 1:
        // x(u) = 2u on [0, 1], 2 + 4(u - 1) on [1, 2]; y(v) = 2v on [0, 1], 2 + 4(v - 1) on [1, 2].
        let xs = [0.0, 1.0, 2.0, 4.0, 6.0];
        let ys = [0.0, 1.0, 2.0, 4.0, 6.0];
        let rows: Vec<Vec<CPoint>> = xs
            .iter()
            .map(|&x| ys.iter().map(|&y| CPoint::new(x, y, 0.0, 1.0)).collect())
            .collect();
        let net = NlSurface::new(
            rows,
            2,
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0],
        )
        .expect("sheet net");
        let sheet = Surface::from(BSplineSurface::from_nurb(net, false));
        let d0 = sheet.natural_uv_domain_with_nurb(&k).expect("d0");

        // 1. Starting within parameter zero of v = 1 must not report a crossing of v = 1.
        let kl = KnotLines::of_trace(&k, &sheet, &d0).expect("kl");
        assert!(
            kl.crossed_sorted(Point2::new(0.5, 1.0 + 1e-13), Point2::new(0.5, 0.2))
                .is_empty(),
            "departing from within zero of a knot line must not clip back onto it"
        );
        assert_eq!(
            kl.crossed_sorted(Point2::new(0.5, 0.2), Point2::new(0.5, 1.5))
                .len(),
            1
        );

        // 2. Parabolic cylinder y = 2 - 0.25 * (x - 2)^2 extruded in z in [-1, 1].
        // Exact quadratic Bezier for x in [0, 4]: (0, 1), (2, 3), (4, 1) -> midpoint (2, 2).
        let p_rows: Vec<Vec<CPoint>> = [(0.0, 1.0), (2.0, 3.0), (4.0, 1.0)]
            .iter()
            .map(|&(x, y)| {
                [-1.0, 1.0]
                    .iter()
                    .map(|&z| CPoint::new(x, y, z, 1.0))
                    .collect()
            })
            .collect();
        let p_net = NlSurface::new(
            p_rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("parabola net");
        let para = Surface::from(BSplineSurface::from_nurb(p_net, false));
        let d1 = para.natural_uv_domain_with_nurb(&k).expect("d1");

        let sols = sheet
            .global_surface_intersect(&k, &d0, &para, &d1, [true, true], Some(1e-5), None)
            .expect("intersect");
        assert_eq!(sols.curves_3d.len(), 1, "expected one intersection curve");
        let uv_curve = sols.surface1_uv_curves[0].as_ref().expect("uv1");
        let CurveKind::BSpline(uv_trim) = uv_curve.kind() else {
            panic!("expected B-spline UV trim");
        };
        let (knots, _) = uv_trim.knots(None).expect("knots");
        let mut found_speed_jump = false;
        for &knot in &knots {
            if knot > knots[0] && knot < *knots.last().expect("last") {
                let pt = uv_trim.evaluate_point(knot).expect("eval knot");
                if (pt.x - 1.0).abs() < 1e-8 && (pt.y - 1.0).abs() < 1e-6 {
                    let dl = uv_trim.evaluate(knot, 1, false, false).expect("left")[1].length();
                    let dr = uv_trim.evaluate(knot, 1, true, false).expect("right")[1].length();
                    let ratio = dl.max(dr) / dl.min(dr).max(1e-30);
                    if ratio > 1.8 && ratio < 2.2 {
                        found_speed_jump = true;
                    }
                }
            }
        }
        assert!(
            found_speed_jump,
            "crossing u = 1 while touching v = 1 must keep the 2x UV speed jump corner at (1, 1); knots={knots:?}"
        );
    }

    /// #38296: two lines nearer each other than the parameter zero (3.6e-8 here) are two lines.
    /// The trace stops on the second of a pair with that line's own two sides, and does not take
    /// the end of the long span between the pairs from beyond the first, where the sheet is three
    /// times slower: that trim was `4/27 (6/2 - 1) 6 = 1.8` off its curve.
    ///
    /// Flat sheet `x = u`, `y = y(v)`, with `C0` knot lines at `v = 1`, `1 + gap`, `2`, `2 + gap`.
    /// The plane meets it in a straight line from `(0, 2 - ds)` to `(10, 8 + rise + ds)`.
    #[test]
    fn trim_between_two_pairs_of_near_knot_lines_follows_its_curve() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let mut bad = Vec::new();
        for gap in [1e-8, 2e-8, 2.5e-8, 3e-8, 4e-8, 6e-8, 1e-7, 1e-6] {
            for speed in [1.0, 6.0, 10.0, 30.0] {
                for ds in [3e-8, 1e-7, 5e-7, 2e-6, 5e-6] {
                    let rise = gap * speed;
                    let (v2, y2, v4, y4) = (1.0 + gap, 2.0 + rise, 2.0 + gap, 8.0 + rise);
                    let ys = [
                        0.0,
                        1.0,
                        2.0,
                        2.0 + 0.5 * rise,
                        y2,
                        0.5 * (y2 + 8.0),
                        8.0,
                        8.0 + 0.5 * rise,
                        y4,
                        y4 + 1.0,
                        y4 + 2.0,
                    ];
                    let rows: Vec<Vec<CPoint>> = [0.0, 5.0, 10.0]
                        .iter()
                        .map(|&x| ys.iter().map(|&y| CPoint::new(x, y, 0.0, 1.0)).collect())
                        .collect();
                    let us = vec![0.0, 0.0, 0.0, 10.0, 10.0, 10.0];
                    let vs = vec![
                        0.0, 0.0, 0.0, 1.0, 1.0, v2, v2, 2.0, 2.0, v4, v4, 3.0, 3.0, 3.0,
                    ];
                    let net = NlSurface::new(rows, 2, 2, us, vs).expect("net");
                    let sheet = Surface::from(BSplineSurface::from_nurb(net, false));
                    let (y0, slope) = (2.0 - ds, (y4 + ds - (2.0 - ds)) / 10.0);
                    let plane = Surface::from(Plane::new(
                        Point3::new(0.0, y0, 0.0),
                        Vec3::new(1.0, slope, 0.0).unitize().expect("u"),
                        Vec3::new(0.0, 0.0, 1.0),
                        Vec2::new(1.0, 1.0),
                        &Extent2d::from_bounds(-2.0, -5.0, 20.0, 5.0),
                    ));
                    let d0 = sheet.natural_uv_domain_with_nurb(&k).expect("d0");
                    let d1 = plane.natural_uv_domain_with_nurb(&k).expect("d1");
                    let sols = sheet
                        .global_surface_intersect(
                            &k,
                            &d0,
                            &plane,
                            &d1,
                            [true, true],
                            Some(1e-5),
                            None,
                        )
                        .expect("intersect");
                    assert_eq!(sols.curves_3d.len(), 1);
                    let CurveKind::BSpline(curve) = sols.curves_3d[0].kind() else {
                        panic!("expected a B-spline curve");
                    };
                    let CurveKind::BSpline(trim) =
                        sols.surface1_uv_curves[0].as_ref().expect("trim").kind()
                    else {
                        panic!("expected a B-spline trim");
                    };
                    let ivl = trim.natural_interval();
                    // how far the trim's image is from the curve, and the curve from the plane
                    let (mut trim_off, mut worst_x, mut curve_off) = (0.0_f64, 0.0, 0.0_f64);
                    for i in 0..=4000 {
                        let t = ivl.min() + f64::from(i) / 4000.0 * ivl.length();
                        let uv = trim.evaluate_point(t).expect("uv");
                        let at = curve.evaluate_point(t).expect("at");
                        let on = sheet
                            .evaluate_point(&k, Point2::new(uv.x, uv.y))
                            .expect("on");
                        let (apart, residual) = (on.distance(at), at.y - (y0 + slope * at.x));
                        // `max` and `>` would pass over a NaN
                        assert!(
                            apart.is_finite() && residual.is_finite(),
                            "gap {gap:e} speed {speed} ds {ds:e}: not finite at {t}"
                        );
                        if apart > trim_off {
                            (trim_off, worst_x) = (apart, at.x);
                        }
                        curve_off = curve_off.max(residual.abs());
                    }
                    // the plane crosses the whole width, so the trace ends at x = 0 and x = 10
                    let [a, b] = [ivl.min(), ivl.max()].map(|t| {
                        let uv = trim.evaluate_point(t).expect("uv");
                        sheet
                            .evaluate_point(&k, Point2::new(uv.x, uv.y))
                            .expect("on")
                            .x
                    });
                    let at_ends = |a: f64, b: f64| a.abs() <= 1e-5 && (b - 10.0).abs() <= 1e-5;
                    let whole = at_ends(a, b) || at_ends(b, a);
                    if !whole || trim_off.max(curve_off) > 2e-5 {
                        bad.push(format!(
                            "gap {gap:e} speed {speed} ds {ds:e}: trim {trim_off:.1e} at x {worst_x:.2}, curve {curve_off:.1e}, ends at x {a} and {b}"
                        ));
                    }
                }
            }
        }
        assert!(
            bad.is_empty(),
            "{} of 160 wrong:\n{}",
            bad.len(),
            bad.join("\n")
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
