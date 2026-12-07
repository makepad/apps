
    use super::*;
    use crate::nurbs::math::CPoint;

    /// A polynomial surface on the net `rows` (row `i` the points of u index `i`), clamped
    /// uniform knots of degree `p` along u and `q` along v.
    fn surface(rows: &[Vec<[f64; 3]>], p: usize, q: usize) -> Surface {
        let knots = |n: usize, d: usize| -> Vec<f64> {
            let spans = n - d;
            let mut k = vec![0.0; d + 1];
            for s in 1..spans {
                k.push(s as f64 / spans as f64);
            }
            k.extend(vec![1.0; d + 1]);
            k
        };
        let net: Vec<Vec<CPoint>> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| CPoint::from_point(Vec3::new(c[0], c[1], c[2])))
                    .collect()
            })
            .collect();
        Surface::new(net, p, q, knots(rows.len(), p), knots(rows[0].len(), q)).unwrap()
    }

    /// A gently curved net of `rows` by `cols` points 10 apart.
    fn grid(rows: usize, cols: usize) -> Vec<Vec<[f64; 3]>> {
        (0..rows)
            .map(|i| {
                (0..cols)
                    .map(|j| {
                        let (x, y) = (10.0 * i as f64, 10.0 * j as f64);
                        [x, y, 0.01 * (x - 20.0) * (y - 30.0) / 10.0]
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_clean_net_has_no_findings() {
        let f = check_net(&surface(&grid(6, 7), 3, 3), &[], 1e-9).unwrap();
        assert!((f.spacing - 10.0).abs() < 0.1, "{f:?}");
        assert!(
            f.near.is_empty() && f.creases.is_empty() && !f.near_truncated,
            "{f:?}"
        );
    }

    #[test]
    fn two_points_0_02_apart_nearly_coincide_and_join_within_half_that() {
        let mut net = grid(6, 7);
        let p = net[2][3];
        net[2][4] = [p[0], p[1] + 0.02, p[2]];
        let f = check_net(&surface(&net, 3, 3), &[], 1e-9).unwrap();
        assert_eq!(f.near.len(), 1, "{f:?}");
        let pair = &f.near[0];
        assert_eq!((pair.a, pair.b), ((2, 3), (2, 4)));
        assert!((pair.distance - 0.02).abs() < 1e-12, "{pair:?}");
        assert_eq!(pair.join_bound, Some(0.5 * pair.distance));
        assert!((pair.midpoint.y - (p[1] + 0.01)).abs() < 1e-12);
        assert!(f.creases.is_empty(), "one pair is no run: {f:?}");
        // the same two points tied as one point are not a finding, nor are points within the
        // coincidence tolerance
        let f = check_net(&surface(&net, 3, 3), &[vec![(2, 3), (2, 4)]], 1e-9).unwrap();
        assert!(f.near.is_empty(), "{f:?}");
        let f = check_net(&surface(&net, 3, 3), &[], 0.05).unwrap();
        assert!(f.near.is_empty(), "{f:?}");
    }

    /// Two neighbouring rows (u indices 2 and 3) run close, their gaps shrinking linearly from
    /// 0.8 to 0.1 along v; one point of the second row slipped 1.5 along the run is the
    /// outlier, found as an along-run slip of that point, against a falling law.
    #[test]
    fn a_crease_with_a_linear_law_and_one_slipped_point_flags_the_point() {
        let cols = 8;
        let mut net = grid(6, cols);
        let second = net[2].clone();
        for (j, (q, p)) in net[3].iter_mut().zip(&second).enumerate() {
            let gap = 0.8 - 0.1 * j as f64;
            *q = [p[0] + gap, p[1], p[2]];
        }
        // the even crease alone is a design: no finding
        let f = check_net(&surface(&net, 3, 3), &[], 1e-9).unwrap();
        assert!(f.creases.is_empty() && f.near.is_empty(), "{f:?}");
        net[3][4][1] += 1.5;
        let f = check_net(&surface(&net, 3, 3), &[], 1e-9).unwrap();
        assert_eq!(f.creases.len(), 1, "{f:?}");
        let c = &f.creases[0];
        assert_eq!(
            (c.direction, c.lines, c.run),
            (Direction::U, [2, 3], [0, cols - 1]),
            "{c:?}"
        );
        // 0.8 at the run's start, falling to 0.1; the last two gaps are within the floor (0.25)
        assert_eq!(c.law.trend, GapTrend::Falling, "{c:?}");
        assert!(
            (c.law.start - 0.8).abs() < 1e-9 && (c.law.end - 0.1).abs() < 1e-9,
            "{c:?}"
        );
        assert_eq!(c.law.hard, Some([6, 7]), "{c:?}");
        assert_eq!(c.outliers.len(), 1, "{c:?}");
        let o = &c.outliers[0];
        assert_eq!((o.index, o.point), (4, (3, 4)), "{o:?}");
        assert!(
            o.along_run && (o.along - 1.5).abs() < 1e-9 && o.across < 1e-9,
            "{o:?}"
        );
        assert!((o.off - (o.gap - o.law_gap)).abs() < 1e-12, "{o:?}");
        assert!((o.law_gap - 0.4).abs() < 1e-9, "{o:?}");
        assert!(
            (o.gap - (0.4_f64 * 0.4 + 1.5 * 1.5).sqrt()).abs() < 1e-9,
            "{o:?}"
        );
        assert_eq!(c.turns, 0, "{c:?}");
        assert_eq!(c.multiplicity, 3);
        assert!(c.parameter > 0.0 && c.parameter < 1.0, "{c:?}");
        assert!(f.near.is_empty(), "the run's pairs are its own: {f:?}");
    }

    /// Rows 2 and 3 of a net with the given gaps along v (row 3 off row 2 along x).
    fn crease_net(gaps: &[f64]) -> Vec<Vec<[f64; 3]>> {
        let mut net = grid(6, gaps.len());
        let second = net[2].clone();
        for ((q, p), g) in net[3].iter_mut().zip(&second).zip(gaps) {
            *q = [p[0] + g, p[1], p[2]];
        }
        net
    }

    /// A crease hard (gaps 0) along part of the run and then fading smoothly, not linearly, is a
    /// design; so is a fade that doubles every step. One point slipped 1.5 along the run in the
    /// fade is the one outlier, judged against its neighbours' gaps, not against a fitted line.
    #[test]
    fn a_hard_then_fading_crease_is_a_design_and_a_slip_in_it_is_found() {
        let hard_then_fade = [0.0, 0.0, 0.0, 0.05, 0.2, 0.45, 0.8, 1.25];
        let f = check_net(&surface(&crease_net(&hard_then_fade), 3, 3), &[], 1e-9).unwrap();
        assert!(f.creases.is_empty() && f.near.is_empty(), "{f:?}");
        let doubling: Vec<f64> = (0..8).map(|j| 0.015 * f64::from(1_u32 << j)).collect();
        let f = check_net(&surface(&crease_net(&doubling), 3, 3), &[], 1e-9).unwrap();
        assert!(f.creases.is_empty() && f.near.is_empty(), "{f:?}");

        let mut net = crease_net(&hard_then_fade);
        net[3][5][1] += 1.5;
        let f = check_net(&surface(&net, 3, 3), &[], 1e-9).unwrap();
        assert_eq!(f.creases.len(), 1, "{f:?}");
        let c = &f.creases[0];
        assert_eq!(
            (c.direction, c.lines, c.run),
            (Direction::U, [2, 3], [0, 7]),
            "{c:?}"
        );
        assert_eq!(c.law.trend, GapTrend::Rising, "{c:?}");
        // the hard stretch: the gaps within the floor (0.25) at the run's start
        assert_eq!(c.law.hard, Some([0, 4]), "{c:?}");
        assert!(
            c.law.start.abs() < 1e-12 && (c.law.end - 1.25).abs() < 1e-9,
            "{c:?}"
        );
        assert_eq!(c.outliers.len(), 1, "{c:?}");
        let o = &c.outliers[0];
        assert_eq!((o.index, o.point), (5, (3, 5)), "{o:?}");
        // across: the fade bends between the neighbours' gaps (0.5 expected, 0.45 there)
        assert!(
            o.along_run && (o.along - 1.5).abs() < 1e-9 && (o.across - 0.05).abs() < 1e-9,
            "{o:?}"
        );
        // expected midway between its neighbours' gaps, 0.2 and 0.8
        assert!((o.law_gap - 0.5).abs() < 1e-9, "{o:?}");
        assert_eq!(c.turns, 0, "{c:?}");
    }

    /// Gaps that shrink and grow again (the edge that comes and goes) turn, with or without an
    /// outlier; the run lies along u when two columns run close.
    #[test]
    fn gaps_that_come_and_go_turn() {
        let rows = 7;
        let mut net = grid(rows, 6);
        let gaps = [0.8, 0.5, 0.2, 0.5, 0.8, 0.5, 0.2];
        for (i, g) in gaps.iter().enumerate() {
            let p = net[i][1];
            net[i][2] = [p[0], p[1] + g, p[2]];
        }
        let f = check_net(&surface(&net, 3, 3), &[], 1e-9).unwrap();
        assert_eq!(f.creases.len(), 1, "{f:?}");
        let c = &f.creases[0];
        assert_eq!(
            (c.direction, c.lines, c.run),
            (Direction::V, [1, 2], [0, rows - 1]),
            "{c:?}"
        );
        // the valleys and the peak are turns, not slips
        assert_eq!((c.turns, c.outliers.len()), (2, 0), "{c:?}");
        assert_eq!(c.law.trend, GapTrend::Turning, "{c:?}");
        assert_eq!(c.gaps.len(), rows);
        assert!(
            c.gaps
                .iter()
                .zip(gaps)
                .all(|(r, g)| (r.gap - g).abs() < 1e-12),
            "{c:?}"
        );
    }

    /// A crease that comes and goes slowly, every step within the floor, turns all the same.
    #[test]
    fn gaps_that_drift_back_turn() {
        let gaps = [0.8, 0.7, 0.6, 0.5, 0.4, 0.5, 0.6, 0.7];
        let f = check_net(&surface(&crease_net(&gaps), 3, 3), &[], 1e-9).unwrap();
        assert_eq!(f.creases.len(), 1, "{f:?}");
        let c = &f.creases[0];
        assert_eq!(
            (c.turns, c.outliers.len(), c.law.trend),
            (1, 0, GapTrend::Turning),
            "{c:?}"
        );
    }

    #[test]
    fn degenerate_nets_find_nothing_and_do_not_fail() {
        // every point one point
        let one = vec![vec![[1.0, 2.0, 3.0]; 4]; 4];
        let f = check_net(&surface(&one, 3, 3), &[], 1e-9).unwrap();
        assert_eq!((f.spacing, f.near.len(), f.creases.len()), (0.0, 0, 0));
        // a 2 by 2 bilinear net, a tolerance that is no number
        let flat = vec![
            vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        ];
        let f = check_net(&surface(&flat, 1, 1), &[vec![(9, 9)]], f64::NAN).unwrap();
        assert!(f.near.is_empty() && f.creases.is_empty(), "{f:?}");
        // huge coordinates
        let mut far = grid(5, 5);
        far[0][0] = [1e300, -1e300, 1e300];
        assert!(check_net(&surface(&far, 3, 3), &[], 1e-9).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
