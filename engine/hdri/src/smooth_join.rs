//! Smooth minimum (union) operator with exact compact support and global `C^2` continuity.
//!
//! For a finite blend width `k > 0`, the operator subtracts a minimal degree-3 polynomial
//! kernel from `min(a, b)` inside the band `|a - b| < k`:
//!
//! ```text
//! smooth_join(a, b, k) = min(a, b) - (k / 6) * h^3,   h = max(0, (k - |a - b|) / k)
//! ```
//!
//! Writing `s = a + b` and `d = a - b`, the function takes the form
//! `0.5 * s + g(d)` where `g(d) = -0.5 * |d| - (k / 6) * (1 - |d| / k)^3` for `|d| < k`
//! and `g(d) = -0.5 * |d|` for `|d| >= k`.
//!
//! At `d = 0`, the derivative jump of `-0.5 * |d|` is cancelled identically by the
//! cubic kernel (`g'(0+) = g'(0-) = 0`), while `g''(0+) = g''(0-) = -1 / k` by symmetry.
//! At `|d| = k`, `g(±k) = -k / 2`, `g'(±k) = ∓1 / 2`, and `g''(±k) = 0`, matching the
//! exterior linear branches through second order. Thus `smooth_join` is globally `C^2`
//! on `R^2`.

/// Smooth union (minimum) of signed distances `a` and `b` over blend width `k`.
///
/// Strictly `C^2`-continuous everywhere in `(a, b)` for any finite `k > 0`.
/// Outside `|a - b| >= k`, returns `a.min(b)` exactly.
///
/// For non-positive or non-finite `k`, falls back to a NaN-safe minimum:
/// returns the other operand if exactly one is NaN, NaN if both are NaN,
/// and `a.min(b)` otherwise.
#[inline]
pub fn smooth_join(a: f32, b: f32, k: f32) -> f32 {
    if a.is_nan() {
        return b;
    }
    if b.is_nan() {
        return a;
    }

    let lo = a.min(b);
    let hi = a.max(b);

    if !(k > 0.0) || !k.is_finite() {
        return lo;
    }
    // Avoid `inf - inf` NaN and keep exact min when either operand is infinite.
    if !lo.is_finite() || !hi.is_finite() {
        return lo;
    }

    // Check compact-support threshold before dividing by `k` to avoid overflow
    // on extreme finite operands (e.g. `±1e20` with tiny `k = 1e-5`).
    let diff = hi - lo;
    if diff >= k {
        return lo;
    }

    let h = ((k - diff) / k).max(0.0);
    lo - (k / 6.0) * (h * h * h)
}

#[cfg(test)]
mod tests {
    use super::smooth_join;

    /// Double-precision reference matching the exact cubic polynomial kernel,
    /// used to verify `C^2` continuity with tight finite-difference steps.
    fn smooth_join_f64(a: f64, b: f64, k: f64) -> f64 {
        let lo = a.min(b);
        let hi = a.max(b);
        let diff = hi - lo;
        if diff >= k {
            return lo;
        }
        let h = (k - diff) / k;
        lo - (k / 6.0) * h * h * h
    }

    #[test]
    fn exact_outside_blend_band() {
        let ks = [1e-4_f32, 0.25, 1.0, 4.5, 100.0];
        let bases = [-50.0_f32, -1.5, 0.0, 1.5, 50.0];
        for &k in &ks {
            for &base in &bases {
                // Exactly at the boundary |a - b| == k
                assert_eq!(smooth_join(base, base + k, k), base);
                assert_eq!(smooth_join(base + k, base, k), base);
                assert_eq!(smooth_join(base - k, base, k), base - k);
                assert_eq!(smooth_join(base, base - k, k), base - k);

                // Strictly outside the band
                let far = k * 1.5 + 0.01;
                assert_eq!(smooth_join(base, base + far, k), base);
                assert_eq!(smooth_join(base + far, base, k), base);
                assert_eq!(smooth_join(base - far, base, k), base - far);
                assert_eq!(smooth_join(base, base - far, k), base - far);
            }
        }
    }

    #[test]
    fn commutativity_across_grid() {
        let vals = [-10.0_f32, -3.1, -1.0, -0.5, -0.1, 0.0, 0.1, 0.5, 1.0, 3.1, 10.0];
        let ks = [0.05_f32, 0.5, 1.0, 3.0, 25.0];
        for &k in &ks {
            for &a in &vals {
                for &b in &vals {
                    assert_eq!(
                        smooth_join(a, b, k),
                        smooth_join(b, a, k),
                        "symmetry failed for a={a}, b={b}, k={k}"
                    );
                }
            }
        }
    }

    #[test]
    fn bounded_error_and_diagonal() {
        let ks = [0.01_f32, 0.3, 1.0, 2.5, 12.0];
        let vals = [-20.0_f32, -2.0, -0.3, 0.0, 0.3, 2.0, 20.0];
        for &k in &ks {
            for &a in &vals {
                // Exact diagonal value: f(a, a, k) = a - k / 6
                let diag = smooth_join(a, a, k);
                let expected = a - k / 6.0;
                let tol = 1e-5 * (1.0 + a.abs() + k);
                assert!(
                    (diag - expected).abs() <= tol,
                    "diagonal mismatch: a={a}, k={k}, got={diag}, expected={expected}"
                );

                for &b in &vals {
                    let v = smooth_join(a, b, k);
                    let m = a.min(b);
                    let eps = 1e-5 * (1.0 + m.abs() + k);
                    assert!(
                        v <= m + eps,
                        "upper bound violated: a={a}, b={b}, k={k}, v={v}, min={m}"
                    );
                    assert!(
                        v >= m - k / 6.0 - eps,
                        "lower bound violated: a={a}, b={b}, k={k}, v={v}, min={m}"
                    );
                }
            }
        }
    }

    #[test]
    fn translation_and_scale_equivariance() {
        let cases = [
            (-1.2_f32, -0.9_f32, 1.0_f32),
            (0.3, 0.8, 1.2),
            (-0.4, 0.4, 0.8),
            (2.0, 5.0, 2.5),
            (1.0, 1.0, 0.7),
        ];
        let shifts = [-10.0_f32, -0.75, 0.0, 1.25, 10.0];
        let scales = [0.05_f32, 0.5, 1.0, 2.5, 16.0];

        for &(a, b, k) in &cases {
            let base = smooth_join(a, b, k);
            for &c in &shifts {
                let shifted = smooth_join(a + c, b + c, k);
                let expected = base + c;
                let tol = 1e-5 * (1.0 + expected.abs());
                assert!(
                    (shifted - expected).abs() <= tol,
                    "translation failed: a={a}, b={b}, k={k}, c={c}, got={shifted}, exp={expected}"
                );
            }
            for &s in &scales {
                let scaled = smooth_join(s * a, s * b, s * k);
                let expected = s * base;
                let tol = 1e-5 * (1.0 + expected.abs());
                assert!(
                    (scaled - expected).abs() <= tol,
                    "scale failed: a={a}, b={b}, k={k}, s={s}, got={scaled}, exp={expected}"
                );
            }
        }
    }

    #[test]
    fn monotonicity_and_partition_of_unity() {
        let k = 1.6_f64;
        let eps = 1e-6_f64;
        for i in -20..=20 {
            let a = i as f64 * 0.15;
            for j in -20..=20 {
                let b = j as f64 * 0.15;
                let dfa = (smooth_join_f64(a + eps, b, k) - smooth_join_f64(a - eps, b, k))
                    / (2.0 * eps);
                let dfb = (smooth_join_f64(a, b + eps, k) - smooth_join_f64(a, b - eps, k))
                    / (2.0 * eps);

                assert!(
                    (-1e-7..=1.0 + 1e-7).contains(&dfa),
                    "df/da out of [0,1]: {dfa} at ({a}, {b})"
                );
                assert!(
                    (-1e-7..=1.0 + 1e-7).contains(&dfb),
                    "df/db out of [0,1]: {dfb} at ({a}, {b})"
                );
                assert!(
                    (dfa + dfb - 1.0).abs() < 1e-7,
                    "partition of unity failed: {dfa} + {dfb} at ({a}, {b})"
                );

                // Direct f32 monotonicity check
                let f0 = smooth_join(a as f32, b as f32, k as f32);
                let fa = smooth_join(a as f32 + 0.05, b as f32, k as f32);
                let fb = smooth_join(a as f32, b as f32 + 0.05, k as f32);
                assert!(fa >= f0 - 1e-6);
                assert!(fb >= f0 - 1e-6);
            }
        }
    }

    #[test]
    fn c2_continuity_at_diagonal_and_boundaries() {
        let k = 2.0_f64;
        let s = 0.7_f64; // Fixed sum s = a + b; vary difference d = a - b
        let g = |d: f64| smooth_join_f64(0.5 * (s + d), 0.5 * (s - d), k);

        let h = 1e-4_f64;
        let offset = 1e-3_f64;

        let deriv1 = |x: f64| (g(x + h) - g(x - h)) / (2.0 * h);
        let deriv2 = |x: f64| (g(x + h) - 2.0 * g(x) + g(x - h)) / (h * h);

        // At d = 0: g(0) = s/2 - k/6, g'(0) = 0, g''(0) = -1/k
        let g0_l = g(-offset);
        let g0_r = g(offset);
        assert!((g0_l - g0_r).abs() < 1e-6);
        assert!((deriv1(-offset) - deriv1(offset)).abs() < 2e-3);
        assert!((deriv1(-offset)).abs() < 1e-3);
        assert!((deriv1(offset)).abs() < 1e-3);
        assert!((deriv2(-offset) - (-1.0 / k)).abs() < 2e-3);
        assert!((deriv2(offset) - (-1.0 / k)).abs() < 2e-3);
        assert!((deriv2(-offset) - deriv2(offset)).abs() < 1e-5);

        // At d = +k: g(k) = s/2 - k/2, g'(k) = -0.5, g''(k) = 0
        let gp_in = k - offset;
        let gp_out = k + offset;
        assert!((g(gp_in) - g(gp_out)).abs() < 2e-3);
        assert!((deriv1(gp_in) - (-0.5)).abs() < 2e-3);
        assert!((deriv1(gp_out) - (-0.5)).abs() < 1e-6);
        assert!((deriv2(gp_in)).abs() < 2e-3);
        assert!((deriv2(gp_out)).abs() < 1e-5);

        // At d = -k: g(-k) = s/2 - k/2, g'(-k) = +0.5, g''(-k) = 0
        let gm_in = -k + offset;
        let gm_out = -k - offset;
        assert!((g(gm_in) - g(gm_out)).abs() < 2e-3);
        assert!((deriv1(gm_in) - 0.5).abs() < 2e-3);
        assert!((deriv1(gm_out) - 0.5).abs() < 1e-6);
        assert!((deriv2(gm_in)).abs() < 2e-3);
        assert!((deriv2(gm_out)).abs() < 1e-5);

        // Ensure f32 implementation tracks the f64 reference tightly across all three seams.
        for &d in &[-k, -k + 0.01, -0.01, 0.0, 0.01, k - 0.01, k] {
            let a = 0.5 * (s + d);
            let b = 0.5 * (s - d);
            let v32 = smooth_join(a as f32, b as f32, k as f32) as f64;
            let v64 = smooth_join_f64(a, b, k);
            assert!((v32 - v64).abs() < 1e-5, "f32/f64 mismatch at d={d}");
        }
    }

    #[test]
    fn associativity_defect_bounded_by_k() {
        let ks = [0.05_f32, 0.4, 1.0, 3.0];
        let vals = [-2.0_f32, -0.5, 0.0, 0.25, 0.8, 2.0];
        for &k in &ks {
            let mut max_defect = 0.0_f32;
            for &a in &vals {
                for &b in &vals {
                    for &c in &vals {
                        let lhs = smooth_join(smooth_join(a, b, k), c, k);
                        let rhs = smooth_join(a, smooth_join(b, c, k), k);
                        let defect = (lhs - rhs).abs();
                        if defect > max_defect {
                            max_defect = defect;
                        }
                    }
                }
            }
            // Theoretical defect for a C^2 smooth min with max shift k/6 is bounded by k/6.
            assert!(
                max_defect <= (1.0 / 6.0 + 1e-3) * k,
                "associativity defect {max_defect} exceeded bound for k={k}"
            );
        }
    }

    #[test]
    fn edge_cases_and_extreme_values() {
        let nan = f32::NAN;
        let inf = f32::INFINITY;
        let ninf = f32::NEG_INFINITY;

        // Invalid or non-finite k => NaN-safe min
        for &bad_k in &[0.0_f32, -0.0, -1.0, nan, inf, ninf] {
            assert_eq!(smooth_join(2.0, 5.0, bad_k), 2.0);
            assert_eq!(smooth_join(5.0, 2.0, bad_k), 2.0);
            assert_eq!(smooth_join(nan, 3.0, bad_k), 3.0);
            assert_eq!(smooth_join(3.0, nan, bad_k), 3.0);
            assert!(smooth_join(nan, nan, bad_k).is_nan());
            assert_eq!(smooth_join(3.0, inf, bad_k), 3.0);
            assert_eq!(smooth_join(inf, 3.0, bad_k), 3.0);
            assert_eq!(smooth_join(3.0, ninf, bad_k), ninf);
            assert_eq!(smooth_join(ninf, 3.0, bad_k), ninf);
            assert_eq!(smooth_join(inf, inf, bad_k), inf);
            assert_eq!(smooth_join(ninf, ninf, bad_k), ninf);
            assert_eq!(smooth_join(inf, ninf, bad_k), ninf);
        }

        // Valid k with NaNs and infinities
        let k = 1.0_f32;
        assert_eq!(smooth_join(nan, 3.0, k), 3.0);
        assert_eq!(smooth_join(3.0, nan, k), 3.0);
        assert!(smooth_join(nan, nan, k).is_nan());
        assert_eq!(smooth_join(3.0, inf, k), 3.0);
        assert_eq!(smooth_join(inf, 3.0, k), 3.0);
        assert_eq!(smooth_join(3.0, ninf, k), ninf);
        assert_eq!(smooth_join(ninf, 3.0, k), ninf);
        assert_eq!(smooth_join(inf, inf, k), inf);
        assert_eq!(smooth_join(ninf, ninf, k), ninf);
        assert_eq!(smooth_join(inf, ninf, k), ninf);
        assert_eq!(smooth_join(ninf, inf, k), ninf);

        // Extreme finite operands with tiny k (no overflow or NaN)
        let tiny_k = 1e-5_f32;
        assert_eq!(smooth_join(1e20, -1e20, tiny_k), -1e20);
        assert_eq!(smooth_join(-1e20, 1e20, tiny_k), -1e20);
        assert_eq!(smooth_join(1e20, 1e20, tiny_k), 1e20);
        assert_eq!(smooth_join(-1e20, -1e20, tiny_k), -1e20);
        assert!(!smooth_join(f32::MAX, -f32::MAX, tiny_k).is_nan());
        assert_eq!(smooth_join(f32::MAX, -f32::MAX, tiny_k), -f32::MAX);
    }
}
