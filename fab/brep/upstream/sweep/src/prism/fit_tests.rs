
    use super::*;

    /// `n` nodes evenly round the circle of radius 10 about the origin.
    fn ring(n: usize) -> Vec<Point2> {
        (0..n)
            .map(|i| {
                let angle = i as f64 * std::f64::consts::TAU / n as f64;
                Point2::new(det::cos(angle) * 10., det::sin(angle) * 10.)
            })
            .collect()
    }

    /// A coarse polygon is no circle (six nodes, or sixteen whose chords are off the arc by more
    /// than the tolerance): its corners stay, none rounded. Within the tolerance sixteen nodes
    /// are the exact circle.
    #[test]
    fn coarse_polygons_are_not_rounded_and_a_fine_one_is_the_circle() {
        let FittedLoop::Polygon(corners) = fit_loop(&ring(6), 1., 1e-6).unwrap() else {
            panic!("a hexagon is no circle")
        };
        assert_eq!(corners.len(), 6);
        let FittedLoop::Polygon(corners) = fit_loop(&ring(16), 0.001, 1e-6).unwrap() else {
            panic!("too coarse for 0.001")
        };
        assert_eq!(corners.len(), 16);
        let FittedLoop::Circle { center, radius } = fit_loop(&ring(16), 0.2, 1e-6).unwrap() else {
            panic!("not the circle")
        };
        assert!(
            dist(center, Point2::new(0., 0.)) < 1e-9 && (radius - 10.).abs() < 1e-9,
            "centre {center:?}, radius {radius}"
        );
    }

    /// A square sampled with nodes along its sides (the first node mid-side) is its four corners,
    /// in order; a node off a side by more than the allowance stays a corner.
    #[test]
    fn straight_runs_join_into_the_corners() {
        let mut nodes = Vec::new();
        for (a, b) in [
            ((0., 0.), (10., 0.)),
            ((10., 0.), (10., 10.)),
            ((10., 10.), (0., 10.)),
            ((0., 10.), (0., 0.)),
        ] {
            for k in 0..5 {
                let t = f64::from(k) / 5.;
                nodes.push(Point2::new(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        nodes.rotate_left(2);
        let corners = straight_runs_joined(&nodes, 1e-6).unwrap();
        let expect = [(10., 0.), (10., 10.), (0., 10.), (0., 0.)].map(|(x, y)| Point2::new(x, y));
        assert_eq!(corners, expect);
        nodes[7].x += 1e-3;
        assert!(straight_runs_joined(&nodes, 1e-6)
            .unwrap()
            .contains(&nodes[7]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
