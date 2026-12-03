
    use super::*;

    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_row_of_five_holes_is_even() {
        // Five M3 holes at 88.75 along a panel edge, the cylinders' middles at varying depths.
        let items: Vec<_> = (0..5)
            .map(|k| ([22.5 + 88.75 * f64::from(k), 20.0, f64::from(k % 2)], Z))
            .collect();
        let s = spacing(&items).unwrap();
        assert_eq!(s.pattern, Pattern::Line);
        assert_eq!(s.order, vec![0, 1, 2, 3, 4]);
        assert_eq!(s.gaps.len(), 4);
        assert!(s.gaps.iter().all(|g| close(*g, 88.75)), "{:?}", s.gaps);
        assert!(close(s.span, 355.0));
        assert!(s.even);
        assert!(close(s.pitch.unwrap(), 88.75));
        assert!(s.odd_gaps.is_empty() && s.circle.is_none());
        // Each gap's ends are in the plane of the first centre.
        assert_eq!(s.gap_points[1], [[111.25, 20.0, 0.0], [200.0, 20.0, 0.0]]);
    }

    #[test]
    fn a_hole_left_out_of_a_row_is_the_odd_gap() {
        let items: Vec<_> = [0.0, 88.75, 266.25, 355.0]
            .iter()
            .map(|x| ([*x, 0.0, 0.0], Z))
            .collect();
        let s = spacing(&items).unwrap();
        assert_eq!(s.pattern, Pattern::Line);
        assert!(!s.even);
        assert!(close(s.pitch.unwrap(), 88.75));
        assert_eq!(s.odd_gaps, vec![1]);
        assert!(close(s.gaps[1], 177.5));
        assert!(close(s.span, 355.0));
    }

    #[test]
    fn picks_in_any_order_are_sorted_along_the_row() {
        // A slanted row, given out of order: it runs from the end item given first.
        let at = |t: f64| ([3.0 * t, 4.0 * t, 7.0], [0.0, 0.0, -2.0]);
        let s = spacing(&[at(2.0), at(3.0), at(0.0), at(1.0)]).unwrap();
        assert_eq!(s.pattern, Pattern::Line);
        assert_eq!(s.order, vec![1, 0, 3, 2]);
        assert!(s.gaps.iter().all(|g| close(*g, 5.0)));
        assert!(s.even && close(s.span, 15.0));
    }

    #[test]
    fn gaps_with_no_two_alike_have_no_pitch() {
        let items: Vec<_> = [0.0, 10.0, 25.0, 45.0]
            .iter()
            .map(|x| ([*x, 0.0, 0.0], Z))
            .collect();
        let s = spacing(&items).unwrap();
        assert!(!s.even && s.pitch.is_none() && s.odd_gaps.is_empty());
    }

    #[test]
    fn a_bolt_circle_gives_its_diameter_and_angles() {
        // Six holes on a 80 mm pitch circle about (10, -5), given out of order.
        let hole = |k: u32| {
            let t = (f64::from(k) * 60.0 + 15.0).to_radians();
            (
                [10.0 + 40.0 * det::cos(t), -5.0 + 40.0 * det::sin(t), 3.0],
                Z,
            )
        };
        let s = spacing(&[hole(0), hole(3), hole(1), hole(5), hole(2), hole(4)]).unwrap();
        assert_eq!(s.pattern, Pattern::Circle);
        // Round the axis from the first: holes 0, 1, 2, 3, 4, 5.
        assert_eq!(s.order, vec![0, 2, 4, 1, 5, 3]);
        let c = s.circle.unwrap();
        assert!(close(c.diameter, 80.0));
        assert!(close(c.centre[0], 10.0) && close(c.centre[1], -5.0) && close(c.centre[2], 3.0));
        assert_eq!(c.angles_deg.len(), 6);
        assert!(
            c.angles_deg.iter().all(|a| close(*a, 60.0)),
            "{:?}",
            c.angles_deg
        );
        // The chord of 60° on radius 40 is 40.
        assert_eq!(s.gaps.len(), 6);
        assert!(s.gaps.iter().all(|g| close(*g, 40.0)));
        assert!(s.even && close(s.pitch.unwrap(), 40.0));
        assert_eq!(c.angle_pitch_deg, Some(60.0));
    }

    #[test]
    fn part_of_a_bolt_circle_has_an_odd_closing_gap() {
        let hole = |deg: f64| {
            let t = deg.to_radians();
            ([40.0 * det::cos(t), 40.0 * det::sin(t), 0.0], Z)
        };
        let s = spacing(&[hole(0.0), hole(60.0), hole(120.0), hole(180.0)]).unwrap();
        assert_eq!(s.pattern, Pattern::Circle);
        let c = s.circle.unwrap();
        assert!(close(c.angles_deg[3], 180.0) && close(c.diameter, 80.0));
        assert!(!s.even && close(s.pitch.unwrap(), 40.0));
        assert_eq!(s.odd_gaps, vec![3]);
        assert_eq!(c.angle_pitch_deg, None);
    }

    #[test]
    fn near_holes_on_a_long_row_are_not_one_centre() {
        // Holes 1 apart on a row 2 000 000 long: a tolerance that grew with the row's length
        // would take the first two for one hole.
        let items: Vec<_> = [0.0, 1.0, 2.0e6]
            .iter()
            .map(|x| ([*x, 0.0, 0.0], Z))
            .collect();
        let s = spacing(&items).unwrap();
        assert_eq!(s.pattern, Pattern::Line);
        assert!(close(s.gaps[0], 1.0) && close(s.gaps[1], 1_999_999.0) && close(s.span, 2.0e6));
        // The same centre twice is refused whatever the size.
        assert!(spacing(&[([0.0; 3], Z), ([2.0e6, 0.0, 0.0], Z), ([0.0; 3], Z)]).is_err());
    }

    #[test]
    fn a_short_axis_has_a_direction_and_a_circle_may_pass_the_coordinate_limit() {
        let row = |axis: [f64; 3]| {
            spacing(&[
                ([0.0; 3], axis),
                ([5.0, 0.0, 0.0], Z),
                ([10.0, 0.0, 0.0], Z),
            ])
            .unwrap()
        };
        assert_eq!(row([0.0, 0.0, 5.0e-13]), row(Z));
        // Four centres at the limit: their circle's radius is sqrt(2) times it.
        let far = 1.0e9;
        let corners = [[far, far], [-far, far], [-far, -far], [far, -far]];
        let items: Vec<_> = corners.iter().map(|[x, y]| ([*x, *y, 0.0], Z)).collect();
        let s = spacing(&items).unwrap();
        assert_eq!(s.pattern, Pattern::Circle);
        let c = s.circle.unwrap();
        assert!((c.diameter - 2.0 * far * 2f64.sqrt()).abs() < 1e-3);
        assert_eq!((s.even, c.angle_pitch_deg), (true, Some(90.0)));
    }

    #[test]
    fn centres_on_no_line_or_circle_keep_their_order() {
        let items = [
            ([0.0, 0.0, 0.0], Z),
            ([10.0, 0.0, 0.0], Z),
            ([10.0, 10.0, 0.0], Z),
            ([3.0, 4.0, 0.0], Z),
        ];
        let s = spacing(&items).unwrap();
        assert_eq!(s.pattern, Pattern::None);
        assert_eq!(s.order, vec![0, 1, 2, 3]);
        assert_eq!(s.gaps.len(), 3);
        assert!(close(s.span, 5.0) && s.circle.is_none());
    }

    #[test]
    fn coincident_non_parallel_and_hostile_items_are_refused() {
        let reason = |items: &[([f64; 3], [f64; 3])]| match spacing(items) {
            Err(SolidError::InvalidInput { reason, .. }) => reason,
            other => panic!("expected a refusal, got {other:?}"),
        };
        // Two picks on one hole's axis, at different depths.
        let shared = [([0.0; 3], Z), ([5.0, 0.0, 0.0], Z), ([5.0, 0.0, 9.0], Z)];
        assert_eq!(reason(&shared), "two of the round items share one centre");
        let skew = [
            ([0.0; 3], Z),
            ([5.0, 0.0, 0.0], Z),
            ([9.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ];
        assert_eq!(
            reason(&skew),
            "the round items must share one axis direction to measure their spacing"
        );
        // Opposite axes are parallel.
        assert!(spacing(&[([0.0; 3], Z), ([5.0, 0.0, 0.0], [0.0, 0.0, -1.0])]).is_ok());
        assert!(spacing(&[([0.0; 3], Z)]).is_err());
        assert!(spacing(&vec![([0.0; 3], Z); 65]).is_err());
        assert!(spacing(&[([f64::NAN, 0.0, 0.0], Z), ([5.0, 0.0, 0.0], Z)]).is_err());
        assert!(spacing(&[([f64::INFINITY, 0.0, 0.0], Z), ([5.0, 0.0, 0.0], Z)]).is_err());
        assert!(spacing(&[([0.0; 3], [0.0; 3]), ([5.0, 0.0, 0.0], Z)]).is_err());
        assert!(spacing(&[([0.0; 3], Z), ([5.0, 0.0, 0.0], [f64::NAN, 0.0, 1.0])]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
