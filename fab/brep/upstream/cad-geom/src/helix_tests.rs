
    use super::*;

    #[test]
    fn a_helix_is_made_to_a_millionth_of_its_largest_size_at_least_1e_6() {
        for ((h, r0, r1), want) in [
            ((40.0, 10.0, 10.0), 40.0e-6),
            ((5.0, 20.0, 30.0), 30.0e-6),
            ((0.5, 0.2, 0.2), 1.0e-6),
        ] {
            let got = helix_tolerance(h, r0, r1);
            assert!((got - want).abs() <= 1e-18, "{h} {r0} {r1}: {got}");
        }
    }

    /// A cylinder of radius 10 about Z through the origin, its face from z = 0 to z = 30.
    fn cylinder() -> HelixAsk {
        HelixAsk {
            surface: RoundSurface {
                origin: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                radius_at_origin: 10.0,
                slope: 0.0,
            },
            extent: [0.0, 30.0],
            input: HelixInput::Turns,
            turns: 3.0,
            pitch: 5.0,
            start: HelixEnd::Angle(0.0),
            end: HelixEnd::Angle(0.0),
            clockwise: true,
        }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs()))
    }

    fn near3(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| near(a[i], b[i]))
    }

    #[test]
    fn the_reference_is_the_least_aligned_world_axis() {
        // Z: X and Y tie, X is first.
        assert_eq!(angle_reference([0.0, 0.0, 1.0]), Some([1.0, 0.0, 0.0]));
        // X: Y and Z tie, Y is first.
        assert_eq!(angle_reference([1.0, 0.0, 0.0]), Some([0.0, 1.0, 0.0]));
        assert_eq!(angle_reference([0.0, 0.0, 0.0]), None);
    }

    #[test]
    fn the_extent_is_the_least_and_most_along_the_axis() {
        let pts = [[10.0, 0.0, 4.0], [0.0, 10.0, -2.0], [-10.0, 0.0, 7.0]];
        assert_eq!(
            axial_extent([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], &pts),
            Some([-3.0, 6.0])
        );
        assert_eq!(axial_extent([0.0; 3], [0.0, 0.0, 1.0], &[]), None);
    }

    #[test]
    fn turns_over_the_face_give_the_pitch() {
        // 3 whole turns from 0 deg back to 0 deg over the 30 mm face: pitch 10.
        let h = place_helix(&cylinder()).unwrap();
        assert!(near(h.turns, 3.0) && near(h.height, 30.0) && near(h.pitch, 10.0));
        assert!(near(h.radius_start, 10.0) && near(h.radius_end, 10.0));
        assert!(near3(h.start, [10.0, 0.0, 0.0]) && near3(h.end, [10.0, 0.0, 30.0]));
        assert!(h.right_handed);
    }

    #[test]
    fn the_end_angle_sets_the_part_of_a_turn() {
        // Clockwise seen from below looking up is anticlockwise about +Z seen from above: from
        // 0 deg to 90 deg is a quarter turn, so 3 turns asked become 3.25.
        let mut ask = cylinder();
        ask.end = HelixEnd::Angle(90.0);
        let h = place_helix(&ask).unwrap();
        assert!(near(h.turns, 3.25), "{}", h.turns);
        assert!(near3(h.end, [0.0, 10.0, 30.0]));
        // The other way round it is three quarters of a turn: 2.75 is nearest 3.
        ask.clockwise = false;
        let h = place_helix(&ask).unwrap();
        assert!(near(h.turns, 2.75), "{}", h.turns);
        assert!(!h.right_handed);
    }

    #[test]
    fn a_whole_turn_end_never_gives_no_turns() {
        let mut ask = cylinder();
        ask.turns = 0.2;
        assert!(near(place_helix(&ask).unwrap().turns, 1.0));
        ask.end = HelixEnd::Angle(180.0);
        assert!(near(place_helix(&ask).unwrap().turns, 0.5));
    }

    #[test]
    fn the_start_angle_turns_the_frame() {
        let mut ask = cylinder();
        ask.start = HelixEnd::Angle(90.0);
        ask.end = HelixEnd::Angle(90.0);
        let h = place_helix(&ask).unwrap();
        assert!(near3(h.start, [0.0, 10.0, 0.0]));
        assert!(near3(
            [h.matrix[0][0], h.matrix[0][1], h.matrix[0][2]],
            [0.0, 1.0, 0.0]
        ));
        assert!(near3(
            [h.matrix[3][0], h.matrix[3][1], h.matrix[3][2]],
            [0.0, 0.0, 0.0]
        ));
    }

    #[test]
    fn pitch_to_an_angle_stays_on_the_face() {
        // 30 mm at pitch 7 is 4.29 turns: 4 whole turns stay on the face, 28 mm high.
        let mut ask = cylinder();
        ask.input = HelixInput::Pitch;
        ask.pitch = 7.0;
        let h = place_helix(&ask).unwrap();
        assert!(near(h.turns, 4.0) && near(h.height, 28.0) && near(h.pitch, 7.0));
        // A pitch longer than the face: even one whole turn back to 0 deg rises past it.
        ask.pitch = 40.0;
        assert_eq!(place_helix(&ask), Err(HelixRefusal::PitchPastFace));
        // A half turn to 180 deg at pitch 40 rises 20 mm and still fits.
        ask.end = HelixEnd::Angle(180.0);
        let h = place_helix(&ask).unwrap();
        assert!(near(h.turns, 0.5) && near(h.height, 20.0));
    }

    #[test]
    fn a_wide_or_steep_helix_does_not_run_past_the_face_either() {
        // How far past the face a pitch may reach does not grow with the radius or the pitch:
        // 30.5 mm of rise on a 30 mm face is refused on a cylinder 1e9 mm wide, and for a
        // billionth of a turn at a pitch of 3.05e10 mm.
        let mut ask = cylinder();
        ask.input = HelixInput::Pitch;
        ask.surface.radius_at_origin = 1.0e9;
        ask.pitch = 30.5;
        assert_eq!(place_helix(&ask), Err(HelixRefusal::PitchPastFace));
        ask.surface.radius_at_origin = 10.0;
        ask.pitch = 3.05e10;
        ask.end = HelixEnd::Angle(360.0e-9 * 1.001);
        assert_eq!(place_helix(&ask), Err(HelixRefusal::PitchPastFace));
        // A pitch of the face's own height makes its one turn, wherever the face is and however
        // wide: the extent's rounding does not refuse it.
        for (radius, low) in [(10.0, 0.0), (1.0e6, 0.1), (10.0, 1.0e6 + 0.1)] {
            let mut ask = cylinder();
            ask.input = HelixInput::Pitch;
            ask.surface.radius_at_origin = radius;
            ask.extent = [low, low + 30.0];
            ask.pitch = 30.0;
            let h = place_helix(&ask).unwrap();
            assert!(near(h.turns, 1.0) && near(h.height, 30.0), "{radius} {low}");
        }
    }

    #[test]
    fn pitch_to_a_point_passes_through_it() {
        // From (10,0,0) to (0,10,20): a quarter turn and whole turns; 20 / 6 = 3.33 turns is
        // nearest 3.25, so the pitch becomes 20 / 3.25.
        let mut ask = cylinder();
        ask.input = HelixInput::Pitch;
        ask.pitch = 6.0;
        ask.end = HelixEnd::Point([0.0, 10.0, 20.0]);
        let h = place_helix(&ask).unwrap();
        assert!(near(h.turns, 3.25) && near(h.height, 20.0) && near(h.pitch, 20.0 / 3.25));
        assert!(near3(h.end, [0.0, 10.0, 20.0]));
    }

    #[test]
    fn turns_and_pitch_set_the_height() {
        let mut ask = cylinder();
        ask.input = HelixInput::TurnsAndPitch;
        ask.turns = 2.0;
        ask.pitch = 4.0;
        let h = place_helix(&ask).unwrap();
        assert!(near(h.height, 8.0) && near(h.turns, 2.0));
        ask.end = HelixEnd::Point([10.0, 0.0, 8.0]);
        assert_eq!(
            place_helix(&ask),
            Err(HelixRefusal::EndPointWithTurnsAndPitch)
        );
    }

    #[test]
    fn a_start_point_near_the_top_runs_down() {
        // Start at the top rim: the far end of the face is the bottom, so it runs down 30 mm.
        let mut ask = cylinder();
        ask.start = HelixEnd::Point([10.0, 0.0, 30.0]);
        let h = place_helix(&ask).unwrap();
        assert!(near(h.height, 30.0));
        assert!(near(h.matrix[2][2], -1.0));
        assert!(near3(h.end, [10.0, 0.0, 0.0]));
    }

    #[test]
    fn a_cone_grows_its_radius_with_height() {
        // Apex at the origin, half-angle 45 deg: the radius is the height. Face from 10 to 20.
        let mut ask = cylinder();
        ask.surface = RoundSurface::cone([0.0; 3], [0.0, 0.0, 1.0], 45.0_f64.to_radians());
        ask.extent = [10.0, 20.0];
        let h = place_helix(&ask).unwrap();
        assert!(near(h.radius_start, 10.0) && near(h.radius_end, 20.0) && near(h.height, 10.0));
        // A face down to the apex: the helix would reach it.
        ask.extent = [0.0, 20.0];
        assert_eq!(place_helix(&ask), Err(HelixRefusal::Apex));
    }

    #[test]
    fn hostile_numbers_are_refused() {
        let mut ask = cylinder();
        ask.turns = f64::NAN;
        assert_eq!(place_helix(&ask), Err(HelixRefusal::Turns));
        ask = cylinder();
        ask.turns = 1.0e9;
        assert_eq!(place_helix(&ask), Err(HelixRefusal::Turns));
        ask = cylinder();
        ask.input = HelixInput::Pitch;
        ask.pitch = -1.0;
        assert_eq!(place_helix(&ask), Err(HelixRefusal::Pitch));
        ask = cylinder();
        ask.start = HelixEnd::Point([0.0, 0.0, 5.0]);
        assert_eq!(place_helix(&ask), Err(HelixRefusal::PointOnAxis));
        ask = cylinder();
        ask.end = HelixEnd::Angle(f64::INFINITY);
        assert_eq!(place_helix(&ask), Err(HelixRefusal::Angle));
        ask = cylinder();
        ask.start = HelixEnd::Point([10.0, 0.0, 5.0]);
        ask.end = HelixEnd::Point([0.0, 10.0, 5.0]);
        assert_eq!(place_helix(&ask), Err(HelixRefusal::NoHeight));
        ask = cylinder();
        ask.surface.axis = [0.0, 0.0, 0.0];
        assert_eq!(place_helix(&ask), Err(HelixRefusal::Surface));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
