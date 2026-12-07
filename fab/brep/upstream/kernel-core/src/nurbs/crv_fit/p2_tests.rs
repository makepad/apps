
    use super::*;
    use crate::nurbs::crv_fit::p1;

    fn pts(c: &[[f64; 3]]) -> Vec<Vec3> {
        c.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect()
    }

    fn eval(c: &Curve, t: f64) -> Vec3 {
        let knt = c.knot_vector().unwrap();
        let b = knt.basis_eval(c.degree(), t, Side::Left).unwrap();
        let mut s = Vec3::ZERO;
        for (r, v) in b.values.iter().enumerate() {
            let pw = c.cpts()[b.span - c.degree() + r];
            s += Vec3::new(pw.x, pw.y, pw.z) * *v;
        }
        s
    }

    fn data() -> Vec<Vec3> {
        pts(&[
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [3.0, 3.0, 1.0],
            [4.0, 1.0, 0.0],
            [6.0, 0.0, 2.0],
            [7.0, 2.0, 1.0],
        ])
    }

    #[test]
    fn interp_hits_points() {
        let a = data();
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        for p in 1..=4 {
            let c = interp(&a, p, ParamMethod::ChordLength).unwrap();
            assert_eq!(c.n(), 5);
            for (q, t) in a.iter().zip(&u) {
                assert!((eval(&c, *t) - *q).length() < 1e-9, "p={p}");
            }
        }
        assert!(matches!(
            interp(&a, 6, ParamMethod::Uniform),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn func_interp_matches_curve_interp() {
        let a = data();
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        let f: Vec<f64> = a.iter().map(|q| q.y).collect();
        let cf = func_interp_given_params(&f, 3, &u).unwrap();
        let c = interp(&a, 3, ParamMethod::ChordLength).unwrap();
        for (v, pw) in cf.values().iter().zip(c.cpts()) {
            assert!((v - pw.y).abs() < 1e-12);
        }
        let lin = func_interp_given_params(&f, 1, &u).unwrap();
        assert_eq!(lin.values(), &f[..]);
    }

    #[test]
    fn lst_sq_reproduces_line() {
        let a: Vec<Vec3> = (0..=10)
            .map(|i| Vec3::new(f64::from(i), 2.0, 0.0))
            .collect();
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        let c = approx_lst_sq(&a, 5, 3, ParamMethod::ChordLength).unwrap();
        for (q, t) in a.iter().zip(&u) {
            assert!((eval(&c, *t) - *q).length() < 1e-9);
        }
        assert!(approx_lst_sq(&a, 1, 1, ParamMethod::ChordLength).is_err());
    }

    #[test]
    fn weighted_without_constraints_is_lst_sq() {
        let a: Vec<Vec3> = (0..=8)
            .map(|i| Vec3::new(f64::from(i), f64::from(i * i) * 0.1, 0.0))
            .collect();
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        let kv = knot_vector_approx(&u, 4, 2).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let wp = vec![1.0; a.len()];
        let data = WeightedData {
            points: &a,
            point_weights: &wp,
            derivs: &[],
            deriv_weights: &[],
            deriv_index: &[],
        };
        let c = weighted_lst_sq_knots(&data, &u, &knt, 4, 2).unwrap();
        assert_eq!(c.n(), 4);
        // Constrained ends: the curve passes through them.
        let mut wp2 = wp.clone();
        wp2[0] = -1.0;
        wp2[8] = -1.0;
        let data = WeightedData {
            point_weights: &wp2,
            ..data
        };
        let c = weighted_lst_sq_knots(&data, &u, &knt, 4, 2).unwrap();
        assert!((eval(&c, 0.0) - a[0]).length() < 1e-9);
        assert!((eval(&c, 1.0) - a[8]).length() < 1e-9);
    }

    #[test]
    fn knot_vectors() {
        let u = [0.0, 0.2, 0.5, 0.7, 1.0];
        let k = knots_derivs(&u, 2).unwrap();
        assert_eq!(k.len(), 13);
        assert_eq!(k[3], 0.1);
        assert_eq!(k[4], 0.2);
        let k = knots_derivs(&u, 3).unwrap();
        assert_eq!(k.len(), 14);
        assert!(knots_derivs(&u[..1], 2).is_err());
        let k = knots_high_end_derivs(&u, 3, 1, 2).unwrap();
        assert_eq!(k.len(), 4 + 1 + 2 + 3 + 2);
        assert!(k.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn matrix_solves() {
        let a = data();
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        let kv = interp_knot_vector(&u, 3).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let cm = calc_matrix(&knt, 3, &u, MatrixEnds::None).unwrap();
        let w = cpts_with_matrix(&a, 3, &cm).unwrap();
        let c = interp(&a, 3, ParamMethod::ChordLength).unwrap();
        for (x, y) in w.iter().zip(c.cpts()) {
            assert!((x.x - y.x).abs() < 1e-12 && (x.y - y.y).abs() < 1e-12);
        }
        let kv = p1::knot_vector_deriv(&u, 3, DerivEnd::Start).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let cm = calc_matrix(&knt, 3, &u, MatrixEnds::Start).unwrap();
        let t = Vec3::new(1.0, 0.0, 0.0);
        let w = deriv_matrix(&a, 3, &knt, t, DerivEnd::Start, &cm).unwrap();
        assert_eq!(w.len(), 7);
    }

    /// Fuzz regressions: absurd degrees / counts return errors.
    #[test]
    fn absurd_degree_is_an_error() {
        let u = [0.0, 0.5, 1.0];
        let big = i64::MAX as usize;
        assert!(knots_derivs(&u, big).is_err());
        assert!(knots_high_end_derivs(&u, 3, big, big).is_err());
        assert!(knots_high_end_derivs(&u, big, 0, 0).is_err());
        let kv = [0.0, 0.0, 1.0, 1.0];
        let knt = KnotVector::from_slice(&kv).unwrap();
        assert!(calc_matrix(&knt, big, &u, MatrixEnds::None).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
