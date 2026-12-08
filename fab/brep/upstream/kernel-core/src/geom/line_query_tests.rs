
    use super::*;

    /// Two skew lines come closest where their common perpendicular meets them; a line crosses a
    /// plane where its distance along the normal is spent; parallel lines, a line along a plane
    /// and a zero direction have no answer.
    #[test]
    fn lines_meet_where_the_solves_say() {
        let v = Vec3::new;
        assert_eq!(
            closest_params(v(0.0, 0.0, 0.0), Vec3::X, v(2.0, 3.0, 1.0), Vec3::Y),
            Some((2.0, -3.0))
        );
        assert_eq!(
            closest_params(
                v(0.0, 0.0, 0.0),
                Vec3::X,
                v(0.0, 1.0, 0.0),
                v(2.0, 0.0, 0.0)
            ),
            None
        );
        assert_eq!(
            plane_crossing(
                v(0.0, 0.0, 0.0),
                v(0.0, 0.0, 2.0),
                v(5.0, 5.0, 3.0),
                Vec3::Z
            ),
            Some(1.5)
        );
        assert_eq!(
            plane_crossing(v(0.0, 0.0, 0.0), Vec3::X, v(0.0, 0.0, 3.0), Vec3::Z),
            None
        );
        assert_eq!(
            plane_crossing(v(0.0, 0.0, 0.0), Vec3::ZERO, v(0.0, 0.0, 3.0), Vec3::Z),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
