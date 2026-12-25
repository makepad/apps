
    use super::*;
    use crate::math::det;

    /// A Bernstein polynomial's value at t (de Casteljau).
    fn eval(b: &[f64], t: f64) -> f64 {
        let mut c = b.to_vec();
        for r in 1..c.len() {
            for i in 0..c.len() - r {
                c[i] = (1.0 - t) * c[i] + t * c[i + 1];
            }
        }
        c[0]
    }

    #[test]
    fn product_and_power_are_the_polynomials() {
        // (1 - t + 2 t) (3 (1-t)^2 + 2 (1-t) t + 5 t^2)
        let a = [1.0, 2.0];
        let b = [3.0, 1.0, 5.0];
        let ab = bern_mul(&a, &b);
        assert_eq!(ab.len(), 4);
        for t in [0.0, 0.25, 0.6, 1.0] {
            assert!((eval(&ab, t) - eval(&a, t) * eval(&b, t)).abs() < 1e-14);
        }
        let p = bern_pow(&a, 3);
        for t in [0.0, 0.3, 1.0] {
            assert!((eval(&p, t) - det::powi(eval(&a, t), 3)).abs() < 1e-13);
        }
        assert_eq!(bern_pow(&a, 0), vec![1.0]);
        assert!(bern_mul(&[], &a).is_empty());
    }

    /// The form is the section: `sum_k g_ik(t) / W(t)` is `f (-p1)^k` for face 0 and
    /// `(1 - f) (p2 - 1)^k` for face 1, as the module's definition of S has it.
    #[test]
    fn form_is_the_section_of_its_definition() {
        for n in 2..=4_usize {
            for w in [-0.9, -0.5252124, 0.0, 0.0342934, 0.5] {
                let form = gn_form(n, w);
                assert_eq!(form.w.len(), 3 * n + 2);
                // the weights are positive (thumbweights below 1)
                assert!(form.w.iter().all(|&x| x > 0.0));
                for t in [0.1_f64, 0.4, 0.5, 0.9] {
                    let a = det::powi(1.0 - t, n as i32 + 1);
                    let b = det::powi(t, n as i32 + 1);
                    let f = a / (a + b);
                    let p1 = t / (1.0 - w + w * t);
                    let p2 = t * (1.0 - w) / (1.0 - w * t);
                    let ww = eval(&form.w, t);
                    for k in 0..=n {
                        let g0 = eval(&form.g[0][k], t) / ww;
                        let g1 = eval(&form.g[1][k], t) / ww;
                        // T1(1 - p1) has (u - 1)^k = (-p1)^k; T2(p2) has (p2 - 1)^k
                        assert!(
                            (g0 - f * det::powi(-p1, k as i32)).abs() < 1e-13,
                            "{n} {w} {t} {k}"
                        );
                        assert!(
                            (g1 - (1.0 - f) * det::powi(p2 - 1.0, k as i32)).abs() < 1e-13,
                            "{n} {w} {t} {k}"
                        );
                    }
                }
            }
        }
    }

    /// The form as the fork builds it: every power multiplied up and every binomial taken
    /// again at each term.
    fn gn_form_term_by_term<Z: Ring>(n: usize, w: Z) -> GnSectionFormT<Z> {
        fn mul<Z: Ring>(a: &[Z], b: &[Z]) -> Vec<Z> {
            let (p, q) = (a.len() - 1, b.len() - 1);
            let mut r = vec![Z::lift(0.0); p + q + 1];
            for (i, &ai) in a.iter().enumerate() {
                for (j, &bj) in b.iter().enumerate() {
                    let c = Z::lift(binom(p, i) * binom(q, j)) / Z::lift(binom(p + q, i + j));
                    r[i + j] = r[i + j] + c * ai * bj;
                }
            }
            r
        }
        fn pow<Z: Ring>(a: &[Z], n: usize) -> Vec<Z> {
            let mut r = vec![Z::lift(1.0)];
            for _ in 0..n {
                r = mul(&r, a);
            }
            r
        }
        let (zero, one) = (Z::lift(0.0), Z::lift(1.0));
        let mut a = vec![zero; n + 2];
        let mut b = vec![zero; n + 2];
        a[0] = one;
        b[n + 1] = one;
        let wt = [one, one - w];
        let w_p_wt = [one - w, one];
        let minus_t = [zero, Z::lift(-1.0)];
        let t_minus_1 = [Z::lift(-1.0), zero];
        let ab: Vec<Z> = a.iter().zip(&b).map(|(&x, &y)| x + y).collect();
        let weights = mul(&mul(&ab, &pow(&w_p_wt, n)), &pow(&wt, n));
        let mut g = [Vec::new(), Vec::new()];
        for k in 0..=n {
            g[0].push(mul(
                &mul(&a, &pow(&wt, n)),
                &mul(&pow(&minus_t, k), &pow(&w_p_wt, n - k)),
            ));
            g[1].push(mul(
                &mul(&b, &pow(&w_p_wt, n)),
                &mul(&pow(&t_minus_1, k), &pow(&wt, n - k)),
            ));
        }
        GnSectionFormT { w: weights, g }
    }

    /// Building each power and binomial once gives the fork's term-by-term form to the
    /// bit (Debug prints a double's every bit but a NaN's payload, and a zero's sign), in
    /// doubles, intervals and the series the evaluation takes it in.
    #[test]
    fn form_built_once_per_power_is_the_term_by_term_form_bit_for_bit() {
        use super::super::interval::Ivl;
        use super::super::tay::Tay;
        for n in 2..=5_usize {
            for w in [-0.9, -0.5252123889, -1.0e-300, 0.0, 0.0342934, 0.5, 0.999] {
                assert_eq!(
                    format!("{:?}", gn_form_t(n, w)),
                    format!("{:?}", gn_form_term_by_term(n, w)),
                    "{n} {w}"
                );
                let wi = Ivl::new(w - 1.0e-3, w + 1.0e-3);
                assert_eq!(
                    format!("{:?}", gn_form_t(n, wi)),
                    format!("{:?}", gn_form_term_by_term(n, wi)),
                    "{n} {w}"
                );
                let mut ws = Tay::of_terms(w, 0.37);
                ws.set(2, -1.25);
                ws.set(3, 1.0e-7);
                ws.set(4, -0.0);
                assert_eq!(
                    format!("{:?}", gn_form_t(n, ws)),
                    format!("{:?}", gn_form_term_by_term(n, ws)),
                    "{n} {w}"
                );
            }
        }
    }

    #[test]
    fn hermite_points_sided_interpolate_values_and_derivatives() {
        let s = [0.0, 1.0, 3.0];
        let v = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];
        let d = [
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(1.5, 0.0, 0.0),
        ];
        let cps = hermite_points_sided(&s, &v, &d, &d);
        assert_eq!(cps.len(), 3 * (s.len() - 1) + 1);
        assert_eq!(cps[0], v[0]);
        assert_eq!(cps[1], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(cps[2], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(cps[3], v[1]);
        assert_eq!(cps[4], Vec3::new(1.0, 3.0, 0.0));
        assert_eq!(cps[5], Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(cps[6], v[2]);
        // A different incoming derivative at the middle station moves only the control
        // point before it; the outgoing one still sets the point after it.
        let mut d_in = d;
        d_in[1] = Vec3::new(6.0, 0.0, 0.0);
        let kinked = hermite_points_sided(&s, &v, &d, &d_in);
        assert_eq!(kinked[2], Vec3::new(-1.0, 1.0, 0.0));
        assert_eq!(kinked[4], cps[4]);
        assert_eq!(
            [kinked[0], kinked[1], kinked[3], kinked[5], kinked[6]],
            [cps[0], cps[1], cps[3], cps[5], cps[6]]
        );
        let (knots, mult) = hermite_knots(&s);
        assert_eq!(knots, s.to_vec());
        assert_eq!(mult, vec![4, 3, 4]);
    }

    /// One derivative at a station: its row is where a third knot would insert it, so the
    /// curve holds the knot twice without that row; two derivatives: three times (#30754).
    #[test]
    fn a_station_with_one_derivative_holds_its_knot_twice() {
        let s = [0.0, 1.0, 3.0];
        let v = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];
        let d = [
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
        ];
        let row = |c: &[Vec3]| {
            let c = c.to_vec();
            move |i: usize| c.get(i).map(|p| [p.x, p.y, p.z, 1.0])
        };
        let smooth = hermite_points_sided(&s, &v, &d, &d);
        assert!(c1_at(&s, 1, &row(&smooth)));
        let mut d_in = d;
        d_in[1] = Vec3::new(3.0, 1e-9, 0.0);
        let kinked = hermite_points_sided(&s, &v, &d, &d_in);
        assert!(!c1_at(&s, 1, &row(&kinked)));
        // ends are never held twice
        assert!(!c1_at(&s, 0, &row(&smooth)) && !c1_at(&s, 2, &row(&smooth)));

        let double = [false, true, false];
        let (knots, mult) = hermite_knots_held(&s, &double);
        assert_eq!((knots, mult), (s.to_vec(), vec![4, 2, 4]));
        let held = without_double(&smooth, 1, &double);
        assert_eq!(held.len(), smooth.len() - 1);
        assert_eq!(&held[..3], &smooth[..3]);
        assert_eq!(&held[3..], &smooth[4..]);
        // the dropped row is the one a knot inserted at s = 1 (alpha = 1 / 3) puts back
        let back = held[2] * (2.0 / 3.0) + held[3] * (1.0 / 3.0);
        assert!((back - smooth[3]).length() < 1e-15);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
