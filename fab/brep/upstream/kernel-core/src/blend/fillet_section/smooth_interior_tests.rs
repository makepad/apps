
    use super::*;
    use crate::math::det;

    #[test]
    fn sided_jumps_cancel_first_and_second_derivative_jumps() {
        for eps in [1e-5, 0.15, 2.0] {
            let (a, a2) = correction_kernels(0.0, eps, true).unwrap();
            let (b, b2) = correction_kernels(0.0, eps, false).unwrap();
            assert_eq!(b.value, a.value);
            assert_eq!(b.first - a.first, 1.0);
            assert_eq!(b.second, a.second);
            assert_eq!(b2.value, a2.value);
            assert_eq!(b2.first, a2.first);
            assert_eq!(b2.second - a2.second, 1.0);
            // G2 changes the shared first derivative; averaging alone omits it.
            assert_eq!(a2.first, -3.0 * eps / 32.0);
        }
    }

    #[test]
    fn endpoint_jets_join_zero_and_match_endpoint_hermite_polynomials() {
        let eps = 0.25;
        for i in -16..=16 {
            let u = f64::from(i) / 16.0;
            let d = eps * u;
            let (g, g2) = correction_kernels(d, eps, false).unwrap();
            let h = 3.0 / 16.0 + u / 2.0 + 3.0 * u * u / 8.0 - det::powi(u, 4) / 16.0;
            let h2 = 3.0 * u / 32.0 + u * u / 4.0 + 3.0 * det::powi(u, 3) / 16.0
                - det::powi(u, 5) / 32.0;
            assert!((g.value - (d.max(0.0) - eps * h)).abs() < 1e-16);
            assert!((g2.value - (det::powi(d.max(0.0), 2) / 2.0 - eps * eps * h2)).abs() < 1e-16);
            let step = if u < 0.0 { 0.0 } else { 1.0 };
            assert!((g.first - (step - (0.5 + 0.75 * u - 0.25 * det::powi(u, 3)))).abs() < 1e-15);
            assert!((g.second + (0.75 - 0.75 * u * u) / eps).abs() < 1e-15);
            assert!(
                (g2.first
                    - (d.max(0.0)
                        - eps
                            * (3.0 / 32.0 + u / 2.0 + 9.0 * u * u / 16.0
                                - 5.0 * det::powi(u, 4) / 32.0)))
                    .abs()
                    < 1e-15
            );
            assert!(
                (g2.second - (step - (0.5 + 9.0 * u / 8.0 - 5.0 * det::powi(u, 3) / 8.0))).abs()
                    < 1e-15
            );
        }
        for d in [-1.0, -eps, eps, 1.0] {
            assert_eq!(
                correction_kernels(d, eps, false).unwrap(),
                (CorrectionJet::default(), CorrectionJet::default())
            );
        }
        for d in [-eps * (1.0 - 1e-6), eps * (1.0 - 1e-6)] {
            let (g, g2) = correction_kernels(d, eps, false).unwrap();
            assert!(g.value.abs() < 1e-17 && g.first.abs() < 1e-12 && g.second.abs() < 1e-5);
            assert!(g2.value.abs() < 1e-17 && g2.first.abs() < 1e-12 && g2.second.abs() < 1e-5);
        }
    }

    #[test]
    fn shrinking_window_has_the_designs_normal_and_tangential_rail_orders() {
        for t in [1e-3, 1e-4, 1e-5] {
            let lambda = 0.15;
            let eps = lambda * 4.0 * t * (1.0 - t);
            let (g, g2) = correction_kernels(eps / 3.0, eps, false).unwrap();
            // Synthetic jumps with the design's orders: Delta_N=t²,
            // Delta2_N=t, Delta_T=t, Delta2_T=1. This checks kernel scaling,
            // not that a particular face satisfies these compatibility orders.
            assert!((t * t * g.value + t * g2.value).abs() <= 0.2 * det::powi(t, 3));
            assert!((t * g.value + g2.value).abs() <= 0.2 * det::powi(t, 2));
            assert!((t * t * g.second).abs() <= 2.0 * t);
            assert!(g2.second.abs() <= 0.5);
        }
    }

    #[test]
    fn invalid_widths_and_unrepresentable_jets_are_errors() {
        for eps in [0.0, -1.0, f64::INFINITY, f64::NAN, f64::MIN_POSITIVE / 16.0] {
            assert!(correction_kernels(0.0, eps, false).is_err());
        }
        assert!(correction_kernels(f64::NAN, 1.0, false).is_err());
    }

    #[test]
    fn large_width_does_not_overflow_a_representable_station_jet() {
        let eps = f64::MAX / 2.0;
        let (g, g2) = correction_kernels(0.0, eps, false).unwrap();
        assert_eq!(g.value, -eps * (3.0 / 16.0));
        assert_eq!(g.second, -0.75 / eps);
        assert!(g.second < 0.0);
        assert_eq!(g2.first, -eps * (3.0 / 32.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
