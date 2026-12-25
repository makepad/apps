
    use super::*;

    /// The most `outside` · sin a and `neutral` · a get ahead of the side, by going round the bend
    /// in small steps.
    fn stepped(angle: f64, sharp: f64, neutral: f64, outside: f64) -> f64 {
        const STEPS: usize = 40_000;
        (0..=STEPS).fold(0.0, |most, i| {
            let a = angle * i as f64 / STEPS as f64;
            let side = if a <= angle / 2.0 {
                sharp * a.det_tan()
            } else {
                2.0 * sharp * (angle / 2.0).det_tan() - sharp * (angle - a).det_tan()
            };
            f64::max(most, (outside * a.det_sin()).max(neutral * a) - side)
        })
    }

    #[test]
    fn it_is_the_most_found_by_stepping_round_the_bend() {
        for degrees in [
            5.0, 30.0, 45.0, 60.0, 65.0, 70.0, 74.0, 76.0, 90.0, 105.0, 120.0, 150.0, 175.0_f64,
        ] {
            for (radius, thickness) in [(0.1, 2.0), (1.0, 2.0), (2.0, 2.0), (4.0, 2.0), (20.0, 1.0)]
            {
                for k in [0.0, 0.33, 0.44, 0.5, 1.0] {
                    for sharp in [radius, radius + thickness] {
                        let (angle, neutral, outside) = (
                            degrees.to_radians(),
                            radius + k * thickness,
                            radius + thickness,
                        );
                        let (got, want) = (
                            ahead_of_side(angle, sharp, neutral, outside),
                            stepped(angle, sharp, neutral, outside),
                        );
                        let case = format!(
                            "{degrees} degrees, R {radius}, T {thickness}, K {k}, sharp {sharp}"
                        );
                        assert!(
                            got >= want - 1e-12 && got - want < 1e-6 * outside,
                            "{case}: {got}, stepped {want}"
                        );
                    }
                }
            }
        }
    }

    /// By hand. Up to the sharp, outside · sin a - sharp · tan a is most where cos³ a = sharp /
    /// outside, and is (outside^⅔ - sharp^⅔)^1.5 there (an astroid's tangent): 0.900393 for 4 and
    /// 2. At 45 degrees that lies past the sharp, and the most is at the wall: 4 sin 45° less
    /// 4 tan 22.5°. A bend toward the material is never ahead, as its sharp lies on its outside.
    #[test]
    fn its_tops_are_the_ones_worked_by_hand() {
        let astroid = (4.0_f64.det_powf(2.0 / 3.0) - 2.0_f64.det_powf(2.0 / 3.0)).det_powf(1.5);
        assert!(
            (ahead_of_side(FRAC_PI_2, 2.0, 3.0, 4.0) - astroid).abs() < 1e-12
                && (astroid - 0.900_393).abs() < 1e-6
        );
        let (sin, tan) = (0.5_f64.sqrt(), 2.0_f64.sqrt() - 1.0);
        assert!(
            (ahead_of_side(FRAC_PI_2 / 2.0, 2.0, 3.0, 4.0) - (4.0 * sin - 4.0 * tan)).abs() < 1e-12
        );
        assert_eq!(ahead_of_side(FRAC_PI_2, 4.0, 3.0, 4.0), 0.0);
    }

    #[test]
    fn nothing_is_ahead_where_there_is_no_bend_or_no_sharp() {
        for angle in [0.0, -1.0, PI, 4.0, f64::NAN, f64::INFINITY] {
            assert_eq!(ahead_of_side(angle, 1.0, 1.5, 2.0), 0.0, "{angle}");
        }
        assert_eq!(ahead_of_side(1.0, f64::NAN, 1.5, 2.0), 0.0);
        assert_eq!(ahead_of_side(1.0, 1.0, f64::INFINITY, 2.0), 0.0);
        assert_eq!(ahead_of_side(1.0, -1.0, 1.5, 2.0), 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
