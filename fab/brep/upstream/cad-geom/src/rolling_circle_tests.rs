
    use super::*;
    use crate::det::DetMath;

    /// The point at `rad` from the origin at `deg` degrees; a negative `rad` is on the far side.
    fn polar(rad: f64, deg: f64) -> [f64; 2] {
        let (s, c) = deg.to_radians().det_sin_cos();
        [rad * c, rad * s]
    }

    /// A circle of radius `r` rolled outside a circle of radius 20, its centre on the circle of
    /// radius 20 + r: every traced point is on the circle of radius 20, `r` from its own centre and
    /// farther from every other (no point is nearer a circle of radius 20 + r than the difference
    /// of the radii). Nothing is cut, whatever `r`.
    #[test]
    fn a_circle_rolled_round_a_circle_cuts_nothing() {
        let params: Vec<f64> = (0..72).map(|k| f64::from(k) * 5.0).collect();
        for r in [0.5, 5.0, 50.0] {
            let cut = rolling_circle_cut(
                &|t| Some(polar(20.0 + r, t)),
                &|t| Some(polar(20.0, t)),
                360.0,
                &params,
                r,
                1e-9,
            );
            assert_eq!(cut, None, "r = {r}");
        }
    }

    /// A circle of radius r whose centre runs round a circle of radius R = 2, touching on the
    /// side toward the middle: the traced point is at radius R - r. With r = 1.5 that is 0.5 out
    /// on the centre's own side, and the nearest centre to it is its own, 2 - 0.5 = 1.5 = r away:
    /// nothing is cut. With r = 3 it is r - R = 1 out on the far side, and the centre opposite it,
    /// half a turn on, is 2 - 1 = 1 away, nearer than the circle's 3: cut, with clearance 1.
    #[test]
    fn a_circle_wider_than_its_path_cuts_the_far_side() {
        let params: Vec<f64> = (0..72).map(|k| f64::from(k) * 5.0).collect();
        let narrow = rolling_circle_cut(
            &|t| Some(polar(2.0, t)),
            &|t| Some(polar(0.5, t)),
            360.0,
            &params,
            1.5,
            1e-9,
        );
        assert_eq!(narrow, None);
        let cut = rolling_circle_cut(
            &|t| Some(polar(2.0, t)),
            &|t| Some(polar(-1.0, t)),
            360.0,
            &params,
            3.0,
            1e-9,
        );
        let cut =
            cut.expect("a circle of radius 3 rolled inside a circle of radius 2 cuts across it");
        assert!((cut.clearance - 1.0).abs() < 1e-9, "{cut:?}");
        // The distance is flat at its least (1 + d²), so the angle is found only to about the
        // square root of a double's resolution: half a turn apart to 1e-4 degrees.
        let apart = (cut.centre_at - cut.contact_at).rem_euclid(360.0);
        assert!((apart - 180.0).abs() < 1e-4, "{cut:?}");
    }

    /// Fewer than three samples, or a point the path does not give, give no answer: also a point
    /// missing only between the samples, where the narrowing looks (the cutting circle of radius 3
    /// above, its path given only at the samples).
    #[test]
    fn fewer_than_three_samples_or_a_missing_point_give_none() {
        let params: Vec<f64> = (0..72).map(|k| f64::from(k) * 5.0).collect();
        let at_samples = |t: f64| (t.rem_euclid(5.0) == 0.0).then(|| polar(2.0, t));
        let between = rolling_circle_cut(
            &at_samples,
            &|t| Some(polar(-1.0, t)),
            360.0,
            &params,
            3.0,
            1e-9,
        );
        assert_eq!(between, None);
        let at = |t: f64| Some([t, 0.0]);
        assert_eq!(
            rolling_circle_cut(&at, &at, 1.0, &[0.0, 0.5], 1.0, 0.0),
            None
        );
        let missing = |t: f64| (t < 0.5).then_some([t, 0.0]);
        assert_eq!(
            rolling_circle_cut(&missing, &at, 1.0, &[0.0, 0.3, 0.6], 1.0, 0.0),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
