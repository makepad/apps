
    use super::*;
    use crate::curve::ellipse::Ellipse;
    use crate::curve::line::Line;
    use crate::math::det;

    fn k() -> Kernel {
        Kernel::default()
    }

    #[test]
    fn a_fold_boundary_touch_has_no_width() {
        let fold = atan2(3.0_f64.sqrt(), -1.0).to_degrees();
        assert_eq!(clip_at_fold(1.0, 2.0, fold, 180.0), None);
    }

    #[test]
    fn a_wrapped_fold_touch_does_not_hide_a_valid_interval() {
        let major: f64 = 1.0;
        let radius: f64 = 1.01;
        let fold = atan2((radius * radius - major * major).sqrt(), -major).to_degrees();
        let part = clip_at_fold(major, radius, 50.0, 360.0 - fold);
        assert_eq!(part, Some((50.0, fold)));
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
        let e = edge_support(&k, &curve, ivl, normals, 0.0, 10.0, 1e-9, FanReach::Normals)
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
        let e = edge_support(&k, &curve, ivl, normals, 5.0, 3.0, 1e-9, FanReach::Normals)
            .unwrap()
            .unwrap();
        let dist = |q: Point3| (det::powi(q.x - 1.5, 2) + q.y * q.y).sqrt();
        let in_fan = |q: Point3| q.x >= 1.5 - 1e-12 && q.y >= -1e-12;
        check_support(&k, &e, 3.0, dist, in_fan);
    }

    /// A ball of radius 9 on the edge along y between a face with normal +x and one with +z: held
    /// all over the closed fan, on its two bounds too (there it touches a face as well), and past
    /// a bound only as far as its centre is known.
    #[test]
    fn a_ball_is_held_by_an_edge_over_its_closed_fan() {
        let (on, r, reach) = (Point3::new(2.0, 5.0, 11.0), 9.0, 1e-4);
        let held = |degrees: f64| {
            let a = degrees.to_radians();
            let centre = on + (Vec3::X * det::cos(a) + Vec3::Z * det::sin(a)) * r;
            held_by_edge(centre, on, Vec3::X, Vec3::Z, reach).unwrap()
        };
        // 1e-4 at the radius 9 is 6.4e-4 degrees
        for inside in [0.0, 0.07, 45.0, 89.93, 90.0, -6e-4, 90.0006] {
            assert!(held(inside), "{inside}");
        }
        for past in [-7e-4, -0.07, 90.0007, 90.07, 180.0, 225.0, 270.0] {
            assert!(!held(past), "{past}");
        }
        let centre = on + Vec3::X * r;
        assert!(!held_by_edge(centre, on, Vec3::X, Vec3::X, reach).unwrap());
    }

    /// A support that reaches past the normals keeps the pipe and the edge and runs past each
    /// normal by a quarter of what the fan lacks to a half turn: over a right angle, 22.5
    /// degrees on each side, about a line, a circle and an ellipse arc alike (the arc's first
    /// normal is the one square to it all along, which the sweep is kept upright by).
    #[test]
    fn a_support_past_the_normals_runs_over_both_bounds() {
        let k = k();
        let frame = Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Y);
        let line: Curve = Line::create_canonical(Point3::ZERO, Vec3::Y).into();
        let circle: Curve = Ellipse::create_canonical_circle(&k, &frame, 40.0, None, None)
            .unwrap()
            .into();
        let ellipse: Curve = Ellipse::create_canonical(
            &k,
            &frame,
            40.0,
            30.0,
            Some(&Extent1d::from_min_max(0.0, 90.0)),
            None,
        )
        .unwrap()
        .into();
        for (curve, ivl, normals) in [
            (&line, Extent1d::from_min_max(0.0, 10.0), [Vec3::X, Vec3::Z]),
            (
                &circle,
                Extent1d::from_min_max(0.0, 90.0),
                [Vec3::X, Vec3::Z],
            ),
            (
                &ellipse,
                Extent1d::from_min_max(0.0, 90.0),
                [Vec3::Z, Vec3::X],
            ),
        ] {
            let at = ivl.min();
            let on = curve.evaluate_point(&k, at).unwrap();
            let turned = |reach: FanReach| {
                let e = edge_support(&k, curve, ivl, normals, at, 5.0, 1e-8, reach)
                    .unwrap()
                    .unwrap();
                let d = e.surface.natural_uv_domain_with_nurb(&k).unwrap();
                let pipe = OffsetSurface::new(
                    &k,
                    e.offset,
                    e.surface.clone_for_evaluation().unwrap(),
                    false,
                    SS_UNKNOWN,
                )
                .unwrap();
                // the four corners' directions from the edge's start, where they lie on it
                let mut angles: Vec<f64> = [
                    (d.min().x, d.min().y),
                    (d.max().x, d.min().y),
                    (d.min().x, d.max().y),
                    (d.max().x, d.max().y),
                ]
                .iter()
                .filter_map(|&(u, v)| {
                    let to = pipe.evaluate_point(&k, Point2::new(u, v)).unwrap() - on;
                    ((to.length() - 5.0).abs() < 1e-8)
                        .then(|| atan2(to.dot(Vec3::Z), to.dot(Vec3::X)).to_degrees())
                })
                .collect();
                angles.sort_by(f64::total_cmp);
                (angles[0], angles[angles.len() - 1])
            };
            let (lo, hi) = turned(FanReach::Normals);
            assert!(lo.abs() < 1e-6 && (hi - 90.0).abs() < 1e-6, "{lo} {hi}");
            let (lo, hi) = turned(FanReach::PastNormals);
            assert!(
                (lo + 22.5).abs() < 1e-6 && (hi - 112.5).abs() < 1e-6,
                "{lo} {hi}"
            );
        }
    }

    /// A line support's domain corners lie along the edge, over its whole length.
    #[test]
    fn line_support_runs_along_the_edge() {
        let k = k();
        let curve: Curve = Line::create_canonical(Point3::new(1.5, 0.0, 0.0), Vec3::Z).into();
        let ivl = Extent1d::from_min_max(0.0, 20.0);
        let normals = [Vec3::Y, Vec3::X];
        let e = edge_support(&k, &curve, ivl, normals, 5.0, 3.0, 1e-9, FanReach::Normals)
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

    /// A quarter of the ellipse x^2 / 9 + y^2 / 4 = 1 in z = 0, between a face above it (normal
    /// +z) and the elliptic wall outside it (#16948, a sharp edge neither a line nor a circle):
    /// its support is the arc over the fan swept along it. At 9 x 9 points, the support lies on
    /// the ellipse; along the fan (the second parameter) its foot stays put; the pipe lies the
    /// radius from it; the fan's ends lie straight up, +z, all along (the first face's normal,
    /// square to the edge everywhere) and level and outward (the wall's normal at the middle, a
    /// quarter turn from +z, carried upright); the normal points away from the edge. Each within
    /// 1e-6, the body's default tolerance, which a support farther from its edge would carry into
    /// the rail traced on it (the sweep is asked for 1e-8 and keeps within the largest deviation
    /// the assertion names).
    #[test]
    fn an_ellipse_arc_s_support_is_its_pipe_swept_over_the_fan() {
        let k = k();
        let frame = Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Y);
        let ivl = Extent1d::from_min_max(0.0, 90.0);
        let curve: Curve = Ellipse::create_canonical(&k, &frame, 3.0, 2.0, Some(&ivl), None)
            .unwrap()
            .into();
        // the wall's outward normal at the middle: along (2 cos t, 3 sin t) at t = 45 degrees
        let wall = Vec3::new(2.0, 3.0, 0.0).unitize().unwrap();
        let (radius, fit) = (0.5, 1e-8);
        let e = edge_support(
            &k,
            &curve,
            ivl,
            [Vec3::Z, wall],
            45.0,
            radius,
            fit,
            FanReach::Normals,
        )
        .unwrap()
        .unwrap();
        assert!(e.swept());
        assert_eq!(e.fan, FanParameter::V);
        let pipe = OffsetSurface::new(
            &k,
            e.offset,
            e.surface.clone_for_evaluation().unwrap(),
            false,
            SS_UNKNOWN,
        )
        .unwrap();
        let d = e.surface.natural_uv_domain_with_nurb(&k).unwrap();
        let near = |q: Point3| {
            let on = curve
                .drop_point(
                    &k,
                    &ivl,
                    q,
                    None,
                    BIG_DOUBLE,
                    None,
                    SolverOperation::Minimize,
                )
                .unwrap();
            assert!(on.success);
            curve.evaluate_point(&k, on.parameter).unwrap()
        };
        let tol = 1e-6;
        // the largest deviation of each kind: off the ellipse, the foot moving along the fan,
        // the pipe off the radius, the fan's start off +z, its end off level
        let mut worst = [0.0_f64; 5];
        let mut keep = |i: usize, x: f64| {
            if let Some(w) = worst.get_mut(i) {
                *w = w.max(x.abs());
            }
        };
        let f = |lo: f64, hi: f64, s: usize| lo + (hi - lo) * (s as f64) / 8.0;
        for i in 0..9 {
            let u = f(d.min().x, d.max().x, i);
            let first = e
                .surface
                .evaluate_point(&k, Point2::new(u, d.min().y))
                .unwrap();
            for j in 0..9 {
                let v = f(d.min().y, d.max().y, j);
                let uv = Point2::new(u, v);
                let on_edge = e.surface.evaluate_point(&k, uv).unwrap();
                keep(0, on_edge.distance(near(on_edge)));
                keep(1, on_edge.distance(first));
                let p = pipe.evaluate_point(&k, uv).unwrap();
                let foot = near(p);
                keep(2, p.distance(foot) - radius);
                let n = e
                    .surface
                    .evaluate_normal(&k, uv, Side::Left, Side::Left)
                    .unwrap();
                assert!(
                    n.dot(p - foot) > 0.0,
                    "{uv:?}: the normal points at the edge"
                );
                let outward = Vec3::new(foot.x / 4.5, foot.y / 2.0, 0.0)
                    .unitize()
                    .unwrap();
                assert!((p - foot).dot(outward) > -tol, "{uv:?}: inside the wall");
                // the arc runs from the wall's end of the fan to +z (it turns so that the normal
                // points away from the edge)
                if j == 0 {
                    keep(4, (p.z - foot.z) / radius);
                }
                if j == 8 {
                    keep(3, (p - foot).cross(Vec3::Z).length() / radius);
                }
            }
        }
        assert!(worst.iter().all(|&w| w < tol), "{worst:?}");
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
            1e-9,
            FanReach::Normals,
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
            1e-9,
            FanReach::Normals,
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
            1e-9,
            FanReach::Normals,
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
