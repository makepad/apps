
    use super::*;
    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::det;
    use crate::math::Point3;
    use crate::surface::ball_patch::BallPatch;
    use crate::surface::curve_bounded_surface::CurveBoundedSurface;
    use crate::surface::offset_surface::OffsetSurface;
    use crate::surface::sphere::Sphere;
    use crate::surface::surf_of_extrusion::SurfOfExtrusion;
    use crate::surface::surf_of_revolution::SurfOfRevolution;
    use crate::topology::FaceId;

    fn faces_of(b: &crate::topology::Brep) -> Vec<FaceId> {
        crate::query::api_queries::get_faces(b).unwrap()
    }

    /// A point inside `s`'s natural domain, off its middle and off its knots.
    fn inside(k: &Kernel, s: &Surface) -> Point2 {
        let d = s.natural_uv_domain_with_nurb(k).unwrap();
        Point2::new(
            d.min().x + 0.537 * (d.max().x - d.min().x),
            d.min().y + 0.419 * (d.max().y - d.min().y),
        )
    }

    /// The normal at `uv` is proved within `tight` and the closed form `exact` (in the
    /// surface's sense) is within its bound; the opposite vector is refused in the
    /// surface's sense and proved, with the same bound, in the reversed one.
    fn check_at(k: &Kernel, s: &Surface, uv: Point2, exact: Vec3, tight: f64) -> UnitVector {
        let n = surface_normal(k, s, uv).unwrap();
        let off = (n.value - exact).length();
        assert!(off <= n.bound + 1e-15, "off {off} bound {}", n.bound);
        assert!(n.bound <= tight, "bound {}", n.bound);
        let flipped = certify(k, s, uv, -n.value, Sense::Surface);
        assert!(
            matches!(flipped, Err(SolidError::Unsupported { .. })),
            "{flipped:?}"
        );
        let r = certify(k, s, uv, -n.value, Sense::Reversed).unwrap();
        assert_eq!(r.bound, n.bound);
        // the point: S(uv) enclosed, the evaluator's point inside its box widened by rounding
        let p = surface_point(k, s, uv).unwrap();
        let e = s.evaluate_point(k, uv).unwrap();
        for (c, x) in p.iter().zip([e.x, e.y, e.z]) {
            let slack = 1e-12 * (1.0 + x.abs());
            assert!(c.lo - slack <= x && x <= c.hi + slack, "{c:?} vs {x}");
            assert!(c.hi - c.lo <= 1e-12 * (1.0 + x.abs()), "{c:?}");
        }
        n
    }

    #[test]
    fn a_box_faces_normals_are_their_axes_in_their_sense() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        for f in faces_of(&b) {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let SurfaceKind::Plane(p) = s.kind() else {
                panic!("a box face is a plane")
            };
            // the plane's normal is its placement's axis, X x Y: one of the box's axes
            let z = p.position().z_axis();
            assert_eq!(
                [z.x.abs(), z.y.abs(), z.z.abs()]
                    .iter()
                    .filter(|&&v| v == 1.0)
                    .count(),
                1
            );
            check_at(&k, s, inside(&k, s), z, 1e-14);
        }
    }

    #[test]
    fn a_sphere_normal_is_radial_times_its_reversal_flag() {
        let mut k = Kernel::default();
        let c = Point3::new(1.0, -2.0, 0.5);
        let b = crate::primitive::api_primitives::create_sphere(&mut k, c, 3.0).unwrap();
        for f in faces_of(&b) {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let SurfaceKind::Sphere(sp) = s.kind() else {
                panic!("a sphere's face")
            };
            let sigma = if sp.base().swap_uv() == sp.inside_out() {
                1.0
            } else {
                -1.0
            };
            let uv = inside(&k, s);
            let p = s.evaluate_point(&k, uv).unwrap();
            check_at(&k, s, uv, (p - c) * (sigma / 3.0), 1e-12);
        }
    }

    #[test]
    fn an_inside_out_sphere_normal_points_in() {
        // the reversal flag decides the sense: the inside-out sphere's normal is inward,
        // and the outward one is refused in its sense
        let k = Kernel::default();
        let c = Point3::new(0.5, 0.25, -1.0);
        let place = Axis2Placement::new(c, Vec3::X, Vec3::Y);
        for (r, sigma) in [(2.0, 1.0), (-2.0, -1.0)] {
            let s = Surface::from(Sphere::create_canonical(&k, &place, r).unwrap());
            let uv = inside(&k, &s);
            let p = s.evaluate_point(&k, uv).unwrap();
            let outward = (p - c) / 2.0;
            check_at(&k, &s, uv, outward * sigma, 1e-12);
            let o = certify(&k, &s, uv, outward, Sense::Surface);
            assert_eq!(o.is_ok(), sigma > 0.0, "{r}: {o:?}");
        }
    }

    #[test]
    fn a_pole_is_proved_on_a_sphere_and_refused_on_its_net() {
        // the sphere's normal is radial, so it holds at its poles; the same net as a ball
        // patch takes S_u x S_v, which vanishes there: refused as degenerate, not guessed
        let k = Kernel::default();
        let c = Point3::new(0.0, 0.0, 1.0);
        let sp =
            Sphere::create_canonical(&k, &Axis2Placement::new(c, Vec3::X, Vec3::Y), 1.0).unwrap();
        let ball = Surface::from(BallPatch::create(sp.base().base(), c, 1.0).unwrap());
        let sp = Surface::from(sp);
        let d = sp.natural_uv_domain_with_nurb(&k).unwrap();
        let sides = [
            Point2::new(d.min().x, 0.5 * (d.min().y + d.max().y)),
            Point2::new(d.max().x, 0.5 * (d.min().y + d.max().y)),
            Point2::new(0.5 * (d.min().x + d.max().x), d.min().y),
            Point2::new(0.5 * (d.min().x + d.max().x), d.max().y),
        ];
        let mut poles = 0;
        for uv in sides {
            let p = sp.evaluate_point(&k, uv).unwrap();
            if (p.x - c.x).abs() > 1e-12 || (p.y - c.y).abs() > 1e-12 {
                continue;
            }
            poles += 1;
            let n = surface_normal(&k, &sp, uv).unwrap();
            assert!(n.bound <= 1e-12, "{n:?}");
            assert!((n.value.z.abs() - 1.0).abs() <= n.bound, "{n:?}");
            let on_net = surface_normal(&k, &ball, uv);
            assert!(
                matches!(on_net, Err(SolidError::Degenerate { .. })),
                "{on_net:?}"
            );
        }
        assert_eq!(poles, 2);
    }

    #[test]
    fn a_cylinder_normal_is_radial_to_its_axis() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 2.0, 5.0)
            .unwrap();
        for f in faces_of(&b) {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let uv = inside(&k, s);
            let n = surface_normal(&k, s, uv).unwrap();
            let p = s.evaluate_point(&k, uv).unwrap();
            let e = if matches!(s.kind(), SurfaceKind::Plane(_)) {
                Vec3::new(0.0, 0.0, n.value.z.signum())
            } else {
                Vec3::new(p.x / 2.0, p.y / 2.0, 0.0) * (n.value.x * p.x + n.value.y * p.y).signum()
            };
            check_at(&k, s, uv, e, 1e-12);
        }
    }

    #[test]
    fn a_cone_side_normal_and_its_apex() {
        // a cone of base radius 2, apex 4 up: the side's normal leans out by the half angle,
        // and the apex has none
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cone(&mut k, Point3::ZERO, 2.0, 0.0, 4.0)
            .unwrap();
        let mut sides = 0;
        for f in faces_of(&b) {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let SurfaceKind::Cone(_) = s.kind_with_nurb(&k).unwrap() else {
                continue;
            };
            sides += 1;
            let uv = inside(&k, s);
            let n = surface_normal(&k, s, uv).unwrap();
            let p = s.evaluate_point(&k, uv).unwrap();
            let rho = (p.x * p.x + p.y * p.y).sqrt();
            // radial (x, y)/rho times cos, plus z times sin, of the half angle atan(2/4)
            let len = 20.0_f64.sqrt();
            let out = Vec3::new(p.x / rho * 4.0 / len, p.y / rho * 4.0 / len, 2.0 / len);
            let e = if n.value.dot(out) > 0.0 { out } else { -out };
            check_at(&k, s, uv, e, 1e-12);
            // the apex: the side of the domain whose points are all at z = 4
            let d = s.natural_uv_domain_with_nurb(&k).unwrap();
            let ends = [
                Point2::new(0.5 * (d.min().x + d.max().x), d.min().y),
                Point2::new(0.5 * (d.min().x + d.max().x), d.max().y),
                Point2::new(d.min().x, 0.5 * (d.min().y + d.max().y)),
                Point2::new(d.max().x, 0.5 * (d.min().y + d.max().y)),
            ];
            let apex = ends
                .into_iter()
                .find(|&uv| (s.evaluate_point(&k, uv).unwrap().z - 4.0).abs() < 1e-12)
                .unwrap();
            assert!(matches!(
                surface_normal(&k, s, apex),
                Err(SolidError::Degenerate { .. })
            ));
        }
        assert_eq!(sides, 1);
    }

    #[test]
    fn a_torus_normal_points_from_its_tube_centre() {
        let mut k = Kernel::default();
        let b =
            crate::primitive::api_primitives::create_torus(&mut k, Point3::ZERO, 4.0, 1.0).unwrap();
        for f in faces_of(&b) {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let uv = inside(&k, s);
            let n = surface_normal(&k, s, uv).unwrap();
            let p = s.evaluate_point(&k, uv).unwrap();
            let rho = (p.x * p.x + p.y * p.y).sqrt();
            let out = p - Point3::new(4.0 * p.x / rho, 4.0 * p.y / rho, 0.0);
            let e = if n.value.dot(out) > 0.0 { out } else { -out };
            check_at(&k, s, uv, e, 1e-12);
        }
    }

    /// A line generator from `a` to `b` with its NURB made.
    fn line(a: Point3, b: Point3) -> Curve {
        let mut l = Line::from_points(a, b, 3);
        l.make_nurb().unwrap();
        Curve::from(l)
    }

    #[test]
    fn a_revolution_and_an_extrusion_of_a_line() {
        // a line at x = 1 parallel to z swept about z: the cylinder of radius 1, its normal
        // radial; the line from the origin to (1, 0, 1) extruded along y: the plane
        // x - z = 0, its normal (1, 0, -1) / sqrt 2 in one sense or the other
        let k = Kernel::default();
        let gen = line(Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 0.0, 2.0));
        let rev = Surface::from(
            SurfOfRevolution::create_canonical(&k, gen, Vec3::ZERO, Vec3::Z, false).unwrap(),
        );
        assert!(matches!(rev.kind(), SurfaceKind::SurfOfRevolution(_)));
        let uv = inside(&k, &rev);
        let n = surface_normal(&k, &rev, uv).unwrap();
        let p = rev.evaluate_point(&k, uv).unwrap();
        let out = Vec3::new(p.x, p.y, 0.0);
        check_at(&k, &rev, uv, out * n.value.dot(out).signum(), 1e-12);
        let ext = Surface::from(
            SurfOfExtrusion::create_canonical(
                &k,
                line(Point3::ZERO, Point3::new(1.0, 0.0, 1.0)),
                Vec3::Y,
            )
            .unwrap(),
        );
        assert!(matches!(ext.kind(), SurfaceKind::SurfOfExtrusion(_)));
        let uv = inside(&k, &ext);
        let n = surface_normal(&k, &ext, uv).unwrap();
        let e = Vec3::new(1.0, 0.0, -1.0) / 2.0_f64.sqrt();
        check_at(&k, &ext, uv, e * n.value.dot(e).signum(), 1e-12);
    }

    #[test]
    fn a_curve_bounded_surface_is_its_basis() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 2.0).unwrap();
        let s = b.face(faces_of(&b)[0]).unwrap().surface.clone().unwrap();
        let cb = Surface::from(CurveBoundedSurface::new(s.clone(), vec![], vec![], true).unwrap());
        let uv = inside(&k, &s);
        let a = surface_normal(&k, &s, uv).unwrap();
        let c = surface_normal(&k, &cb, uv).unwrap();
        assert_eq!(a, c);
        assert_eq!(
            surface_point(&k, &s, uv).unwrap(),
            surface_point(&k, &cb, uv).unwrap()
        );
    }

    #[test]
    fn a_ball_patch_normal_is_radial_in_its_net_s_sense() {
        // the sphere's net as a ball patch: the same net, its sense the net's S_u x S_v
        let k = Kernel::default();
        let c = Point3::new(0.0, 1.0, 0.0);
        let sp =
            Sphere::create_canonical(&k, &Axis2Placement::new(c, Vec3::X, Vec3::Y), 1.5).unwrap();
        let s = Surface::from(BallPatch::create(sp.base().base(), c, 1.5).unwrap());
        assert!(matches!(s.kind(), SurfaceKind::BallPatch(_)));
        let uv = inside(&k, &s);
        let n = surface_normal(&k, &s, uv).unwrap();
        let p = s.evaluate_point(&k, uv).unwrap();
        let out = (p - c) / 1.5;
        check_at(&k, &s, uv, out * n.value.dot(out).signum(), 1e-12);
    }

    #[test]
    fn an_offset_surface_and_a_value_off_the_normal_are_refused() {
        let k = Kernel::default();
        let sp = Surface::from(
            Sphere::create_canonical(
                &k,
                &Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Y),
                1.0,
            )
            .unwrap(),
        );
        let uv = inside(&k, &sp);
        let off = Surface::from(OffsetSurface::new(&k, 0.5, sp.clone(), true, 0).unwrap());
        assert!(matches!(
            surface_normal(&k, &off, uv),
            Err(SolidError::Unsupported { .. })
        ));
        // a value at right angles to the normal is about sqrt 2 off: refused either way
        let n = surface_normal(&k, &sp, uv).unwrap().value;
        let other = n.cross(Vec3::Z).unitize().unwrap();
        for sense in [Sense::Surface, Sense::Reversed] {
            assert!(certify(&k, &sp, uv, other, sense).is_err());
        }
        assert!(certify(&k, &sp, uv, Vec3::new(f64::NAN, 0.0, 0.0), Sense::Surface).is_err());
    }

    #[test]
    fn a_moved_normal_is_measured_by_how_far_it_moved() {
        // certify a value turned by a known angle off the exact normal: the bound covers
        // it and is no smaller than the chord
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let f = faces_of(&b)[0];
        let s = b.face(f).unwrap().surface.as_ref().unwrap();
        let uv = inside(&k, s);
        let n = surface_normal(&k, s, uv).unwrap();
        let t = 1e-3_f64;
        let other = if n.value.x.abs() < 0.5 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let moved = n.value * det::cos(t) + other * det::sin(t);
        let m = certify(&k, s, uv, moved, Sense::Surface).unwrap();
        let chord = 2.0 * det::sin(t / 2.0);
        assert!(m.bound >= chord * (1.0 - 1e-9), "{} vs {chord}", m.bound);
        assert!(m.bound <= chord + 1e-12, "{} vs {chord}", m.bound);
    }

    #[test]
    fn a_rounded_net_normal_on_a_rational_patch_is_enclosed() {
        // the sphere's net is rational: its knots and weights not powers of two
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 1.0 / 3.0)
            .unwrap();
        for f in faces_of(&b) {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let uv = inside(&k, s);
            let n = surface_normal(&k, s, uv).unwrap();
            let p = s.evaluate_point(&k, uv).unwrap();
            let out = p * 3.0;
            check_at(&k, s, uv, out * n.value.dot(out).signum(), 1e-12);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
