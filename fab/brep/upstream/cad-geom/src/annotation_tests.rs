
    use super::*;

    fn close(a: Vec2, b: Vec2) -> bool {
        (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9
    }

    #[test]
    fn text_sits_inside_its_margins_and_mirrored_text_starts_on_the_right() {
        let mut frame = TextFrame::turned(0.0);
        frame.include(Vec2::new(0.0, 0.0));
        frame.include(Vec2::new(20.0, 10.0));
        let (at, width) = frame.anchor([4.0, 1.0, 2.0, 3.0], Align::Start, Align::Start, false);
        assert!(
            close(at, Vec2::new(4.0, 1.0)) && (width - 14.0).abs() < 1e-9,
            "{at:?} {width}"
        );
        let (at, _) = frame.anchor([4.0, 1.0, 2.0, 3.0], Align::Start, Align::End, true);
        assert!(
            close(at, Vec2::new(18.0, 7.0)),
            "the right margin keeps mirrored text off the right side: {at:?}"
        );
        let (at, width) = frame.anchor(
            [30.0, 0.0, 30.0, f64::NAN],
            Align::Middle,
            Align::Middle,
            false,
        );
        assert!(
            close(at, Vec2::new(10.0, 5.0)) && width == 0.0,
            "{at:?} {width}"
        );
        // One margin wider than the box: the text stays on the box's middle, not past its side.
        let (at, _) = frame.anchor([30.0, 0.0, 0.0, 0.0], Align::Middle, Align::Start, false);
        assert!(close(at, Vec2::new(10.0, 0.0)), "{at:?}");
    }

    #[test]
    fn a_turned_box_is_measured_on_its_own_axes() {
        // Text at 90° reads up the plane (Y down): along is -Y, down is +X.
        let mut frame = TextFrame::turned(90.0);
        frame.include(Vec2::new(0.0, 0.0));
        frame.include(Vec2::new(5.0, 10.0));
        let (at, width) = frame.anchor([0.0; 4], Align::Start, Align::Start, false);
        assert!(
            close(at, Vec2::new(0.0, 10.0)) && (width - 10.0).abs() < 1e-9,
            "{at:?} {width}"
        );
        let level = frame.on_axes_of(&TextFrame::turned(0.0));
        assert_eq!(
            level.extent().map(|v| (v * 1e6).round() / 1e6),
            [0.0, 5.0, 0.0, 10.0]
        );
    }

    #[test]
    fn table_lines_skip_merged_cells_and_the_outline() {
        let mut table = TextFrame::turned(0.0);
        table.include(Vec2::new(0.0, 0.0));
        table.include(Vec2::new(20.0, 10.0));
        let cells = [
            [0.0, 20.0, 0.0, 5.0],
            [0.0, 10.0, 5.0, 10.0],
            [10.0, 20.0, 5.0, 10.0],
        ];
        let lines = table_lines(
            &table,
            &cells,
            TableLines {
                outline: Some(0.2),
                header: None,
                rows: Some(0.1),
                cols: Some(0.1),
            },
        );
        let ends: Vec<(Vec<Vec2>, f64)> = lines.into_iter().map(|l| (l.points, l.width)).collect();
        assert_eq!(ends.len(), 3, "{ends:?}");
        assert_eq!(
            ends[1],
            (vec![Vec2::new(0.0, 5.0), Vec2::new(20.0, 5.0)], 0.1)
        );
        assert_eq!(
            ends[2],
            (vec![Vec2::new(10.0, 5.0), Vec2::new(10.0, 10.0)], 0.1)
        );
        let header = table_lines(
            &table,
            &cells,
            TableLines {
                header: Some(0.3),
                ..TableLines::default()
            },
        );
        assert_eq!(
            header,
            [Line {
                points: vec![Vec2::new(0.0, 5.0), Vec2::new(20.0, 5.0)],
                closed: false,
                width: 0.3
            }]
        );
        // Three rows, the left cell spanning the first two: the header line is under the first
        // row only, and not through the merged cell.
        let mut tall = TextFrame::turned(0.0);
        tall.include(Vec2::new(0.0, 0.0));
        tall.include(Vec2::new(20.0, 15.0));
        let cells = [
            [0.0, 10.0, 0.0, 10.0],
            [10.0, 20.0, 0.0, 5.0],
            [10.0, 20.0, 5.0, 10.0],
            [0.0, 20.0, 10.0, 15.0],
        ];
        let header = table_lines(
            &tall,
            &cells,
            TableLines {
                header: Some(0.3),
                ..TableLines::default()
            },
        );
        assert_eq!(
            header,
            [Line {
                points: vec![Vec2::new(10.0, 5.0), Vec2::new(20.0, 5.0)],
                closed: false,
                width: 0.3
            }]
        );
    }

    #[test]
    fn an_aligned_dimension_lies_on_its_text_side_with_arrows_facing_out() {
        let style = DimensionStyle {
            arrow_length: 1.0,
            extension_offset: 0.5,
            extension_height: 1.0,
            inward: false,
        };
        let (p0, p1) = (Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
        let lines = dimension_lines(
            Dimension::Aligned { height: 5.0 },
            p0,
            p1,
            style,
            Some(Vec2::new(5.0, -6.0)),
        )
        .unwrap_or_default();
        // Two extension lines, the dimension line and two barbs at each end.
        assert_eq!(lines.len(), 7, "{lines:?}");
        assert_eq!(lines[0], vec![Vec2::new(0.0, -0.5), Vec2::new(0.0, -6.0)]);
        assert_eq!(lines[2], vec![Vec2::new(0.0, -5.0), Vec2::new(10.0, -5.0)]);
        assert!(
            lines[3][0].x > 0.0,
            "the first arrow's barbs point back into the line: {:?}",
            lines[3]
        );
        assert!(dimension_lines(Dimension::Aligned { height: 1.0 }, p0, p0, style, None).is_none());
        let cross = dimension_lines(Dimension::Center, p0, Vec2::new(2.0, 0.0), style, None)
            .unwrap_or_default();
        assert_eq!(
            cross,
            [
                vec![Vec2::new(-2.0, 0.0), Vec2::new(2.0, 0.0)],
                vec![Vec2::new(0.0, -2.0), Vec2::new(0.0, 2.0)]
            ]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
