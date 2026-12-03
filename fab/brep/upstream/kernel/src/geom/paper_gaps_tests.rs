
    use super::*;

    #[test]
    fn projected_endpoints_must_be_distinct_in_the_view() {
        let origin = [10.0, 0.0, 0.0];
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(!projected_endpoints_are_distinct(
            origin,
            axes,
            [[11.0, 2.0, 3.0], [11.0, 2.0, 9.0]]
        ));
        assert!(projected_endpoints_are_distinct(
            origin,
            axes,
            [[11.0, 2.0, 3.0], [12.0, 2.0, 9.0]]
        ));
    }

    #[test]
    fn centre_cross_extends_beyond_the_circle_along_both_axes() {
        let cross = centre_cross([10.0, 20.0], 3.0, 2.0).unwrap();
        assert_eq!(
            cross,
            [[[5.0, 20.0], [15.0, 20.0]], [[10.0, 15.0], [10.0, 25.0]]]
        );
        let [a, b] = cross[0];
        assert!((straight_length(a, b) - 10.0).abs() < EPS);
        assert!(centre_cross([LIMIT, 0.0], 3.0, 2.0).is_none());
    }

    #[test]
    fn crossings_and_text_boxes_merge_and_preserve_start_distances() {
        let lines = [([4.0, -2.0], [4.0, 2.0]), ([5.0, -2.0], [5.0, 2.0])];
        let boxes = [[[7.0, -1.0], [8.0, -1.0], [8.0, 1.0], [7.0, 1.0]]];
        let p = cut([0.0, 0.0], [10.0, 0.0], &lines, &boxes, 0.5).unwrap();
        // The expected positions are exact paper values; allow arithmetic roundoff.
        let expected = [
            Piece {
                start: [0.0, 0.0],
                end: [3.5, 0.0],
                distance: 0.0,
            },
            Piece {
                start: [5.5, 0.0],
                end: [6.5, 0.0],
                distance: 5.5,
            },
            Piece {
                start: [8.5, 0.0],
                end: [10.0, 0.0],
                distance: 8.5,
            },
        ];
        assert_eq!(p.len(), expected.len());
        for (actual, wanted) in p.iter().zip(expected) {
            for (actual, wanted) in actual
                .start
                .into_iter()
                .chain(actual.end)
                .zip(wanted.start.into_iter().chain(wanted.end))
            {
                assert!((actual - wanted).abs() <= 1e-12, "{actual} != {wanted}");
            }
            assert!((actual.distance - wanted.distance).abs() <= 1e-12);
        }
        assert_eq!(
            cut(
                [0.0, 0.0],
                [10.0, 0.0],
                &[([0.0, 0.0], [10.0, 0.0])],
                &[],
                0.5
            )
            .unwrap(),
            Vec::new()
        );
        assert_eq!(
            cut([0.0, 0.0], [10.0, 0.0], &[], &[], 0.5).unwrap().len(),
            1
        );
    }

    #[test]
    fn hostile_and_malformed_inputs_are_refused() {
        let box_bad = [[[0.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 0.0]]];
        assert!(cut([0.0, 0.0], [10.0, 0.0], &[], &box_bad, 0.5).is_err());
        assert!(cut([f64::MAX, 0.0], [10.0, 0.0], &[], &[], 0.5).is_err());
        assert!(cut([0.0, 0.0], [10.0, 0.0], &[], &[], f64::NAN).is_err());
        assert!(cut([0.0, 0.0], [10.0, 0.0], &[], &[], MAX_MARGIN + 1.0).is_err());
        assert!(cut(
            [0.0, 0.0],
            [10.0, 0.0],
            &[([1.0, 1.0], [1.0, 1.0])],
            &[],
            0.5
        )
        .is_err());
    }
    #[test]
    fn short_perpendicular_crossing_and_box_scale_with_the_geometry() {
        for scale in [1e-5, 1.0, 1e4] {
            let pieces = cut(
                [0.0, 0.0],
                [scale, 0.0],
                &[([0.5 * scale, -0.5 * scale], [0.5 * scale, 0.5 * scale])],
                &[],
                0.1 * scale,
            )
            .unwrap();
            assert_eq!(pieces.len(), 2);
            assert!(
                (pieces.first().unwrap().end.into_iter().next().unwrap() - 0.4 * scale).abs()
                    < scale * 1e-12
            );
            assert!(
                (pieces.get(1).unwrap().start.into_iter().next().unwrap() - 0.6 * scale).abs()
                    < scale * 1e-12
            );
            let text = [[
                [0.4 * scale, -0.1 * scale],
                [0.6 * scale, -0.1 * scale],
                [0.6 * scale, 0.1 * scale],
                [0.4 * scale, 0.1 * scale],
            ]];
            let pieces = cut([0.0, 0.0], [scale, 0.0], &[], &text, 0.0).unwrap();
            assert_eq!(pieces.len(), 2);
            assert!(
                (pieces.first().unwrap().end.into_iter().next().unwrap() - 0.4 * scale).abs()
                    < scale * 1e-12
            );
            assert!(
                (pieces.get(1).unwrap().start.into_iter().next().unwrap() - 0.6 * scale).abs()
                    < scale * 1e-12
            );
        }
    }

    #[test]
    fn extend_lengthens_both_ends_along_the_stroke_and_refuses_coincident_ends() {
        let (start, end) = extend([1.0, 1.0], [4.0, 5.0], 2.5).unwrap();
        // The stroke is 3-4-5, so 2.5 along it is (1.5, 2.0).
        assert!((start[0] + 0.5).abs() < 1e-12 && (start[1] + 1.0).abs() < 1e-12);
        assert!((end[0] - 5.5).abs() < 1e-12 && (end[1] - 7.0).abs() < 1e-12);
        assert_eq!(
            extend([2.0, 3.0], [7.0, 3.0], 0.0).unwrap(),
            ([2.0, 3.0], [7.0, 3.0])
        );
        assert!(extend([2.0, 3.0], [2.0, 3.0], 1.0).is_err());
        assert!(extend([0.0, 0.0], [1.0, 0.0], f64::NAN).is_err());
        assert!(extend([0.0, 0.0], [1.0, 0.0], 5_001.0).is_err());
        assert!(extend([0.0, f64::INFINITY], [1.0, 0.0], 1.0).is_err());
        assert!(extend([-f64::MAX, 0.0], [f64::MAX, 0.0], 0.0).is_err());
        // Ends off any paper are still apart: the caller bounds them to its paper.
        assert_eq!(
            extend([0.0, 0.0], [2e5, 0.0], 0.0).unwrap(),
            ([0.0, 0.0], [2e5, 0.0])
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
