
    use super::*;

    #[test]
    fn a_junction_line_starts_at_the_deeper_tangent_line_and_ends_at_the_nearer_far_edge() {
        let axis = junction_axis(Vec2::new(0.0, 1.0), Vec2::new(0.0, 4.0)).unwrap();
        assert_eq!(axis, Vec2::new(0.0, 1.0));
        assert_eq!(junction_axis(Vec2::ZERO, Vec2::ZERO), None);
        let near = [Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0)];
        let (origin, reach) = junction_line(near, [10.0, 6.0], axis);
        assert_eq!((origin, reach), (Vec2::new(0.0, -1.0), 7.0));
    }

    #[test]
    fn a_flange_reaches_as_far_as_its_corners_on_the_line() {
        let outline = [
            Vec2::new(2.0, 0.0),
            Vec2::new(2.0, 5.0),
            Vec2::new(3.0, 9.0),
        ];
        let (x, y) = (Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0));
        let shift = |v: Vec2| v + Vec2::new(0.0, 1.0);
        let corner = Vec2::new(2.0, 0.0);
        assert_eq!(flange_reach(outline, corner, x, shift, y), Some(6.0));
        assert_eq!(flange_reach(outline, Vec2::ZERO, x, shift, y), None);
    }

    #[test]
    fn the_room_behind_an_origin_is_its_deepest_point() {
        let outline = [Vec2::new(0.0, -4.0), Vec2::new(1.0, 2.0)];
        let axis = Vec2::new(0.0, 1.0);
        assert_eq!(room_behind(&outline, Vec2::new(0.0, -1.0), axis), 3.0);
    }

    #[test]
    fn a_slit_strip_runs_a_width_past_its_far_end() {
        let corners = slit_strip(Vec2::ZERO, Vec2::new(2.0, 0.0), 0.5).unwrap();
        assert_eq!(
            corners,
            [
                Vec2::new(0.0, 0.25),
                Vec2::new(2.5, 0.25),
                Vec2::new(2.5, -0.25),
                Vec2::new(0.0, -0.25),
            ]
        );
        assert_eq!(slit_strip(Vec2::ZERO, Vec2::ZERO, 0.5), None);
    }

    #[test]
    fn junction_slit_extends_in_both_directions() {
        // Along +Y from (2, 3), depth 2 ends at y=1 and reach 4 ends at y=7.
        assert_eq!(
            junction_slit(Vec2::new(2.0, 3.0), Vec2::new(0.0, 1.0), 4.0, 2.0),
            [Vec2::new(2.0, 1.0), Vec2::new(2.0, 7.0)]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
