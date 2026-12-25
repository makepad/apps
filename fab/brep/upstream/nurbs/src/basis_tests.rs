
    use super::*;

    /// A small deterministic generator (no dependency): xorshift64*.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// NURBS Book A2.3 (`basis_derivatives_array`) against each function from its own local knots
    /// (`local_basis_array`, Cox–de Boor and eq. 2.9, what `basis_derivatives` read before): the
    /// same polynomials by two recurrences, so they agree to rounding. Each step of either
    /// recurrence is a convex combination or a difference quotient over one run of knots, adding
    /// a few units in the last place relative to the size of that order's derivatives; over p
    /// degrees and k derivative steps that is a few times p·ε of the largest k-th derivative
    /// there. The bound below is 1e-12 of it (p ≤ 16: p·ε ≈ 3.6e-15, so 250 times that) and the
    /// test asserts the values sum to 1 and each derivative row to 0 as closely (the worst seen is
    /// 1.6e-14). 1000 random clamped
    /// knot vectors with repeated knots, degrees 1 to 16, orders 0 to 4, interior points, knots
    /// and both ends.
    #[test]
    fn a_span_s_derivatives_agree_with_each_function_s_own() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut worst = 0.0f64;
        for case in 0..1000 {
            let p = 1 + case % MAX_SPLINE_DEGREE;
            let inner = (rng.next() * 6.0) as usize;
            let mut k: Vec<f64> = vec![0.0; p + 1];
            let mut x = 0.0;
            for _ in 0..inner {
                if rng.next() < 0.7 || k.len() == p + 1 {
                    x += 0.05 + rng.next() * 3.0;
                }
                k.push(x);
            }
            x += 0.05 + rng.next() * 3.0;
            k.extend(vec![x; p + 1]);
            let n = k.len() - p - 1;
            // Interior knots may repeat up to p times here (a run of p + 1 cuts the spline).
            let mut ts = vec![0.0, x, rng.next() * x];
            ts.extend(k.iter().copied());
            for t in ts {
                for order in 0..=4usize {
                    let Some((first, ders)) = basis_derivatives_array::<5>(&k, p, n, t, order) else { continue };
                    let span = first + p;
                    let side = if t >= k[n] { Side::Left } else { Side::Right };
                    let each: Vec<_> = (first..=span).map(|i| local_basis_array(&k[i..=i + p + 1], t, side, order)).collect();
                    for kk in 0..=order {
                        let old: Vec<f64> = each.iter().map(|d| d[kk]).collect();
                        let size = old.iter().fold(1.0f64, |m, v| m.max(v.abs()));
                        let mut sum = 0.0;
                        for (j, o) in old.iter().enumerate() {
                            let e = (ders[kk][j] - o).abs() / size;
                            worst = worst.max(e);
                            assert!(e <= 1e-12, "p {p} order {order} k {kk} t {t} j {j}: {} vs {o}", ders[kk][j]);
                            sum += ders[kk][j];
                        }
                        let want = if kk == 0 { 1.0 } else { 0.0 };
                        assert!((sum - want).abs() / size <= 1e-12, "p {p} k {kk} t {t}: sum {sum}");
                    }
                }
            }
        }
        eprintln!("worst relative difference {worst:e}");
    }

    /// Outside the domain each function still comes from its own knots, as before: an
    /// unclamped spline's partial basis there is kept, bit for bit.
    #[test]
    fn outside_the_domain_each_function_keeps_its_own_knots() {
        let k = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let (p, n) = (2, 4);
        for t in [0.5, 1.5, 5.5] {
            let (first, ders) = basis_derivatives_array::<3>(&k, p, n, t, 2).unwrap();
            let side = if t >= k[n] { Side::Left } else { Side::Right };
            for j in 0..=p {
                let old = local_basis_array(&k[first + j..=first + j + p + 1], t, side, 2);
                for kk in 0..=2 {
                    assert_eq!(ders[kk][j].to_bits(), old[kk].to_bits(), "t {t} j {j} k {kk}");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
