
    use super::*;

    /// #15108: the corner patch of a rounded box centred on `y = 0`, its pole one ulp-ish off
    /// the normal of its third side's plane. Every point of that side is a quarter turn from
    /// the pole; `angle(p, foot)` on the rounded `foot` gave pi and the patch was refused.
    #[test]
    fn a_pole_normal_to_the_third_side_is_a_quarter_turn_from_it() {
        let a = Vec3::new(0.0, 0.0, 3.0);
        let b = Vec3::new(-3.0, 0.0, 0.0);
        for p in [
            Vec3::new(0.0, 3.000_000_000_000_001_8, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(1e-15, 3.0, -2e-15),
        ] {
            let theta = farthest_from_pole(p, a, b);
            assert!((theta - 0.5 * PI).abs() <= 1e-14, "{p:?}: {theta}");
        }
    }

    /// A pole tilted a resolved amount off the normal: the closed form, pi/2 plus the tilt
    /// (the farthest point on the arc lies away from the tilt).
    #[test]
    fn a_tilted_pole_is_the_tilt_past_a_quarter_turn() {
        let a = Vec3::new(0.0, 0.0, 3.0);
        let b = Vec3::new(-3.0, 0.0, 0.0);
        for t in [1e-9_f64, 1e-6, 1e-3, 0.3] {
            // tilted towards (1, 0, -1): the farthest point is (-1, 0, 1) / sqrt 2, inside the arc
            let p = Vec3::new(
                det::sin(t) / 2f64.sqrt(),
                det::cos(t),
                -det::sin(t) / 2f64.sqrt(),
            ) * 3.0;
            let theta = farthest_from_pole(p, a, b);
            assert!((theta - (0.5 * PI + t)).abs() <= 1e-14, "{t}: {theta}");
        }
    }

    /// Real defects are still caught: a pole on the third side's great circle, across from a
    /// point of the side, is a half turn from it (the patch is refused: not under a half
    /// turn), and a pole whose farthest point is off the arc takes the arc's end.
    #[test]
    fn a_pole_on_the_third_sides_circle_is_still_a_half_turn() {
        let a = Vec3::new(1.0, 0.0, 0.0);
        let b = Vec3::new(0.0, 1.0, 0.0);
        let p = Vec3::new(-1.0, -1.0, 0.0);
        let theta = farthest_from_pole(p, a, b);
        assert!(theta >= PI, "{theta}");
        // its farthest point (1, -1, 0) / sqrt 2 is off the arc: the end a, 3/4 of a half turn
        let q = Vec3::new(-1.0, 1.0, 0.0);
        let theta = farthest_from_pole(q, a, b);
        assert!((theta - 0.75 * PI).abs() <= 1e-15, "{theta}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
