
    use super::*;
    use crate::det;

    #[test]
    fn runs_meeting_end_to_end_join_in_order_whichever_way_each_points() {
        // An L from (10,10) down to (10,0) and on to (0,0), its second leg given from (0,0), and a
        // run apart.
        let runs = [
            [[10.0, 10.0, 0.0], [10.0, 0.0, 0.0]],
            [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0]],
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
        ];
        assert_eq!(
            joined(&runs, 1e-6),
            vec![vec![(0, false), (2, true)], vec![(1, false)]]
        );
    }

    #[test]
    fn a_closed_loop_is_one_chain_and_runs_just_apart_stay_apart() {
        let square = [
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            [[1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.0, 1.0, 0.0], [0.0, 0.0, 0.0]],
        ];
        assert_eq!(
            joined(&square, 1e-6),
            vec![vec![(0, false), (1, false), (2, false), (3, false)]]
        );
        let apart = [
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[1.001, 0.0, 0.0], [2.0, 0.0, 0.0]],
        ];
        assert_eq!(joined(&apart, 1e-6).len(), 2);
        assert!(joined(&[], 1e-6).is_empty());
    }

    fn close(got: f64, want: f64) {
        assert!((got - want).abs() < 1e-9, "{got} against {want}");
    }

    /// The face the run lies over is z = 0; the corner opens at α between it and a face rising
    /// from the run, `air` halving α: the standoff puts the moved run `reach` (plus any overlap)
    /// off the face, and as far off the rising one.
    #[test]
    fn the_standoff_follows_the_corner_s_angle_and_its_overlap() {
        let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let base = [x, y];
        for degrees in [90.0_f64, 60.0, 120.0] {
            let half = (degrees / 2.0).to_radians();
            let air = [0.0, -det::cos(half), det::sin(half)];
            // the rising face: along the run, and up from it at α to the base
            let rising = Some([x, [0.0, -det::cos(2.0 * half), det::sin(2.0 * half)]]);
            for gap in [0.0, 0.5, -4.0] {
                let d = corner_standoff(air, base, rising, [gap, gap], 5.0).unwrap();
                // off the rising face: the rise along air; off the face: the run's gap and the rise
                let rise = d * det::sin(half);
                close(rise, 5.0 + (-gap).max(0.0));
                assert!(gap + rise >= 5.0 - 1e-9, "{degrees}° gap {gap}: {d}");
            }
        }
        close(
            corner_standoff(
                [0.0, -0.5_f64.sqrt(), 0.5_f64.sqrt()],
                base,
                Some([x, [0.0, 0.0, 1.0]]),
                [0.0, 0.0],
                5.0,
            )
            .unwrap(),
            5.0 * std::f64::consts::SQRT_2,
        );
        close(
            corner_standoff(
                [0.0, -(3.0_f64.sqrt()) / 2.0, 0.5],
                base,
                None,
                [-4.0, -4.0],
                5.0,
            )
            .unwrap(),
            18.0,
        );
        assert_eq!(
            corner_standoff([0.0, -1.0, 0.0], base, None, [0.0, 0.0], 5.0),
            None,
            "no angle to look into"
        );
        let run = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
        assert_eq!(
            off_corner(
                off_corner(run, [0.0, 0.0, 1.0], 3.0, false),
                [0.0, 0.0, 1.0],
                3.0,
                true
            ),
            run
        );
    }

    /// A tapered run: `air` does not halve the corner. With |`air` · n| 0.795768 off the base and
    /// 0.766811 off the rising face, `reach` 1 and gaps 0 and 0.1, the base alone asks 1.256648,
    /// which leaves the rising face only 0.963611 away; the standoff is the rising face's 1 /
    /// 0.766811, so the moved run lies at least `reach` off both.
    #[test]
    fn a_tapered_run_s_standoff_clears_both_faces() {
        let (q, t) = (0.795768_f64, 0.766811_f64);
        let p = (1.0 - q * q).sqrt();
        let air = [0.0, -p, q];
        // the rising face's normal: t along air, the rest along x; the plane through u and v
        let w = (1.0 - t * t).sqrt();
        let (u, v) = ([0.0, q, p], [t, w * p, -w * q]);
        let base = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let gap = [0.0, 0.1];
        close(corner_standoff(air, base, None, gap, 1.0).unwrap(), 1.0 / q);
        let d = corner_standoff(air, base, Some([u, v]), gap, 1.0).unwrap();
        close(d, 1.0 / t);
        assert!(
            d * q + gap[0].min(gap[1]) >= 1.0 - 1e-9 && d * t >= 1.0 - 1e-9,
            "{d}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
