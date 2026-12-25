
    use super::{boxed, clears_ray, Box3, Vec3};
    fn xy(x: f64, y: f64) -> Box3 {
        boxed(Vec3::new(x, y, 0.0).to_array())
    }

    #[test]
    fn one_flank_crosses_the_quarter_ray_but_both_clear_the_opposite_cut() {
        let reach = 1e-4;
        let quarter = Vec3::Y;
        let front = Vec3::X;
        let first = [xy(3.0, 3.0), xy(-2.0, 4.0)];
        let other = [xy(5.0, -0.5), xy(4.0, 3.0)];
        assert!(!clears_ray(first, quarter, front, reach));
        assert!(clears_ray(other, quarter, front, reach));
        assert!(clears_ray(first, -front, quarter, reach));
        assert!(clears_ray(other, -front, quarter, reach));
        assert!(!clears_ray(
            [xy(-5.0, 1.0), xy(-4.0, -2.0)],
            -front,
            quarter,
            reach
        ));
    }

    #[test]
    fn the_cut_needs_clearance_beyond_the_zone_at_both_ends() {
        let tolerance = 0.125;
        let cut = Vec3::Y;
        for x in [tolerance / 2.0, tolerance] {
            assert!(!clears_ray(
                [xy(x, 3.0), xy(2.0, 3.0)],
                cut,
                Vec3::X,
                tolerance
            ));
        }
        assert!(clears_ray(
            [xy(2.0 * tolerance, 3.0), xy(2.0, 3.0)],
            cut,
            Vec3::X,
            tolerance
        ));
        assert!(clears_ray(
            [xy(-5.0, -2.0), xy(5.0, -2.0)],
            cut,
            Vec3::X,
            tolerance
        ));
        assert!(!clears_ray(
            [xy(0.0, 3.0), xy(0.0, 5.0)],
            cut,
            Vec3::X,
            tolerance
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
