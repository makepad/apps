
    use super::*;

    fn cfn(fu: &[f64], p: usize, u: &[f64]) -> CurveFunction {
        CurveFunction::new(fu.to_vec(), p, u.to_vec()).unwrap()
    }

    fn eval(f: &CurveFunction, u: f64) -> f64 {
        f.eval(u, Side::Left).unwrap()
    }

    #[test]
    fn refine_keeps_function() {
        let f = cfn(
            &[1.0, -2.0, 3.0, 0.5, 4.0],
            3,
            &[0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0],
        );
        let g = f.refine(&[0.2, 0.4, 0.7, 0.7]).unwrap();
        assert_eq!(g.n(), 8);
        assert_eq!(
            g.knots(),
            &[0.0, 0.0, 0.0, 0.0, 0.2, 0.4, 0.4, 0.7, 0.7, 1.0, 1.0, 1.0, 1.0]
        );
        for k in 0..=20 {
            let u = f64::from(k) / 20.0;
            assert!((eval(&f, u) - eval(&g, u)).abs() < 1e-12);
        }
    }

    #[test]
    fn refine_errors() {
        let f = cfn(&[1.0, 2.0, 3.0], 2, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert!(matches!(
            f.refine(&[]),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        assert!(matches!(
            f.refine(&[0.0, 0.5]),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
        ));
    }

    #[test]
    fn deriv_matches_evaluator() {
        let f = cfn(
            &[1.0, -2.0, 3.0, 0.5, 4.0],
            3,
            &[0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0],
        );
        let d1 = f.deriv(1).unwrap();
        let d2 = f.deriv(2).unwrap();
        assert_eq!(d1.degree(), 2);
        assert_eq!(d1.knots(), &[0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0]);
        for k in 0..=10 {
            let u = f64::from(k) / 10.0;
            let ds = f.derivs(u, Side::Left, 2).unwrap();
            assert!((ds[1] - eval(&d1, u)).abs() < 1e-9);
            assert!((ds[2] - eval(&d2, u)).abs() < 1e-9);
        }
        assert!(matches!(
            f.deriv(4),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        assert_eq!(f.deriv(0).unwrap(), f);
    }

    #[test]
    fn product_of_functions_evaluates_to_product() {
        let mut f = cfn(
            &[1.0, -2.0, 3.0, 0.5],
            2,
            &[0.0, 0.0, 0.0, 0.3, 1.0, 1.0, 1.0],
        );
        let mut g = cfn(
            &[2.0, 1.0, -1.0, 0.25, 3.0],
            3,
            &[0.0, 0.0, 0.0, 0.0, 0.6, 1.0, 1.0, 1.0, 1.0],
        );
        let h = f.multiply_func(&mut g).unwrap();
        assert_eq!(h.degree(), 5);
        for k in 0..=20 {
            let u = f64::from(k) / 20.0;
            assert!(
                (eval(&f, u) * eval(&g, u) - eval(&h, u)).abs() < 1e-10,
                "u={u}"
            );
        }
    }

    #[test]
    fn product_rescales_shorter_range() {
        let mut f = cfn(&[1.0, 2.0, 0.0], 2, &[0.0, 0.0, 0.0, 2.0, 2.0, 2.0]);
        let mut g = cfn(&[1.0, 3.0], 1, &[0.0, 0.0, 1.0, 1.0]);
        let h = f.multiply_func(&mut g).unwrap();
        assert_eq!(g.knots(), &[0.0, 0.0, 2.0, 2.0]);
        assert_eq!(h.knots().first(), Some(&0.0));
        assert_eq!(h.knots().last(), Some(&2.0));
        for k in 0..=8 {
            let u = f64::from(k) / 4.0;
            assert!((eval(&f, u) * eval(&g, u) - eval(&h, u)).abs() < 1e-12);
        }
    }

    #[test]
    fn product_zero_degree() {
        let mut f = cfn(&[2.0], 0, &[0.0, 1.0]);
        let mut g = cfn(&[1.0, 3.0], 1, &[5.0, 5.0, 6.0, 6.0]);
        let h = f.multiply_func(&mut g).unwrap();
        assert_eq!(h.values(), &[2.0, 6.0]);
        assert_eq!(h.knots(), &[5.0, 5.0, 6.0, 6.0]);
        let mut f2 = cfn(&[2.0, 3.0], 0, &[0.0, 0.5, 1.0]);
        assert!(matches!(
            f2.multiply_func(&mut g),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn product_degree_limit() {
        let k: Vec<f64> = [vec![0.0; 10], vec![1.0; 10]].concat();
        let mut f = cfn(&[1.0; 10], 9, &k);
        let mut g = f.clone();
        assert!(matches!(
            f.multiply_func(&mut g),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Degree))
        ));
    }

    #[test]
    fn product_with_curve() {
        let mut f = cfn(&[1.0, 2.0, 0.5], 2, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, 1.0),
            CPoint::new(2.0, 2.0, 2.0, 2.0),
            CPoint::new(3.0, 0.0, 1.0, 1.0),
            CPoint::new(4.0, 1.0, 0.0, 1.0),
        ];
        let mut c = Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0]).unwrap();
        let h = f.multiply_crv(&mut c.clone()).unwrap();
        let h4 = f.multiply_crv_4d(&mut c).unwrap();
        assert_eq!(h.degree(), 4);
        assert_eq!(h.knots(), h4.knots());
        // The 4d product scales the weights, the xyz product keeps the weights' function.
        let wf = cfn(
            &c.cpts().iter().map(|p| p.w).collect::<Vec<_>>(),
            2,
            c.knots(),
        );
        let wprod = f.multiply_func(&mut wf.clone()).unwrap();
        for (a, b) in h4.cpts().iter().zip(wprod.values()) {
            assert!((a.w - b).abs() < 1e-12);
        }
    }

    /// Fuzz regression: `p + q` overflowed for huge degrees; the sum is above
    /// `NL_MAXDEG` either way.
    #[test]
    fn huge_degree_product_is_a_degree_error() {
        let k = [0.0, 0.0, 1.0, 1.0];
        // (`usize::MAX` does not fit upstream's signed index at all: `InvalidInput`.)
        for p in [1usize << 31, i64::MAX as usize] {
            let mut f = cfn(&[1.0, 2.0], p, &k);
            let mut g = cfn(&[1.0, 2.0], 1, &k);
            let r = f.multiply_func(&mut g);
            assert!(
                matches!(
                    r,
                    Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Degree))
                ),
                "{r:?}"
            );
            let r = g.multiply_func(&mut f);
            assert!(
                matches!(
                    r,
                    Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Degree))
                ),
                "{r:?}"
            );
            let r = f.deriv(1);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
