
    use super::*;

    fn c126(k: usize, m: usize, t: &[f64], w: &[f64], pts: &[Vec3], v: [f64; 2]) -> Result<Curve> {
        iges_126_curve(&Entity126 { k, m, t, w, pts, v })
    }

    fn line_pts(k: usize) -> Vec<Vec3> {
        (0..k).map(|i| Vec3::new(i as f64, 0.0, 0.0)).collect()
    }

    #[test]
    fn validate_checks_bounds_and_order() {
        let u = [0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0];
        assert!(validate(&u, 6, 2, [0.0, 2.0]).is_ok());
        assert!(validate(&u, 6, 2, [0.5, 1.5]).is_ok());
        let knot = Err(SolidError::nurbs(OP_VALIDATE, NurbsFailure::Knots));
        assert_eq!(validate(&u, 6, 2, [1.0, 1.0]), knot);
        assert_eq!(validate(&u, 6, 2, [-0.5, 1.0]), knot);
        assert_eq!(validate(&u, 6, 2, [0.0, 2.5]), knot);
        let bad = [0.0, 0.0, 1.0, 0.5, 2.0, 2.0];
        assert_eq!(validate(&bad, 5, 1, [0.0, 2.0]), knot);
        assert!(matches!(
            validate(&u, 6, 7, [0.0, 1.0]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            validate(&u, 9, 2, [0.0, 1.0]),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn curve_126_clean_is_unchanged() {
        let t = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        let c = c126(3, 2, &t, &[1.0; 4], &line_pts(4), [0.0, 1.0]).unwrap();
        assert_eq!(c.knots(), &t);
        assert!(!c.is_rational());
        assert_eq!(c.cpts()[2], CPoint::new(2.0, 0.0, 0.0, NOW));
    }

    #[test]
    fn curve_126_rational_and_2d() {
        let t = [0.0, 0.0, 1.0, 1.0];
        let pts = [Vec3::new(1.0, 2.0, NOZ), Vec3::new(3.0, 4.0, NOZ)];
        let c = c126(1, 1, &t, &[1.0, 2.0], &pts, [0.0, 1.0]).unwrap();
        assert_eq!(c.cpts()[1], CPoint::new(6.0, 8.0, NOZ, 2.0));
    }

    #[test]
    fn curve_126_errors() {
        let t = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let pts = line_pts(3);
        let e = |r: Result<Curve>| match r {
            Err(e) => e.nurbs_failure().copied(),
            _ => None,
        };
        assert_eq!(
            e(c126(2, 0, &t, &[1.0; 3], &pts, [0.0, 1.0])),
            Some(NurbsFailure::Degree)
        );
        assert_eq!(
            e(c126(2, 2, &t, &[1.0, 1e-4, 1.0], &pts, [0.0, 1.0])),
            Some(NurbsFailure::WeightOutOfRange {
                index: 1,
                weight: 1e-4,
                min: WEIGHT_MIN,
                max: WEIGHT_MAX
            })
        );
        assert_eq!(
            e(c126(2, 2, &t, &[1.0; 3], &pts, [1.0, 0.0])),
            Some(NurbsFailure::Knots)
        );
        assert!(matches!(
            c126(2, 2, &t[..5], &[1.0; 3], &pts, [0.0, 1.0]),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn clamp_unclamped_curve() {
        // Uniform knots 0..=7, degree 2, 5 points: clamp to [2, 5].
        let u: Vec<f64> = (0..8).map(f64::from).collect();
        let pw: Vec<CPoint> = (0..5)
            .map(|i| CPoint::new(f64::from(i), 0.0, 0.0, NOW))
            .collect();
        let mut c = Curve::new(pw, 2, u).unwrap();
        clamp_curve(&mut c, [2.0, 5.0]).unwrap();
        assert_eq!(c.knots(), &[2.0, 2.0, 2.0, 3.0, 4.0, 5.0, 5.0, 5.0]);
        assert_eq!(c.n(), 4);
        // The clamped curve keeps the original's end points C(2) and C(5).
        assert_eq!(c.cpts()[0], CPoint::new(0.5, 0.0, 0.0, NOW));
        assert_eq!(c.cpts()[4], CPoint::new(3.5, 0.0, 0.0, NOW));
    }

    #[test]
    fn clamp_junk_ends_in_place() {
        let u = vec![-1.0, 0.0, 0.0, 1.0, 1.0, 2.0];
        let pw = vec![CPoint::new(0.0, 0.0, 0.0, NOW); 3];
        let mut c = Curve::new(pw, 2, u).unwrap();
        clamp_curve(&mut c, [0.0, 1.0]).unwrap();
        assert_eq!(c.knots(), &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn correct_reduces_multiplicities() {
        // Interior knot 1 of multiplicity 3 > p = 2, end multiplicity 4 > p + 1.
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        let pw: Vec<CPoint> = (0..7)
            .map(|i| CPoint::new(f64::from(i), 0.0, 0.0, NOW))
            .collect();
        let mut c = Curve::new(pw, 2, u).unwrap();
        correct_curve_knots(&mut c).unwrap();
        assert_eq!(c.knots(), &[0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0]);
        assert_eq!(c.n(), 4);
        assert_eq!(c.storage(), (5, 8));
    }

    #[test]
    fn correct_rejects_malformed_curve() {
        let u = vec![0.0; 6];
        let pw = vec![CPoint::default(); 3];
        let mut c = Curve::new(pw, 2, u).unwrap();
        assert!(matches!(
            correct_curve_knots(&mut c),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn clamp_degenerate_bounds() {
        let u: Vec<f64> = (0..8).map(f64::from).collect();
        let pw = vec![CPoint::default(); 5];
        let mut c = Curve::new(pw, 2, u).unwrap();
        // Reversed bounds (not validated) leave no control points.
        assert!(clamp_curve(&mut c, [5.0, 2.0]).is_err());
    }

    #[test]
    fn surface_128_clamps_both_directions() {
        let s: Vec<f64> = (0..6).map(f64::from).collect(); // 3 x deg 2, unclamped
        let t = [0.0, 0.0, 1.0, 1.0]; // 2 x deg 1, clamped
        let w = vec![vec![1.0; 2]; 3];
        let pts: Vec<Vec<Vec3>> = (0..3)
            .map(|i| {
                (0..2)
                    .map(|j| Vec3::new(f64::from(i), f64::from(j), 0.0))
                    .collect()
            })
            .collect();
        let sur = iges_128_surface(&Entity128 {
            k1: 2,
            k2: 1,
            m1: 2,
            m2: 1,
            s: &s,
            t: &t,
            w: &w,
            pts: &pts,
            u: [2.0, 3.0],
            v: [0.0, 1.0],
        })
        .unwrap();
        assert_eq!(sur.u_knots(), &[2.0, 2.0, 2.0, 3.0, 3.0, 3.0]);
        assert_eq!(sur.v_knots(), &t);
        assert_eq!(sur.indices().n, 2);
    }

    /// A NaN weight is outside `[WEIGHT_MIN, WEIGHT_MAX]` like any other bad weight
    /// (#35667): `w < MIN || w > MAX` is false for NaN, so it used to build a NaN net.
    #[test]
    fn surface_128_refuses_a_nan_weight() {
        let s = [0.0, 0.0, 1.0, 1.0];
        let pts: Vec<Vec<Vec3>> = (0..2)
            .map(|i| {
                (0..2)
                    .map(|j| Vec3::new(f64::from(i), f64::from(j), 0.0))
                    .collect()
            })
            .collect();
        let build = |w: &[Vec<f64>]| {
            iges_128_surface(&Entity128 {
                k1: 1,
                k2: 1,
                m1: 1,
                m2: 1,
                s: &s,
                t: &s,
                w,
                pts: &pts,
                u: [0.0, 1.0],
                v: [0.0, 1.0],
            })
        };
        assert!(build(&[vec![1.0, 2.0], vec![1.0, 1.0]]).is_ok());
        for w in [
            vec![vec![1.0, f64::NAN], vec![1.0, 1.0]],
            vec![vec![f64::NAN; 2]; 2],
        ] {
            assert_eq!(
                build(&w).err().and_then(|e| e.nurbs_failure().copied()),
                Some(NurbsFailure::Weight),
                "{w:?}"
            );
        }
    }

    #[test]
    fn correct_surface_reduces_v() {
        let u = vec![0.0, 0.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 1.0, 1.0];
        let net = vec![vec![CPoint::new(1.0, 1.0, 1.0, NOW); 3]; 2];
        let mut s = Surface::new(net, 1, 1, u, v).unwrap();
        correct_surface_knots(&mut s).unwrap();
        assert_eq!(s.v_knots(), &[0.0, 0.0, 1.0, 1.0]);
        assert_eq!(s.indices().m, 1);
    }

    /// #427 (`UB-250`): upstream `N_IgesClampSrf` writes past its new knot vector for these
    /// knots. The port's checked indexing refuses them instead. Shapes the reference does
    /// handle stay as upstream: a NaN interior knot between clamped ends takes the "already
    /// clamped" path and is kept, so the fork's broader guard (tangency-labs/smlib@0a7e06d,
    /// which also refuses infinite and huge knots the reference accepts) is not ported.
    #[test]
    fn clamp_surface_refuses_the_427_knots() {
        // degree 2 in v: knots.len() - 3 control points
        let clamp = |v: Vec<f64>, vb: [f64; 2]| {
            let net = vec![vec![CPoint::new(1.0, 1.0, 1.0, NOW); v.len() - 3]; 2];
            let mut s = Surface::new(net, 1, 2, vec![0.0, 0.0, 1.0, 1.0], v).unwrap();
            clamp_surface(&mut s, [0.0, 1.0], vb).map(|()| s.v_knots().to_vec())
        };
        let refused = |r: Result<Vec<f64>>| matches!(r, Err(SolidError::InvalidInput { .. }));
        let issue = vec![360.0, 360.0, 360.0, f64::NAN, f64::NAN, 540.0, 540.0, 540.0];
        assert!(refused(clamp(issue, [360.0, 540.0])));
        let descending = vec![0.0, 0.0, 0.0, 0.8, 0.2, 1.0, 1.0];
        assert!(refused(clamp(descending, [0.1, 0.9])));
        let good = || vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        for vb in [[-1.0, 2.0], [1.5, 2.0], [f64::NAN, 1.0]] {
            assert!(refused(clamp(good(), vb)), "{vb:?}");
        }
        // As upstream: already clamped, nothing written, the NaN kept.
        let nan = clamp(vec![0.0, 0.0, 0.0, f64::NAN, 1.0, 1.0, 1.0], [0.0, 1.0]).unwrap();
        assert!(nan[3].is_nan());
        assert_eq!(
            clamp(good(), [0.25, 0.75]).unwrap(),
            [0.25, 0.25, 0.25, 0.5, 0.75, 0.75, 0.75]
        );
    }

    /// Fuzz regression: a huge degree overflowed the clamp / knot-correction index
    /// arithmetic (and sized a huge allocation).
    #[test]
    fn huge_degree_is_an_error() {
        let pw: Vec<CPoint> = (0..4)
            .map(|i| CPoint::new(f64::from(i), 0.0, 0.0, NOW))
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        for p in [1usize << 31, i64::MAX as usize, usize::MAX] {
            let mut c = Curve::new(pw.clone(), p, u.clone()).unwrap();
            let r = clamp_curve(&mut c, [0.25, 0.75]);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
            let r = correct_curve_knots(&mut c);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
