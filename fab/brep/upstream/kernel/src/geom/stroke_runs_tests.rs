
    use super::*;
    use crate::math::det;

    /// 30 degrees: the turn a regular 12-gon makes at each corner.
    const COS_30: f64 = 0.866;

    fn ring(n: usize) -> Vec<[f64; 2]> {
        (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [50.0 + 5.0 * det::cos(a), 50.0 + 5.0 * det::sin(a)]
            })
            .collect()
    }

    #[test]
    fn an_open_line_is_cut_at_its_sharp_turns_only() {
        // A right angle at (10, 0), then a 10 degree bend at (10, 10).
        let bend = [
            10.0 + 10.0 * det::sin(10f64.to_radians()),
            10.0 + 10.0 * det::cos(10f64.to_radians()),
        ];
        let line = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], bend];
        assert_eq!(
            runs(&line, false, 1e-3, COS_30),
            [
                Run {
                    points: vec![[0.0, 0.0], [10.0, 0.0]],
                    closed: false
                },
                Run {
                    points: vec![[10.0, 0.0], [10.0, 10.0], bend],
                    closed: false
                },
            ]
        );
    }

    #[test]
    fn a_smooth_loop_is_one_closed_run_with_or_without_its_start_repeated() {
        let loop_ = ring(48);
        let expected = [Run {
            points: loop_.clone(),
            closed: true,
        }];
        assert_eq!(runs(&loop_, true, 1e-3, COS_30), expected);
        // A full circle flattened from 0 to a whole turn ends on its first point again.
        let mut repeated = loop_.clone();
        repeated.push(loop_[0]);
        assert_eq!(runs(&repeated, true, 1e-3, COS_30), expected);
        // Not closed, the same points are an open line with two ends.
        assert_eq!(
            runs(&repeated, false, 1e-3, COS_30),
            [Run {
                points: repeated.clone(),
                closed: false
            }]
        );
    }

    #[test]
    fn a_loop_with_corners_starts_and_ends_at_its_first_corner() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let sides = runs(&square, true, 1e-3, COS_30);
        let sides: Vec<_> = sides
            .iter()
            .map(|run| (run.points.clone(), run.closed))
            .collect();
        assert_eq!(
            sides,
            [
                (vec![[0.0, 0.0], [10.0, 0.0]], false),
                (vec![[10.0, 0.0], [10.0, 10.0]], false),
                (vec![[10.0, 10.0], [0.0, 10.0]], false),
                (vec![[0.0, 10.0], [0.0, 0.0]], false),
            ]
        );
        // A drop: an arc from 30 to 330 degrees and the point where its end tangents meet, the
        // only corner (a 60 degree turn). The one run goes from that point round to it again.
        let mut drop_: Vec<[f64; 2]> = (0..=40)
            .map(|i| {
                let a = (30.0 + 7.5 * f64::from(i)).to_radians();
                [5.0 * det::cos(a), 5.0 * det::sin(a)]
            })
            .collect();
        let tip = [5.0 / det::cos(30f64.to_radians()), 0.0];
        drop_.push(tip);
        let round = runs(&drop_, true, 1e-3, COS_30);
        assert_eq!(round.len(), 1);
        assert_eq!(round[0].points.len(), 43);
        assert_eq!(
            (round[0].points[0], round[0].points[42], round[0].closed),
            (tip, tip, false)
        );
        assert_eq!(round[0].points[1..42], drop_[..41]);
    }

    #[test]
    fn points_closer_than_the_step_are_one_point() {
        let line = [
            [0.0, 0.0],
            [0.0, 0.0004],
            [10.0, 0.0],
            [10.0, 0.0],
            [20.0, 0.0],
        ];
        assert_eq!(
            runs(&line, false, 1e-3, COS_30),
            [Run {
                points: vec![[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]],
                closed: false
            }]
        );
        let dot = [[3.0, 4.0], [3.0, 4.0]];
        assert_eq!(
            runs(&dot, false, 1e-3, COS_30),
            [Run {
                points: vec![[3.0, 4.0]],
                closed: false
            }]
        );
        assert_eq!(
            runs(&dot, true, 1e-3, COS_30),
            [Run {
                points: vec![[3.0, 4.0]],
                closed: false
            }]
        );
        assert!(runs(&[], true, 1e-3, COS_30).is_empty());
    }

    #[test]
    fn a_point_that_is_not_a_number_cuts_the_line_and_nothing_panics() {
        let line = [
            [0.0, 0.0],
            [10.0, 0.0],
            [f64::NAN, 0.0],
            [30.0, 0.0],
            [40.0, 0.0],
        ];
        for closed in [false, true] {
            let cut = runs(&line, closed, 1e-3, COS_30);
            assert!(cut.len() > 1, "{cut:?}");
            assert!(cut.iter().all(|run| !run.closed));
        }
        assert_eq!(
            runs(&[[0.0, 0.0], [1.0, 0.0]], false, f64::NAN, f64::NAN).len(),
            1
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
