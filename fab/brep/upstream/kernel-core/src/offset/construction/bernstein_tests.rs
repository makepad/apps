
    /// The tensor product of basis tables is the de Casteljau value at every grid point, to a
    /// few ULPs of the coefficients' size, for each degree pair up to cubic by quartic.
    #[test]
    fn values_on_a_grid_are_de_casteljau_s() {
        let ts: [f64; 7] = core::array::from_fn(|i| (i as f64 + 0.5) / 7.0);
        for du in 0..=3 {
            for dv in 0..=4 {
                let c: Vec<f64> = (0..(du + 1) * (dv + 1))
                    .map(|k| ((k * 7919) % 101) as f64 * 0.37 - 15.0)
                    .collect();
                let scale = c.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
                let p = Bernstein2::new(du, dv, c).unwrap();
                let (bu, bv) = (basis_table(du, &ts).unwrap(), basis_table(dv, &ts).unwrap());
                let grid = p.values_on(&bu, &bv).unwrap();
                for (i, row) in grid.iter().enumerate() {
                    for (j, &x) in row.iter().enumerate() {
                        let want = p.eval(ts[i], ts[j]);
                        assert!(
                            (x - want).abs() <= 1e-14 * scale.max(1.0),
                            "{du} {dv} {i} {j}: {x} {want}"
                        );
                    }
                }
                // tables of other degrees are refused
                assert!(p
                    .values_on(&basis_table(du + 1, &ts).unwrap(), &bv)
                    .is_none());
            }
        }
    }

    use super::*;
    use crate::geom::expansion;
    use crate::math::det;

    fn poly(du: usize, dv: usize, f: impl Fn(usize, usize) -> f64) -> Bernstein2 {
        let mut c = Vec::new();
        for i in 0..=du {
            for j in 0..=dv {
                c.push(f(i, j));
            }
        }
        Bernstein2::new(du, dv, c).unwrap()
    }

    /// The product, written as it was before its second factor's scaled coefficients were
    /// made once: every coefficient of both factors scaled inside the loop.
    fn mul_reference(a: &Bernstein2, o: &Bernstein2, b: &Binomials) -> Vec<f64> {
        let (du, dv) = (a.du + o.du, a.dv + o.dv);
        let mut out = vec![0.0; (du + 1) * (dv + 1)];
        for (ia, ra) in a.rows().enumerate() {
            for (ja, &x) in ra.iter().enumerate() {
                let x = x * b.get(a.du, ia) * b.get(a.dv, ja);
                for (ib, rb) in o.rows().enumerate() {
                    let row = (ia + ib) * (dv + 1);
                    for (jb, &y) in rb.iter().enumerate() {
                        let y = y * b.get(o.du, ib) * b.get(o.dv, jb);
                        if let Some(slot) = out.get_mut(row + ja + jb) {
                            *slot += x * y;
                        }
                    }
                }
            }
        }
        for (i, row) in out.chunks_mut(dv + 1).enumerate() {
            for (j, slot) in row.iter_mut().enumerate() {
                *slot /= b.get(du, i) * b.get(dv, j);
            }
        }
        out
    }

    /// The product is the same bits as the product computed with every coefficient scaled in
    /// the loop, over degrees from constants to unequal (3, 5) by (4, 2) and ones (elevation).
    #[test]
    fn the_product_keeps_its_bits() {
        let b = Binomials::new();
        let wobble = |seed: f64| {
            move |i: usize, j: usize| {
                #[allow(clippy::cast_precision_loss)]
                let (x, y) = (i as f64, j as f64);
                det::sin(seed * (x + 1.3) * (y + 0.7))
                    * det::powi(10f64, (i + 2 * j) as i32 % 5 - 2)
                    + seed
            }
        };
        for (da, db) in [
            ((0, 0), (0, 0)),
            ((0, 0), (2, 3)),
            ((1, 0), (1, 1)),
            ((3, 5), (4, 2)),
            ((2, 2), (2, 2)),
            ((6, 1), (0, 7)),
        ] {
            for seed in [0.37, -1.9, 12.25] {
                let a = poly(da.0, da.1, wobble(seed));
                let o = poly(db.0, db.1, wobble(seed * 0.5 + 0.1));
                let ones = poly(db.0, db.1, |_, _| 1.0);
                for other in [&o, &ones] {
                    let got = a.mul(other, &b).unwrap();
                    let want = mul_reference(&a, other, &b);
                    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
                    assert_eq!(
                        bits(got.coefficients()),
                        bits(&want),
                        "{da:?} {db:?} {seed}"
                    );
                }
            }
        }
    }

    const SAMPLES: [f64; 5] = [0.0, 0.2, 0.5, 0.7, 1.0];

    #[test]
    fn product_derivative_split_and_elevation_agree_with_values() {
        let b = Binomials::new();
        let p = poly(2, 1, |i, j| (i as f64) * 1.5 - (j as f64) + 0.25);
        let q = poly(1, 3, |i, j| det::sin((i + 2 * j) as f64));
        let pq = p.mul(&q, &b).unwrap();
        let e = p.elevate(4, 3, &b).unwrap();
        let du = pq.deriv_u();
        let (l, r) = pq.split_u(0.3);
        let s = pq.restrict(0.1, 0.6, 0.2, 0.9);
        let h = 1e-6;
        for &u in &SAMPLES {
            for &v in &SAMPLES {
                let want = p.eval(u, v) * q.eval(u, v);
                assert!((pq.eval(u, v) - want).abs() < 1e-12);
                assert!((e.eval(u, v) - p.eval(u, v)).abs() < 1e-12);
                let fd = (pq.eval((u + h).min(1.0), v) - pq.eval((u - h).max(0.0), v))
                    / ((u + h).min(1.0) - (u - h).max(0.0));
                assert!((du.eval(u, v) - fd).abs() < 1e-5, "{u} {v}");
                let lv = l.eval(u, v);
                assert!((lv - pq.eval(0.3 * u, v)).abs() < 1e-12);
                assert!((r.eval(u, v) - pq.eval(0.3 + 0.7 * u, v)).abs() < 1e-12);
                let sv = s.eval(u, v);
                assert!((sv - pq.eval(0.1 + 0.5 * u, 0.2 + 0.7 * v)).abs() < 1e-12);
                assert!(pq.min_coefficient() <= want && want <= pq.max_coefficient());
            }
        }
    }

    #[test]
    fn degrees_past_the_bound_are_refused() {
        let b = Binomials::new();
        let p = poly(MAX_DEGREE, 0, |_, _| 1.0);
        assert!(p.mul(&poly(1, 0, |_, _| 1.0), &b).is_err());
        assert!(Bernstein2::new(1, 1, vec![0.0; 3]).is_err());
    }

    /// The row width `dv + 1` is never zero and cannot overflow: `new` refuses a
    /// degree past [`MAX_DEGREE`] before it counts coefficients, and splitting,
    /// restricting and transposing keep the degrees.
    #[test]
    fn extreme_degrees_neither_panic_nor_change_values() {
        assert!(Bernstein2::new(usize::MAX, usize::MAX, Vec::new()).is_err());
        assert!(Bernstein2::new(0, MAX_DEGREE + 1, vec![0.0; MAX_DEGREE + 2]).is_err());
        let k = Bernstein2::constant(2.5);
        let wide = poly(0, MAX_DEGREE, |_, j| 1.0 + (j as f64) * 0.01);
        let tall = poly(MAX_DEGREE, 0, |i, _| 1.0 - (i as f64) * 0.01);
        for p in [&k, &wide, &tall] {
            let (lu, ru) = p.split_u(0.4);
            let (lv, rv) = p.split_v(0.4);
            let s = p.restrict(0.1, 0.9, 0.2, 0.8);
            for &u in &SAMPLES {
                for &v in &SAMPLES {
                    assert!((lu.eval(u, v) - p.eval(0.4 * u, v)).abs() < 1e-9);
                    assert!((ru.eval(u, v) - p.eval(0.4 + 0.6 * u, v)).abs() < 1e-9);
                    assert!((lv.eval(u, v) - p.eval(u, 0.4 * v)).abs() < 1e-9);
                    assert!((rv.eval(u, v) - p.eval(u, 0.4 + 0.6 * v)).abs() < 1e-9);
                    assert!((s.eval(u, v) - p.eval(0.1 + 0.8 * u, 0.2 + 0.6 * v)).abs() < 1e-9);
                }
            }
            assert_eq!(lu.degrees(), p.degrees());
            assert_eq!(rv.degrees(), p.degrees());
        }
    }

    /// Whether `|c - e / den| <= err`, exactly: `|c den - e| <= err den` in expansions,
    /// `e` the exact numerator and `den > 0` exact.
    fn within(c: f64, e: &[f64], den: f64, err: f64) -> bool {
        let diff = expansion::sub(&expansion::product(c, den).unwrap(), e);
        let room = expansion::product(err, den).unwrap();
        expansion::sign(&expansion::sub(&room, &diff)) >= 0
            && expansion::sign(&expansion::add(&room, &diff)) >= 0
    }

    /// Coefficients of both signs over five decades, none a short binary fraction.
    fn mixed(du: usize, dv: usize, seed: f64) -> Bernstein2 {
        poly(du, dv, |i, j| {
            let k = (i * (dv + 1) + j) as f64;
            det::sin((k + seed) * 0.7) * det::powi(10f64, (i + 2 * j) as i32 % 5 - 2) + 1.0 / 3.0
        })
    }

    /// The weights of the exact half `[0, 1/2]` (`left`) or `[1/2, 1]` of degree `n` on
    /// coefficient `j` of the new coefficient `i`, dyadic, so exact.
    fn half_weight(b: &Binomials, n: usize, i: usize, j: usize, left: bool) -> f64 {
        let (k, m) = if left {
            (i, j)
        } else {
            (n - i, j.wrapping_sub(i))
        };
        if m > k {
            return 0.0;
        }
        b.get(k, m) * det::powi(0.5f64, k as i32)
    }

    /// The exact product of `fa` and `fb`, coefficient by coefficient (row by row): the
    /// numerator, an expansion, and the denominator `C(du, i) C(dv, j)`, exact.
    fn exact_product(b: &Binomials, fa: &Bernstein2, fb: &Bernstein2) -> Vec<(Vec<f64>, f64)> {
        let ((au, av), (bu, bv)) = (fa.degrees(), fb.degrees());
        let (du, dv) = (au + bu, av + bv);
        let mut out = Vec::new();
        for i in 0..=du {
            for j in 0..=dv {
                let mut sum = vec![0.0];
                for (ia, ra) in fa.rows().enumerate() {
                    for (ja, &x) in ra.iter().enumerate() {
                        for (ib, rb) in fb.rows().enumerate() {
                            for (jb, &y) in rb.iter().enumerate() {
                                if ia + ib != i || ja + jb != j {
                                    continue;
                                }
                                let w =
                                    b.get(au, ia) * b.get(av, ja) * b.get(bu, ib) * b.get(bv, jb);
                                let xy = expansion::product(x, y).unwrap();
                                sum = expansion::add(&sum, &expansion::scale(&xy, w).unwrap());
                            }
                        }
                    }
                }
                out.push((sum, b.get(du, i) * b.get(dv, j)));
            }
        }
        out
    }

    /// [`Bounded::mul`] and [`Bounded::quarter`] hold each coefficient within their bound of
    /// the exact one, checked in exact arithmetic (`geom::expansion`): the product's
    /// coefficient times `C(du, i) C(dv, j)` against the exact sum of its terms, and a
    /// quarter of the product, taken as exact, against its exact de Casteljau weights. The
    /// rounding happens (some coefficient is off the exact one) and is counted.
    #[test]
    fn the_counted_rounding_holds_the_exact_coefficients() {
        let b = Binomials::new();
        let (fa, fb) = (mixed(3, 2, 0.1), mixed(4, 3, 0.9));
        let p = Bounded::exact(fa.clone())
            .mul(&Bounded::exact(fb.clone()), &b)
            .unwrap();
        let (du, dv) = p.f.degrees();
        let mut rounded = 0;
        for (k, (sum, den)) in exact_product(&b, &fa, &fb).iter().enumerate() {
            let c = p.f.coefficients()[k];
            assert!(within(c, sum, *den, p.err), "product {k}");
            rounded += usize::from(!within(c, sum, *den, 0.0));
        }
        assert!(rounded > 0);
        for (u0, v0) in [(0.0, 0.5), (0.5, 0.0)] {
            let q = Bounded::exact(p.f.clone()).quarter(u0 > 0.0, v0 > 0.0);
            let mut rounded = 0;
            for i in 0..=du {
                for j in 0..=dv {
                    let mut sum = vec![0.0];
                    for (k, row) in p.f.rows().enumerate() {
                        for (l, &x) in row.iter().enumerate() {
                            let w = half_weight(&b, du, i, k, u0 == 0.0)
                                * half_weight(&b, dv, j, l, v0 == 0.0);
                            if w != 0.0 {
                                sum = expansion::add(&sum, &expansion::product(x, w).unwrap());
                            }
                        }
                    }
                    let c = q.f.coefficients()[i * (dv + 1) + j];
                    assert!(within(c, &sum, 1.0, q.err), "quarter {u0} {v0} {i} {j}");
                    rounded += usize::from(!within(c, &sum, 1.0, 0.0));
                }
            }
            assert!(rounded > 0);
        }
    }

    /// Below the normal range a rounding is absolute, not relative: half the least
    /// subnormal `t` rounds to 0. The half split of `[t, t]` (exactly `t` on the square)
    /// gives its second coefficient as 0, and the bound covers that.
    #[test]
    fn a_rounding_below_the_normal_range_is_counted() {
        let t = f64::from_bits(1);
        let f = Bounded::exact(Bernstein2::new(1, 0, vec![t, t]).unwrap());
        let q = f.quarter(false, false);
        assert_eq!(q.f.coefficients(), &[t, 0.0]);
        for &c in q.f.coefficients() {
            assert!((c - t).abs() <= q.err, "{c} {}", q.err);
        }
        // `3 t` times `(1 + 2^-52) 2^1023` is `3 2^-51 + 3 2^-103` exactly, rounded by
        // `2^-103`, while `gamma * 3 t` alone underflows to 0
        let (a, b) = (3.0 * t, (1.0 + f64::EPSILON) * det::powi(2f64, 1023));
        let p = Bounded::exact(Bernstein2::constant(a))
            .mul(&Bounded::exact(Bernstein2::constant(b)), &Binomials::new())
            .unwrap();
        let exact = [3.0 * det::powi(2f64, -103), 3.0 * det::powi(2f64, -51)];
        let c = p.f.coefficients()[0];
        assert!(!within(c, &exact, 1.0, 0.0));
        assert!(within(c, &exact, 1.0, p.err), "{}", p.err);
    }

    /// [`Bounded::add_scaled`], [`Bounded::scale`], the derivatives and [`Bounded::mul`] of
    /// an operand that is itself off the exact polynomial `g` by up to its bound: each result
    /// is within its bound of the same operation on `g`, in exact arithmetic, so the operands'
    /// bounds are carried as well as each operation's own rounding counted.
    #[test]
    fn the_counted_rounding_carries_through_sums_scalings_and_derivatives() {
        let b = Binomials::new();
        let (g, h) = (mixed(3, 2, 0.1), mixed(3, 2, 0.9));
        let e = 8.0 * f64::EPSILON * g.max_abs_coefficient();
        let off = poly(3, 2, |i, j| {
            let c = g.coefficients()[i * 3 + j];
            if (i + j) % 2 == 0 {
                c + 0.5 * e
            } else {
                c - 0.25 * e
            }
        });
        let a = Bounded { f: off, err: e };
        let x = -0.7;
        let gc = g.coefficients();
        let s = a.add_scaled(&Bounded::exact(h.clone()), x, &b).unwrap();
        for (k, &c) in s.f.coefficients().iter().enumerate() {
            let want = expansion::add(
                &[gc[k]],
                &expansion::product(x, h.coefficients()[k]).unwrap(),
            );
            assert!(within(c, &want, 1.0, s.err), "sum {k}");
        }
        let t = a.scale(x);
        for (k, &c) in t.f.coefficients().iter().enumerate() {
            let want = expansion::product(x, gc[k]).unwrap();
            assert!(within(c, &want, 1.0, t.err), "scale {k}");
        }
        let du = a.deriv_u();
        for i in 0..3 {
            for j in 0..3 {
                let step = expansion::sub(&[gc[(i + 1) * 3 + j]], &[gc[i * 3 + j]]);
                let want = expansion::scale(&step, 3.0).unwrap();
                assert!(
                    within(du.f.coefficients()[i * 3 + j], &want, 1.0, du.err),
                    "u {i} {j}"
                );
            }
        }
        let dv = a.deriv_v();
        for i in 0..4 {
            for j in 0..2 {
                let step = expansion::sub(&[gc[i * 3 + j + 1]], &[gc[i * 3 + j]]);
                let want = expansion::scale(&step, 2.0).unwrap();
                assert!(
                    within(dv.f.coefficients()[i * 2 + j], &want, 1.0, dv.err),
                    "v {i} {j}"
                );
            }
        }
        let p = a.mul(&Bounded::exact(h.clone()), &b).unwrap();
        for (k, (sum, den)) in exact_product(&b, &g, &h).iter().enumerate() {
            assert!(
                within(p.f.coefficients()[k], sum, *den, p.err),
                "product {k}"
            );
        }
    }

    /// [`Bernstein2::transpose_uv`], [`Bernstein2::flip_v`], [`Bernstein2::one_minus_v`],
    /// [`Bernstein2::div_v1`] and [`Bounded::div_v1`]: exact algebraic identities and counted
    /// error propagation across pole factoring.
    #[test]
    fn pole_factoring_helpers_are_exact_with_counted_rounding() {
        let b = Binomials::new();
        let q = mixed(3, 2, 0.35);
        let l = Bernstein2::one_minus_v();
        let p = q.mul(&l, &b).unwrap();

        // Exact quotient recovers q to rounding, and non-vanishing polynomials return None.
        let q_back = p.div_v1().unwrap();
        assert_eq!(q_back.degrees(), q.degrees());
        for (&a, &c) in q_back.coefficients().iter().zip(q.coefficients()) {
            assert!(
                (a - c).abs() <= gamma(8) * q.max_abs_coefficient(),
                "{a} vs {c}"
            );
        }
        assert!(q.div_v1().is_none());
        assert!(Bernstein2::constant(0.0).div_v1().is_none());

        // Transpose and flip_v match parameter evaluation exactly.
        let qt = q.transpose_uv();
        let qf = q.flip_v();
        for u in [0.0, 0.25, 0.7, 1.0] {
            for v in [0.0, 0.3, 0.85, 1.0] {
                assert!((qt.eval(u, v) - q.eval(v, u)).abs() < 1e-14);
                assert!((qf.eval(u, v) - q.eval(u, 1.0 - v)).abs() < 1e-14);
            }
        }

        // Bounded::div_v1 carries operand error through `dv / (dv - j)` and covers exact q.
        let e = 8.0 * f64::EPSILON * p.max_abs_coefficient();
        let (du, dv) = p.degrees();
        let stride = dv + 1;
        let perturbed = poly(du, dv, |i, j| {
            let c = p.coefficients()[i * stride + j];
            if j == dv {
                0.0
            } else if (i + j) % 2 == 0 {
                c + 0.5 * e
            } else {
                c - 0.25 * e
            }
        });
        let qb = Bounded {
            f: perturbed,
            err: e,
        }
        .div_v1()
        .unwrap();
        for (idx, (&got, &want)) in qb.f.coefficients().iter().zip(q.coefficients()).enumerate() {
            assert!(
                (got - want).abs() <= qb.err,
                "coeff {idx}: {got} vs {want} (err {})",
                qb.err
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
