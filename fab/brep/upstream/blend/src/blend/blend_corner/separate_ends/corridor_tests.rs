
    use super::*;

    #[test]
    fn an_oblique_trim_needs_more_than_box_overlap_to_obstruct() {
        let test = |segment: [[f64; 2]; 2]| {
            segment_contacts_rectangle(
                segment.map(|end| end.map(Ivl::from)),
                [Span::between(0.0, 1.0); 2],
                [Some(0.0); 2],
            )
        };
        for (mut segment, expected) in [
            ([[0.5, 2.0], [2.0, 0.5]], false),
            ([[0.5, 1.5], [1.5, 0.5]], true),
        ] {
            assert_eq!(test(segment), Some(expected));
            segment.reverse();
            assert_eq!(test(segment), Some(expected));
        }
        assert_eq!(test([[-1.0, 0.5], [2.0, 0.5]]), Some(true));
        assert_eq!(
            segment_contacts_rectangle(
                [
                    [Ivl::from(0.5), Ivl::new(1.25, 2.0)],
                    [Ivl::from(1.5), Ivl::from(0.5)]
                ],
                [Span::between(0.0, 1.0); 2],
                [Some(0.0); 2],
            ),
            None
        );
    }
    #[test]
    fn a_foreign_box_overlap_is_not_a_contact_witness() {
        let arm = Arm::new(
            Point3::ZERO,
            Point3::X,
            Point3::Y,
            Point3::Z,
            1.0,
            [FaceId::from_index(0); 5],
        )
        .unwrap();
        let triangle = |x, y| {
            let [a, b, c] = [
                Point3::new(0.5, 2.0, 0.5),
                Point3::new(2.0, 0.5, 0.5),
                Point3::new(x, y, 0.5),
            ]
            .map(point_bounds);
            let segments = [[a, b], [b, c], [c, a]].map(|nominal| BoundarySegment {
                nominal,
                lifted: Some(nominal),
            });
            Polygon {
                loops: vec![segments.into_iter().collect()],
                lifted: None,
            }
        };
        let outside = triangle(2.0, 2.0);
        let bounds =
            polygon_bounds(outside.loops.iter().flatten().map(|edge| edge.nominal)).unwrap();
        assert_eq!(arm.contacts(bounds), Some(true));
        assert!(!arm.has_foreign_contact(&outside));
        assert!(arm.has_foreign_contact(&triangle(0.5, 0.5)));
    }

    #[test]
    fn an_oblique_carrier_that_misses_the_cap_cannot_hide_a_lifted_trim_entering_it() {
        let arm = Arm::new(
            Point3::ZERO,
            Point3::X,
            Point3::Y,
            Point3::Z,
            1.0,
            [FaceId::from_index(0); 5],
        )
        .unwrap();
        let point = |x, y| point_bounds(Point3::new(x, y, 0.0));
        let delta = 1e-9;
        let a = point(0.5, 1.5 + delta);
        let z = point(1.5 + delta, 0.5);
        let far = point(2.0, 2.0);
        let cap = |lifted| Polygon {
            loops: vec![vec![
                BoundarySegment {
                    nominal: [a, z],
                    lifted,
                },
                BoundarySegment {
                    nominal: [z, far],
                    lifted: None,
                },
                BoundarySegment {
                    nominal: [far, a],
                    lifted: None,
                },
            ]],
            lifted: None,
        };
        assert_eq!(
            clear_rectangle(&cap(None), arm, (2, 0.0), [0, 1], false),
            Some(true)
        );
        let lifted = Some([point(0.5, 1.5 - delta), point(1.5 - delta, 0.5)]);
        assert_eq!(
            clear_rectangle(&cap(lifted), arm, (2, 0.0), [0, 1], false),
            None
        );
    }
    #[test]
    fn a_glued_rail_can_start_just_before_the_corner() {
        let near = Ivl::from(-3.552713678800501e-15);
        let ideal = Ivl::from(5.0);
        let rounded = [near, Ivl::from(4.999999999999998)];
        let at_plane = [near, ideal];
        let enclosed = [
            Ivl::new(-5.329070518200751e-15, 1.7763568394002505e-15),
            Ivl::new(4.9999999999999964, 5.0000000000000036),
        ];
        assert!(reconciles_rail_ends(rounded, [at_plane, enclosed], ideal));
        assert!(reconciles_rail_ends(rounded, [at_plane, rounded], ideal));
        assert!(!reconciles_rail_ends(at_plane, [at_plane, rounded], ideal));

        let zero = Ivl::from(0.0);
        let bits = 5.0_f64.to_bits();
        let spatial = [zero, Ivl::from(f64::from_bits(bits - 4))];
        let might_reach = [zero, Ivl::new(f64::from_bits(bits - 2), 5.0)];
        assert!(!reconciles_rail_ends(
            spatial,
            [spatial, might_reach],
            ideal
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
