
    use super::*;

    fn pts() -> Vec<Vec3> {
        [
            (-11.0, 2.0),
            (-11.0, 5.0),
            (-10.0, 7.0),
            (-6.0, 4.0),
            (-2.0, 7.0),
            (2.0, 6.0),
            (4.0, 6.0),
            (6.0, 7.0),
            (9.0, 8.0),
            (12.0, 6.0),
            (13.0, 4.0),
            (13.0, 2.0),
        ]
        .iter()
        .map(|&(x, y)| Vec3::new(x, y, 0.0))
        .collect()
    }

    fn close(a: Vec3, b: Vec3, tol: f64) -> bool {
        (a - b).length() <= tol
    }

    fn at_param(c: &Curve, u: f64, der: usize) -> Vec<Vec3> {
        c.derivs(u, Side::Left, der).unwrap()
    }

    #[test]
    fn end_derivs_interpolates_points_and_derivatives() {
        let a = pts();
        let ds = Vec3::new(3.0, 4.0, 0.0);
        let de = Vec3::new(0.0, -5.0, 0.0);
        let mut slot = None;
        interp_end_derivs(
            &a,
            3,
            ds,
            de,
            ParamSource::Method(ParamMethod::ChordLength),
            &mut slot,
        )
        .unwrap();
        let c = slot.unwrap();
        assert_eq!(c.n(), a.len() + 1);
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        for (q, t) in a.iter().zip(&u) {
            assert!(close(at_param(&c, *t, 0)[0], *q, 1e-9));
        }
        assert!(close(at_param(&c, 0.0, 1)[1], ds, 1e-9));
        assert!(close(at_param(&c, 1.0, 1)[1], de, 1e-9));
    }

    #[test]
    fn end_derivs_inherited_keeps_knots_and_checks_storage() {
        let a = pts();
        let n = a.len() + 1;
        let p = 3;
        let ni = n - p;
        let mut knots = vec![0.0; p + 1];
        knots.extend((1..=ni).map(|i| i as f64 / (ni + 1) as f64));
        knots.extend(vec![1.0; p + 1]);
        let cur = Curve::new(vec![CPoint::default(); n + 1], p, knots.clone()).unwrap();
        let mut slot = Some(cur.clone());
        let ds = Vec3::new(1.0, 0.0, 0.0);
        interp_end_derivs(&a, p, ds, ds, ParamSource::Inherited, &mut slot).unwrap();
        assert_eq!(slot.unwrap().knots(), knots.as_slice());

        let small = Curve::new(vec![CPoint::default(); n], p, knots).unwrap();
        let mut slot = Some(small);
        let r = interp_end_derivs(&a, p, ds, ds, ParamSource::Inherited, &mut slot);
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Storage))
        ));
    }

    #[test]
    fn end_derivs_rejects_degree_and_short_estimates() {
        let a = pts();
        let mut slot = None;
        let v = Vec3::new(1.0, 0.0, 0.0);
        let r = interp_end_derivs(
            &a,
            1,
            v,
            v,
            ParamSource::Method(ParamMethod::Uniform),
            &mut slot,
        );
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        let two = &a[..2];
        let r = interp_end_derivs(
            two,
            3,
            Vec3::ZERO,
            v,
            ParamSource::Method(ParamMethod::Uniform),
            &mut slot,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn cubic_spline_interpolates() {
        let a = pts();
        let ds = Vec3::new(3.0, 4.0, 0.0);
        let de = Vec3::new(0.0, -5.0, 0.0);
        let c = cubic_spline_interp(&a, ds, de, ParamMethod::ChordLength).unwrap();
        assert_eq!((c.n(), c.degree(), c.m()), (a.len() + 1, 3, a.len() + 5));
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        for (q, t) in a.iter().zip(&u) {
            assert!(close(at_param(&c, *t, 0)[0], *q, 1e-9));
        }
        assert!(close(at_param(&c, 0.0, 1)[1], ds, 1e-9));
        assert!(close(at_param(&c, 1.0, 1)[1], de, 1e-9));
        // Small cases and the estimate.
        for k in 1..4 {
            let c = cubic_spline_interp(&a[..=k], ds, de, ParamMethod::Uniform).unwrap();
            assert!(close(at_param(&c, 1.0, 0)[0], a[k], 1e-9));
        }
        assert!(cubic_spline_interp(&a, Vec3::ZERO, Vec3::ZERO, ParamMethod::Uniform).is_ok());
        let r = cubic_spline_interp(&a[..1], ds, de, ParamMethod::Uniform);
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn first_derivs_interpolates_points_and_rescales() {
        let a = pts();
        let mut d: Vec<Vec3> = (0..a.len())
            .map(|i| a[(i + 1).min(a.len() - 1)] - a[i.saturating_sub(1)])
            .collect();
        let c = interp_first_derivs(&a, &mut d, 3, VectorKind::Tangent, ParamMethod::ChordLength)
            .unwrap();
        assert_eq!(c.n(), 2 * a.len() - 1);
        let len = dist_polygon(&a);
        for v in &d {
            assert!((v.length() - len).abs() <= 1e-9 * len);
        }
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        for (q, t) in a.iter().zip(&u) {
            assert!(close(at_param(&c, *t, 0)[0], *q, 1e-9));
        }
        let r = interp_first_derivs(&a, &mut d, 4, VectorKind::Derivative, ParamMethod::Uniform);
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Degree))
        ));
    }

    #[test]
    fn knots_and_tangents_returns_and_merges_knots() {
        let a = pts();
        let mut knt = None;
        let c = interp_knots_and_tangents(
            &a,
            None,
            EndTangents::None,
            VectorKind::Tangent,
            &mut knt,
            1.0,
            3,
        )
        .unwrap();
        assert_eq!(knt.as_deref(), Some(c.knots()));

        // A coarse suggested knot vector gets the missing ideal knots merged in.
        let mut knt = Some(vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]);
        let mut ts = Vec3::new(1.0, 1.0, 0.0);
        let c = interp_knots_and_tangents(
            &a,
            None,
            EndTangents::Same(&mut ts),
            VectorKind::Tangent,
            &mut knt,
            0.8,
            3,
        )
        .unwrap();
        let merged = knt.unwrap();
        assert!(merged.len() > 9);
        assert!(merged.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(c.n(), a.len() + 1);
        assert!(close(at_param(&c, 0.0, 1)[1], ts, 1e-9));

        let mut knt = Some(vec![0.5; 6]);
        let r = interp_knots_and_tangents(
            &a,
            None,
            EndTangents::None,
            VectorKind::Tangent,
            &mut knt,
            1.0,
            3,
        );
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        let mut knt = None;
        let r = interp_knots_and_tangents(
            &a,
            None,
            EndTangents::None,
            VectorKind::Tangent,
            &mut knt,
            1.5,
            3,
        );
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        let mut t = Vec3::new(1.0, 0.0, 0.0);
        let r = interp_knots_and_tangents(
            &a[..2],
            None,
            EndTangents::Start(&mut t),
            VectorKind::Derivative,
            &mut knt,
            1.0,
            3,
        );
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn knots_and_tangents_refuses_fewer_points_than_the_degree_needs() {
        // two or three points cannot carry a cubic: the fit used to return two or three
        // control points of degree 3, a curve the .smb reader refuses
        let a = pts();
        for few in [&a[..2], &a[..3]] {
            let r = interp_knots_and_tangents(
                few,
                None,
                EndTangents::None,
                VectorKind::Tangent,
                &mut None,
                1.0,
                3,
            );
            assert!(r.is_err(), "{} points: {r:?}", few.len());
        }
        let c = interp_knots_and_tangents(
            &a[..3],
            None,
            EndTangents::None,
            VectorKind::Tangent,
            &mut None,
            1.0,
            2,
        )
        .unwrap();
        assert_eq!((c.n(), c.degree(), c.m()), (2, 2, 5));
    }

    #[test]
    fn closed_conditions_closes_smoothly() {
        let mut a = pts();
        a.push(a[0]);
        let c = approx_closed_conditions(&a, 3, None, 2, ParamMethod::ChordLength).unwrap();
        let s = at_param(&c, 0.0, 2);
        let e = c.derivs(1.0, Side::Right, 2).unwrap();
        for (x, y) in s.iter().zip(&e) {
            assert!(close(*x, *y, 1e-8 * (1.0 + x.length())));
        }
        let d = [Vec3::new(5.0, 0.0, 0.0)];
        let c = approx_closed_conditions(&a, 3, Some(&d), 1, ParamMethod::Uniform).unwrap();
        assert!(close(at_param(&c, 0.0, 1)[1], d[0], 1e-9));
        let r = approx_closed_conditions(&a, 2, None, 2, ParamMethod::Uniform);
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn high_derivs_interpolates_end_derivatives() {
        let a = pts();
        let ds = [Vec3::new(3.0, 4.0, 0.0), Vec3::new(1.0, -2.0, 0.5)];
        let de = [Vec3::new(0.0, -5.0, 0.0)];
        let c = interp_high_derivs(&a, 4, &ds, &de, ParamMethod::ChordLength).unwrap();
        assert_eq!(c.n(), a.len() + 2);
        let s = at_param(&c, 0.0, 2);
        assert!(close(s[0], a[0], 1e-9));
        assert!(close(s[1], ds[0], 1e-9));
        assert!(close(s[2], ds[1], 1e-8));
        assert!(close(
            c.derivs(1.0, Side::Right, 1).unwrap()[1],
            de[0],
            1e-9
        ));
        let r = interp_high_derivs(&a, 2, &ds, &[], ParamMethod::Uniform);
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        let r = interp_high_derivs(&a, 0, &[], &[], ParamMethod::Uniform);
        assert!(matches!(
            r,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    /// `interp_high_derivs` is `interp_high_derivs_params` at the parameters of its
    /// parametrization, bit for bit.
    #[test]
    fn high_derivs_is_params_at_its_parametrization() {
        let a = pts();
        let ds = [Vec3::new(3.0, 4.0, 0.0), Vec3::new(1.0, -2.0, 0.5)];
        let de = [Vec3::new(0.0, -5.0, 0.0)];
        for par in [
            ParamMethod::Uniform,
            ParamMethod::ChordLength,
            ParamMethod::Centripetal,
        ] {
            let c = interp_high_derivs(&a, 4, &ds, &de, par).unwrap();
            let u = param_values(&a, par).unwrap();
            let d = interp_high_derivs_params(&a, 4, &ds, &de, &u).unwrap();
            assert_eq!(c.knots(), d.knots());
            assert_eq!(c.cpts(), d.cpts());
        }
        let r = interp_high_derivs_params(&a, 4, &ds, &de, &[0.0, 1.0]);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

    /// At given parameters the fit reproduces a cubic polynomial exactly (it lies in
    /// the spline space): X(t) = (t^2, t^3, t^2 - t^3), zero speed at t = 0 with
    /// X''(0) = (2, 0, 2), the fork's tangent-end use (cd47efd).
    #[test]
    fn high_derivs_params_reproduces_cubic() {
        let x = |t: f64| Vec3::new(t * t, t * t * t, t * t - t * t * t);
        let u = [0.0, 0.15, 0.4, 0.7, 1.0];
        let a: Vec<Vec3> = u.iter().map(|&t| x(t)).collect();
        let ds = [Vec3::ZERO, Vec3::new(2.0, 0.0, 2.0)];
        let c = interp_high_derivs_params(&a, 3, &ds, &[], &u).unwrap();
        assert_eq!(c.n(), a.len() + 1);
        for i in 0..=20 {
            let t = f64::from(i) / 20.0;
            assert!(close(at_param(&c, t, 0)[0], x(t), 1e-12), "t = {t}");
        }
        let s = at_param(&c, 0.0, 2);
        assert!(close(s[1], Vec3::ZERO, 1e-12));
        assert!(close(s[2], ds[1], 1e-11));
    }

    /// Fuzz regressions: an absurd derivative count fails with `NL_MEM_ERR` (as a
    /// failed upstream allocation) and an absurd degree with an error, no abort.
    #[test]
    fn absurd_counts_are_errors() {
        let a = pts();
        assert!(matches!(
            approx_closed_conditions(&a, 3, None, 1 << 62, ParamMethod::Uniform),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
        assert!(
            approx_closed_conditions(&a, i64::MAX as usize, None, 1, ParamMethod::Uniform).is_err()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
