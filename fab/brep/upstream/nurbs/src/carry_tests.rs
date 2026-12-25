
    use super::*;

    /// A quadratic over [0, 2] from (0, 0, 0) by (1, 0, 0) to (2, 0, 0), its last weight 2
    /// (homogeneous (4, 0, 0, 2)). Carried to x = 3 over a span of 1, the tail piece's points
    /// are halfway, x = 2.5, and x = 3, each times the end's weight 2: 5 and 6. The knots end
    /// 2, 2 (one fewer than before) then 3, 3, 3. Carried to x = -1 over a span of 0.5, the
    /// head piece's points from the far end are x = -1 and -0.5 (weight 1), and the knots begin
    /// -0.5 three times, then 0, 0.
    #[test]
    fn a_spline_is_carried_on_straight_from_both_ends() {
        let knots = [0.0, 0.0, 0.0, 2.0, 2.0, 2.0];
        let points = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [4.0, 0.0, 0.0, 2.0],
        ];
        let head = Some((
            Vec3 {
                x: -1.0,
                y: 0.0,
                z: 0.0,
            },
            0.5,
        ));
        let tail = Some((
            Vec3 {
                x: 3.0,
                y: 0.0,
                z: 0.0,
            },
            1.0,
        ));
        let (k, p) = carried_straight(&knots, &points, head, tail).unwrap();
        assert_eq!(k, [-0.5, -0.5, -0.5, 0.0, 0.0, 2.0, 2.0, 3.0, 3.0, 3.0]);
        let x: Vec<[f64; 2]> = p.iter().map(|p| [p[0], p[3]]).collect();
        assert_eq!(
            x,
            [
                [-1.0, 1.0],
                [-0.5, 1.0],
                [0.0, 1.0],
                [1.0, 1.0],
                [4.0, 2.0],
                [5.0, 2.0],
                [6.0, 2.0]
            ]
        );
    }

    /// A span of 1e-12 on a range of 2 is under 2e-9, and 2 + 1e-20 is 2 itself: neither is a
    /// knot span, so nothing is made.
    #[test]
    fn a_span_lost_in_the_end_knot_is_refused() {
        let knots = [0.0, 0.0, 2.0, 2.0];
        let points = [[0.0, 0.0, 0.0, 1.0], [2.0, 0.0, 0.0, 1.0]];
        for span in [1e-12, 1e-20] {
            let to = Vec3 {
                x: 3.0,
                y: 0.0,
                z: 0.0,
            };
            assert_eq!(
                carried_straight(&knots, &points, None, Some((to, span))),
                None
            );
            assert_eq!(
                carried_straight(&knots, &points, Some((to, span)), None),
                None
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
