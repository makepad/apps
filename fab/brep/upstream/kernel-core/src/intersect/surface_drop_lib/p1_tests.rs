
    use super::*;
    use crate::surface::plane::Plane;

    fn plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    #[test]
    fn new_is_uninitialised() {
        let p = DropPt::new(0.5, Some(false));
        assert_eq!(p.t, 0.5);
        assert_eq!(p.degen_curve, Some(false));
        assert_eq!(p.good_drop, None);
        assert!(p.crv_pd[2].is_undef());
        assert_eq!(p.drop_deriv_rtn, BIG_ULONG);
        let mut q = DropPt::new(1.0, None);
        q.assign(&p);
        assert_eq!(q, p);
    }

    #[test]
    fn good_tangent_drop_limits() {
        let mut p = DropPt::new(0.0, None);
        p.srf_to_crv_ang_deg = 5.0;
        p.srf_to_crv_speed_ratio = 1.0;
        assert!(!p.is_good_tangent_drop(Some(false)));
        assert!(p.is_good_tangent_drop(Some(true)));
        assert!(p.is_good_tangent_drop(None));
    }

    #[test]
    fn stack_round_trip() {
        let mut s = Vec::new();
        assert!(pop_stack(&mut s).is_err());
        push_point(1.0, [Point2::new(2.0, 3.0), Vec2::new(4.0, 5.0)], &mut s);
        push_point(6.0, [Point2::new(7.0, 8.0), Vec2::new(9.0, 10.0)], &mut s);
        let (t, uv) = stack_look(&s).expect("look");
        assert_eq!((t, uv[0].x, uv[1].y), (6.0, 7.0, 10.0));
        assert_eq!(s.len(), 10);
        let (t, _) = pop_stack(&mut s).expect("pop");
        assert_eq!(t, 6.0);
        let (t, _) = pop_stack(&mut s).expect("pop");
        assert_eq!(t, 1.0);
        assert!(s.is_empty());
    }

    #[test]
    fn fix_boundary_curves_snaps() {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut poly = vec![
            Point3::new(-0.1, 0.5, 0.0),
            Point3::new(-0.2, 0.6, 0.0),
            Point3::new(0.3, 0.7, 0.0),
            Point3::new(0.5, 0.5, 0.0),
        ];
        assert!(fix_boundary_curves(&mut poly, &d, 1e-9, 1e-9).expect("fix"));
        assert_eq!(poly[0].x, 0.0);
        assert_eq!(poly[1].x, 0.0);
        let mut bad = vec![Point3::ZERO; 6];
        assert!(fix_boundary_curves(&mut bad, &d, 1e-9, 1e-9).is_err());
        let mut short = vec![Point3::ZERO; 3];
        assert!(!fix_boundary_curves(&mut short, &d, 1e-9, 1e-9).expect("short"));
    }

    #[test]
    fn near_a_boundary_only_a_curve_running_along_it_is_flattened() {
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);

        // Within tolerance of the V minimum, tangents running along it are flattened
        // as upstream does.
        let mut start = DropPt::new(0.0, None);
        let mut end = DropPt::new(1.0, None);
        start.uv_pd = [Point2::new(0.2, 0.004), Vec2::new(1.0, -0.002)];
        end.uv_pd = [Point2::new(0.8, 0.002), Vec2::new(1.0, -0.002)];
        assert!(start.fix_boundary_tangents(&domain, &mut end, 0.01, 0.01, 1e-3));
        assert_eq!(start.uv_pd[1].y, 0.0);
        assert_eq!(end.uv_pd[1].y, 0.0);

        // An oblique tangent (across less than along) still flattens, as upstream.
        start.uv_pd = [Point2::new(0.2, 0.004), Vec2::new(1.0, -0.5)];
        end.uv_pd = [Point2::new(0.8, 0.002), Vec2::new(1.0, -0.5)];
        assert!(start.fix_boundary_tangents(&domain, &mut end, 0.01, 0.01, 1e-3));
        assert_eq!(start.uv_pd[1].y, 0.0);
        assert_eq!(end.uv_pd[1].y, 0.0);

        // A tangent running mostly across the boundary is kept: zeroing it would
        // fold the span into a cusp where the curve only passes near the boundary.
        start.uv_pd = [Point2::new(0.2, 0.004), Vec2::new(0.5, -1.0)];
        end.uv_pd = [Point2::new(0.8, 0.002), Vec2::new(0.5, -1.0)];
        assert!(!start.fix_boundary_tangents(&domain, &mut end, 0.01, 0.01, 1e-3));
        assert_eq!(start.uv_pd[1].y, -1.0);
        assert_eq!(end.uv_pd[1].y, -1.0);

        // A short oblique monotone arrival onto a boundary (staying inside the domain) where
        // zeroing the cross-boundary tangents would induce a cusp-scale radius of curvature
        // (`along^2 / (6 * across) < 1e-4 * along_dom`) keeps its traced tangents.
        let mut s_oblique = DropPt::new(0.0, None);
        let mut e_oblique = DropPt::new(2e-5, None);
        s_oblique.uv_pd = [Point2::new(2e-7, 0.999_998_6), Vec2::new(-0.01, 0.07)];
        e_oblique.uv_pd = [Point2::new(0.0, 1.0), Vec2::new(-0.01, 0.07)];
        assert!(!s_oblique.fix_boundary_tangents(&domain, &mut e_oblique, 1e-6, 1e-6, 1e-5));
        assert_eq!(s_oblique.uv_pd[1].x, -0.01);
        assert_eq!(e_oblique.uv_pd[1].x, -0.01);

        // A span leaving a C0 knot line of a face whose surface is 24 times faster across its
        // u max than along v (T-5017's shell, the drop's UV tolerances 2.6e-7 in u and 6.4e-6
        // in v): it moves 8.5e-8 across over 1.15e-5 along, a radius of 2.6e-4 in (u, v)
        // against a cusp scale of 2.2e-4 there (v range 2.16), so the (u, v) estimate alone
        // flattens it. Measured on the surface the radius's ratio to the cusp scale is 24
        // times smaller (1.2 / 24 = 0.05): the traced tangents stay. With equal UV tolerances
        // (an isotropic surface) it is flattened as before, and so it is on a mildly uneven
        // surface (ratio 3.9, below `UNEVEN_SURFACE_RATIO`), where widening would have kept it.
        let leaving = || {
            let dom = Extent2d::from_bounds(
                1.903_438_645_633e-3,
                49.417_920_425_33,
                0.997_492_337_207_1,
                51.582_055_205_03,
            );
            let mut s = DropPt::new(0.0, None);
            let mut e = DropPt::new(1.404_719_4e-5, None);
            s.uv_pd = [
                Point2::new(0.997_492_285_485_9, 50.0),
                Vec2::new(-6.095_279_6e-3, 0.824_578_66),
            ];
            e.uv_pd = [
                Point2::new(0.997_492_200_156_2, 50.000_011_543_58),
                Vec2::new(-6.095_057_7e-3, 0.824_565_59),
            ];
            (dom, s, e)
        };
        let (dom, mut s_leave, mut e_leave) = leaving();
        assert!(!s_leave.fix_boundary_tangents(&dom, &mut e_leave, 2.611e-7, 6.353e-6, 1e-4));
        assert_eq!(s_leave.uv_pd[1].x, -6.095_279_6e-3);
        assert_eq!(e_leave.uv_pd[1].x, -6.095_057_7e-3);
        let (dom, mut s_iso, mut e_iso) = leaving();
        assert!(s_iso.fix_boundary_tangents(&dom, &mut e_iso, 2.611e-7, 2.611e-7, 1e-4));
        assert_eq!(s_iso.uv_pd[1].x, 0.0);
        assert_eq!(e_iso.uv_pd[1].x, 0.0);
        let (dom, mut s_mild, mut e_mild) = leaving();
        assert!(s_mild.fix_boundary_tangents(&dom, &mut e_mild, 2.611e-7, 3.9 * 2.611e-7, 1e-4));
        assert_eq!(s_mild.uv_pd[1].x, 0.0);
        assert_eq!(e_mild.uv_pd[1].x, 0.0);

        // Likewise a two-span polygon whose interior knot is within tolerance of
        // the boundary but whose neighbours lie mostly across it stays as it is.
        let mut polygon: Vec<_> = (0..=6)
            .map(|i| {
                let d = f64::from(i) - 3.0;
                Point3::new(0.5 + 0.0001 * d, 0.004 - 0.0005 * d, 0.0)
            })
            .collect();
        let before = polygon.clone();
        let _ = fix_boundary_curves(&mut polygon, &domain, 0.01, 0.01).unwrap();
        assert_eq!(polygon, before);

        // The same knot with neighbours running along the boundary is flattened.
        let mut along: Vec<_> = (0..=6)
            .map(|i| {
                let d = f64::from(i) - 3.0;
                Point3::new(0.5 + 0.1 * d, 0.004 - 0.0005 * d, 0.0)
            })
            .collect();
        assert!(fix_boundary_curves(&mut along, &domain, 0.01, 0.01).unwrap());
        assert_eq!(along[2].y, 0.004);
        assert_eq!(along[4].y, 0.004);
    }

    /// #22816: the spans of a variable round's drop, both ends clamped onto v = 0 (the
    /// round's tangent edge), whose kept tangents put an inner control point 7e-7 and 2e-16
    /// outside; zeroed across v = 0 they lie on it. The same holds for an end one ulp inside
    /// the bound (the seam span's, as Windows computes it) and for one outside it by
    /// rounding, which is put on it. An end within the UV tolerance above v = 0 whose control
    /// point is outside by less than it (GNU's trace) has its tangent shortened onto v = 0. A
    /// tangent whose control point stays inside, an oblique crossing, a control point farther
    /// outside than the tolerance, an end farther from the boundary than the tolerance and a
    /// span not in increasing parameter are left as traced.
    #[test]
    fn a_kept_tangent_that_takes_a_span_out_of_the_domain_at_a_boundary_end_is_zeroed() {
        let d = Extent2d::from_bounds(0.5, 0.0, 1.0, 1.0);
        let span = |s: [f64; 4], e: [f64; 4], t: [f64; 2]| {
            let mut a = DropPt::new(t[0], None);
            let mut b = DropPt::new(t[1], None);
            a.uv_pd = [Point2::new(s[0], s[1]), Vec2::new(s[2], s[3])];
            b.uv_pd = [Point2::new(e[0], e[1]), Vec2::new(e[2], e[3])];
            let changed = a.keep_boundary_tangents_inside(&d, &mut b, 1e-6, 1e-6);
            (changed, a.uv_pd[1], b.uv_pd[1])
        };
        let t = [0.518_016_868_798_480_3, 0.532_832_611_179_682_4];
        // the hole at (-0.8, 0.3): the start's tangent leaves across v = 0, the end's
        // (6e-15) arrives from outside it
        let (changed, a, b) = span(
            [
                0.518_016_878_431_237_4,
                0.0,
                1.000_013_664_067_842_5,
                -1.369_515_977_017_373_7e-4,
            ],
            [
                0.532_832_611_179_682_4,
                0.0,
                0.999_999_999_999_999_4,
                6.365_276_386_181_530_4e-15,
            ],
            t,
        );
        assert!(changed);
        assert_eq!((a.y, b.y), (0.0, 0.0));
        assert_eq!(
            (a.x, b.x),
            (1.000_013_664_067_842_5, 0.999_999_999_999_999_4)
        );
        // a start tangent into the domain and an end tangent arriving from inside are kept
        let (changed, a, b) = span([0.6, 0.0, 1.0, 1e-4], [0.7, 0.0, 1.0, -1e-4], [0.0, 0.1]);
        assert!(!changed);
        assert_eq!((a.y, b.y), (1e-4, -1e-4));
        // an oblique crossing (more across than along) keeps its tangent, though its
        // control point is outside: the end of a span arriving across v = 0, the start of
        // one leaving across it
        let (changed, _, b) = span([0.6, 0.2, 1.0, 0.0], [0.7, 0.0, 0.5, 1.0], [0.0, 0.1]);
        assert!(!changed);
        assert_eq!(b.y, 1.0);
        let (changed, a, _) = span([0.6, 0.0, 0.5, -1.0], [0.7, 0.2, 1.0, 0.0], [0.0, 0.1]);
        assert!(!changed);
        assert_eq!(a.y, -1.0);
        // an end near the boundary whose control point is farther outside than the tolerance
        // (3.3e-6) is not this fix-up's
        let (changed, ..) = span([0.6, 1e-12, 1.0, -1e-4], [0.7, 0.1, 1.0, 0.0], [0.0, 0.1]);
        assert!(!changed);
        // the drop's span along v = 0 as GNU's arithmetic traces it: the start 1.7e-15 above
        // v = 0 (eight ulps of 1), its inner control point 1.9e-16 below; the tangent is
        // shortened until the point is on v = 0, the end's (on v = 0) zeroed
        let t = [0.253_214_321_856_804_15, 0.268_922_181_002_524];
        let (v0, dv0) = (1.735_596_012_556_707_6e-15, -3.670_976_706_021_079_7e-13);
        let (changed, a, b) = span(
            [0.253_214_321_856_804_04, v0, 1.000_000_000_000_000_9, dv0],
            [
                0.268_922_181_002_524_1,
                0.0,
                0.999_999_999_999_998_4,
                6.348_862_810_947_376e-14,
            ],
            t,
        );
        assert!(changed);
        let inner = v0 + a.y * (t[1] - t[0]) / 3.0;
        assert!((0.0..=1e-30).contains(&inner), "{inner}");
        assert!(dv0 < a.y && a.y < 0.0, "{}", a.y);
        assert_eq!((a.x, b.y), (1.000_000_000_000_000_9, 0.0));
        // with a tolerance below the end's offset the span is left as traced
        let mut a = DropPt::new(t[0], None);
        let mut b = DropPt::new(t[1], None);
        a.uv_pd = [Point2::new(0.6, v0), Vec2::new(1.0, dv0)];
        b.uv_pd = [Point2::new(0.7, 0.5), Vec2::new(1.0, 0.0)];
        assert!(!a.keep_boundary_tangents_inside(&d, &mut b, 1e-6, 1e-15));
        // the drop's span along the round's seam: its end, the corner (1, 0), came out one
        // ulp inside u = 1 and its tangent took the inner control point to u = 1.0001
        let one_ulp_in = 1.0 - f64::EPSILON / 2.0;
        let (changed, a, b) = span(
            [1.0, 0.124_730_763_878_196_57, 0.0, -0.998_203_770_030_139_6],
            [
                one_ulp_in,
                0.0,
                -0.002_548_544_537_326_095_8,
                -0.996_855_994_290_722_5,
            ],
            [0.875, 1.0],
        );
        assert!(changed);
        assert_eq!((a.x, b.x), (0.0, 0.0));
        assert_eq!(b.y, -0.996_855_994_290_722_5);
        // an end outside v = 0 by rounding is put on it, and its tangent kept inside
        let mut a = DropPt::new(0.0, None);
        let mut b = DropPt::new(0.1, None);
        a.uv_pd = [Point2::new(0.6, -1e-17), Vec2::new(1.0, -1e-4)];
        b.uv_pd = [Point2::new(0.7, 0.0), Vec2::new(1.0, 0.0)];
        assert!(a.keep_boundary_tangents_inside(&d, &mut b, 1e-6, 1e-6));
        assert_eq!(a.uv_pd, [Point2::new(0.6, 0.0), Vec2::new(1.0, 0.0)]);
        // an end farther outside than rounding is not this fix-up's (the proof refuses it)
        a.uv_pd = [Point2::new(0.6, -1e-12), Vec2::new(1.0, -1e-4)];
        assert!(!a.keep_boundary_tangents_inside(&d, &mut b, 1e-6, 1e-6));
        assert_eq!(a.uv_pd[0].y, -1e-12);
        // the u maximum: the start's tangent leaves across u = 1, the end's stays inside
        let (changed, a, b) = span([1.0, 1.0, 2e-3, -1.0], [1.0, 0.9, 2e-3, -1.0], [0.0, 0.1]);
        assert!(changed);
        assert_eq!((a.x, b.x), (0.0, 2e-3));
        // no span to keep inside
        let (changed, ..) = span([0.6, 0.0, 1.0, -1e-4], [0.7, 0.0, 1.0, 0.0], [0.1, 0.1]);
        assert!(!changed);
    }

    #[test]
    fn fix_boundary_tangents_on_umin() {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut a = DropPt::new(0.0, None);
        let mut b = DropPt::new(1.0, None);
        a.uv_pd = [Point2::new(0.0, 0.1), Vec2::new(0.2, 1.0)];
        b.uv_pd = [Point2::new(0.0, 0.9), Vec2::new(0.3, 1.0)];
        assert!(a.fix_boundary_tangents(&d, &mut b, 1e-9, 1e-9, 1e-6));
        assert_eq!(a.uv_pd[1].x, 0.0);
        assert_eq!(b.uv_pd[1].x, 0.0);
    }

    #[test]
    fn moving_along_plane_boundary() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut p = DropPt::new(0.0, None);
        p.uv_pd[0] = Point2::new(0.0, 0.5);
        p.crv_pd[1] = Vec3::new(0.0, 1.0, 0.0);
        p.normal_to_crv_ang_deg = 90.0;
        let r = p
            .is_moving_along_boundary(k, &s, &d, 1e-9, 1e-9, 5.0, SurfParamType::Both)
            .expect("along");
        assert_eq!(r, PointContainment::OnBoundary);
        p.uv_pd[0] = Point2::new(0.5, 0.5);
        let r = p
            .is_moving_along_boundary(k, &s, &d, 1e-9, 1e-9, 5.0, SurfParamType::Both)
            .expect("interior");
        assert_eq!(r, PointContainment::Unknown);
    }

    #[test]
    fn iso_drop_on_plane() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let c = Curve::from(crate::curve::line::Line::from_points(
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::new(1.0, 0.5, 0.0),
            3,
        ));
        let r = s
            .drop_iso_curve(
                k,
                &d,
                &c,
                &Extent1d::from_min_max(0.0, 1.0),
                Point2::new(0.0, 0.5),
                1e-6,
            )
            .expect("iso");
        assert!(r.successful);
        assert!(r.iso_uv_curve.is_some());
    }

    #[test]
    fn drop_and_trim_iso_line() {
        // the flat bilinear patch P(u, v) = (u, v, 0) and the u-iso line v = 0.3
        let w =
            |x: f64, y: f64| crate::nurbs::math::CPoint::new(x, y, 0.0, crate::nurbs::math::NOW);
        let net = vec![
            vec![w(0.0, 0.0), w(0.0, 1.0)],
            vec![w(1.0, 0.0), w(1.0, 1.0)],
        ];
        let kn = vec![0.0, 0.0, 1.0, 1.0];
        let n = crate::nurbs::srf_basic::Surface::new(net, 1, 1, kn.clone(), kn).unwrap();
        let s = Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(
            n, false,
        ));
        let c = Curve::from(crate::curve::line::Line::from_points(
            Vec3::new(0.0, 0.3, 0.0),
            Vec3::new(1.0, 0.3, 0.0),
            3,
        ));
        let r = s.drop_and_trim_curve::<crate::topology::ObjectHandle>(
            &Kernel::default(),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            &c,
            &Extent1d::from_min_max(0.0, 1.0),
            1e-6,
            true,
            true,
            None,
        );
        let r = r.expect("drop and trim");
        assert_eq!(r.uv_curves.len(), 1);
        assert!(r.max_drop_to_surf < 1e-9);
        assert!(r.max_approx_dev < 1e-9);
        let uv = &r.uv_curves[0];
        let ivl = uv.natural_interval();
        let a = uv
            .evaluate_point(&Kernel::default(), ivl.min())
            .expect("start");
        let b = uv
            .evaluate_point(&Kernel::default(), ivl.max())
            .expect("end");
        assert!(
            (a.x - 0.0).abs() < 1e-9 && (a.y - 0.3).abs() < 1e-9,
            "{a:?}"
        );
        assert!(
            (b.x - 1.0).abs() < 1e-9 && (b.y - 0.3).abs() < 1e-9,
            "{b:?}"
        );
    }

    #[test]
    fn motion_along_a_seam_keeps_one_parameter_side_in_both_directions() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        // A triangular tube: S(u, 0) == S(u, 3) == (1, 0, u).
        // Its seam is straight, so motion along it has zero perpendicular step.
        let ring = [(1.0, 0.0), (-0.5, 1.0), (-0.5, -1.0), (1.0, 0.0)];
        let net: Vec<Vec<_>> = [0.0, 1.0]
            .into_iter()
            .map(|z| {
                ring.iter()
                    .map(|&(x, y)| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let open = vec![0.0, 0.0, 1.0, 1.0];
        let closed = vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0];
        for transpose in [false, true] {
            let (points, u_knots, v_knots) = if transpose {
                let transposed = (0..4)
                    .map(|v| (0..2).map(|u| net[u][v]).collect())
                    .collect();
                (transposed, closed.clone(), open.clone())
            } else {
                (net.clone(), open.clone(), closed.clone())
            };
            let nurb =
                crate::nurbs::srf_basic::Surface::new(points, 1, 1, u_knots, v_knots).unwrap();
            let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
            for (low, high) in [(0.0, 3.0), (3.0, 0.0)] {
                let uv = |along, side| {
                    if transpose {
                        Point2::new(side, along)
                    } else {
                        Point2::new(along, side)
                    }
                };
                let mut start = DropPt::new(0.0, None);
                let mut end = DropPt::new(1.0, None);
                start.uv_pd[0] = uv(0.2, low);
                start.on_seam = Some(true);
                start.entering_domain = Some(false);
                start.leaving_domain = Some(false);
                end.uv_pd[0] = uv(0.8, high);
                let before = surface.evaluate_point(&k, end.uv_pd[0]).unwrap();
                let direction = if transpose {
                    SurfParamType::U
                } else {
                    SurfParamType::V
                };
                start
                    .check_seam_jump(&k, &surface, direction, 1e-9, &mut end)
                    .unwrap();
                assert_eq!(end.uv_pd[0], uv(0.8, low));
                let after = surface.evaluate_point(&k, end.uv_pd[0]).unwrap();
                assert!(before.distance(after) < 1e-12);

                // An approximated seam can project slightly inside the opposite
                // boundary. The same 3D correction bound still governs its side.
                let near_high = if high == 3.0 {
                    high - 1e-8
                } else {
                    high + 1e-8
                };
                end.uv_pd[0] = uv(0.8, near_high);
                start
                    .check_seam_jump(&k, &surface, direction, 1e-6, &mut end)
                    .unwrap();
                assert_eq!(end.uv_pd[0], uv(0.8, low));

                // A curve can leave tangentially and then enter the interior.
                // An unbounded along-seam correction must leave this candidate
                // available for the existing span-accuracy refinement.
                let interior = if low == 0.0 { 2.0 } else { 1.0 };
                end.uv_pd[0] = uv(0.8, interior);
                start
                    .check_seam_jump(&k, &surface, direction, 1e-9, &mut end)
                    .unwrap();
                assert_eq!(end.uv_pd[0], uv(0.8, interior));

                // A full winding may have tangential ends on the seam. Snapping
                // its ambiguous endpoint cannot make the flattened span pass:
                // the source curve's interior still forces subdivision.
                let tangent = if transpose {
                    Vec2::new(0.0, 0.6)
                } else {
                    Vec2::new(0.6, 0.0)
                };
                let winding_uv = Curve::from(HermiteCurve::from_2d(
                    uv(0.2, low),
                    tangent,
                    uv(0.8, high),
                    tangent,
                    2,
                ));
                let winding = Curve::from(
                    crate::curve::crv_on_surf::CrvOnSurf::new(
                        &k,
                        winding_uv,
                        surface.clone(),
                        None,
                        0,
                    )
                    .unwrap(),
                );
                start.uv_pd[1] = tangent;
                end.uv_pd[0] = uv(0.8, high);
                end.uv_pd[1] = tangent;
                start
                    .check_seam_jump(&k, &surface, direction, 1e-9, &mut end)
                    .unwrap();
                let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
                assert!(
                    !start
                        .test_span_accuracy(
                            &k, &surface, &domain, &winding, &end, 1e-6, 1e-6, 1e-6, true,
                        )
                        .unwrap()
                        .passes
                );

                // A transverse crossing can make a full turn between equal 3D
                // endpoints. Retain its parameter winding.
                start.entering_domain = Some(true);
                end.uv_pd[0] = uv(0.2, high);
                start
                    .check_seam_jump(&k, &surface, direction, 1e-9, &mut end)
                    .unwrap();
                assert_eq!(end.uv_pd[0], uv(0.2, high));
            }
        }
    }

    #[test]
    fn an_along_seam_hint_cannot_move_a_point_beyond_the_3d_bound() {
        let k = Kernel::default();
        let surface = plane();
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let mut start = DropPt::new(0.0, None);
        let mut end = DropPt::new(1.0, None);
        start.uv_pd[0] = Point2::new(domain.mid().x, domain.min().y);
        start.on_seam = Some(true);
        start.entering_domain = Some(false);
        start.leaving_domain = Some(false);
        end.uv_pd[0] = Point2::new(domain.mid().x, domain.max().y);
        let before = end.uv_pd[0];
        // Even an incorrect closure hint cannot snap distinct 3D boundaries.
        start
            .check_seam_jump(&k, &surface, SurfParamType::V, 1e-9, &mut end)
            .unwrap();
        assert_eq!(end.uv_pd[0], before);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
