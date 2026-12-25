
    use super::*;

    #[test]
    fn long_shallow_loop_crossings_are_not_parallel() {
        let rectangle = |points: [Point2; 4]| {
            points
                .iter()
                .zip(points.iter().cycle().skip(1))
                .map(|(&a, &b)| Seg2::Line { a, b })
                .collect::<Vec<_>>()
        };
        let a = rectangle([
            Point2::new(0.0, 0.0),
            Point2::new(1e14, 0.0),
            Point2::new(1e14, 0.02),
            Point2::new(0.0, 0.02),
        ]);
        for shift in [0.0, 0.5] {
            let b = rectangle([
                Point2::new(0.0, -0.2 + shift),
                Point2::new(1e14, 0.2 + shift),
                Point2::new(1e14, 0.22 + shift),
                Point2::new(0.0, -0.18 + shift),
            ]);
            // Both sloping sides cross y=0 and y=0.02 inside 0<x<1e14.
            // Shifting by 0.5 puts every point at y>=0.3, above A's y<=0.02.
            for (left, right) in [(&a, &b), (&b, &a)] {
                assert_eq!(loops_meet(left, right, 0.001), shift == 0.0);
                let reversed: Vec<_> = right.iter().rev().map(Seg2::reversed).collect();
                assert_eq!(loops_meet(left, &reversed, 0.001), shift == 0.0);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
