
    use super::*;

    /// The quadratic from (0, 0) to (2, 0) whose middle control point is at (1, `y`).
    fn quadratic(y: f64, weights: Option<&[f64]>) -> Result<Curve> {
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 2,
            control_points: &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, y, 0.0),
                Point3::new(2.0, 0.0, 0.0),
            ],
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights,
            trim: None,
        })
        .map(Curve::from)
    }

    #[test]
    fn a_straight_bspline_is_one_whose_control_points_are_on_its_chord() {
        let tol = 1e-6;
        let segment = |b: f64| {
            Curve::from(
                BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(b, 0.0, 0.0))
                    .unwrap(),
            )
        };
        assert!(straight_bspline(&segment(4.0), tol));
        // a chord no longer than the tolerance is no line
        assert!(!straight_bspline(&segment(0.5 * tol), tol));
        // bowed out by half its middle control point's offset
        assert!(straight_bspline(&quadratic(0.5 * tol, None).unwrap(), tol));
        assert!(!straight_bspline(&quadratic(4.0 * tol, None).unwrap(), tol));
        // rational: on the chord with positive weights; a negative weight is refused by
        // the constructor, or not straight
        // points beside the segment's start, within `tol` of its line and of its extension
        // by `tol` but 0.9 sqrt 2 `tol` from the segment: the curve leaves it by over `tol`
        let mut control = vec![Point3::new(-0.9 * tol, -0.9 * tol, 0.0); 9];
        control[0] = Point3::ZERO;
        control[8] = Point3::new(100.0, 0.0, 0.0);
        let hooked = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 8,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[9, 9],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        assert!(!straight_bspline(&Curve::from(hooked), tol));
        let rational = quadratic(0.0, Some(&[1.0, 2.0, 1.0])).unwrap();
        assert!(straight_bspline(&rational, tol));
        if let Ok(negative) = quadratic(0.0, Some(&[1.0, -0.5, 1.0])) {
            assert!(!straight_bspline(&negative, tol));
        }
    }

    #[test]
    fn quartic_multiplies_bernstein_quadratics() {
        // (1 - t)^2 * t^2 = t^2 - 2t^3 + t^4: Bernstein coefficients [0, 0, 1/6, 0, 0]
        let c = quartic([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(c, [0.0, 0.0, 1.0 / 6.0, 0.0, 0.0]);
        // 1 * 1 = 1
        assert_eq!(quartic([1.0; 3], [1.0; 3]), [1.0; 5]);
    }

    #[test]
    fn seam_point_interpolates_the_conic() {
        let seam = Seam {
            p: Point3::new(0.0, 0.0, 0.0),
            s: Point3::new(1.0, 1.0, 0.0),
            x: Point3::new(2.0, 0.0, 0.0),
            weight: 1.0,
            ..Seam::default()
        };
        assert_eq!(seam_point(&seam, 0.0), seam.p);
        assert_eq!(seam_point(&seam, 1.0), seam.x);
        assert_eq!(seam_point(&seam, 0.5), Point3::new(1.0, 0.5, 0.0));
    }

    #[test]
    fn two_lines_cross_at_their_offset_corner() {
        let n = Vec3::Z;
        let a = Wall {
            start: Point3::new(0.0, 0.0, 0.0),
            dir: Vec3::X,
            offset: Vec3::new(0.0, 1.0, 0.0),
            ..Wall::default()
        };
        let b = Wall {
            start: Point3::new(10.0, 0.0, 0.0),
            dir: Vec3::Y,
            offset: Vec3::new(-1.0, 0.0, 0.0),
            ..Wall::default()
        };
        let x = crossing(&a, &b, 1.0, n, b.start, None);
        assert_eq!(x, Some(Point3::new(9.0, 1.0, 0.0)));
        // parallel lines do not cross
        assert_eq!(crossing(&a, &a, 1.0, n, b.start, None), None);
    }

    /// Two circles touching inside each other, as the arcs of a crescent at its tip: these
    /// centres and radii, as doubles, are exactly 63.6 = 591.6 - 528 apart, touching at
    /// (113.92, 0); `h^2` comes out -2.3e-10. Moved apart by a micrometre, they do not meet.
    #[test]
    fn two_circles_touching_within_rounding_touch() {
        let circle = |x: f64, r: f64| Wall {
            arc: true,
            center: Point3::new(x, 0.0, 0.0),
            axis: Vec3::Z,
            radius: r,
            ..Wall::default()
        };
        let a = circle(-477.68, 591.6);
        let b = circle(-414.08, 528.0);
        let tip = Point3::new(113.92, 0.0, 0.0);
        let x = crossing(&a, &b, 0.0, Vec3::Z, tip, None);
        assert!(x.is_some_and(|x| x.distance(tip) < 1e-9), "{x:?}");
        let c = circle(-414.081, 528.0);
        assert_eq!(crossing(&a, &c, 0.0, Vec3::Z, tip, None), None);
    }

    /// Two large circles touching inside each other, radii 1e8 and 1e8 - 1 with centres 1
    /// apart: `ra^2 - rb^2` rounds by 1, which put the touching point half a unit off both.
    #[test]
    fn two_large_circles_touching_inside_touch_where_they_do() {
        let circle = |x: f64, r: f64| Wall {
            arc: true,
            center: Point3::new(x, 0.0, 0.0),
            axis: Vec3::Z,
            radius: r,
            ..Wall::default()
        };
        let tip = Point3::new(1e8, 0.0, 0.0);
        let x = crossing(
            &circle(0.0, 1e8),
            &circle(1.0, 99_999_999.0),
            0.0,
            Vec3::Z,
            tip,
            None,
        );
        assert!(x.is_some_and(|x| x.distance(tip) < 1e-6), "{x:?}");
    }

    /// A line starting 1e8 from a circle of radius 1: `(d.w)^2` and `w.w` are 1e16 and round
    /// by units, so the discriminant's bound did not prove that the line y = 2 misses the
    /// circle (it touched at (0, 2), a radius off); its foot from the centre does.
    #[test]
    fn a_line_far_from_its_start_misses_a_circle_it_misses() {
        let circle = Wall {
            arc: true,
            axis: Vec3::Z,
            radius: 1.0,
            ..Wall::default()
        };
        let line = |y: f64| Wall {
            start: Point3::new(1e8, y, 0.0),
            dir: Vec3::X,
            ..Wall::default()
        };
        assert_eq!(
            crossing(&line(2.0), &circle, 0.0, Vec3::Z, Point3::ZERO, None),
            None
        );
    }

    /// A line touching a circle, as at the issue's lower horn's tip (the line from (406, s.y)
    /// to the circle's point t = (c + r, 0), leaning 1.6e-8 off x = 406): the discriminant
    /// `(d.w)^2 - (w.w - r^2)` came out -2.2e-11, the foot's `|q| - r` 0, and they meet at the
    /// line's foot from the centre, 5.3e-8 from t (the line
    /// crosses the circle at t and 1.1e-7 above it). Moved a micrometre off the circle, they do
    /// not meet.
    #[test]
    fn a_line_touching_a_circle_within_rounding_touches_it() {
        let c = Point3::new(-340.614_824_473_321_73, 0.0, 0.0);
        let r = 746.614_824_457_444_7;
        let t = Point3::new(405.999_999_984_122_95, 0.0, 0.0);
        let circle = Wall {
            arc: true,
            center: c,
            axis: Vec3::Z,
            radius: r,
            ..Wall::default()
        };
        let line = |x: f64| {
            let start = Point3::new(x, -223.013_212_796_215_44, 0.0);
            Wall {
                start,
                dir: (Point3::new(x - 406.0 + t.x, 0.0, 0.0) - start)
                    .unitize()
                    .unwrap_or(Vec3::Y),
                ..Wall::default()
            }
        };
        let x = crossing(&line(406.0), &circle, 0.0, Vec3::Z, t, None);
        assert!(x.is_some_and(|x| x.distance(t) < 1e-7), "{x:?}");
        assert_eq!(
            crossing(&line(406.001), &circle, 0.0, Vec3::Z, t, None),
            None
        );
    }

    #[test]
    fn has_corner_empty_composite_does_not_panic() {
        let k = Kernel::default();
        let empty = CompositeCurve::new(3);
        assert!(!has_corner(&k, &empty, Vec3::Z));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
