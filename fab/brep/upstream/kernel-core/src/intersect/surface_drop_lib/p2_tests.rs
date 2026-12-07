
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::math::det;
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

    fn pt(t: f64, uv: Point2, duv: Vec2) -> DropPt {
        let mut p = DropPt::new(t, Some(false));
        p.uv_pd = [uv, duv];
        p.on_pole = Some(false);
        p
    }

    #[test]
    fn add_to_curve_builds_and_flushes() {
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut poly = Vec::new();
        let mut knots = Vec::new();
        let mut curves = Vec::new();
        let mut ch = false;
        let a = pt(0.0, Point2::new(0.1, 0.1), Vec2::new(0.5, 0.0));
        let b = pt(1.0, Point2::new(0.6, 0.1), Vec2::new(0.5, 0.0));
        let c = pt(2.0, Point2::new(0.6, 0.6), Vec2::new(0.0, 0.5));
        let mut add = |p: &DropPt, q: &DropPt, poly: &mut Vec<Point3>, knots: &mut Vec<f64>| {
            add_to_curve(
                &Kernel::default(),
                &s,
                &d,
                p,
                q,
                poly,
                knots,
                1e-6,
                1e-9,
                1e-9,
                &mut curves,
                &mut ch,
            )
        };
        add(&a, &b, &mut poly, &mut knots).unwrap();
        assert_eq!(poly.len(), 4);
        assert_eq!(knots, vec![0.0, 1.0]);
        add(&b, &c, &mut poly, &mut knots).unwrap();
        assert_eq!(poly.len(), 7);
        // a discontinuous span flushes the curve
        add(&a, &b, &mut poly, &mut knots).unwrap();
        assert_eq!(poly.len(), 4);
        // a zero length span flushes and is skipped
        add(&b, &b, &mut poly, &mut knots).unwrap();
        assert!(poly.is_empty() && knots.is_empty());
        assert_eq!(curves.len(), 2);
        assert!(!ch);
    }

    #[test]
    fn preserving_a_near_boundary_uv_drop_keeps_the_transverse_tangent() {
        let k = Kernel::default();
        let surface = plane();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // The exact line v = 1 - 2^-20 u approaches the boundary obliquely.
        // Its whole polygon is inside, including the endpoint on v = 1.
        let slope = det::powi(2.0_f64, -20);
        let tangent = Vec2::new(1.0, -slope);
        let a = pt(0.0, Point2::new(0.0, 1.0), tangent);
        let b = pt(0.5, Point2::new(0.5, 1.0 - slope / 2.0), tangent);
        let c = pt(1.0, Point2::new(1.0, 1.0 - slope), tangent);
        let mut polygon = Vec::new();
        let mut knots = Vec::new();
        let mut curves = Vec::new();
        let mut changed = false;
        // The last span starts a second curve, exercising the intermediate flush.
        for (start, end) in [(&a, &b), (&b, &c), (&a, &b)] {
            add_to_curve_with_policy(
                &k,
                &surface,
                &domain,
                start,
                end,
                &mut polygon,
                &mut knots,
                slope,
                slope,
                slope,
                &mut curves,
                &mut changed,
                BoundaryPolicy::Preserve,
            )
            .unwrap();
        }
        assert_eq!(curves.len(), 1);
        flush_curve_with_policy(
            &domain,
            &mut polygon,
            &mut knots,
            slope,
            slope,
            &mut curves,
            &mut changed,
            BoundaryPolicy::Preserve,
        )
        .unwrap();
        assert_eq!(curves.len(), 2);
        assert!(!changed);
        for curve in curves {
            for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let t = curve.natural_interval().evaluate(fraction);
                let jet = curve.evaluate(t, 1, false, false).unwrap();
                // Cubic evaluation has rounding; it must retain the line and its
                // nonzero cross-boundary derivative, including at the shared knot.
                assert!((jet[0].y - (1.0 - slope * t)).abs() <= 32.0 * f64::EPSILON);
                assert!((jet[1].y + slope).abs() <= 32.0 * f64::EPSILON);
            }
        }
    }

    #[test]
    fn preserving_a_uv_drop_refuses_an_unproved_span_instead_of_snapping_it() {
        let k = Kernel::default();
        let surface = plane();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        for derivative in [1.0, f64::NAN] {
            let a = pt(0.0, Point2::new(0.0, 1.0), Vec2::new(1.0, derivative));
            let b = pt(1.0, Point2::new(1.0, 0.5), Vec2::new(1.0, 0.0));
            let mut polygon = Vec::new();
            let mut knots = Vec::new();
            let mut curves = Vec::new();
            let mut changed = false;
            assert!(add_to_curve_with_policy(
                &k,
                &surface,
                &domain,
                &a,
                &b,
                &mut polygon,
                &mut knots,
                1.0,
                1.0,
                1.0,
                &mut curves,
                &mut changed,
                BoundaryPolicy::Preserve,
            )
            .is_err());
            assert!(polygon.is_empty() && knots.is_empty() && curves.is_empty());
            assert!(!changed);
        }
    }

    #[test]
    fn flush_without_knots_is_a_no_op() {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut curves = Vec::new();
        let mut ch = false;
        flush_curve(
            &d,
            &mut Vec::new(),
            &mut Vec::new(),
            0.0,
            0.0,
            &mut curves,
            &mut ch,
        )
        .unwrap();
        assert!(curves.is_empty() && !ch);
    }

    #[test]
    fn next_point_early_returns() {
        let k = Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let c = Curve::from(crate::curve::line::Line::from_points(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        let mut off = DropOffset::new(1.0, SS_NONE);
        let mut end = DropPt::new(0.0, None);
        let outside = pt(0.0, Point2::new(2.0, 0.5), Vec2::new(1.0, 0.0));
        let r = outside
            .get_next_point(
                &k,
                &s,
                &mut off,
                SS_NONE,
                None,
                &d,
                SurfParamType::Neither,
                &c,
                1e-6,
                0.5,
                &mut end,
            )
            .unwrap();
        assert_eq!(r, PointOutcome::BadSurfacePoint);
        assert_eq!(end.t, 0.5);
        assert_eq!(end.degen_curve, Some(false));
        let mut leaving = pt(0.0, Point2::new(0.0, 0.5), Vec2::new(1.0, 0.0));
        leaving.on_boundary = Some(true);
        leaving.leaving_domain = Some(true);
        let r = leaving
            .get_next_point(
                &k,
                &s,
                &mut off,
                SS_NONE,
                None,
                &d,
                SurfParamType::Neither,
                &c,
                1e-6,
                0.5,
                &mut end,
            )
            .unwrap();
        assert_eq!(r, PointOutcome::OutsideOfDomain);
    }

    #[test]
    fn set_properties_degenerate_curve() {
        let k = Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut p = DropPt::new(0.0, Some(true));
        p.uv_pd = [Point2::new(0.5, 0.5), Vec2::new(0.0, 0.0)];
        p.crv_pd = [
            Vec3::new(0.5, 0.5, 2.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
        ];
        let mut off = DropOffset::new(1.0, SS_NONE);
        let r = p
            .set_properties(&k, &s, &mut off, SS_NONE, 1e-6, &d, true)
            .unwrap();
        assert_eq!(r, PointOutcome::from_status(p.drop_deriv_rtn));
        assert_eq!(off.offset_distance, 2.0);
        assert_eq!(p.good_drop, Some(true));
        assert_eq!(p.on_boundary, Some(false));
        assert_eq!(p.drop_to_surf, 2.0);
    }

    #[test]
    fn set_properties_tangent_along_normal_is_sm_err() {
        let k = Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut p = DropPt::new(0.0, Some(false));
        p.uv_pd = [Point2::new(0.5, 0.5), Vec2::new(0.0, 0.0)];
        p.crv_pd = [
            Vec3::new(0.5, 0.5, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 0.0),
        ];
        let mut off = DropOffset::new(1.0, SS_NONE);
        assert!(p
            .set_properties(&k, &s, &mut off, SS_NONE, 1e-6, &d, true)
            .is_err());
        assert_eq!(p.good_drop, Some(false));
    }

    /// A zero tangent with the curve's degeneracy unknown has no angle to the normal: the
    /// stop is a degenerate tangent (`SM_ERR`) that keeps the angle's error as its cause.
    #[test]
    fn set_properties_zero_tangent_keeps_the_angle_error() {
        let k = Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut p = DropPt::new(0.0, None);
        p.uv_pd = [Point2::new(0.5, 0.5), Vec2::new(0.0, 0.0)];
        p.crv_pd = [
            Vec3::new(0.5, 0.5, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
        ];
        let mut off = DropOffset::new(1.0, SS_NONE);
        let e = p
            .set_properties(&k, &s, &mut off, SS_NONE, 1e-6, &d, true)
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::DegenerateTangent)
        );
        assert_eq!(crate::error::upstream_status(&e), Some(SM_ERR));
        assert!(
            matches!(
                e.cause(),
                Some(SolidError::InvalidInput {
                    operation: "geom::vector3d::Vec3::angle_between",
                    ..
                })
            ),
            "{:?}",
            e.cause()
        );
        assert_eq!(p.good_drop, Some(false));
    }

    /// A sphere of radius 10 about the origin, `degrees` of longitude round its axis
    /// (u), pole to pole (v); with `swap` its parameters swapped (the poles on u ends).
    fn sphere(k: &Kernel, degrees: f64, swap: bool) -> Surface {
        use crate::surface::sphere::{Sphere, SphereOptions};
        let mut sp = Sphere::new(
            k,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -90.0, degrees, 90.0),
            10.0,
            SphereOptions::default(),
        )
        .unwrap();
        sp.make_nurb(k).unwrap();
        let mut s = Surface::from(sp);
        if swap {
            s.swap_uv(k).unwrap();
        }
        s
    }

    /// WR-647: at a pole on the seam, the tangent match `found` on a seam end outside
    /// the drop domain takes the other end when that one is inside; in a domain with
    /// both ends, it takes the end the point it continues is on. The same at either end
    /// and with the poles on u ends (free parameter v).
    #[test]
    fn a_pole_point_on_the_seam_keeps_its_side() {
        let k = Kernel::default();
        let tol = 1e-6;
        let eps = 1e-9;
        for swap in [false, true] {
            let s = sphere(&k, 360.0, swap);
            let d = s.natural_uv_domain_with_nurb(&k).unwrap();
            let dir = if swap {
                SurfParamType::V
            } else {
                SurfParamType::U
            };
            let (lo, hi, other) = if swap {
                (d.v_min(), d.v_max(), d.u_max())
            } else {
                (d.u_min(), d.u_max(), d.v_max())
            };
            let mid = 0.5 * (lo + hi);
            // (the free parameter `f` and the other one `o` as a UV point; a drop domain
            // `a..b` in the free parameter)
            let at = |f: f64, o: f64| {
                if swap {
                    Point2::new(o, f)
                } else {
                    Point2::new(f, o)
                }
            };
            let dom = |a: f64, b: f64| {
                let (p, q) = (
                    at(a, if swap { d.u_min() } else { d.v_min() }),
                    at(b, other),
                );
                Extent2d::from_bounds(p.x, p.y, q.x, q.y)
            };
            for (domain, from, to, want) in [
                // only one end in the drop domain, whatever the reference
                (dom(mid, hi), hi, lo + eps, hi),
                (dom(mid, hi), mid, lo + eps, hi),
                (dom(lo, mid), lo, hi - eps, lo),
                (dom(lo, mid), mid, hi - eps, lo),
                // both ends: the reference's end
                (dom(lo, hi), hi, lo + eps, hi),
                (dom(lo, hi), lo, hi - eps, lo),
            ] {
                let got = keep_seam_side(&k, &s, &domain, at(from, other), at(to, other), dir, tol)
                    .unwrap();
                assert_eq!(got, at(want, other), "swap {swap}: from {from}, found {to}");
            }
        }
    }

    /// WR-647: `found` stays as `FindDegenParamForDirection` gave it unless it is on the
    /// seam of a closed free parameter and the other end is the drop domain's side:
    /// in a domain with both ends, a reference off the seam (a span start far from it)
    /// or on its own end; an answer off the seam; an answer whose end is the only one in
    /// the domain; and a sphere open round its axis.
    #[test]
    fn a_pole_point_off_the_seam_or_on_an_open_surface_is_unchanged() {
        let k = Kernel::default();
        let tol = 1e-6;
        let eps = 1e-9;
        let s = sphere(&k, 360.0, false);
        let d = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi, v) = (d.u_min(), d.u_max(), d.v_max());
        let mid = 0.5 * (lo + hi);
        let q = 0.25 * (hi - lo);
        let dom = |a: f64, b: f64| Extent2d::from_bounds(a, d.v_min(), b, v);
        for (domain, from, to) in [
            (dom(lo, hi), hi - q, lo + eps),
            (dom(lo, hi), lo + q, hi - eps),
            (dom(lo, hi), lo, lo + eps),
            (dom(lo, hi), hi, hi - eps),
            (dom(lo, hi), hi, lo + 10.0 * tol),
            (dom(mid, hi), hi, hi - q),
            (dom(mid, hi), hi, hi - eps),
            (dom(lo, mid), hi, lo + eps),
        ] {
            let found = Point2::new(to, v);
            let got = keep_seam_side(
                &k,
                &s,
                &domain,
                Point2::new(from, v),
                found,
                SurfParamType::U,
                tol,
            )
            .unwrap();
            assert_eq!(got, found, "from {from}, found {to}");
        }
        let open = sphere(&k, 180.0, false);
        let d = open.natural_uv_domain_with_nurb(&k).unwrap();
        let found = Point2::new(d.u_min() + eps, d.v_max());
        let got = keep_seam_side(
            &k,
            &open,
            &d,
            Point2::new(d.u_max(), d.v_max()),
            found,
            SurfParamType::U,
            tol,
        )
        .unwrap();
        assert_eq!(got, found, "open sphere");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
