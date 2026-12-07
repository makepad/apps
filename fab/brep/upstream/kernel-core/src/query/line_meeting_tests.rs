
    use super::*;
    use crate::Point2;

    fn hit(parameter: f64) -> FaceLineHit {
        FaceLineHit {
            parameter,
            uv: Point2::new(0.0, 0.0),
            point: Point3::new(0.0, 0.0, parameter),
        }
    }

    #[test]
    fn the_nearest_hit_wins_and_a_tie_goes_ahead() {
        assert_eq!(nearest_line_hit(&[], 1e-9), None);
        let nearest = nearest_line_hit(&[hit(-3.0), hit(2.0), hit(9.0)], 1e-9);
        assert_eq!(nearest.map(|h| h.parameter), Some(2.0));
        let tied = nearest_line_hit(&[hit(-2.0), hit(2.0)], 1e-9);
        assert_eq!(tied.map(|h| h.parameter), Some(2.0));
    }

    #[test]
    fn a_meeting_ahead_or_behind_is_chosen_by_distance() {
        assert_eq!(nearer_line_meeting(Some(3.0), Some(2.0)), Some(-2.0));
        assert_eq!(nearer_line_meeting(Some(2.0), Some(2.0)), Some(2.0));
        assert_eq!(nearer_line_meeting(None, Some(4.0)), Some(-4.0));
        assert_eq!(nearer_line_meeting(None, None), None);
    }

    #[test]
    fn directions_points_and_distances_across_a_surface() {
        assert_eq!(
            line_unit_direction(Vec3::new(0.0, 0.0, 5.0)),
            Some(Vec3::new(0.0, 0.0, 1.0))
        );
        assert_eq!(line_unit_direction(Vec3::new(0.0, 0.0, 0.0)), None);
        assert_eq!(line_unit_direction(Vec3::new(f64::NAN, 0.0, 1.0)), None);
        let p = point_along_line(Point3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 0.0, 1.0), -2.0);
        assert_eq!(p, Point3::new(1.0, 2.0, 1.0));
        let across = distance_across_surface(
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(3.0, 0.0, 3.0),
        );
        assert!((across - 2.0).abs() < 1e-12, "{across}");
        let o = Point3::new(0.0, 0.0, 0.0);
        let plain = distance_across_surface(o, o, Point3::new(3.0, 4.0, 0.0));
        assert!((plain - 5.0).abs() < 1e-12, "{plain}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
