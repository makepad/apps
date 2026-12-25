
    // Moved from SolidCraft's `crates/geom` with the T-splines that use these (#32743).
    use super::{basis_bezier, split_basis};
    use crate::basis::{binomial, local_basis, Side};

    struct Lcg(u64);
    impl Lcg {
        fn unit(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    const KNOTS: [f64; 12] = [0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.5, 0.9, 1.0, 1.0, 1.0, 1.0];

    fn samples() -> Vec<f64> {
        (0..=200).map(|k| k as f64 / 200.0).collect()
    }

    /// Bernstein polynomial `Bᵢ,ₚ(x)`.
    fn bernstein(p: usize, i: usize, x: f64) -> f64 {
        binomial(p, i) * crate::powi(x, i as i32) * crate::powi(1.0 - x, (p - i) as i32)
    }

    #[test]
    fn single_function_knot_insertion_is_exact() {
        let mut rng = Lcg(7);
        for _ in 0..200 {
            let mut kn: Vec<f64> = (0..5).map(|_| (rng.unit() * 8.0).round() / 8.0).collect();
            kn.sort_by(f64::total_cmp);
            if kn[0] == kn[4] {
                continue;
            }
            let k = kn[0] + (kn[4] - kn[0]) * (rng.unit() * 8.0).round() / 8.0;
            let (c1, c2) = split_basis(&kn, k).unwrap();
            let mut merged = kn.clone();
            let at = merged.iter().position(|&x| x > k).unwrap_or(5);
            merged.insert(at, k);
            for u in samples() {
                let u = kn[0] - 0.1 + u * (kn[4] - kn[0] + 0.2);
                let f = |k: &[f64]| local_basis(k, u, Side::Right, 0)[0];
                let lhs = f(&kn);
                let rhs = c1 * f(&merged[..5]) + c2 * f(&merged[1..]);
                assert!(
                    (lhs - rhs).abs() < 1e-14,
                    "{kn:?} insert {k} at {u}: {lhs} vs {rhs}"
                );
            }
        }
    }

    #[test]
    fn basis_bezier_coefficients_reproduce_the_function() {
        let p = 3;
        let spans: Vec<(f64, f64)> = KNOTS
            .windows(2)
            .filter(|w| w[0] < w[1])
            .map(|w| (w[0], w[1]))
            .collect();
        for i in 0..KNOTS.len() - p - 1 {
            let local = &KNOTS[i..i + p + 2];
            for &(a, b) in &spans {
                let c = basis_bezier(local, a, b).unwrap();
                for k in 0..=20 {
                    let x = k as f64 / 20.0;
                    let u = a + (b - a) * x;
                    let side = if x >= 1.0 { Side::Left } else { Side::Right };
                    let want = local_basis(local, u, side, 0)[0];
                    let got: f64 = c
                        .iter()
                        .enumerate()
                        .map(|(j, cj)| cj * bernstein(p, j, x))
                        .sum();
                    assert!(
                        (want - got).abs() < 1e-14,
                        "N{i} on [{a}, {b}] at {u}: {want} vs {got}"
                    );
                }
            }
        }
        assert!(
            basis_bezier(&KNOTS[..5], 0.0, 0.5).is_err(),
            "a knot inside the interval is refused"
        );
        assert!(basis_bezier(&KNOTS[..5], f64::NAN, 0.5).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
