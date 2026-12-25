
    use super::*;

    /// [`times_power_range`] gives every bit [`mul0`] with [`power_range`] gives: ends that are
    /// zeros of either sign, subnormal, about the outward rounding's 1e-300 and its 9e-293 edge,
    /// huge, infinite, NaN, out of order, and narrow intervals about random numbers of every size.
    #[test]
    fn a_product_with_a_power_range_is_the_general_products_bit_for_bit() {
        let mut ends = vec![
            0.0,
            -0.0,
            1.0,
            -1.0,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            f64::from_bits(1),
            -f64::from_bits(1),
            f64::MAX,
            -f64::MAX,
            1.0e-300,
            -1.0e-300,
            9.0e-293,
            -9.0e-293,
            2.0e-8,
            1.0e-160,
            1.0e160,
            -7.25,
        ];
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..2000 {
            let bits = next();
            let e = i32::try_from(next() % 640).unwrap_or(0) - 320;
            ends.push(f64::from_bits(bits));
            ends.push(
                (bits >> 11) as f64 / (1_u64 << 53) as f64 * crate::math::det::powi(10f64, e),
            );
            ends.push(
                -((bits >> 12) as f64) / (1_u64 << 52) as f64 * crate::math::det::powi(10f64, e),
            );
        }
        let bits = |v: Ivl| (v.lo.to_bits(), v.hi.to_bits());
        let mut pairs: Vec<Ivl> = Vec::new();
        for (i, &a) in ends.iter().enumerate() {
            for &b in ends.iter().skip(i % 61).step_by(61) {
                pairs.push(Ivl::new(a, b));
            }
            pairs.push(Ivl::new(
                super::super::interval::round_down(a),
                super::super::interval::round_up(a),
            ));
        }
        for x in pairs {
            for j in 0..6 {
                assert_eq!(
                    bits(times_power_range(x, j)),
                    bits(mul0(x, power_range(j))),
                    "{x:?} times t^{j}'s range"
                );
            }
        }
    }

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
