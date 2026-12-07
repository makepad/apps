
    use super::*;
    use crate::math::EFF_ZERO;

    fn sorted(r: &Roots) -> Vec<f64> {
        let mut v = r.to_vec();
        v.sort_by(f64::total_cmp);
        v
    }

    fn close(a: &[f64], b: &[f64], tol: f64) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol)
    }

    // prog_test my_test_polynomial (smCurveTest.cpp).
    #[test]
    fn quadratic_upstream_cases() {
        let r = solve_quadratic(&[2.0, 3.0, 1.0], EFF_ZERO);
        assert_eq!(r.len(), 2);
        assert!((r[0] + r[1] + 3.0).abs() < EFF_ZERO);
        assert_eq!(solve_quadratic(&[2.0, 7.0, 6.0], EFF_ZERO).len(), 2);
        let r = solve_quadratic(&[1.0, 2.0, 1.0], EFF_ZERO);
        assert_eq!(r.len(), 1);
        assert!((r[0] + 1.0).abs() < EFF_ZERO);
        assert!(solve_quadratic(&[1.0, -1.0, 1.0], EFF_ZERO).is_empty());
    }

    #[test]
    fn quadratic_degenerate() {
        assert!(solve_quadratic(&[1.0, 0.0, 0.0], EFF_ZERO).is_empty());
        assert_eq!(
            solve_quadratic(&[2.0, 4.0, 0.0], EFF_ZERO).as_slice(),
            &[-0.5]
        );
        assert_eq!(
            solve_quadratic(&[0.0, 0.0, 3.0], EFF_ZERO).as_slice(),
            &[0.0]
        );
        assert_eq!(
            solve_quadratic(&[0.0, 2.0, 1.0], EFF_ZERO).as_slice(),
            &[0.0, -2.0]
        );
        // Slightly negative discriminant above the tolerance but below sqrt(eff zero).
        assert_eq!(solve_quadratic(&[1.0 + 1e-8, 2.0, 1.0], EFF_ZERO).len(), 1);
    }

    #[test]
    fn cubic_upstream_cases() {
        let r = solve_cubic(&[6.0, 11.0, 6.0, 1.0], EFF_ZERO);
        assert!(close(&sorted(&r), &[-3.0, -2.0, -1.0], 1e-9));
        let r = solve_cubic(&[1.0, 3.0, 3.0, 1.0], EFF_ZERO);
        assert!(close(&r, &[-1.0], 1e-9));
        let r = solve_cubic(&[2.0, 5.0, 4.0, 1.0], EFF_ZERO);
        assert!(close(&sorted(&r), &[-2.0, -1.0], 1e-9));
        let r = solve_cubic(&[1.0, 0.0, 0.0, 1.0], EFF_ZERO);
        assert!(close(&r, &[-1.0], 1e-12));
    }

    #[test]
    fn shifting_a_cubic_with_a_double_root_does_not_split_it() {
        // (x - 20.25)^2 (x - 20.4375) has exact binary coefficients.
        let coefficients = [-2145447.0 / 256.0, 39609.0 / 32.0, -975.0 / 16.0, 1.0];
        let actual = sorted(&solve_cubic(&coefficients, EFF_ZERO));
        assert!(close(&actual, &[20.25, 20.4375], 1e-9), "{actual:?}");
    }

    #[test]
    fn cubic_falls_back_to_quadratic() {
        let r = solve_cubic(&[2.0, 3.0, 1.0, 0.0], EFF_ZERO);
        assert!(close(&sorted(&r), &[-2.0, -1.0], 1e-12));
    }

    #[test]
    fn quartic_upstream_cases() {
        let r = solve_quartic(&[-24.0, -38.0, -13.0, 2.0, 1.0], EFF_ZERO);
        assert!(close(&sorted(&r), &[-3.0, -2.0, -1.0, 4.0], 1e-9));
        let r = solve_quartic(&[1.0, 4.0, 6.0, 4.0, 1.0], EFF_ZERO);
        assert!(close(&r, &[-1.0], 1e-9));
        let r = solve_quartic(&[2.0, 7.0, 9.0, 5.0, 1.0], EFF_ZERO);
        assert_eq!(r.len(), 2);
        let r = solve_quartic(&[1.0, 0.0, -2.0, 0.0, 1.0], EFF_ZERO);
        assert!(close(&sorted(&r), &[-1.0, 1.0], 1e-9));
    }

    #[test]
    fn quartic_resolves_three_nearby_simple_roots() {
        // (x + 11/16)(x - 1/128)(x - 1/32)(x - 3/64), with exact binary coefficients.
        let expected = [-11.0 / 16.0, 1.0 / 128.0, 1.0 / 32.0, 3.0 / 64.0];
        let coefficients = [
            -33.0 / 4194304.0,
            371.0 / 262144.0,
            -467.0 / 8192.0,
            77.0 / 128.0,
            1.0,
        ];
        let actual = sorted(&solve_quartic(&coefficients, EFF_ZERO));
        assert!(close(&actual, &expected, 1e-10), "{actual:?}");
    }

    #[test]
    fn quartic_degenerate() {
        // Falls back to the cubic, duplicates removed.
        let r = solve_quartic(&[6.0, 11.0, 6.0, 1.0, 0.0], EFF_ZERO);
        assert_eq!(r.len(), 3);
        // x^4 + 1 = 0 has no real roots.
        assert!(solve_quartic(&[1.0, 0.0, 0.0, 0.0, 1.0], EFF_ZERO).is_empty());
        // x^4 - x = 0: r == 0 branch, roots 0 and 1.
        let r = solve_quartic(&[0.0, -1.0, 0.0, 0.0, 1.0], EFF_ZERO);
        assert!(close(&sorted(&r), &[0.0, 1.0], 1e-9));
        // Tolerance above one: resolvent cubic has no root, port uses z = 0.
        let _ = solve_quartic(&[1.0, 2.0, 3.0, 4.0, 5.0], 2.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
