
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
