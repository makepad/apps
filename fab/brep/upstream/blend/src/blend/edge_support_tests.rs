
    use super::*;
    use crate::curve::ellipse::Ellipse;
    use crate::curve::line::Line;
    use crate::math::det;

    fn k() -> Kernel {
        Kernel::default()
    }

    /// The support's point at each of 9 parameter pairs and its offset pipe's point, with the
    /// pipe's distance from the edge (`radius` for the pipe).
    fn check_support(
        k: &Kernel,
        e: &EdgeSupport,
        radius: f64,
        dist: impl Fn(Point3) -> f64,
        in_fan: impl Fn(Point3) -> bool,
    ) {
        let surf = &e.surface;
        let d = surf.natural_uv_domain_with_nurb(k).unwrap();
        let pipe = OffsetSurface::new(
            k,
            e.offset,
            surf.clone_for_evaluation().unwrap(),
            false,
            SS_UNKNOWN,
        )
        .unwrap();
        for i in 0..3 {
            for j in 0..3 {
                let f = |lo: f64, hi: f64, s: usize| lo + (hi - lo) * (s as f64) / 2.0;
                let uv = Point2::new(f(d.min().x, d.max().x, i), f(d.min().y, d.max().y, j));
                let on_edge = surf.evaluate_point(k, uv).unwrap();
                assert!(dist(on_edge) < 1e-12);
                let p = pipe.evaluate_point(k, uv).unwrap();
                assert!((dist(p) - radius).abs() < 1e-12);
                assert!(in_fan(p));
            }
        }
    }

    #[test]
    fn circle_support_is_the_pipe_over_the_fan() {
        let k = k();
        let frame = Axis2Placement::new(Point3::new(0.0, 0.0, 10.0), Vec3::X, Vec3::Y);
        let curve: Curve = Ellipse::create_canonical_circle(&k, &frame, 7.0, None, None)
            .unwrap()
            .into();
        let ivl = Extent1d::from_min_max(0.0, 360.0);
        let normals = [Vec3::Z, Vec3::X];
        let e = edge_support(&k, &curve, ivl, normals, 0.0, 10.0)
            .unwrap()
            .unwrap();
        let dist = |q: Point3| {
            let rho = (q.x * q.x + q.y * q.y).sqrt();
            (det::powi(rho - 7.0, 2) + det::powi(q.z - 10.0, 2)).sqrt()
        };
        let in_fan = |q: Point3| {
            let rho = (q.x * q.x + q.y * q.y).sqrt();
            q.z >= 10.0 - 1e-12 && rho >= 7.0 - 1e-12
        };
        check_support(&k, &e, 10.0, dist, in_fan);
    }

    #[test]
    fn line_support_is_the_pipe_over_the_fan() {
        let k = k();
        let curve: Curve = Line::create_canonical(Point3::new(1.5, 0.0, 0.0), Vec3::Z).into();
        let ivl = Extent1d::from_min_max(0.0, 20.0);
        let normals = [Vec3::Y, Vec3::X];
        let e = edge_support(&k, &curve, ivl, normals, 5.0, 3.0)
            .unwrap()
            .unwrap();
        let dist = |q: Point3| (det::powi(q.x - 1.5, 2) + q.y * q.y).sqrt();
        let in_fan = |q: Point3| q.x >= 1.5 - 1e-12 && q.y >= -1e-12;
        check_support(&k, &e, 3.0, dist, in_fan);
    }

    /// A line support's domain corners lie along the edge, over its whole length.
    #[test]
    fn line_support_runs_along_the_edge() {
        let k = k();
        let curve: Curve = Line::create_canonical(Point3::new(1.5, 0.0, 0.0), Vec3::Z).into();
        let ivl = Extent1d::from_min_max(0.0, 20.0);
        let normals = [Vec3::Y, Vec3::X];
        let e = edge_support(&k, &curve, ivl, normals, 5.0, 3.0)
            .unwrap()
            .unwrap();
        let domain = e.surface.natural_uv_domain_with_nurb(&k).unwrap();
        for u in [domain.min().x, domain.max().x] {
            for v in [domain.min().y, domain.max().y] {
                let q = e.surface.evaluate_point(&k, Point2::new(u, v)).unwrap();
                assert!(
                    q.z >= -1e-9 && q.z <= 20.0 + 1e-9,
                    "corner ({u}, {v}) at z {}",
                    q.z
                );
            }
        }
    }

    #[test]
    fn ellipse_arc_has_no_support() {
        let k = k();
        let frame = Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Y);
        let curve: Curve = Ellipse::create_canonical(
            &k,
            &frame,
            3.0,
            2.0,
            Some(&Extent1d::from_min_max(0.0, 90.0)),
            None,
        )
        .unwrap()
        .into();
        let r = edge_support(
            &k,
            &curve,
            Extent1d::from_min_max(0.0, 90.0),
            [Vec3::Z, Vec3::X],
            45.0,
            1.0,
        )
        .unwrap();
        assert!(r.is_none());
    }

    /// A fan past the pipe's fold is clipped at the fold: its support stays on the edge and its pipe does not pass the axis.
    #[test]
    fn a_fan_past_the_pipe_s_fold_is_clipped_there() {
        let k = k();
        let frame = Axis2Placement::new(Point3::new(0.0, 0.0, 10.0), Vec3::X, Vec3::Y);
        let curve: Curve = Ellipse::create_canonical_circle(&k, &frame, 7.0, None, None)
            .unwrap()
            .into();
        let normals = [Vec3::Z, Vec3::new(-1.0, 0.0, 0.0)];
        let e = edge_support(
            &k,
            &curve,
            Extent1d::from_min_max(0.0, 360.0),
            normals,
            0.0,
            10.0,
        )
        .unwrap()
        .unwrap();
        let dist = |q: Point3| {
            let rho = (q.x * q.x + q.y * q.y).sqrt();
            (det::powi(rho - 7.0, 2) + det::powi(q.z - 10.0, 2)).sqrt()
        };
        check_support(&k, &e, 10.0, dist, |q: Point3| q.z >= 10.0 - 1e-12);
        let d = e.surface.natural_uv_domain_with_nurb(&k).unwrap();
        for v in [d.min().y, d.max().y] {
            assert!(7.0 + 10.0 * det::cos(v.to_radians()) >= -1e-9);
        }
    }

    /// A fan wholly past the pipe's fold has no support.
    #[test]
    fn a_fan_wholly_past_the_fold_has_no_support() {
        let k = k();
        let frame = Axis2Placement::new(Point3::new(0.0, 0.0, 10.0), Vec3::X, Vec3::Y);
        let curve: Curve = Ellipse::create_canonical_circle(&k, &frame, 7.0, None, None)
            .unwrap()
            .into();
        let normals = [Vec3::new(-0.8, 0.0, 0.6), Vec3::new(-1.0, 0.0, 0.0)];
        let r = edge_support(
            &k,
            &curve,
            Extent1d::from_min_max(0.0, 360.0),
            normals,
            0.0,
            10.0,
        )
        .unwrap();
        assert!(r.is_none());
    }

    /// A fan straddling 180 degrees keeps its short arc (the ends' angles 170 and -170 span 20).
    #[test]
    fn a_fan_across_180_degrees_is_the_short_arc() {
        let k = k();
        let frame = Axis2Placement::new(Point3::new(0.0, 0.0, 10.0), Vec3::X, Vec3::Y);
        let curve: Curve = Ellipse::create_canonical_circle(&k, &frame, 7.0, None, None)
            .unwrap()
            .into();
        let (c, s) = (
            det::cos(10.0_f64.to_radians()),
            det::sin(10.0_f64.to_radians()),
        );
        let normals = [Vec3::new(-c, 0.0, s), Vec3::new(-c, 0.0, -s)];
        let e = edge_support(
            &k,
            &curve,
            Extent1d::from_min_max(0.0, 360.0),
            normals,
            0.0,
            3.0,
        )
        .unwrap()
        .unwrap();
        let dist = |q: Point3| {
            let rho = (q.x * q.x + q.y * q.y).sqrt();
            (det::powi(rho - 7.0, 2) + det::powi(q.z - 10.0, 2)).sqrt()
        };
        let in_fan = |q: Point3| {
            let rho = (q.x * q.x + q.y * q.y).sqrt();
            rho <= 7.0 - 3.0 * c + 1e-12 && (q.z - 10.0).abs() <= 3.0 * s + 1e-12
        };
        check_support(&k, &e, 3.0, dist, in_fan);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
