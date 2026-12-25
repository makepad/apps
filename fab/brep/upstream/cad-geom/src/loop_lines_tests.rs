
    use super::*;

    fn polygon(points: &[(f64, f64)]) -> Loop2 {
        Loop2::polygon(
            &points
                .iter()
                .map(|&(x, y)| Vec2::new(x, y))
                .collect::<Vec<_>>(),
        )
    }

    /// A 100 × 60 rectangle anticlockwise from the origin: four runs, each facing out of it, and a
    /// corner at each vertex, the bottom edge's normal (−y) then the right edge's (+x) at (100, 0).
    #[test]
    fn a_rectangles_runs_face_out_and_meet_at_its_corners() {
        let lp = polygon(&[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)]);
        let (runs, corners) = straight_runs(&lp, true);
        let aways: Vec<Vec2> = runs.iter().map(|r| r.away).collect();
        assert_eq!(
            aways,
            [
                Vec2::new(0.0, -1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(-1.0, 0.0)
            ]
        );
        assert_eq!(corners.len(), 4);
        let at = corners
            .iter()
            .find(|c| c.at == Vec2::new(100.0, 0.0))
            .unwrap();
        assert_eq!(at.away, [Vec2::new(0.0, -1.0), Vec2::new(1.0, 0.0)]);
        // Clockwise, the same rectangle's runs still face out of it.
        let (runs, _) = straight_runs(&lp.reversed(), true);
        assert!(runs.iter().all(|r| aways.contains(&r.away)), "{runs:?}");
        // As a hole, they face into it, away from the material round it.
        let (runs, _) = straight_runs(&lp, false);
        assert_eq!(runs[0].away, Vec2::new(0.0, 1.0));
    }

    /// The bottom edge split at x 40 and again at the loop's start (x 70 to 100, then 0 to 40) is
    /// one run of the bottom edge, joined across the loop's start, and no corner on it.
    #[test]
    fn lines_along_one_line_are_one_run_across_the_loops_start() {
        let lp = polygon(&[
            (40.0, 0.0),
            (100.0, 0.0),
            (100.0, 60.0),
            (0.0, 60.0),
            (0.0, 0.0),
        ]);
        let (runs, corners) = straight_runs(&lp, true);
        assert_eq!(runs.len(), 4, "{runs:?}");
        assert!(
            runs.iter()
                .any(|r| r.a == Vec2::new(0.0, 0.0) && r.b == Vec2::new(100.0, 0.0)),
            "{runs:?}"
        );
        assert_eq!(corners.len(), 4);
        assert!(corners.iter().all(|c| c.at != Vec2::new(40.0, 0.0)));
    }

    /// A slot (two lines and two half circles): two runs, no corner, as an arc parts them.
    #[test]
    fn an_arc_parts_two_runs_with_no_corner() {
        use std::f64::consts::PI;
        let lp = Loop2 {
            segs: vec![
                Seg2::Line {
                    a: Vec2::new(0.0, 0.0),
                    b: Vec2::new(20.0, 0.0),
                },
                Seg2::Arc {
                    center: Vec2::new(20.0, 5.0),
                    radius: 5.0,
                    start: -PI / 2.0,
                    sweep: PI,
                },
                Seg2::Line {
                    a: Vec2::new(20.0, 10.0),
                    b: Vec2::new(0.0, 10.0),
                },
                Seg2::Arc {
                    center: Vec2::new(0.0, 5.0),
                    radius: 5.0,
                    start: PI / 2.0,
                    sweep: PI,
                },
            ],
        };
        let (runs, corners) = straight_runs(&lp, true);
        assert_eq!(runs.len(), 2);
        assert!(corners.is_empty(), "{corners:?}");
        assert_eq!(loop_circle(&lp), None);
    }

    /// A circle as two half arcs is one circle; a half circle closed by a line is none.
    #[test]
    fn two_half_arcs_are_one_circle() {
        use std::f64::consts::PI;
        let c = Vec2::new(30.0, 40.0);
        let halves = Loop2 {
            segs: [0.0, PI]
                .map(|start| Seg2::Arc {
                    center: c,
                    radius: 5.0,
                    start,
                    sweep: PI,
                })
                .to_vec(),
        };
        assert_eq!(loop_circle(&halves), Some((c, 5.0)));
        let half = Loop2 {
            segs: vec![
                Seg2::Arc {
                    center: c,
                    radius: 5.0,
                    start: 0.0,
                    sweep: PI,
                },
                Seg2::Line {
                    a: Vec2::new(25.0, 40.0),
                    b: Vec2::new(35.0, 40.0),
                },
            ],
        };
        assert_eq!(loop_circle(&half), None);
    }

    /// The point (3, 4) stands on the x axis at (3, 0); lines along x either way are parallel, a
    /// slanted one isn't.
    #[test]
    fn a_foot_is_square_under_its_point() {
        let x_axis = [Vec2::ZERO, Vec2::new(10.0, 0.0)];
        assert_eq!(foot(Vec2::new(3.0, 4.0), x_axis), Some(Vec2::new(3.0, 0.0)));
        assert_eq!(foot(Vec2::new(3.0, 4.0), [Vec2::ZERO, Vec2::ZERO]), None);
        assert!(parallel(
            x_axis,
            [Vec2::new(5.0, 2.0), Vec2::new(-1.0, 2.0)]
        ));
        assert!(!parallel(x_axis, [Vec2::ZERO, Vec2::new(10.0, 1.0)]));
        assert!(
            same_way(Vec2::new(1.0, 0.0), Vec2::new(1.0, 0.0))
                && !same_way(Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0))
        );
    }

    /// Two lines 20 apart overlapping from x 30 to 60 face each other at x 45; apart along their
    /// way, they face at the end of the first nearer the second. Slanted to each other, none.
    #[test]
    fn parallel_lines_face_each_other_where_they_overlap() {
        let a = [Vec2::new(0.0, 0.0), Vec2::new(60.0, 0.0)];
        assert_eq!(
            facing(a, [Vec2::new(90.0, 20.0), Vec2::new(30.0, 20.0)]),
            Some([Vec2::new(45.0, 0.0), Vec2::new(45.0, 20.0)])
        );
        assert_eq!(
            facing(a, [Vec2::new(80.0, 20.0), Vec2::new(90.0, 20.0)]),
            Some([Vec2::new(60.0, 0.0), Vec2::new(60.0, 20.0)])
        );
        assert_eq!(
            facing(a, [Vec2::new(-30.0, -5.0), Vec2::new(-10.0, -5.0)]),
            Some([Vec2::new(0.0, 0.0), Vec2::new(0.0, -5.0)])
        );
        assert_eq!(facing(a, [Vec2::new(0.0, 5.0), Vec2::new(10.0, 6.0)]), None);
    }

    /// A circle of radius 5 at (30, 40) starts and ends at (35, 40), half way round at (25, 40).
    #[test]
    fn a_circles_marks_are_either_side_of_its_centre() {
        let [start, mid, end] = circle_marks(Vec2::new(30.0, 40.0), 5.0);
        assert!(
            start.dist(Vec2::new(35.0, 40.0)) < 1e-12 && end.dist(start) < 1e-12,
            "{start:?} {end:?}"
        );
        assert!(mid.dist(Vec2::new(25.0, 40.0)) < 1e-12, "{mid:?}");
    }

    /// The stretch 2..5 of a line up from (1, 0), moved 4 to either side: 3 x 4 = 12, anticlockwise
    /// whichever side it lies on.
    #[test]
    fn a_band_beside_a_line_is_the_rectangle_on_that_side() {
        let band = |aside: f64| {
            band_beside(
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                (2.0, 5.0),
                Vec2::new(aside, 0.0),
            )
        };
        for (aside, inside) in [(4.0, Vec2::new(3.0, 3.0)), (-4.0, Vec2::new(-1.0, 3.0))] {
            let r = band(aside);
            assert!((r.outer.signed_area() - 12.0).abs() < 1e-12, "{aside}");
            assert!(r.outer.contains(inside), "{aside}");
        }
    }

    /// Of an edge up x = 0 and one along x, only the first runs across +x: another on its line
    /// from y 4 to 20 shares it from 4 to its end at 10. One off the line, or only touching its
    /// end, shares nothing.
    #[test]
    fn edges_across_a_direction_share_what_lies_on_one_line() {
        let p = Vec2::new;
        let mine = [(p(0.0, 0.0), p(0.0, 10.0)), (p(0.0, 0.0), p(10.0, 0.0))];
        let shared = |others: &[(Vec2, Vec2)]| shared_sides(&mine, others, p(1.0, 0.0), 1e-7, 0.1);
        assert_eq!(
            shared(&[(p(0.0, 20.0), p(0.0, 4.0)), (p(0.0, 0.0), p(10.0, 0.0))]),
            [[p(0.0, 4.0), p(0.0, 10.0)]]
        );
        assert!(shared(&[(p(1.0, 0.0), p(1.0, 10.0)), (p(0.0, 10.0), p(0.0, 12.0))]).is_empty());
    }

    /// Stretches of the x axis that overlap or meet end to end are one; one past a gap, and one
    /// on a parallel line, stay apart.
    #[test]
    fn stretches_on_one_line_that_meet_are_one() {
        let p = Vec2::new;
        let line = |a: f64, b: f64, y: f64| [p(a, y), p(b, y)];
        assert_eq!(
            join_stretches(
                vec![
                    line(8.0, 9.0, 0.0),
                    line(2.0, 5.0, 0.0),
                    line(0.0, 1.0, 1.0),
                    line(0.0, 2.0, 0.0),
                    line(4.0, 6.0, 0.0),
                ],
                1e-7
            ),
            [
                line(0.0, 6.0, 0.0),
                line(0.0, 1.0, 1.0),
                line(8.0, 9.0, 0.0)
            ]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
