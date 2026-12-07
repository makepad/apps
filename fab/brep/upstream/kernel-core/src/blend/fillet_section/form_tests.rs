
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
