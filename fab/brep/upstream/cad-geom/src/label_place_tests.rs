
    use super::*;

    /// A spot 2 along +x, 3 along +y and 1 at 45 degrees; a direction read back by [`direction`]
    /// gives the same spot through [`polar`] (#29994: the Dimension tool's candidate spots).
    #[test]
    fn polar_spots_and_directions_agree() {
        let close = |a: Vec2, b: Vec2| (a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12;
        assert!(close(polar(0.0, 2.0), Vec2::new(2.0, 0.0)));
        assert!(close(
            polar(core::f64::consts::FRAC_PI_2, 3.0),
            Vec2::new(0.0, 3.0)
        ));
        let h = core::f64::consts::FRAC_1_SQRT_2;
        assert!(close(
            polar(core::f64::consts::FRAC_PI_4, 1.0),
            Vec2::new(h, h)
        ));
        for d in [
            Vec2::new(1.0, 2.0),
            Vec2::new(-3.0, 0.5),
            Vec2::new(0.0, -1.0),
        ] {
            let length = (d.x * d.x + d.y * d.y).sqrt();
            assert!(close(polar(direction(d), length), d), "{d:?}");
        }
    }

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    /// The middle of a 90 degree angle from +x is its own; a spot near either side, outside it,
    /// at the vertex or not finite is not (#29994).
    #[test]
    fn a_spot_is_in_the_sector_middle_only_well_inside_the_angle() {
        let quarter = core::f64::consts::FRAC_PI_2;
        assert!(in_sector_middle(v(1.0, 0.0), quarter, v(1.0, 1.0)));
        assert!(
            !in_sector_middle(v(1.0, 0.0), quarter, v(1.0, 0.05)),
            "by the start side"
        );
        assert!(
            !in_sector_middle(v(1.0, 0.0), quarter, v(0.05, 1.0)),
            "by the end side"
        );
        assert!(
            !in_sector_middle(v(1.0, 0.0), quarter, v(-1.0, -1.0)),
            "the reflex angle"
        );
        assert!(
            !in_sector_middle(v(1.0, 0.0), quarter, v(0.0, 0.0)),
            "the vertex"
        );
        assert!(
            !in_sector_middle(v(1.0, 0.0), quarter, v(f64::NAN, 1.0)),
            "not finite"
        );
        // an angle starting past the x axis, its middle across it
        assert!(in_sector_middle(v(1.0, -1.0), quarter, v(1.0, 0.0)));
    }

    /// A point ahead of the centre toward the end is on the end's side; one behind or square
    /// to it is not (#29994).
    #[test]
    fn a_point_is_on_the_end_side_only_ahead_of_the_centre() {
        let (centre, end) = (v(2.0, 1.0), v(6.0, 1.0));
        assert!(on_end_side(centre, end, v(3.0, 5.0)));
        assert!(!on_end_side(centre, end, v(1.0, -5.0)));
        assert!(!on_end_side(centre, end, v(2.0, 9.0)), "square to it");
    }

    /// An arrowhead pointing left from a shaft along +x has its sides 9 back along the shaft
    /// and 3 to either side; a shaft of no length leaves both on the tip.
    #[test]
    fn an_arrowheads_sides_run_back_along_the_shaft_and_out_to_each_side() {
        let [a, b] = arrowhead_sides(v(1.0, 2.0), v(21.0, 2.0), 9.0, 3.0);
        assert_eq!((a[0], b[0]), (v(1.0, 2.0), v(1.0, 2.0)));
        let mut ends = [a[1], b[1]].map(|p| (p.x, p.y));
        ends.sort_by(|p, q| p.1.total_cmp(&q.1));
        assert_eq!(ends, [(10.0, -1.0), (10.0, 5.0)]);
        assert_eq!(
            arrowhead_sides(v(1.0, 2.0), v(1.0, 2.0), 9.0, 3.0),
            [[v(1.0, 2.0); 2]; 2]
        );
    }

    /// Crossing segments meet; parallel and apart ones do not; an end on the other segment and a
    /// shared end count as meeting, as a label touching a line is not clear of it.
    #[test]
    fn segments_meet_when_they_cross_or_touch() {
        assert!(segments_meet(
            v(0.0, 0.0),
            v(10.0, 10.0),
            v(0.0, 10.0),
            v(10.0, 0.0)
        ));
        assert!(!segments_meet(
            v(0.0, 0.0),
            v(10.0, 0.0),
            v(0.0, 1.0),
            v(10.0, 1.0)
        ));
        assert!(
            !segments_meet(v(0.0, 0.0), v(4.0, 0.0), v(5.0, -1.0), v(5.0, 1.0)),
            "short of the other"
        );
        assert!(
            segments_meet(v(0.0, 0.0), v(5.0, 0.0), v(5.0, -1.0), v(5.0, 1.0)),
            "an end on the other"
        );
        assert!(
            segments_meet(v(0.0, 0.0), v(5.0, 5.0), v(5.0, 5.0), v(9.0, 0.0)),
            "a shared end"
        );
        assert!(
            !segments_meet(v(0.0, 0.0), v(2.0, 0.0), v(3.0, 0.0), v(5.0, 0.0)),
            "in line, apart"
        );
    }

    /// A segment through a box, one ending inside it and one past it.
    #[test]
    fn a_segment_meets_a_box_it_runs_into() {
        let (min, max) = (v(0.0, 0.0), v(10.0, 5.0));
        assert!(
            segment_meets_box(v(-5.0, 2.0), v(15.0, 2.0), min, max),
            "through it"
        );
        assert!(
            segment_meets_box(v(5.0, 2.0), v(5.0, 20.0), min, max),
            "from inside"
        );
        assert!(
            !segment_meets_box(v(-5.0, 6.0), v(15.0, 6.0), min, max),
            "above it"
        );
        assert!(
            !segment_meets_box(v(11.0, -1.0), v(20.0, 9.0), min, max),
            "beside it"
        );
    }

    /// The arc-length fallback tier and the pointer's side of a linear dimension's line, the
    /// tests Automatic placement makes on its candidates (#29997).
    #[test]
    fn inside_a_radius_and_the_side_of_a_line() {
        assert!(within_radius(v(3.0, 4.0), 5.5));
        assert!(
            !within_radius(v(3.0, 4.0), 5.0),
            "on the circle is not inside"
        );
        assert!(!within_radius(v(-6.0, 0.0), 5.0));
        assert!(same_side_of_line(v(10.0, 2.0), v(-40.0, 25.0)));
        assert!(same_side_of_line(v(10.0, -2.0), v(3.0, -0.5)));
        assert!(!same_side_of_line(v(10.0, 2.0), v(10.0, -2.0)));
        assert!(
            same_side_of_line(v(0.0, 0.0), v(5.0, 1.0)),
            "on the line counts as above"
        );
        assert!(!same_side_of_line(v(0.0, 0.0), v(5.0, -1.0)));
    }

    #[test]
    fn polyline_length_rows_and_frames() {
        assert_eq!(
            polyline_length(&[v(0.0, 0.0), v(3.0, 4.0), v(3.0, 10.0)]),
            11.0
        );
        assert_eq!(polyline_length(&[v(1.0, 1.0)]), 0.0);
        assert!(in_row(v(0.0, 10.0), v(50.0, 11.0), 1.5));
        assert!(in_row(v(10.0, 0.0), v(11.0, 50.0), 1.5));
        assert!(!in_row(v(0.0, 0.0), v(5.0, 5.0), 1.5));
        assert_eq!(span_along(v(0.0, 0.0), v(-30.0, 4.0), v(1.0, 0.0)), 30.0);
        // The frame's second axis is its first turned counter-clockwise: (0, 1) for (1, 0).
        assert_eq!(
            from_frame(v(5.0, 5.0), v(1.0, 0.0), v(2.0, 3.0)),
            v(7.0, 8.0)
        );
        assert_eq!(
            from_frame(v(0.0, 0.0), v(0.0, 1.0), v(2.0, 3.0)),
            v(-3.0, 2.0)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
