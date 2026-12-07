
    use super::*;
    use crate::nurbs::math::{NOW, NOZ};

    fn crv(pts: &[[f64; 4]], p: usize, u: &[f64]) -> Curve {
        let pw = pts
            .iter()
            .map(|&[x, y, z, w]| CPoint::new(x, y, z, w))
            .collect();
        Curve::new(pw, p, u.to_vec()).unwrap()
    }

    fn cubic() -> Curve {
        crv(
            &[
                [0.0, 0.0, 0.0, NOW],
                [1.0, 2.0, 0.0, NOW],
                [3.0, 2.0, 1.0, NOW],
                [4.0, 0.0, 1.0, NOW],
                [6.0, -1.0, 0.0, NOW],
            ],
            3,
            &[0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0],
        )
    }

    fn quarter_circle() -> Curve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        crv(
            &[[1.0, 0.0, NOZ, 1.0], [w, w, NOZ, w], [0.0, 1.0, NOZ, 1.0]],
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
    }

    fn pt(c: &Curve, u: f64) -> Vec3 {
        c.eval(u, Side::Left).unwrap()
    }

    fn close(a: Vec3, b: Vec3, tol: f64) -> bool {
        (a.x - b.x).abs() < tol && (a.y - b.y).abs() < tol && (a.z - b.z).abs() < tol
    }

    #[test]
    fn non_rat_first_deriv_matches_derivs() {
        let c = cubic();
        let d = c.non_rat_first_deriv(1).unwrap();
        assert_eq!(d.degree(), 2);
        for k in 0..=10 {
            let u = f64::from(k) / 10.0;
            let want = c.derivs(u, Side::Left, 1).unwrap()[1];
            assert!(close(pt(&d, u), want, 1e-12));
        }
        assert!(c.non_rat_first_deriv(4).is_err());
        assert!(quarter_circle().non_rat_first_deriv(1).is_err());
    }

    #[test]
    fn rat_first_deriv_matches_derivs() {
        let c = quarter_circle();
        let d = c.rat_first_deriv().unwrap();
        for k in 0..=8 {
            let u = f64::from(k) / 8.0;
            let want = c.derivs(u, Side::Left, 1).unwrap()[1];
            assert!(close(pt(&d, u), want, 1e-9), "{u}");
        }
    }

    #[test]
    fn sum_and_difference() {
        let a = cubic();
        let mut b = cubic();
        b.constant_multiply(2.0);
        let s = a.sum_diff(&b, SumDiff::Plus).unwrap();
        let d = a.sum_diff(&b, SumDiff::Minus).unwrap();
        for k in 0..=5 {
            let u = f64::from(k) / 5.0;
            let (pa, pb) = (pt(&a, u), pt(&b, u));
            assert!(close(pt(&s, u), pa + pb, 1e-12));
            assert!(close(pt(&d, u), pa - pb, 1e-12));
        }
        let r = quarter_circle()
            .sum_diff(&quarter_circle(), SumDiff::Plus)
            .unwrap();
        let p = pt(&r, 0.3);
        let q = pt(&quarter_circle(), 0.3);
        assert!((p.x - 2.0 * q.x).abs() < 1e-12 && (p.y - 2.0 * q.y).abs() < 1e-12);
    }

    #[test]
    fn refine_to_knot_vector_keeps_curve() {
        let c = cubic();
        let x = [0.2, 0.4, 0.7];
        let qw = c.refine_to_knot_vector(&x).unwrap();
        assert_eq!(qw.len(), c.n() + x.len() + 1);
        let r = c.refine(&x).unwrap();
        assert_eq!(qw, r.cpts());
        assert!(c.refine_to_knot_vector(&[]).is_err());
        assert!(c.refine_to_knot_vector(&[0.0]).is_err());
        assert!(c.refine_to_knot_vector(&[1.0]).is_err());
    }

    #[test]
    fn reparam_rat_keeps_shape() {
        let c = cubic();
        let r = c.reparam_rat(2.0, 0.0, 1.0, 1.0).unwrap();
        assert!(r.is_rational());
        // s = 2u / (u + 1): u = 0.5 -> s = 2/3.
        assert!(close(pt(&r, 2.0 / 3.0), pt(&c, 0.5), 1e-12));
        assert!(c.reparam_rat(0.0, 1.0, 1.0, 0.0).is_err());
    }

    #[test]
    fn reparam_weights_equalises_end_weights() {
        let mut c = crv(
            &[
                [0.0, 0.0, 0.0, 1.0],
                [2.0, 4.0, 0.0, 2.0],
                [6.0, 0.0, 0.0, 3.0],
            ],
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let before = pt(&c, 0.0);
        c.reparam_weights(1.0, 0.0, 1.0).unwrap();
        let (w0, wn) = (c.cpts()[0].w, c.cpts()[2].w);
        assert!((w0 - wn).abs() < 1e-12 && (w0 - 1.0).abs() < 1e-12);
        assert!(close(pt(&c, 0.0), before, 1e-12));

        let mut nr = cubic();
        nr.reparam_weights(1.0, 0.0, 1.0).unwrap();
        assert_eq!(nr, cubic());
    }

    #[test]
    fn reparam_end_weights_sets_weights() {
        let mut c = quarter_circle();
        let mid = pt(&c, 0.5);
        c.reparam_end_weights(2.0, 3.0).unwrap();
        assert_eq!(c.cpts()[0].w, 2.0);
        assert_eq!(c.cpts()[2].w, 3.0);
        assert_eq!(c.param_bounds(), (0.0, 1.0));
        // Same curve, other parametrisation: the old midpoint is still on it.
        let mut best = f64::MAX;
        for k in 0..=1000 {
            let p = pt(&c, f64::from(k) / 1000.0);
            best = best.min((p - mid).length());
        }
        assert!(best < 2e-3);
    }

    #[test]
    fn reparam_mult_knots_uses_arc_length() {
        // Two straight Bezier pieces of lengths 1 and 3 with a double knot at 0.5.
        let c = crv(
            &[
                [0.0, 0.0, 0.0, NOW],
                [0.5, 0.0, 0.0, NOW],
                [1.0, 0.0, 0.0, NOW],
                [2.5, 0.0, 0.0, NOW],
                [4.0, 0.0, 0.0, NOW],
            ],
            2,
            &[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
        );
        let r = c.reparam_mult_knots(1e-6).unwrap();
        let u = r.knots();
        assert!((u[3] - 1.0).abs() < 1e-9 && (u[4] - 1.0).abs() < 1e-9);
        assert!((u[7] - 4.0).abs() < 1e-9);
        assert_eq!(r.cpts(), c.cpts());
    }

    #[test]
    fn multiply_routines() {
        let mut c = cubic();
        c.constant_multiply(3.0);
        assert_eq!(c.cpts()[1], CPoint::new(3.0, 6.0, 0.0, NOW));
        let mut c = quarter_circle();
        c.constant_multiply_4d(2.0);
        assert_eq!(c.cpts()[0], CPoint::new(2.0, 0.0, NOZ, 2.0));
        let mut c = cubic();
        c.linear_multiply(1.0, 1.0).unwrap();
        assert_eq!(c, cubic());
        c.linear_multiply(0.0, 2.0).unwrap();
        assert_eq!(c.cpts()[0], CPoint::new(0.0, 0.0, 0.0, NOW));
        assert_eq!(c.cpts()[4], CPoint::new(12.0, -2.0, 0.0, NOW));
    }

    #[test]
    fn unbounded_eval_extends_and_wraps() {
        let c = cubic();
        let mut st = UnboundedEval::default();
        let inside = c
            .eval_unbounded_pts_and_derivs(0.3, 1, Continuity::G1, &mut st)
            .unwrap();
        assert!(st.ext.is_none());
        assert_eq!(inside, c.derivs(0.3, Side::Left, 1).unwrap());
        let out = c
            .eval_unbounded_pts_and_derivs(2.5, 0, Continuity::G1, &mut st)
            .unwrap();
        assert_eq!(out.len(), 1);
        let e = st.ext.as_ref().unwrap();
        assert!(e.param_bounds().1 >= 2.5);
        assert!(!st.g1_closed);

        // A closed square polygon of degree 1 is G1 closed? No: corners. A full
        // circle is.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let circle = crv(
            &[
                [1.0, 0.0, NOZ, 1.0],
                [w, w, NOZ, w],
                [0.0, 1.0, NOZ, 1.0],
                [-w, w, NOZ, w],
                [-1.0, 0.0, NOZ, 1.0],
                [-w, -w, NOZ, w],
                [0.0, -1.0, NOZ, 1.0],
                [w, -w, NOZ, w],
                [1.0, 0.0, NOZ, 1.0],
            ],
            2,
            &[
                0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
            ],
        );
        let mut st = UnboundedEval::default();
        let p = circle
            .eval_unbounded_pts_and_derivs(1.25, 0, Continuity::G2, &mut st)
            .unwrap();
        assert!(st.g1_closed);
        assert!(close(p[0], pt(&circle, 0.25), 1e-12));
    }

    #[test]
    fn remove_knots_deriv_constraints_keeps_ends() {
        // A cubic with redundant knots: inserting knots then removing them.
        let c = cubic().refine(&[0.2, 0.7]).unwrap();
        let free = c
            .remove_knots_deriv_constraints(1e-9, ConstrainedEnds::None, 1)
            .unwrap();
        assert_eq!(free, c.remove_knots(1e-9).unwrap());
        assert!(free.n() < c.n());
        let both = c
            .remove_knots_deriv_constraints(1e-9, ConstrainedEnds::Both, 3)
            .unwrap();
        assert!(both.n() >= free.n());
        assert_eq!(ConstrainedEnds::from_flag(7), ConstrainedEnds::None);
        assert_eq!(SumDiff::from_flag(2), Some(SumDiff::Minus));
    }

    #[test]
    fn offset_bound_of_circle() {
        let c = quarter_circle();
        let muu = c
            .offset_max_2nd_deriv(0.5, Vec3::new(0.0, 0.0, 1.0))
            .unwrap();
        assert!(muu.is_finite() && muu > 0.0);
    }

    /// Fuzz regressions: a huge degree overflowed `non_rat_first_deriv`, and a huge
    /// derivative order overflowed the start constraint `r <= p + der`.
    #[test]
    fn huge_degree_and_derivative_order_do_not_overflow() {
        let c = cubic();
        for p in [1usize << 31, i64::MAX as usize, usize::MAX] {
            let h = Curve::new(c.cpts().to_vec(), p, c.knots().to_vec()).unwrap();
            let r = h.non_rat_first_deriv(1);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
            let r = h.remove_knots_deriv_constraints(1e-3, ConstrainedEnds::Both, 1);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        }
        let all = c.remove_knots_deriv_constraints(1e-3, ConstrainedEnds::Both, usize::MAX >> 1);
        let start = c.remove_knots_deriv_constraints(1e-3, ConstrainedEnds::Start, 1 << 40);
        assert!(all.is_ok() && start.is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
