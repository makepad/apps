
    use super::*;
    use crate::curve::ellipse::{Ellipse, EllipseOptions};
    use crate::math::Point3;
    use crate::primitive::api_primitives as api;
    use crate::topology::Brep;

    /// The surfaces of a B-rep's faces.
    fn surfaces(b: &Brep) -> Vec<Surface> {
        crate::topology::brep::p1::faces(b, None)
            .unwrap()
            .into_iter()
            .filter_map(|f| crate::topology::face::p2::surface(b, f).unwrap().cloned())
            .collect()
    }

    fn of_kind(b: &Brep, pick: impl Fn(&SurfaceKind) -> bool) -> Surface {
        surfaces(b)
            .into_iter()
            .find(|s| pick(s.kind()))
            .expect("the body has a face of the kind")
    }

    /// A circle about `centre` in the plane across `normal`.
    fn circle(k: &Kernel, centre: Point3, x: Vec3, y: Vec3, radius: f64) -> Curve {
        let domain = Extent1d::from_min_max(0.0, 360.0);
        let opts = EllipseOptions::default();
        Curve::from(Ellipse::new(k, centre, x, y, domain, radius, radius, &opts).unwrap())
    }

    /// The exact normal lines of a unit sphere, a cylinder of radius 2 about z, a cone
    /// and a torus at points inside a ball lie in the ball's cone, and a ball reaching
    /// the axis or the centre has none.
    #[test]
    fn a_normal_cone_holds_the_normals_of_every_point_in_its_ball() {
        type Point = dyn Fn(f64, f64) -> (Vec3, Vec3);
        let mut k = Kernel::default();
        let sphere = of_kind(
            &api::create_sphere(&mut k, Point3::ZERO, 1.0).unwrap(),
            |s| matches!(s, SurfaceKind::Sphere(_)),
        );
        let cylinder = of_kind(
            &api::create_cylinder(&mut k, Point3::ZERO, 2.0, 5.0).unwrap(),
            |s| matches!(s, SurfaceKind::Cone(_)),
        );
        let cone = of_kind(
            &api::create_cone(&mut k, Point3::ZERO, 2.0, 1.0, 3.0).unwrap(),
            |s| matches!(s, SurfaceKind::Cone(_)),
        );
        let torus = of_kind(
            &api::create_torus(&mut k, Point3::ZERO, 3.0, 1.0).unwrap(),
            |s| matches!(s, SurfaceKind::Torus(_)),
        );
        // points on each surface, with their exact normals
        let radius = 0.05;
        let on_sphere = |u: f64, v: f64| {
            let n = Vec3::new(
                det::cos(v) * det::cos(u),
                det::cos(v) * det::sin(u),
                det::sin(v),
            );
            (n, n)
        };
        let on_cylinder = |u: f64, v: f64| {
            let n = Vec3::new(det::cos(u), det::sin(u), 0.0);
            (n * 2.0 + Vec3::Z * (2.5 + v), n)
        };
        // radius 2 at z = 0 down to 1 at z = 3: slope -1/3
        let on_cone = |u: f64, v: f64| {
            let h = 1.5 + v;
            let r = 2.0 - h / 3.0;
            let radial = Vec3::new(det::cos(u), det::sin(u), 0.0);
            (radial * r + Vec3::Z * h, radial + Vec3::Z / 3.0)
        };
        let on_torus = |u: f64, v: f64| {
            let radial = Vec3::new(det::cos(u), det::sin(u), 0.0);
            let n = radial * det::cos(v) + Vec3::Z * det::sin(v);
            (radial * 3.0 + n, n)
        };
        let cases: [(&Surface, &Point); 4] = [
            (&sphere, &on_sphere),
            (&cylinder, &on_cylinder),
            (&cone, &on_cone),
            (&torus, &on_torus),
        ];
        for (surface, point) in cases {
            let (m, _) = point(0.7, 0.3);
            let held = surface.normal_cone_in_ball(m, radius).unwrap();
            let mut widest = 0.0_f64;
            for i in -20..=20 {
                for j in -20..=20 {
                    let (p, n) = point(0.7 + 0.004 * f64::from(i), 0.3 + 0.004 * f64::from(j));
                    if (p - m).length() > radius {
                        continue;
                    }
                    let off = line_angle(held.axis, n);
                    assert!(off <= held.half_angle, "{off} > {}", held.half_angle);
                    widest = widest.max(off);
                }
            }
            // and the cone is no idle bound: a normal uses a good part of it
            assert!(widest > 0.2 * held.half_angle, "{widest} {held:?}");
            assert!(surface.normal_cone_in_ball(Point3::ZERO, 0.1).is_none());
        }
        // a ball across the cone's apex height (z = 6) has none
        assert!(cone
            .normal_cone_in_ball(Point3::new(0.1, 0.0, 5.99), 0.05)
            .is_none());
    }

    /// `generator` (in the plane y = 0) revolved once about z.
    fn revolved(k: &Kernel, generator: BSplineCurve) -> Surface {
        use crate::surface::surf_of_revolution::SurfOfRevolution;
        let rev = SurfOfRevolution::create_canonical(
            k,
            Curve::from(generator),
            Point3::ZERO,
            Vec3::Z,
            false,
        )
        .unwrap();
        Surface::from(rev)
    }

    /// The half circle r `minor` about `(major, 0, 0)` in the plane y = 0 from its bottom out
    /// to its top, as two quadratic arcs (a generator of two pieces, the knot at its outermost
    /// point).
    fn half_circle(major: f64, minor: f64) -> BSplineCurve {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::NurbCircleParam;
        let frame = Axis2Placement::new(Point3::new(major, 0.0, 0.0), Vec3::X, Vec3::Z);
        BSplineCurve::create_circle_segment_min_arcs(
            3,
            &frame,
            minor,
            -90.0,
            90.0,
            NurbCircleParam::Quadratic,
            2,
        )
        .unwrap()
    }

    /// The exact normal lines of two surfaces of revolution at points inside a ball lie in the
    /// ball's cone: the half circle r 1 about (3, 0, 0) revolved (the torus of major radius
    /// 3), at a generic point and at the knot between its generator's two arcs (the ball
    /// spans both), and the half circle r 1 about the origin revolved (the unit sphere), at a
    /// point 0.2 from the axis. A ball reaching the axis has none.
    #[test]
    fn a_surface_of_revolution_s_normal_cone_holds_the_normals_in_its_ball() {
        type Point = dyn Fn(f64, f64) -> (Vec3, Vec3);
        let k = Kernel::default();
        let torus = revolved(&k, half_circle(3.0, 1.0));
        let sphere = revolved(&k, half_circle(0.0, 1.0));
        assert!(matches!(torus.kind(), SurfaceKind::SurfOfRevolution(_)));
        assert!(matches!(sphere.kind(), SurfaceKind::SurfOfRevolution(_)));
        let on_torus = |u: f64, v: f64| {
            let radial = Vec3::new(det::cos(u), det::sin(u), 0.0);
            let n = radial * det::cos(v) + Vec3::Z * det::sin(v);
            (radial * 3.0 + n, n)
        };
        let on_sphere = |u: f64, v: f64| {
            let n = Vec3::new(
                det::cos(v) * det::cos(u),
                det::cos(v) * det::sin(u),
                det::sin(v),
            );
            (n, n)
        };
        let radius = 0.05;
        // (surface, its points, the ball's centre's (u, v), whether the cone is checked as
        // no idle bound): near the axis the turn about it bounds a normal that barely turns
        let near_axis = det::acos(0.2);
        let cases: [(&Surface, &Point, [f64; 2], bool); 3] = [
            (&torus, &on_torus, [0.7, 0.3], true),
            (&torus, &on_torus, [0.7, 0.0], true),
            (&sphere, &on_sphere, [0.7, near_axis], false),
        ];
        for (surface, point, [u0, v0], tight) in cases {
            let (m, _) = point(u0, v0);
            let held = surface
                .normal_cone_in_ball(m, radius)
                .unwrap_or_else(|| panic!("no cone at ({u0}, {v0})"));
            let mut widest = 0.0_f64;
            let mut inside = 0;
            for i in -40..=40 {
                for j in -40..=40 {
                    let (p, n) = point(u0 + 0.004 * f64::from(i), v0 + 0.002 * f64::from(j));
                    if (p - m).length() > radius {
                        continue;
                    }
                    inside += 1;
                    let off = line_angle(held.axis, n);
                    assert!(off <= held.half_angle, "{off} > {}", held.half_angle);
                    widest = widest.max(off);
                }
            }
            assert!(inside > 100, "{inside}");
            if tight {
                assert!(widest > 0.2 * held.half_angle, "{widest} {held:?}");
            }
        }
        // a ball reaching the axis has none: about a point 0.03 from it, and about the pole
        let (close, _) = on_sphere(0.7, det::acos(0.03));
        assert!(sphere.normal_cone_in_ball(close, radius).is_none());
        assert!(sphere.normal_cone_in_ball(Vec3::Z, radius).is_none());
        assert!(torus.normal_cone_in_ball(Point3::ZERO, 0.1).is_none());
    }

    /// A generator whose tangent has a part around the axis: the line `(1, s, s)`, `s` in
    /// `[-1, 1]`, revolved about z is the hyperboloid of one sheet `x^2 + y^2 - z^2 = 1`, its
    /// normal along `(x, y, -z)`. Its exact normal lines at points inside a ball lie in the
    /// ball's cone, and the cone is no idle bound.
    #[test]
    fn a_skew_line_s_hyperboloid_has_the_normals_in_its_ball_in_its_cone() {
        let k = Kernel::default();
        let line = BSplineCurve::create_line_segment(
            3,
            Point3::new(1.0, -1.0, -1.0),
            Point3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        let rev = {
            use crate::surface::surf_of_revolution::SurfOfRevolution;
            SurfOfRevolution::create_canonical(&k, Curve::from(line), Point3::ZERO, Vec3::Z, false)
                .unwrap()
        };
        let hyperboloid = Surface::from(rev);
        assert!(matches!(
            hyperboloid.kind(),
            SurfaceKind::SurfOfRevolution(_)
        ));
        // the line's point at `s` turned by `u` about z, and the normal there
        let point = |u: f64, s: f64| {
            let (c, n) = (det::cos(u), det::sin(u));
            let p = Vec3::new(c - s * n, n + s * c, s);
            (p, Vec3::new(p.x, p.y, -p.z))
        };
        let radius = 0.05;
        for [u0, s0] in [[0.7, 0.4], [2.0, -0.6], [0.0, 0.0]] {
            let (m, _) = point(u0, s0);
            let held = hyperboloid
                .normal_cone_in_ball(m, radius)
                .unwrap_or_else(|| panic!("no cone at ({u0}, {s0})"));
            let mut widest = 0.0_f64;
            let mut inside = 0;
            for i in -40..=40 {
                for j in -40..=40 {
                    let (p, n) = point(u0 + 0.002 * f64::from(i), s0 + 0.002 * f64::from(j));
                    if (p - m).length() > radius {
                        continue;
                    }
                    inside += 1;
                    let off = line_angle(held.axis, n);
                    assert!(
                        off <= held.half_angle,
                        "({u0}, {s0}): {off} > {}",
                        held.half_angle
                    );
                    widest = widest.max(off);
                }
            }
            assert!(inside > 100, "{inside}");
            assert!(
                widest > 0.2 * held.half_angle,
                "({u0}, {s0}): {widest} {held:?}"
            );
        }
    }

    /// A plane through a unit sphere at the height `h` crosses it at `acos h`: the
    /// circle's reach is the tolerance over `sqrt(1 - h^2)`, enclosed from above and
    /// within a few per cent. A plane 1e-9 inside the sphere's top is tangent to it as
    /// far as any ball shows, and has no reach.
    #[test]
    fn a_circle_s_reach_on_a_sphere_is_the_tolerance_over_the_crossing_s_sine() {
        let mut k = Kernel::default();
        let sphere = of_kind(
            &api::create_sphere(&mut k, Point3::ZERO, 1.0).unwrap(),
            |s| matches!(s, SurfaceKind::Sphere(_)),
        );
        let block = api::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let plane = surfaces(&block)
            .into_iter()
            .find(|s| match s.kind() {
                SurfaceKind::Plane(p) => p.position().z_axis().z.abs() > 0.5,
                _ => false,
            })
            .expect("the block has a face across z");
        let tol = 1e-5;
        for h in [0.0_f64, 0.5, 0.9, 0.999] {
            let r = (1.0 - h * h).sqrt();
            let c = circle(&k, Point3::new(0.0, 0.0, h), Vec3::X, Vec3::Y, r);
            let ivl = c.natural_interval();
            let reach = intersection_reach(&k, &c, &ivl, &plane, &sphere, tol)
                .unwrap()
                .expect("a crossing has a reach");
            let exact = tol / r;
            assert!(reach >= exact, "h {h}: {reach} < {exact}");
            assert!(reach <= 1.6 * exact, "h {h}: {reach} against {exact}");
            if h == 0.0 {
                assert!(reach <= 1.001 * exact, "{reach}");
            }
        }
        let h: f64 = 1.0 - 1e-9;
        let r = (1.0 - h * h).sqrt();
        let c = circle(&k, Point3::new(0.0, 0.0, h), Vec3::X, Vec3::Y, r);
        let ivl = c.natural_interval();
        assert!(intersection_reach(&k, &c, &ivl, &plane, &sphere, tol)
            .unwrap()
            .is_none());
        // no reach without a tolerance
        let c = circle(&k, Point3::ZERO, Vec3::X, Vec3::Y, 1.0);
        let ivl = c.natural_interval();
        assert!(intersection_reach(&k, &c, &ivl, &plane, &sphere, 0.0)
            .unwrap()
            .is_none());
    }

    /// A plane square to a cylinder's axis (a drilled hole's floor or rim) crosses it at a
    /// quarter turn everywhere: the hole's circle has the tolerance itself as its reach,
    /// within rounding, read with no pieces, and no wider than the pieces prove it. A plane
    /// leaning 30 degrees from square is read from the pieces as before: its ellipse round
    /// the cylinder meets it at 60 degrees at the least, so the reach is the tolerance over
    /// sin 60, enclosed from above.
    #[test]
    #[allow(clippy::disallowed_methods)] // the closed form's angle
    fn a_plane_square_to_a_cylinder_has_the_tolerance_as_its_reach_with_no_pieces() {
        let mut k = Kernel::default();
        let r = 2.0;
        let cylinder = of_kind(
            &api::create_cylinder(&mut k, Point3::ZERO, r, 5.0).unwrap(),
            |s| matches!(s, SurfaceKind::Cone(_)),
        );
        let block = api::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let plane = surfaces(&block)
            .into_iter()
            .find(|s| match s.kind() {
                SurfaceKind::Plane(p) => p.position().z_axis().z.abs() > 0.5,
                _ => false,
            })
            .expect("the block has a face across z");
        let tol = 1e-5;
        let c = circle(&k, Point3::new(0.0, 0.0, 1.0), Vec3::X, Vec3::Y, r);
        let ivl = c.natural_interval();
        let sources = [
            ConeSource::of(&plane, false),
            ConeSource::of(&cylinder, false),
        ];
        let theta = plane_across_axis([&sources[0], &sources[1]])
            .expect("a plane and a cylinder")
            .theta;
        assert!(theta <= 0.5 * std::f64::consts::PI && theta > 0.5 * std::f64::consts::PI - 1e-12);
        let reach = intersection_reach(&k, &c, &ivl, &plane, &cylinder, tol)
            .unwrap()
            .expect("a square crossing has a reach");
        assert!(reach >= tol && reach <= tol * (1.0 + 1e-12), "{reach}");
        let pieces =
            pieces_least_crossing_sine(&k, &c, &ivl, [&sources[0], &sources[1]], 4.0 * tol)
                .unwrap()
                .expect("the pieces prove a crossing");
        assert!(
            pieces <= det::sin(theta),
            "{pieces} against {}",
            det::sin(theta)
        );
        // a plane leaning 30 degrees about x: its normal (0, -sin 30, cos 30)
        let lean = 30.0_f64.to_radians();
        let leaning = Surface::from(crate::surface::plane::Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::new(0.0, lean.cos(), lean.sin()),
            crate::math::Vec2::new(1.0, 1.0),
            &crate::geom::extent2d::Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        let ls = ConeSource::of(&leaning, false);
        let across = plane_across_axis([&ls, &sources[1]]).expect("a plane and a cylinder");
        assert!(across.lean > FINE);
        let ellipse = Curve::from(
            Ellipse::new(
                &k,
                Point3::ZERO,
                Vec3::X,
                Vec3::new(0.0, lean.cos(), lean.sin()),
                Extent1d::from_min_max(0.0, 360.0),
                r,
                r / lean.cos(),
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let ivl = ellipse.natural_interval();
        let reach = intersection_reach(&k, &ellipse, &ivl, &leaning, &cylinder, tol)
            .unwrap()
            .expect("a leaning crossing has a reach");
        let exact = tol / (0.5 * std::f64::consts::PI - lean).sin();
        assert!(
            reach >= exact && reach <= 1.05 * exact,
            "{reach} against {exact}"
        );
    }

    /// #29866: a plane square to a cone's axis crosses it everywhere at the angle whose
    /// tangent is the cone's height over its radius: for a cone of radius 3 and height 4 the
    /// sine is 4/5, so the reach is 5/4 of the tolerance, at a circle 1.5 tolerances from the
    /// apex as at one half way up. No ball about the small circle stays clear of the apex, so
    /// the pieces prove nothing there. A plane leaning by 20 degrees crosses it at no less than
    /// that angle less 20 degrees, but has no reach: only a plane square to the axis takes the
    /// closed form of a cone.
    #[test]
    #[allow(clippy::disallowed_methods)] // the closed form's angle
    fn a_plane_across_a_cone_has_a_reach_as_near_the_apex_as_one_likes() {
        let mut k = Kernel::default();
        let cone = of_kind(
            &api::create_cone(&mut k, Point3::ZERO, 3.0, 0.0, 4.0).unwrap(),
            |s| matches!(s, SurfaceKind::Cone(_)),
        );
        let plane = |lean: f64| {
            Surface::from(crate::surface::plane::Plane::new(
                Point3::ZERO,
                Vec3::X,
                Vec3::new(0.0, lean.cos(), lean.sin()),
                crate::math::Vec2::new(1.0, 1.0),
                &crate::geom::extent2d::Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
            ))
        };
        let tol = 1e-5;
        let square = plane(0.0);
        for depth in [1.5e-5, 2.0] {
            let c = circle(
                &k,
                Point3::new(0.0, 0.0, 4.0 - depth),
                Vec3::X,
                Vec3::Y,
                0.75 * depth,
            );
            let reach = intersection_reach(&k, &c, &c.natural_interval(), &square, &cone, tol)
                .unwrap()
                .expect("a square section has a reach");
            assert!(
                reach >= 1.25 * tol && reach <= 1.25 * tol * (1.0 + 1e-12),
                "depth {depth}: {reach}"
            );
        }
        let sources = [ConeSource::of(&square, false), ConeSource::of(&cone, false)];
        let small = circle(
            &k,
            Point3::new(0.0, 0.0, 4.0 - 1.5e-5),
            Vec3::X,
            Vec3::Y,
            0.75 * 1.5e-5,
        );
        let ivl = small.natural_interval();
        assert!(pieces_least_crossing_sine(
            &k,
            &small,
            &ivl,
            [&sources[0], &sources[1]],
            4.0 * tol
        )
        .unwrap()
        .is_none());
        let lean = 20.0_f64.to_radians();
        let tilted = plane(lean);
        let across = plane_across_axis([
            &ConeSource::of(&tilted, false),
            &ConeSource::of(&cone, false),
        ])
        .expect("a plane and a cone");
        let exact = (4.0_f64 / 3.0).atan() - lean;
        assert!(
            across.theta <= exact && across.theta >= exact - 1e-12,
            "{} against {exact}",
            across.theta
        );
        for lean in [lean, 1e-3, 1e-6] {
            assert!(
                intersection_reach(&k, &small, &ivl, &plane(lean), &cone, tol)
                    .unwrap()
                    .is_none(),
                "a plane leaning by {lean} is left to the pieces, which prove nothing"
            );
        }
    }

    /// #19680: the parabola `y = x^2`, `x` in `[-1, 1]` (a quadratic Bezier), extruded
    /// along `+z`: its normal at `(x, x^2, z)` runs along `(2 x, -1, 0)`. The exact normal
    /// lines at points inside a ball about a point of it lie in the ball's cone, the cone is
    /// no idle bound, a ball tipped along the extrusion has the same cone, and a ball that
    /// no point of the surface reaches has none.
    #[test]
    fn an_extrusion_s_normal_cone_holds_the_normals_of_every_point_in_its_ball() {
        use crate::geom::extent2d::Extent2d;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        let k = Kernel::default();
        let pw = vec![
            CPoint::new(-1.0, 1.0, 0.0, NOW),
            CPoint::new(0.0, -1.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 2.0, 2.0, 2.0]).unwrap();
        let generator = Curve::from(BSplineCurve::from_nurb(cur, 3, false));
        let domain = Extent2d::from_bounds(0.0, 0.0, 2.0, 1.0);
        let e = SurfOfExtrusion::new(
            &k,
            generator,
            Point3::new(-1.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            domain,
            false,
        )
        .unwrap();
        let surface = Surface::from(e);
        let point = |x: f64, z: f64| (Vec3::new(x, x * x, z), Vec3::new(2.0 * x, -1.0, 0.0));
        for (x0, radius) in [(0.3, 0.05), (-0.6, 0.01), (0.0, 0.2)] {
            let (m, _) = point(x0, 0.5);
            let source = ConeSource::of(&surface, true);
            let held = source.cone(m, radius).unwrap();
            let mut widest = 0.0_f64;
            for i in -100..=100 {
                for j in -10..=10 {
                    let (p, n) = point(x0 + 0.003 * f64::from(i), 0.5 + 0.02 * f64::from(j));
                    if (p - m).length() > radius {
                        continue;
                    }
                    let off = line_angle(held.axis, n);
                    assert!(off <= held.half_angle, "{x0}: {off} > {}", held.half_angle);
                    widest = widest.max(off);
                }
            }
            assert!(widest > 0.2 * held.half_angle, "{x0}: {widest} {held:?}");
            // the same over a ball moved along the extrusion
            let tipped = source.cone(m + Vec3::new(0.0, 0.0, 7.0), radius).unwrap();
            assert!(line_angle(tipped.axis, held.axis) <= 1e-12, "{x0}");
            assert!((tipped.half_angle - held.half_angle).abs() <= 1e-12, "{x0}");
        }
        // a line along the extrusion 1e-5 off the surface (across it, at x = 0.3) is within
        // a band of 2e-5, one 3e-5 off (2.6e-5 from it) is not
        let off = |h: f64| {
            let n = Vec3::new(0.6, -1.0, 0.0) / det::hypot(0.6, 1.0);
            let p = Vec3::new(0.3, 0.09, 0.0) - n * h;
            [p, p + Vec3::new(0.0, 0.0, 1.0)]
        };
        assert!(tube_within_band(&k, &surface, off(1e-5), 0.0, 2e-5).unwrap());
        assert!(!tube_within_band(&k, &surface, off(3e-5 / 0.857), 0.0, 2e-5).unwrap());
        // a ball no point of the surface reaches
        assert!(ConeSource::of(&surface, true)
            .cone(Point3::new(0.0, 0.5, 0.5), 0.1)
            .is_none());
    }

    /// #19680: a strip is proved only where the seam lies within the band of the crossing
    /// surface: a line 1e-5 outside a cylinder of radius 2 (along its axis) is within a band
    /// of 2e-5, a line 3e-5 outside is not, nor one leaning off it, and a plane takes a
    /// segment within the band at both ends.
    #[test]
    fn a_seam_is_within_the_band_of_a_surface_only_where_proved() {
        let mut k = Kernel::default();
        let cylinder = of_kind(
            &api::create_cylinder(&mut k, Point3::ZERO, 2.0, 5.0).unwrap(),
            |s| matches!(s, SurfaceKind::Cone(_)),
        );
        let line = |x0: f64, x1: f64| [Vec3::new(x0, 0.0, 0.0), Vec3::new(x1, 0.0, 5.0)];
        assert!(tube_within_band(&k, &cylinder, line(2.00001, 2.00001), 0.0, 2e-5).unwrap());
        assert!(tube_within_band(&k, &cylinder, line(1.99999, 1.99999), 0.0, 2e-5).unwrap());
        assert!(!tube_within_band(&k, &cylinder, line(2.00003, 2.00003), 0.0, 2e-5).unwrap());
        assert!(!tube_within_band(&k, &cylinder, line(2.00001, 2.00001), 1.5e-5, 2e-5).unwrap());
        assert!(!tube_within_band(&k, &cylinder, line(2.00001, 2.0001), 0.0, 2e-5).unwrap());
        // a chord of the circle dips inside it between its ends
        let chord = [Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.99, 0.19975, 0.0)];
        assert!(!tube_within_band(&k, &cylinder, chord, 0.0, 2e-5).unwrap());
        let block = api::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let plane = surfaces(&block)
            .into_iter()
            .find(|s| match s.kind() {
                SurfaceKind::Plane(p) => p.position().z_axis().z.abs() > 0.5,
                _ => false,
            })
            .expect("the block has a face across z");
        let height = match plane.kind() {
            SurfaceKind::Plane(p) => p.position().origin().z,
            _ => unreachable!(),
        };
        let flat = |dz: f64| {
            [
                Vec3::new(0.0, 0.0, height + dz),
                Vec3::new(1.0, 1.0, height - dz),
            ]
        };
        assert!(tube_within_band(&k, &plane, flat(1.5e-5), 0.0, 2e-5).unwrap());
        assert!(!tube_within_band(&k, &plane, flat(2.5e-5), 0.0, 2e-5).unwrap());
    }

    /// #31831: a Viviani-style cylinder shifted slightly past a sphere's pole crosses the
    /// sphere nearly tangentially at the equator, so whole-curve reach is unbounded, yet right
    /// at the sphere pole the two surfaces meet orthogonally (`reach ≈ tol`).
    #[test]
    fn intersection_reach_at_point_is_local_at_sphere_pole() {
        let mut k = Kernel::default();
        let sphere_brep = api::create_sphere(&mut k, Point3::ZERO, 10_000.0).unwrap();
        let sphere = of_kind(&sphere_brep, |s| matches!(s, SurfaceKind::Sphere(_)));
        let cyl_brep = api::create_cylinder(
            &mut k,
            Point3::new(5_000.0 + 2e-5, 0.0, -11_000.0),
            5_000.0,
            22_000.0,
        )
        .unwrap();
        let cyl = of_kind(&cyl_brep, |s| matches!(s, SurfaceKind::Cone(_)));
        let tol = 1e-5;
        let reach = intersection_reach_at_point(&sphere, &cyl, Vec3::new(0.0, 0.0, 10_000.0), tol)
            .expect("orthogonal at sphere pole");
        assert!(reach >= tol && reach < 1.01 * tol, "reach={reach}");
        // At the equator tangency point (10_000, 0, 0) the surfaces are tangent -> None.
        let eq = intersection_reach_at_point(&sphere, &cyl, Vec3::new(10_000.0, 0.0, 0.0), tol);
        assert!(
            eq.is_none(),
            "expected unbounded at equator tangency, got {eq:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
