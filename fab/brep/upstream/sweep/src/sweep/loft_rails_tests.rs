
    use super::*;

    #[test]
    fn a_relative_tolerance_is_its_fraction_of_the_size_at_least_the_floor() {
        assert!((Tolerance::Relative(1e-4).resolve(40.0) - 4e-3).abs() < 1e-15);
        assert_eq!(
            Tolerance::Relative(1e-4).resolve(1e-3),
            RELATIVE_TOLERANCE_FLOOR
        );
        assert_eq!(Tolerance::Absolute(0.5).resolve(1e6), 0.5);
        assert!(!Tolerance::Relative(f64::NAN).is_valid());
        assert!(!Tolerance::Absolute(0.0).is_valid());
    }

    #[test]
    fn a_polyline_keeps_its_points_in_order_as_a_degree_one_curve() {
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 2.0, 0.0),
        ];
        let c = polyline(&pts).unwrap();
        let plain = Plain::of(&c).unwrap();
        assert_eq!(plain.degree, 1);
        assert_eq!(plain.points, pts);
        assert_eq!(plain.knots.len(), pts.len() + 2);
        assert!(plain.weights.is_none());
        assert!(polyline(&pts[..1]).is_err());
    }

    #[test]
    fn collinear_points_are_the_straight_ones() {
        let line = [
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(5.0, 5.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
        ];
        assert!(collinear(&line));
        let bent = [line[0], Point3::new(10.0, 10.0, 0.0), line[2]];
        assert!(!collinear(&bent));
    }

    #[test]
    fn arc_nurbs_builds_exact_rational_quadratic_arcs() {
        let (knots, ctrl) = arc_nurbs(
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap();
        assert_eq!(knots, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(ctrl.len(), 3);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        assert!((ctrl[0][0] - 10.0).abs() < 1e-12 && ctrl[0][1].abs() < 1e-12);
        assert!((ctrl[1][3] - w).abs() < 1e-12);
        assert!((ctrl[1][0] / w - 10.0).abs() < 1e-12 && (ctrl[1][1] / w - 10.0).abs() < 1e-12);
        assert!(ctrl[2][0].abs() < 1e-12 && (ctrl[2][1] - 10.0).abs() < 1e-12);

        let (k2, c2) = arc_nurbs(
            Point3::new(5.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::Z,
            std::f64::consts::PI,
        )
        .unwrap();
        assert_eq!(c2.len(), 5);
        assert_eq!(k2.len(), 8);

        assert!(arc_nurbs(Point3::ZERO, Point3::ZERO, Vec3::Z, 1.0).is_err());
        assert!(arc_nurbs(Point3::new(1.0, 0.0, 0.0), Point3::ZERO, Vec3::ZERO, 1.0).is_err());
        assert!(arc_nurbs(Point3::new(1.0, 0.0, 0.0), Point3::ZERO, Vec3::X, 1.0).is_err());
        assert!(arc_nurbs(Point3::new(1.0, 0.0, 0.0), Point3::ZERO, Vec3::Z, 0.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
