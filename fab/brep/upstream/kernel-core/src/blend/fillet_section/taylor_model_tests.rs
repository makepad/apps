
    use super::*;

    /// A fixed-seed generator in `[0, 1)`.
    fn rng(seed: u64) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1_u64 << 53) as f64
        }
    }

    fn contains(i: Ivl, x: f64) -> bool {
        i.lo <= x && x <= i.hi
    }

    /// A model of the polynomial `p` (point coefficients) and its value at t.
    fn poly(p: &[f64]) -> (Tm, impl Fn(f64) -> f64 + '_) {
        let tm = Tm::from_poly(&p.iter().map(|&x| Ivl::from(x)).collect::<Vec<_>>(), ZERO);
        let f = move |t: f64| p.iter().rev().fold(0.0, |acc, &c| acc * t + c);
        (tm, f)
    }

    /// Products, quotients and square roots of random polynomials of degree up to 9 (past
    /// the model's degree) hold their values at 401 points of `[-1, 1]`, and so does a
    /// composition of them (`sqrt(a b) / (1 + c^2)`), over 200 fixed-seed draws. The
    /// polynomials under a square root or a quotient stay at least 1 on `[-1, 1]` (their
    /// constant term is at least the sum of the others' bounds plus 1), where the functions
    /// are defined.
    #[test]
    fn operations_hold_their_sampled_values() {
        let mut next = rng(0x2545_f491_4f6c_dd1d);
        let mut judged = 0;
        for _ in 0..200 {
            let mut draw = |deg: usize, base: f64| -> Vec<f64> {
                let mut p: Vec<f64> = (0..=deg).map(|_| 2.0 * next() - 1.0).collect();
                if let Some(p0) = p.first_mut() {
                    *p0 += base;
                }
                p
            };
            let (pa, pb, pc) = (draw(9, 11.0), draw(4, 6.0), draw(3, 0.0));
            let (a, fa) = poly(&pa);
            let (b, fb) = poly(&pb);
            let (c, fc) = poly(&pc);
            let prod = a * b;
            let quot = a / b;
            let root = a.sqrt_tm();
            let comp = (a * b).sqrt_tm() / (Tm::lift(1.0) + c * c);
            for i in 0..=400 {
                let t = -1.0 + 2.0 * f64::from(i) / 400.0;
                let (x, y, z) = (fa(t), fb(t), fc(t));
                // the point evaluation's own rounding: a few ulps of the terms' size
                let slack = |v: f64| 1e-13 * (1.0 + v.abs());
                for (m, v) in [
                    (prod, x * y),
                    (quot, x / y),
                    (root, x.sqrt()),
                    (comp, (x * y).sqrt() / (1.0 + z * z)),
                ] {
                    let e = m.at(t);
                    assert!(
                        e.lo - slack(v) <= v && v <= e.hi + slack(v),
                        "t {t}: {v:e} outside [{:e}, {:e}]",
                        e.lo,
                        e.hi
                    );
                    assert!(contains(m.range(), v) || (m.range().lo - slack(v) <= v));
                    judged += 1;
                }
            }
        }
        assert_eq!(judged, 200 * 401 * 4);
    }

    /// A model keeps a cancellation intervals lose: `(1 + t)^2 - (1 + 2t + t^2)` is
    /// within rounding of 0, where its terms' ranges are `[0, 4]` each.
    #[test]
    fn a_difference_of_equal_functions_cancels() {
        let (a, _) = poly(&[1.0, 1.0]);
        let (b, _) = poly(&[1.0, 2.0, 1.0]);
        let d = (a * a - b).range();
        assert!(d.mag() < 1e-14, "{d:?}");
        let r = a.range();
        assert!(r.lo <= 0.0 && r.hi >= 2.0);
    }

    /// A reciprocal or square root of a range holding 0 is unbounded or the plain interval
    /// one, never a model that claims more.
    #[test]
    fn a_range_holding_zero_proves_nothing() {
        let (a, _) = poly(&[0.5, 1.0]);
        assert_eq!(a.recip().rem, Ivl::whole());
        let s = a.sqrt_tm();
        assert_eq!(s.c.iter().skip(1).filter(|c| !is_zero(**c)).count(), 0);
        assert!(contains(s.range(), 0.0) && contains(s.range(), 1.5_f64.sqrt()));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
