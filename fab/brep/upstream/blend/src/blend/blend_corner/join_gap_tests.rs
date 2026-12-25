
    use super::*;
    use crate::math::det;

    fn exact(value: f64) -> Bounded {
        Bounded { value, bound: 0.0 }
    }

    fn straight(arc: f64) -> EdgeBend {
        EdgeBend {
            curvature: 0.0,
            arc,
        }
    }

    fn close(got: f64, want: f64) -> bool {
        (got - want).abs() <= 1e-14 * want.abs()
    }

    // These check that the code computes the formulas of the module docs, rounded up: the
    // bound itself is proved there.
    #[test]
    fn the_overlap_gap_computes_its_formula() {
        let beta = 5.9e-5_f64;
        let (c, s) = (exact(det::cos(beta)), exact(det::sin(beta)));
        // equal reaches, straight edges: R (sec beta - 1)
        let gap = overlap_gap([exact(1.0); 2], c, s, [straight(1.0); 2]).unwrap();
        let want = 1.0 / det::cos(beta) - 1.0;
        assert!(gap.value >= want && gap.value <= want + 1e-15, "{gap:?}");
        assert!(gap.bound < 1e-14, "{gap:?}");
        // a rail of an edge of curvature 0.625 at reach 1: kr = 0.625 / 0.375, the sagitta
        // over X = 2 tan beta, times sec beta
        let bent = EdgeBend {
            curvature: 0.625,
            arc: 1.0,
        };
        let gap = overlap_gap([exact(1.0); 2], c, s, [bent, straight(1.0)]).unwrap();
        let kr = 0.625 / 0.375;
        let x = 2.0 * det::tan(beta);
        let sag = kr * x * x / (1.0 + (1.0 - kr * kr * x * x).sqrt());
        let want = 1.0 / det::cos(beta) - 1.0 + sag / det::cos(beta);
        assert!(
            gap.value >= want && close(gap.value, want),
            "{gap:?} {want}"
        );
        // unequal reaches stand apart by their difference: first order
        let gap = overlap_gap(
            [exact(1.0), exact(0.9)],
            exact(1.0),
            exact(0.0),
            [straight(1.0); 2],
        )
        .unwrap();
        assert!((gap.value - 0.1).abs() < 1e-15);
        // the inputs' bounds carry through
        let wide = Bounded {
            value: 1.0,
            bound: 1e-12,
        };
        let gap = overlap_gap([wide, exact(1.0)], c, s, [straight(1.0); 2]).unwrap();
        assert!(gap.bound >= 1e-12, "{gap:?}");
    }

    #[test]
    fn a_curvature_over_a_square_is_bounded_from_above() {
        // `fma` rounds once, so its sign is the sign of the exact `r den^2 - num`: with `den^2`
        // exact (an integer below 2^26), it proves `r >= num / den^2` exactly.
        for den in 1..=200_u32 {
            let den = f64::from(den);
            for num in [1.0, 2.0, 3.0, 7.0, 10.0, 0.1, 1e-3, 123.456, 1e9] {
                let r = over_square(num, den);
                assert!(r.mul_add(den * den, -num) >= 0.0, "{num} / {den}^2 <= {r}");
                assert!(
                    r <= num / (den * den) * (1.0 + 1e-14),
                    "{num} / {den}^2: {r}"
                );
            }
        }
        // the old form rounded the square up, which made the quotient smaller than the exact
        // one: 1 / 5^2 came out below 1 / 25
        let old = up(1.0 / up(25.0, 1), 1);
        assert!(old.mul_add(25.0, -1.0) < 0.0, "{old}");
    }

    #[test]
    fn the_sagitta_exceeds_the_quadratic_term() {
        // k x^2 / (1 + sqrt(1 - k^2 x^2)) > k x^2 / 2, by 7% near k x = 1/2
        let sag = sagitta(1.0, 0.499).unwrap();
        assert!(
            close(
                sag,
                0.499 * 0.499 / (1.0 + (1.0 - 0.499_f64 * 0.499).sqrt())
            ),
            "{sag}"
        );
        assert!(sag > 0.5 * 0.499 * 0.499 * 1.07);
        assert_eq!(sagitta(1.0, 0.51), None);
        assert_eq!(sagitta(f64::NAN, 0.1), None);
        assert_eq!(sagitta(-1.0, 0.1), None);
        assert_eq!(sagitta(0.0, 1e6), Some(0.0));
    }

    #[test]
    fn the_overlap_gap_refuses_what_it_cannot_bound() {
        let one = [exact(1.0); 2];
        let flat = [straight(1.0); 2];
        assert_eq!(overlap_gap(one, exact(0.0), exact(1.0), flat), None);
        assert_eq!(overlap_gap(one, exact(-0.5), exact(0.8), flat), None);
        assert_eq!(
            overlap_gap([exact(f64::NAN), exact(1.0)], exact(1.0), exact(0.0), flat),
            None
        );
        assert_eq!(
            overlap_gap([exact(1.0), exact(-1.0)], exact(1.0), exact(0.0), flat),
            None
        );
        // a zero reach, or one not proved positive: the crossing argument needs `R2 > 0`
        assert_eq!(
            overlap_gap([exact(1.0), exact(0.0)], exact(1.0), exact(0.0), flat),
            None
        );
        let unsure_reach = Bounded {
            value: 1e-12,
            bound: 2e-12,
        };
        assert_eq!(
            overlap_gap([exact(1.0), unsure_reach], exact(1.0), exact(0.0), flat),
            None
        );
        assert_eq!(overlap_gap(one, exact(f64::NAN), exact(0.0), flat), None);
        // a cosine not proved positive
        let unsure = Bounded {
            value: 1e-20,
            bound: 1e-19,
        };
        assert_eq!(overlap_gap(one, unsure, exact(0.0), flat), None);
        // tan beta past 1/2
        assert_eq!(overlap_gap(one, exact(0.8), exact(0.6), flat), None);
        // a rail that may fold at its reach, or bent too much over its run
        let folded = EdgeBend {
            curvature: 1.0,
            arc: 1.0,
        };
        assert_eq!(
            overlap_gap(one, exact(1.0), exact(0.0), [folded, straight(1.0)]),
            None
        );
        let tight = EdgeBend {
            curvature: 0.9,
            arc: 1.0,
        };
        assert_eq!(
            overlap_gap(one, exact(0.9), exact(0.4), [tight, straight(1.0)]),
            None
        );
        // a curvature bound over less edge than the rail runs: 1.05 X
        let beta = 1e-3_f64;
        let x = 2.0 * det::tan(beta);
        let (c, s) = (exact(det::cos(beta)), exact(det::sin(beta)));
        assert_eq!(
            overlap_gap(one, c, s, [straight(1.04 * x), straight(1.0)]),
            None
        );
        assert!(overlap_gap(one, c, s, [straight(1.06 * x), straight(1.0)]).is_some());
        assert_eq!(
            overlap_gap(
                one,
                exact(1.0),
                exact(0.0),
                [
                    EdgeBend {
                        curvature: f64::INFINITY,
                        arc: 1.0
                    },
                    straight(1.0)
                ]
            ),
            None
        );
    }

    #[test]
    fn a_rail_s_curvature_bound_follows_its_offset() {
        assert_eq!(rail_curvature(0.0, 1.0), Some(0.0));
        assert!(close(rail_curvature(0.25, 1.0).unwrap(), 0.25 / 0.75));
        assert!(rail_curvature(0.25, 1.0).unwrap() >= 0.25 / 0.75);
        assert!(close(rail_curvature(0.5, 1.0).unwrap(), 1.0));
        assert_eq!(rail_curvature(1.0, 1.0), None);
        assert_eq!(rail_curvature(f64::NAN, 1.0), None);
        assert_eq!(rail_curvature(0.1, -1.0), None);
        assert_eq!(rail_curvature(-0.1, 1.0), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
