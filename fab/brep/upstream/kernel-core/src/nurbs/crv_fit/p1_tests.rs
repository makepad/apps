
    use super::*;
    use crate::nurbs::math::MatrixType;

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

    #[test]
    fn param_values_methods() {
        let a = pts(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 3.0, 0.0]]);
        let u = param_values(&a, ParamMethod::Uniform).unwrap();
        assert_eq!(u, vec![0.0, 0.5, 1.0]);
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        assert_eq!(u, vec![0.0, 0.25, 1.0]);
        let u = param_values(&a, ParamMethod::Centripetal).unwrap();
        let s = 1.0 + 3.0_f64.sqrt();
        assert_eq!(u, vec![0.0, 1.0 / s, 1.0]);
        // Coincident points: interior parameters stay 0.
        let z = pts(&[[1.0, 1.0, 1.0]; 3]);
        assert_eq!(
            param_values(&z, ParamMethod::ChordLength).unwrap(),
            vec![0.0, 0.0, 1.0]
        );
        assert_eq!(
            param_values(&z[..1], ParamMethod::Uniform).unwrap(),
            vec![1.0]
        );
        assert!(param_values::<Vec3>(&[], ParamMethod::Uniform).is_err());
    }

    #[test]
    fn knot_vectors() {
        let u = [0.0, 0.2, 0.5, 0.7, 1.0];
        let k = interp_knot_vector(&u, 3).unwrap();
        assert_eq!(k.len(), 9);
        assert_eq!(&k[..4], &[0.0; 4]);
        assert_eq!(k[4], (0.2 + 0.5 + 0.7) / 3.0);
        assert_eq!(&k[5..], &[1.0; 4]);

        let k = knot_vector_end_derivs(&u, 3).unwrap();
        assert_eq!(k.len(), 11);
        assert_eq!(k[4], (0.0 + 0.2 + 0.5) / 3.0);
        let k = knot_vector_deriv(&u, 3, DerivEnd::Start).unwrap();
        assert_eq!(k.len(), 10);
        assert!(matches!(
            knot_vector_deriv(&u, 6, DerivEnd::End),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        let k = knot_vector_approx(&u, 3, 2).unwrap();
        assert_eq!(k.len(), 7);
        assert!(knot_vector_approx(&u, 5, 2).is_err());
    }

    #[test]
    fn interpolation_hits_points() {
        let a = pts(&[
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [3.0, 3.0, 1.0],
            [4.0, 1.0, 0.0],
            [6.0, 0.0, 2.0],
        ]);
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        let kv = interp_knot_vector(&u, 3).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let c = interp_given_params(&a, &u, &knt, 3).unwrap();
        for (q, t) in a.iter().zip(&u) {
            let e = eval(&c, *t);
            assert!((e - *q).length() < 1e-9, "{e:?} vs {q:?}");
        }
        let lin =
            interp_given_params(&a, &u, &KnotVector::from_slice(&[0.0; 7]).unwrap(), 1).unwrap();
        assert_eq!(lin.cpts()[2], CPoint::from_point(a[2]));
    }

    #[test]
    fn interpolation_with_derivs() {
        let a = pts(&[
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [3.0, 3.0, 1.0],
            [4.0, 1.0, 0.0],
        ]);
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        let kv = knot_vector_end_derivs(&u, 3).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let ds = Vec3::new(1.0, 0.0, 0.0);
        let de = Vec3::new(0.0, -1.0, 0.0);
        let c = interp_knots_and_derivs(&a, &u, &knt, 3, ds, de).unwrap();
        assert_eq!(c.n(), 5);
        for (q, t) in a.iter().zip(&u) {
            assert!((eval(&c, *t) - *q).length() < 1e-9);
        }
        let kv = knot_vector_deriv(&u, 3, DerivEnd::End).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let c = interp_knots_and_deriv(&a, &u, &knt, 3, de, DerivEnd::End).unwrap();
        assert_eq!(c.n(), 4);
        for (q, t) in a.iter().zip(&u) {
            assert!((eval(&c, *t) - *q).length() < 1e-9);
        }
    }

    #[test]
    fn first_derivs_cubic() {
        let a = pts(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]]);
        let d = pts(&[[1.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, -1.0, 0.0]]);
        let u = [0.0, 0.5, 1.0];
        let kv = [0.0, 0.0, 0.0, 0.0, 0.25, 0.75, 1.0, 1.0, 1.0, 1.0];
        let knt = KnotVector::from_slice(&kv).unwrap();
        let c = interp_first_derivs_and_knots(&a, &d, &u, &knt, 3).unwrap();
        assert_eq!(c.n(), 5);
        assert!((eval(&c, 0.5) - a[1]).length() < 1e-9);
        assert!(matches!(
            interp_first_derivs_and_knots(&a, &d, &u, &knt, 4),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Degree))
        ));
    }

    #[test]
    fn approximation_reproduces_line_data() {
        let a: Vec<Vec3> = (0..=10)
            .map(|i| Vec3::new(f64::from(i), 2.0, 0.0))
            .collect();
        let u = param_values(&a, ParamMethod::ChordLength).unwrap();
        let kv = knot_vector_approx(&u, 5, 3).unwrap();
        let knt = KnotVector::from_slice(&kv).unwrap();
        let c = approx_knots(&a, &u, &knt, 5, 3).unwrap();
        for (q, t) in a.iter().zip(&u) {
            assert!((eval(&c, *t) - *q).length() < 1e-9);
        }
        let line = approx_knots(&a, &u, &KnotVector::from_slice(&[0.0; 4]).unwrap(), 1, 1).unwrap();
        assert_eq!(
            line.cpts()[1],
            CPoint::from_point(a[10]),
            "the line runs to the last point"
        );
    }

    /// Two control points: the fit is the line through the first and the last point, as the
    /// contract says, whatever lies between them (five points on a line here, and the same
    /// ends with the middle points off it). Before, it was the line through the first two
    /// points, which a rebuild of a two-section loft's straight direction met.
    #[test]
    fn two_control_points_fit_the_line_through_the_first_and_last_point() {
        let on_line: Vec<Vec3> = (0..=4)
            .map(|i| Vec3::new(f64::from(i), 2.0 * f64::from(i), -1.0))
            .collect();
        let u = [0.0, 0.25, 0.5, 0.75, 1.0];
        let knt = KnotVector::from_slice(&[0.0, 0.0, 1.0, 1.0]).unwrap();
        let line = approx_knots(&on_line, &u, &knt, 1, 1).unwrap();
        assert_eq!(
            line.cpts(),
            &[
                CPoint::from_point(on_line[0]),
                CPoint::from_point(on_line[4])
            ][..]
        );
        for (q, t) in on_line.iter().zip(&u) {
            assert!((eval(&line, *t) - *q).length() < 1e-12, "{q:?} at {t}");
        }
        let mut bent = on_line.clone();
        bent[2] = Vec3::new(2.0, 9.0, 3.0);
        let ends = approx_knots(&bent, &u, &knt, 1, 1).unwrap();
        assert_eq!(
            ends.cpts(),
            &[CPoint::from_point(bent[0]), CPoint::from_point(bent[4])][..]
        );
    }

    /// solidcraft#32946's review: one sample is fewer than a two-point fit takes (`m < n`), and
    /// is refused as the contract says, not fitted as a constant curve.
    #[test]
    fn a_two_point_fit_of_one_sample_is_refused() {
        let one = [Vec3::new(1.0, 2.0, 3.0)];
        let knt = KnotVector::from_slice(&[0.0, 0.0, 1.0, 1.0]).unwrap();
        let refused = approx_knots(&one, &[0.0], &knt, 1, 1);
        assert!(
            matches!(refused, Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))),
            "{:?}",
            refused.map(|c| c.cpts().to_vec())
        );
    }

    #[test]
    fn matrix_solves() {
        let a = pts(&[[0.0, 0.0, 0.0], [1.0, 2.0, 0.0], [3.0, 3.0, 1.0]]);
        let mut cm = RealMatrix::new(2, 2, MatrixType::Banded, 3).unwrap();
        for i in 0..=2 {
            cm.set(i, 1, 2.0).unwrap();
        }
        cm.set(1, 0, 0.5).unwrap();
        cm.lu_decompose().unwrap();
        let grid = vec![a.clone(), a.clone()];
        let r = cpts_from_srf_data(&grid, 1, DataDir::V, &cm).unwrap();
        assert_eq!(r.len(), 3);
        assert!(cpts_from_srf_data(&grid, 1, DataDir::U, &cm).is_err());
        let kv = [0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        let knt = KnotVector::from_slice(&kv).unwrap();
        let w = derivs_matrix(&a[..1], 3, &knt, a[1], a[2], &cm).unwrap();
        assert_eq!(w.len(), 3);
    }

    /// Fuzz regressions: absurd degrees / counts return errors instead of
    /// overflowing `NL_INDEX` arithmetic or aborting on allocation.
    #[test]
    fn absurd_degree_is_an_error() {
        let u = [0.0, 0.5, 1.0];
        let big = i64::MAX as usize;
        assert!(interp_knot_vector(&u, big).is_err());
        assert!(knot_vector_end_derivs(&u, big).is_err());
        assert!(knot_vector_deriv(&u, big, DerivEnd::Start).is_err());
        assert!(knot_vector_approx(&u, 2, big).is_err());
        assert!(matches!(
            interp_knot_vector(&u, 1 << 61),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
        let a = pts(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]]);
        let kv = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let knt = KnotVector::from_slice(&kv).unwrap();
        // An overflowing n + p + 1 never matches the knot count: NL_INP_ERR.
        assert!(matches!(
            interp_given_params(&a, &u, &knt, big),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        assert!(matches!(
            interp_knots_and_derivs(&a, &u, &knt, big, a[0], a[1]),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        assert!(approx_knots(&a, &u, &knt, big, big).is_err());
        let cm = RealMatrix::new(4, 4, MatrixType::Full, 0).unwrap();
        assert!(derivs_matrix(&a, big, &knt, a[0], a[1], &cm).is_err());
    }

    /// Chord-length and centripetal parameters of rational `CPoint`s must be invariant under
    /// rigid translations and positive weight rescaling, and stay finite on degenerate w = 0
    /// points (#33625).
    #[test]
    fn issue_33625_cpoint_param_values_are_translation_and_weight_invariant() {
        let euclid = [
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 10.0),
            Vec3::new(6.0, 0.0, 16.0),
        ];
        let weights = [1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0];
        let make_cpts = |shift: Vec3, scale_w: f64| -> Vec<CPoint> {
            euclid
                .iter()
                .zip(weights)
                .map(|(&p, w)| {
                    let q = p + shift;
                    let sw = w * scale_w;
                    CPoint::new(q.x * sw, q.y * sw, q.z * sw, sw)
                })
                .collect()
        };
        for method in [ParamMethod::ChordLength, ParamMethod::Centripetal] {
            let want = param_values(&euclid, method).unwrap();
            for (shift, scale_w) in [
                (Vec3::ZERO, 1.0),
                (Vec3::new(0.0, 0.0, 60.0), 1.0),
                (Vec3::new(0.0, 0.0, -16.0), 1.0),
                (Vec3::new(500.0, -300.0, 1000.0), 1.0),
                (Vec3::new(0.0, 0.0, 1000.0), 3.5),
            ] {
                let got = param_values(&make_cpts(shift, scale_w), method).unwrap();
                assert_eq!(got.len(), want.len());
                for (g, w) in got.iter().zip(&want) {
                    assert!(
                        (g - w).abs() < 1e-12,
                        "method={method:?} shift={shift:?} scale_w={scale_w}: got {got:?} vs want {want:?}"
                    );
                }
            }
        }
        // Degenerate zero-weight inputs must not produce NaN or infinity.
        let degen = [
            CPoint::new(0.0, 0.0, 0.0, 0.0),
            CPoint::new(1.0, 0.0, 0.0, 0.0),
            CPoint::new(3.0, 0.0, 0.0, 0.0),
        ];
        let u = param_values(&degen, ParamMethod::ChordLength).unwrap();
        assert!(u.iter().all(|v| v.is_finite()), "{u:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
