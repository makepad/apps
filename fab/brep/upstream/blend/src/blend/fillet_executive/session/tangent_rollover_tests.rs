
    use super::*;
    use crate::surface::surface::SurfaceKind;

    /// A cylinder's offset toward its axis folds past its radius, and away from it never: the
    /// bound proves the offset regular at 4.5 toward the axis of a radius 5 cylinder and away
    /// from it at 20, and not at 5.1 toward it.
    #[test]
    fn a_cylinder_s_offset_is_proved_regular_below_its_radius_only() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            5.0,
            10.0,
        )
        .unwrap();
        let face = b
            .faces()
            .ids()
            .find(|&f| {
                matches!(
                    crate::topology::face::p2::surface(&b, f)
                        .unwrap()
                        .unwrap()
                        .kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .unwrap();
        let domain = crate::topology::face::p2::uv_domain(&b, face).unwrap();
        let at = Point2::new(
            0.5 * (domain.min.x + domain.max.x),
            0.5 * (domain.min.y + domain.max.y),
        );
        let surface = crate::topology::face::p2::surface(&b, face)
            .unwrap()
            .unwrap();
        let p = surface.evaluate_point(&k, at).unwrap();
        let n = surface
            .evaluate_normal(
                &k,
                at,
                crate::nurbs::knots::Side::Left,
                crate::nurbs::knots::Side::Left,
            )
            .unwrap();
        // the offset along the normal that moves toward the axis
        let inward = if p.x * n.x + p.y * n.y > 0.0 {
            -1.0
        } else {
            1.0
        };
        assert!(offset_proved_regular(&k, &b, face, 4.5 * inward, at).unwrap());
        assert!(offset_proved_regular(&k, &b, face, -20.0 * inward, at).unwrap());
        assert!(!offset_proved_regular(&k, &b, face, 5.1 * inward, at).unwrap());
    }

    /// The NURB of the one face of a radius 5 sphere about the origin, a box of its parameters
    /// clear of its poles (the middle third of `v`, all of `u`), and the sign of the offset
    /// along the NURB's normal that moves toward the centre.
    fn sphere_net(k: &mut Kernel) -> (crate::nurbs::srf_basic::Surface, [f64; 4], f64) {
        let b = crate::primitive::api_primitives::create_sphere(k, Point3::new(0.0, 0.0, 0.0), 5.0)
            .unwrap();
        let face = b
            .faces()
            .ids()
            .find(|&f| crate::topology::face::p2::surface(&b, f).unwrap().is_some())
            .unwrap();
        let surface = crate::topology::face::p2::surface(&b, face)
            .unwrap()
            .unwrap();
        let with = crate::topology::brep::p3::with_nurb(k, surface)
            .unwrap()
            .unwrap();
        let nurb = with.gw_nurb().unwrap().clone();
        let (u0, u1) = (nurb.u_knots()[0], *nurb.u_knots().last().unwrap());
        let (v0, v1) = (nurb.v_knots()[0], *nurb.v_knots().last().unwrap());
        let third = (v1 - v0) / 3.0;
        let uv_box = [u0, u1, v0 + third, v1 - third];
        // the NURB's normal at the box's middle, against the way out of the sphere
        let at = Point2::new(0.5 * (u0 + u1), 0.5 * (v0 + v1));
        let [p, du, dv, _, _, _] = surface.evaluate_2nd_derivatives(k, at, true, true).unwrap();
        (nurb, uv_box, -p.dot(du.cross(dv)).signum())
    }

    /// A ball of radius 12 rolling inside a radius 5 sphere: both factors `1 - d / 5` are
    /// negative, so their product is positive (a product test alone passes it), and the offset
    /// is the sphere of radius 7 turned inside out. The bound refuses it, and proves 2 toward
    /// the centre and 12 away from it.
    #[test]
    fn a_sphere_s_offset_past_its_centre_is_refused() {
        let mut k = Kernel::default();
        let (nurb, uv_box, inward) = sphere_net(&mut k);
        assert!(nurb_offset_unfolded(&k, &nurb, 2.0 * inward, uv_box).unwrap());
        assert!(nurb_offset_unfolded(&k, &nurb, -12.0 * inward, uv_box).unwrap());
        assert!(!nurb_offset_unfolded(&k, &nurb, 12.0 * inward, uv_box).unwrap());
    }

    /// A non-finite offset, control point or knot is not proved (the enclosures' folds would
    /// drop a NaN).
    #[test]
    fn the_fold_bound_refuses_a_nan() {
        let mut k = Kernel::default();
        let (nurb, uv_box, inward) = sphere_net(&mut k);
        assert!(nurb_offset_unfolded(&k, &nurb, 2.0 * inward, uv_box).unwrap());
        assert!(!nurb_offset_unfolded(&k, &nurb, f64::NAN, uv_box).unwrap());
        let mut net = nurb.cpts();
        net[1][1].x = f64::NAN;
        let (p, q) = nurb.degrees();
        let broken = crate::nurbs::srf_basic::Surface::new(
            net,
            p,
            q,
            nurb.u_knots().to_vec(),
            nurb.v_knots().to_vec(),
        )
        .unwrap();
        assert!(!nurb_offset_unfolded(&k, &broken, 2.0 * inward, uv_box).unwrap());
    }

    /// A rail with a NaN control point gives no pieces, and a piece with one no ball: the
    /// control-point folds (`f64::min`, `f64::max`) would drop it and leave a finite ball.
    #[test]
    fn the_rail_certificate_refuses_a_nan() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let curve = |y: f64| {
            let pw = vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, y, 0.0, NOW),
                CPoint::new(2.0, 0.0, 0.0, NOW),
            ];
            let nl = NlCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
            Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::from_nurb(
                nl, 3, false,
            ))
        };
        let pieces = rail_pieces(&curve(1.0), 0.0, 1.0).unwrap().unwrap();
        assert!(pieces.iter().all(|p| p.ball().is_some()));
        assert!(rail_pieces(&curve(f64::NAN), 0.0, 1.0).unwrap().is_none());
        let piece = RailPiece {
            h: vec![
                [0.0, 0.0, 0.0, 1.0],
                [f64::NAN, 1.0, 0.0, 1.0],
                [2.0, 0.0, 0.0, 1.0],
            ],
            err: 0.0,
            depth: 0,
        };
        assert!(piece.ball().is_none());
    }

    /// Certified lower bound between coaxial analytic circles: proves separation for the #26081
    /// rollover circle (r = 3.8948125, z = 9.77e-9) against the tangent seam circle (r = 3.895,
    /// z = 0) and refuses non-coaxial or tilted circles when their slack exceeds separation.
    #[test]
    fn coaxial_ellipse_distance_lower_bound_certifies_separation() {
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;

        let k = Kernel::default();
        let circle = |origin: Point3, x_dir: Vec3, y_dir: Vec3, radius: f64| -> Curve {
            let frame = Axis2Placement::new(origin, x_dir, y_dir);
            Ellipse::create_canonical_circle(&k, &frame, radius, None, None)
                .unwrap()
                .into()
        };
        let seam = circle(Point3::new(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 3.895);
        let rail = circle(
            Point3::new(0.0, 0.0, 9.7656e-9),
            Vec3::X,
            Vec3::Y,
            3.8948125,
        );
        let lower = coaxial_ellipse_distance_lower_bound(&rail, &seam).unwrap();
        assert!(
            (lower - 0.0001875).abs() < 1e-10,
            "coaxial separation {lower}"
        );
        // Perpendicular circles are not coaxial: no bound returned.
        let perp = circle(Point3::new(0.0, 0.0, 0.0), Vec3::X, Vec3::Z, 3.8948125);
        assert!(coaxial_ellipse_distance_lower_bound(&perp, &seam).is_none());
        // A lateral centre shift larger than radial separation reduces the bound to 0.
        let shifted = circle(Point3::new(0.001, 0.0, 0.0), Vec3::X, Vec3::Y, 3.8948125);
        assert_eq!(
            coaxial_ellipse_distance_lower_bound(&shifted, &seam).unwrap(),
            0.0
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
