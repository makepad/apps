
    use super::points_meet;
    use crate::math::Point3;

    const O: Point3 = Point3::new(0.0, 0.0, 0.0);

    #[test]
    fn points_meet_up_to_the_sum_of_their_tolerances_and_not_past_it() {
        // 3-4-5: the distance is exactly 5.
        let b = Point3::new(3.0, 4.0, 0.0);
        assert_eq!(points_meet(O, 2.0, b, 3.0), Some(8.0));
        assert_eq!(points_meet(O, 6.0, b, 0.0), Some(6.0));
        assert_eq!(points_meet(O, 5.0, b, 0.0), Some(5.0));
        // The next tolerance below 5 is short of the distance.
        assert_eq!(
            points_meet(O, f64::from_bits(5.0f64.to_bits() - 1), b, 0.0),
            None
        );
        assert_eq!(
            points_meet(O, 0.0, b, f64::from_bits(5.0f64.to_bits() - 1)),
            None
        );
        // One point: the larger tolerance.
        assert_eq!(points_meet(b, 0.0, b, 0.0), Some(0.0));
        assert_eq!(points_meet(b, 1e-7, b, 2e-7), Some(2e-7));
        // 1.5e-7 apart at 1e-7 each: one point, its ball reaching past the other's.
        let near = Point3::new(1.5e-7, 0.0, 0.0);
        let t = points_meet(O, 1e-7, near, 1e-7).unwrap_or(f64::NAN);
        assert!((t - 2.5e-7).abs() < 1e-20, "{t}");
        assert_eq!(
            points_meet(O, 1e-7, Point3::new(2.1e-7, 0.0, 0.0), 1e-7),
            None
        );
    }

    #[test]
    fn a_point_or_tolerance_that_is_not_a_number_never_meets() {
        assert_eq!(points_meet(O, f64::NAN, O, 1.0), None);
        assert_eq!(points_meet(O, 1.0, O, f64::INFINITY), None);
        assert_eq!(points_meet(O, -1.0, O, 2.0), None);
        assert_eq!(
            points_meet(Point3::new(f64::NAN, 0.0, 0.0), 1.0, O, 1.0),
            None
        );
        assert_eq!(
            points_meet(Point3::new(f64::INFINITY, 0.0, 0.0), 1.0, O, 1.0),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
