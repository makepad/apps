
    use super::*;

    const CUBIC_KNOTS: [f64; 8] = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    const CUBIC: [[f64; 2]; 4] = [[0.0, 0.0], [1.0, 2.0], [3.0, 2.0], [4.0, 0.0]];

    fn cubic() -> Spline {
        spline(3, &CUBIC_KNOTS, &CUBIC).unwrap()
    }

    /// A Bezier cubic's point at its middle is (P0 + 3 P1 + 3 P2 + P3) / 8 and its derivative 3 (P1 - P0 + 2 (P2 - P1) + P3 - P2) / 4.
    #[test]
    fn a_cubics_point_and_derivative_at_its_middle() {
        let d = derivatives(&cubic(), 0.5, 1, true).unwrap();
        assert_eq!(d[0], [2.0, 1.5]);
        assert_eq!(d[1], [4.5, 0.0]);
        assert_eq!(point(&cubic(), 0.5, true).unwrap(), [2.0, 1.5]);
        assert_eq!(
            (degree(&cubic()), knots(&cubic()), control(&cubic())),
            (3, &CUBIC_KNOTS[..], CUBIC.to_vec())
        );
    }

    /// The span of a knot read from the left starts there; from the right it is the one before.
    #[test]
    fn a_span_at_a_knot_from_both_sides() {
        let knots = [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0];
        assert_eq!(knot_span(2, &knots, 1.0, true), Some(3));
        assert_eq!(knot_span(2, &knots, 1.0, false), Some(2));
        assert_eq!(knot_span(2, &knots, 1.5, true), Some(3));
        assert_eq!(knot_span(9, &knots, 1.5, true), None);
    }

    /// On a uniform cubic's middle span at its start the basis is 1/6, 4/6, 1/6, 0 and the values sum to 1.
    #[test]
    fn basis_functions_of_a_uniform_cubic() {
        let knots: Vec<f64> = (0..10).map(f64::from).collect();
        let (span, n) = basis_functions(3, &knots, 4.0, true).unwrap();
        assert_eq!(span, 4);
        let want = [1.0 / 6.0, 4.0 / 6.0, 1.0 / 6.0, 0.0];
        for (a, b) in n.iter().zip(want) {
            assert!((a - b).abs() < 1e-15, "{n:?}");
        }
        assert!((n.iter().sum::<f64>() - 1.0).abs() < 1e-15);
        assert_eq!(basis_functions(3, &knots[..3], 4.0, true), None);
    }

    /// A two-span quadratic cuts into two Bezier quadratics that meet at the knot.
    #[test]
    fn bezier_pieces_of_a_two_span_curve() {
        let knots = [0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0];
        let c = spline(2, &knots, &[[0.0, 0.0], [1.0, 2.0], [3.0, 2.0], [4.0, 0.0]]).unwrap();
        let pieces = bezier_pieces(&c).unwrap();
        assert_eq!(pieces.len(), 2);
        assert_eq!(
            control(&pieces[0]),
            vec![[0.0, 0.0], [1.0, 2.0], [2.0, 2.0]]
        );
        assert_eq!(
            control(&pieces[1]),
            vec![[2.0, 2.0], [3.0, 2.0], [4.0, 0.0]]
        );
    }

    /// Splitting a cubic at its middle and clamping it to a part keep the curve's points.
    #[test]
    fn a_split_and_a_clamp_keep_the_curve() {
        let (a, b) = split(&cubic(), 0.5).unwrap();
        assert_eq!(
            point(&a, 0.25, true).unwrap(),
            point(&cubic(), 0.25, true).unwrap()
        );
        assert_eq!(control(&b).first(), control(&a).last());
        let open = spline(3, &[-1.0, -0.5, 0.0, 0.0, 1.0, 1.0, 1.5, 2.0], &CUBIC).unwrap();
        let c = clamped(&open, [0.0, 1.0]).unwrap();
        assert_eq!(&knot_ends(&c), &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    }

    fn knot_ends(s: &Spline) -> Vec<f64> {
        knots(s).to_vec()
    }

    /// A degree-elevated parabola reduces back to the parabola, and a line has no lower degree to reach.
    #[test]
    fn the_degree_of_an_elevated_parabola_reduces() {
        let parabola = spline(
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            &[[0.0, 0.0], [1.0, 2.0], [2.0, 0.0]],
        )
        .unwrap();
        let elevated = spline(
            3,
            &CUBIC_KNOTS,
            &[
                [0.0, 0.0],
                [2.0 / 3.0, 4.0 / 3.0],
                [4.0 / 3.0, 4.0 / 3.0],
                [2.0, 0.0],
            ],
        )
        .unwrap();
        let back = degree_reduced(&elevated).unwrap();
        assert_eq!(degree(&back), 2);
        assert!(distance_bound(&parabola, &back).unwrap() < 1e-9);
        assert!(degree_reduced(
            &spline(1, &[0.0, 0.0, 1.0, 1.0], &[[0.0, 0.0], [1.0, 1.0]]).unwrap()
        )
        .is_none());
        assert!(
            distance_bound(
                &parabola,
                &spline(
                    2,
                    &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    &[[0.0, 1.0], [1.0, 3.0], [2.0, 1.0]]
                )
                .unwrap()
            )
            .unwrap()
                >= 1.0
        );
    }

    /// A tridiagonal system with a known solution is solved; one that is not positive definite is not.
    #[test]
    fn a_banded_solve_with_a_known_solution() {
        // [[2,-1,0],[-1,2,-1],[0,-1,2]] x = [1,0,1] has x = [1,1,1].
        let rows = [0.0, 2.0, -1.0, -1.0, 2.0, -1.0, -1.0, 2.0, 0.0];
        let x = solve_banded(3, 1, &rows, &[1.0, 0.0, 1.0], 1e-14).unwrap();
        for v in &x {
            assert!((v - 1.0).abs() < 1e-12, "{x:?}");
        }
        let flat = [0.0, 1.0, 1.0, 1.0, 1.0, 0.0];
        assert_eq!(solve_banded(2, 1, &flat, &[1.0, 1.0], 1e-14), None);
        assert_eq!(
            solve_banded(3, 1, &rows[..8], &[1.0, 0.0, 1.0], 1e-14),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
