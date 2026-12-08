
    use super::*;

    #[test]
    fn a_wave_that_peaks_inside_its_span_is_boxed_at_the_peak() {
        // y = 2 + 3 cos(x / 10) over a whole turn's middle: peak 5 at x = 0, trough -1 at x = 10 pi.
        let b = wave_bounds(-10.0, 10.0, 10.0, 2.0, 3.0, 0.0);
        assert_eq!(b[0], -10.0);
        assert_eq!(b[1], 10.0);
        assert!((b[3] - 5.0).abs() < 1e-12);
        assert!(b[2] > 2.0 && b[2] < 5.0);
    }

    #[test]
    fn the_height_line_and_circle_helpers_follow_the_axis() {
        let (z, x, y, o) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]);
        assert_eq!(height_along([0.0, 2.0, 5.0], o, z), 5.0);
        assert_eq!(
            line_along_axis([1.0, 1.0, 0.0], [1.0, 1.0, 4.0], z, 1e-9),
            Ok(true)
        );
        assert_eq!(
            line_along_axis([1.0, 1.0, 0.0], [2.0, 1.0, 4.0], z, 1e-9),
            Ok(false)
        );
        assert!(circle_round_axis([0.0, 0.0, 3.0], x, y, 2.0, o, z, 2.0));
        assert!(!circle_round_axis([1.0, 0.0, 3.0], x, y, 2.0, o, z, 2.0));
    }

    #[test]
    fn a_slanted_circle_cut_unrolls_to_a_cosine() {
        // The cut of a plane tilted 45 degrees about y across a wall of radius 2 on the z axis:
        // an ellipse with radii (2 sqrt 2, 2) in the plane, centred on the axis.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let got = ellipse_on_wall(
            [0.0, 0.0, 1.0],
            [s, 0.0, s],
            [0.0, 1.0, 0.0],
            [2.0 * 2f64.sqrt(), 2.0],
            [0.0; 3],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            2.0,
        )
        .unwrap();
        // y = 1 + 2 cos(phi): at phi = 0 the plane z = x + 1 reaches x = 2, z = 3.
        assert!(
            (got[0] - 1.0).abs() < 1e-12 && (got[1] - 2.0).abs() < 1e-12 && got[2].abs() < 1e-12
        );
        // A circle the wall does not hold is refused.
        assert!(ellipse_on_wall(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [3.0, 2.0],
            [0.0; 3],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            2.0
        )
        .is_none());
    }

    #[test]
    fn hostile_numbers_are_refused_not_answered() {
        let (z, x, y, o) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]);
        let s = std::f64::consts::SQRT_2;
        for r in [f64::NAN, f64::INFINITY, 0.0, -2.0] {
            assert!(
                ellipse_on_wall(o, [s, 0.0, 0.0], [0.0, s, 0.0], [2.0, 2.0], o, z, x, y, r)
                    .is_none()
            );
        }
        // A wall of no radius has no unrolling: the box holds the cosine at any phase.
        let b = wave_bounds(-1.0, 1.0, 0.0, 0.0, 1.0, 0.0);
        assert_eq!(b, [-1.0, 1.0, -1.0, 1.0]);
        assert!(wave_bounds(-1.0, 1.0, f64::NAN, 0.0, 1.0, 0.0)
            .iter()
            .all(|v| v.is_finite()));
        // A zero or non-finite axis is no direction.
        assert!(line_along_axis(o, [5.0, 0.0, 3.0], [0.0; 3], 1e-9).is_err());
        assert!(line_along_axis(o, [5.0, 0.0, 3.0], [f64::NAN, 0.0, 1.0], 1e-9).is_err());
        // A circle of another radius than the wall's, or tilted, is not the wall's circle.
        assert!(!circle_round_axis([0.0, 0.0, 3.0], x, y, 5.0, o, z, 2.0));
        let t = std::f64::consts::FRAC_1_SQRT_2;
        assert!(!circle_round_axis(
            [0.0, 0.0, 3.0],
            x,
            [0.0, t, t],
            2.0,
            o,
            z,
            2.0
        ));
        // A frame longer than one is judged by its direction, not its length.
        assert!(circle_round_axis(
            [0.0, 0.0, 3.0],
            [5.0, 0.0, 0.0],
            [0.0, 5.0, 0.0],
            2.0,
            o,
            z,
            2.0
        ));
        assert!(!circle_round_axis(
            [0.0, 0.0, 3.0],
            [5.0, 0.0, 0.0],
            [0.0, 3.0, 4.0],
            2.0,
            o,
            z,
            2.0
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
