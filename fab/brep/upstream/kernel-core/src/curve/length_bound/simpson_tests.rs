
    use super::*;

    /// The pair factors over their binomials, for the cubic: `N`'s degree-4 coefficients are
    /// `3 (A_1 w_0 - A_0 w_1)`, `3/2 (A_2 w_0 - A_0 w_2)`,
    /// `(A_3 w_0 - A_0 w_3) / 2 + 3/2 (A_2 w_1 - A_1 w_2)`, `3/2 (A_3 w_1 - A_1 w_3)` and
    /// `3 (A_3 w_2 - A_2 w_3)`, which at the start give `N(0) = 3 (A_1 w_0 - A_0 w_1)`, the
    /// hodograph's numerator there from `A'(0) = 3 (A_1 - A_0)` and `W'(0) = 3 (w_1 - w_0)`.
    #[test]
    fn the_cubic_numerator_factors() {
        let factor = |i: usize, j: usize| {
            (i - j) as f64 * binomial(3, i) * binomial(3, j) / binomial(4, i + j - 1)
        };
        assert_eq!(factor(1, 0), 3.0);
        assert_eq!(factor(2, 0), 1.5);
        assert_eq!(factor(3, 0), 0.5);
        assert_eq!(factor(2, 1), 1.5);
        assert_eq!(factor(3, 1), 1.5);
        assert_eq!(factor(3, 2), 3.0);
    }

    /// The Taylor coefficients of `t³` in Bernstein form `[0, 0, 0, 1]` hold its derivatives over
    /// `k!` at every parameter in `[0, 1]`: `t³` in `[0, 1]`, `3t²` in `[0, 3]`, `3t` in `[0, 3]`,
    /// `1`, and nothing past the degree.
    #[test]
    fn a_cube_s_taylor_coefficients_hold_its_derivatives() {
        let b = Bernstein([0.0, 0.0, 0.0, 1.0].map(Ivl::from).to_vec());
        let c = b.coefficients();
        assert_eq!(c.len(), 4);
        let holds = |x: Ivl, lo: f64, hi: f64| x.lo <= lo && hi <= x.hi;
        assert!(holds(c[0], 0.0, 1.0) && holds(c[1], 0.0, 3.0), "{c:?}");
        assert!(holds(c[2], 0.0, 3.0) && holds(c[3], 1.0, 1.0), "{c:?}");
        let [s0, s1, s2] = b.samples().unwrap();
        assert!(holds(s0, 0.0, 0.0) && holds(s1, 0.125, 0.125) && holds(s2, 1.0, 1.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
