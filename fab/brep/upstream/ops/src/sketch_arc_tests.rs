
    use super::*;

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn directions_are_unit_and_refuse_coincident_points() {
        assert_eq!(unit_between([1.0, 1.0], [4.0, 1.0]), Some([1.0, 0.0]));
        assert_eq!(
            left_normal_between([0.0, 0.0], [0.0, 2.0]),
            Some([-1.0, 0.0])
        );
        assert_eq!(unit_between([1.0, 1.0], [1.0, 1.0]), None);
        assert_eq!(left_normal_between([0.0, 0.0], [f64::NAN, 1.0]), None);
    }

    #[test]
    fn the_circle_through_three_points_has_their_centre_and_the_sweep_through_the_third() {
        assert_eq!(
            circumcentre([1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]),
            Some([0.0, 0.0])
        );
        assert_eq!(circumcentre([0.0, 0.0], [1.0, 1.0], [2.0, 2.0]), None);
        let side = std::f64::consts::FRAC_1_SQRT_2;
        // Quarter of the unit circle from (1, 0) to (0, 1): the third point on the far side
        // makes the long arc, on the near side the quarter.
        let (centre, r, sweep) = three_point_circle([1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]).unwrap();
        assert!(near(centre, [0.0, 0.0]) && (r - 1.0).abs() < 1e-9);
        assert!((sweep - 1.5 * core::f64::consts::PI).abs() < 1e-9);
        let (_, _, near_sweep) = three_point_circle([1.0, 0.0], [0.0, 1.0], [side, side]).unwrap();
        assert!((near_sweep - 0.5 * core::f64::consts::PI).abs() < 1e-9);
        assert_eq!(three_point_circle([0.0, 0.0], [1.0, 0.0], [2.0, 0.0]), None);
    }

    #[test]
    fn a_radius_or_a_sweep_gives_the_third_point_nearest_the_cursor() {
        let (s, e) = ([1.0, 0.0], [-1.0, 0.0]);
        // A half circle: its middle is on the cursor's side of the chord.
        let by_sweep =
            arc_third_point(s, e, [0.0, 5.0], None, Some(core::f64::consts::PI)).unwrap();
        assert!(near(by_sweep, [0.0, 1.0]));
        let below = arc_third_point(s, e, [0.0, -5.0], None, Some(core::f64::consts::PI)).unwrap();
        assert!(near(below, [0.0, -1.0]));
        let by_radius = arc_third_point(s, e, [0.0, 5.0], Some(1.0), None).unwrap();
        assert!(near(by_radius, [0.0, 1.0]));
        // The sweep wins when both are typed.
        let both =
            arc_third_point(s, e, [0.0, 5.0], Some(9.0), Some(core::f64::consts::PI)).unwrap();
        assert!(near(both, [0.0, 1.0]));
        assert_eq!(arc_third_point(s, e, [0.0, 5.0], Some(0.5), None), None);
        assert_eq!(arc_third_point(s, e, [0.0, 5.0], None, Some(0.0)), None);
        assert_eq!(arc_third_point(s, e, [0.0, 5.0], None, None), None);
        assert_eq!(arc_third_point(s, s, [0.0, 5.0], Some(1.0), None), None);
    }

    #[test]
    fn the_tangent_arc_touches_the_direction_at_its_start() {
        // The circle through (0, 0) and (0, 2) that touches the x axis at the origin.
        let (centre, r) = tangent_arc_centre([0.0, 0.0], [0.0, 2.0], [1.0, 0.0]).unwrap();
        assert!(near(centre, [0.0, 1.0]) && (r - 1.0).abs() < 1e-9);
        // Along the chord there is none, nor for coincident points.
        assert_eq!(tangent_arc_centre([0.0, 0.0], [5.0, 0.0], [1.0, 0.0]), None);
        assert_eq!(tangent_arc_centre([0.0, 0.0], [0.0, 0.0], [1.0, 0.0]), None);
    }

    #[test]
    fn the_bisector_centre_is_the_nearest_point_of_the_chord_s_bisector() {
        assert_eq!(
            bisector_centre([-1.0, 0.0], [1.0, 0.0], [3.0, 4.0]),
            Some([0.0, 4.0])
        );
        assert_eq!(bisector_centre([1.0, 1.0], [1.0, 1.0], [3.0, 4.0]), None);
    }

    #[test]
    fn a_direction_is_square_to_a_radius_when_across_it() {
        assert!(is_square_to_radius([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]));
        assert!(!is_square_to_radius([0.0, 0.0], [1.0, 0.0], [1.0, 0.0]));
        assert!(!is_square_to_radius([1.0, 0.0], [1.0, 0.0], [0.0, 1.0]));
    }

    #[test]
    fn a_point_is_on_a_line_within_the_tolerance_of_it() {
        // The line through (1, 1) along (3, 4), a length 5 direction: (4, 5) is on it, and the
        // points 0.01 to its side of it are 0.01 off whichever way the direction is given.
        let (o, d) = ([1.0, 1.0], [3.0, 4.0]);
        assert!(on_line([4.0, 5.0], o, d, 1e-9));
        assert!(on_line([4.0, 5.0], o, [-0.6, -0.8], 1e-9));
        assert!(!on_line([4.008, 4.994], o, d, 0.009));
        assert!(on_line([4.008, 4.994], o, d, 0.011));
        assert!(on_line([-1.992, -3.006], o, d, 0.011));
        // A direction of no length gives no line.
        assert!(!on_line(o, o, [0.0, 0.0], 1.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
