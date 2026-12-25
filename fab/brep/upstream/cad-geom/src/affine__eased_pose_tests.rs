
    use super::*;

    fn quarter_turn_about_z() -> Matrix {
        [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [5.0, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn the_ends_are_the_two_poses() {
        let to = quarter_turn_about_z();
        assert_eq!(eased_pose(&IDENTITY, &to, [1.0, 2.0, 3.0], 1.0), to);
        let start = eased_pose(&IDENTITY, &to, [1.0, 2.0, 3.0], 0.0);
        for r in 0..4 {
            for c in 0..4 {
                assert!((start[r][c] - IDENTITY[r][c]).abs() < 1e-12, "{start:?}");
            }
        }
    }

    #[test]
    fn the_middle_is_half_the_turn_with_the_centre_on_its_line() {
        let to = quarter_turn_about_z();
        let centre = [1.0, 2.0, 3.0];
        let e = 1.0 - 0.5_f64 * 0.5 * 0.5;
        let m = eased_pose(&IDENTITY, &to, centre, 0.5);
        let angle = e * std::f64::consts::FRAC_PI_2;
        assert!(
            (m[0][0] - crate::det::cos(angle)).abs() < 1e-12
                && (m[0][1] - crate::det::sin(angle)).abs() < 1e-12,
            "{m:?}"
        );
        let (a, b) = (apply_point(&IDENTITY, centre), apply_point(&to, centre));
        let at = apply_point(&m, centre);
        for i in 0..3 {
            assert!((at[i] - (a[i] + (b[i] - a[i]) * e)).abs() < 1e-12, "{at:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
