
    use super::*;
    use cad_geom::det::DetMath;

    /// A circle of radius `r` about the origin in the xy plane from angle `a0` to `a1`
    /// (radians, at most a half turn), as a rational quadratic arc: its knots and homogeneous
    /// points.
    fn arc(r: f64, a0: f64, a1: f64) -> (Vec<f64>, Vec<[f64; 4]>) {
        let half = 0.5 * (a1 - a0);
        let w = half.det_cos();
        let mid = 0.5 * (a0 + a1);
        let m = r / w;
        let points = vec![
            [r * a0.det_cos(), r * a0.det_sin(), 0.0, 1.0],
            [w * m * mid.det_cos(), w * m * mid.det_sin(), 0.0, w],
            [r * a1.det_cos(), r * a1.det_sin(), 0.0, 1.0],
        ];
        (vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], points)
    }

    /// The point of `edge` at `t`, projected.
    fn at(edge: &RingEdge<'_>, t: f64) -> Vec3 {
        let space = Space::new(edge.degree, edge.knots.to_vec()).unwrap();
        let [x, y, z, w] = space.eval(edge.points, t, 0).unwrap();
        HPoint { x, y, z, w }.project().unwrap()
    }

    /// Each side's pieces run on from the last and share the side's fractions from 0 to 1, and
    /// the sides close the loop.
    fn assert_chained(edges: &[RingEdge<'_>], sides: &[Vec<RingPiece>]) {
        assert_eq!(sides.len(), 4);
        for (i, side) in sides.iter().enumerate() {
            assert_eq!(side.first().unwrap().at[0], 0.0);
            assert_eq!(side.last().unwrap().at[1], 1.0);
            for w in side.windows(2) {
                assert_eq!(w[0].at[1], w[1].at[0]);
            }
            let end = side.last().unwrap();
            let next = sides[(i + 1) % 4].first().unwrap();
            let (a, b) = (
                at(&edges[end.edge], end.range[1]),
                at(&edges[next.edge], next.range[0]),
            );
            assert!(
                a.dist(b) <= 1e-12,
                "side {i} ends at {a:?}, the next starts at {b:?}"
            );
        }
    }

    /// A whole circle in one edge, its quarters joined at knots: the ring's breaks are those
    /// knots exactly, a quarter of the circle each.
    #[test]
    fn a_circle_in_one_edge_breaks_at_its_quarter_knots() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let knots = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let points = vec![
            [10.0, 0.0, 0.0, 1.0],
            [10.0 * s, 10.0 * s, 0.0, s],
            [0.0, 10.0, 0.0, 1.0],
            [-10.0 * s, 10.0 * s, 0.0, s],
            [-10.0, 0.0, 0.0, 1.0],
            [-10.0 * s, -10.0 * s, 0.0, s],
            [0.0, -10.0, 0.0, 1.0],
            [10.0 * s, -10.0 * s, 0.0, s],
            [10.0, 0.0, 0.0, 1.0],
        ];
        let edges = [RingEdge {
            degree: 2,
            knots: &knots,
            points: &points,
        }];
        let sides = ring_sides(&edges, &[false]).unwrap();
        assert_chained(&edges, &sides);
        for (i, side) in sides.iter().enumerate() {
            let q = 0.25 * i as f64;
            assert_eq!(side.len(), 1, "side {i}: {side:?}");
            assert_eq!(side[0].range, [q, q + 0.25], "side {i}");
        }
    }

    /// Three arcs of a third of a circle each, meeting smoothly: no vertex is near a quarter of
    /// the loop's length, so three breaks fall inside arcs, each a quarter turn on from the
    /// last (to the length tables' sampling), and two sides span a vertex.
    #[test]
    fn three_smooth_arcs_break_at_quarter_turns() {
        let third = 2.0 * std::f64::consts::PI / 3.0;
        let arcs: Vec<(Vec<f64>, Vec<[f64; 4]>)> = (0..3)
            .map(|k| arc(5.0, third * f64::from(k), third * f64::from(k + 1)))
            .collect();
        let edges: Vec<RingEdge<'_>> = arcs
            .iter()
            .map(|(knots, points)| RingEdge {
                degree: 2,
                knots,
                points,
            })
            .collect();
        let sides = ring_sides(&edges, &[false; 3]).unwrap();
        assert_chained(&edges, &sides);
        for (i, side) in sides.iter().enumerate() {
            let start = side[0];
            let p = at(&edges[start.edge], start.range[0]);
            let angle = p.y.det_atan2(p.x).rem_euclid(2.0 * std::f64::consts::PI);
            let want = std::f64::consts::FRAC_PI_2 * i as f64;
            assert!(
                (angle - want).abs() < 1e-3,
                "side {i} starts at {angle}, not {want}"
            );
        }
        assert_eq!(
            sides.iter().filter(|s| s.len() == 2).count(),
            2,
            "{sides:?}"
        );
    }

    /// A loop of no length has no ring.
    #[test]
    fn a_loop_of_no_length_has_no_ring() {
        let knots = [0.0, 0.0, 1.0, 1.0];
        let points = [[1.0, 2.0, 3.0, 1.0]; 2];
        let edge = RingEdge {
            degree: 1,
            knots: &knots,
            points: &points,
        };
        assert_eq!(ring_sides(&[edge, edge], &[false, false]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
