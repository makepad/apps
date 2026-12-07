
    use super::*;

    fn line3(p: usize) -> Curve {
        // A straight cubic-ish curve along x with uniform interior knots.
        let n = p + 2;
        let pw: Vec<CPoint> = (0..=n)
            .map(|i| CPoint::new(i as f64, 0.0, 0.0, NOW))
            .collect();
        let mut u = vec![0.0; p + 1];
        u.push(1.0 / 3.0);
        u.push(2.0 / 3.0);
        u.extend(std::iter::repeat_n(1.0, p + 1));
        Curve::new(pw, p, u).unwrap()
    }

    fn arc() -> Curve {
        // Quarter circle, rational quadratic, 3D.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let pw = vec![
            CPoint::new(1.0, 0.0, 0.0, 1.0),
            CPoint::new(w, w, 0.0, w),
            CPoint::new(0.0, 1.0, 0.0, 1.0),
        ];
        Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
    }

    #[test]
    fn eval_pt_is_homogeneous() {
        let c = arc();
        let q = c.eval_pt(0.5, Side::Left).unwrap();
        let e = c.eval(0.5, Side::Left).unwrap();
        assert!((q.x / q.w - e.x).abs() < 1e-15);
        assert!((q.y / q.w - e.y).abs() < 1e-15);
        assert!(matches!(
            c.eval_pt(1.5, Side::Left),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
        ));
    }

    #[test]
    fn derivs_at_knot_rows() {
        let c = line3(3);
        let d = c.derivs_at_knot(1.0 / 3.0, Side::Right, 4).unwrap();
        assert_eq!(d.len(), 5);
        assert_eq!(d[4], CPoint::new(0.0, 0.0, 0.0, NOW));
        let p0 = c.eval_pt(1.0 / 3.0, Side::Left).unwrap();
        assert!((d[0].x - p0.x).abs() < 1e-14);
    }

    #[test]
    fn even_spaced_points() {
        let c = arc();
        let r = c.eval_even_spaced_pts(0.0, 1.0, 8, 1e-6).unwrap();
        assert_eq!(r.points.len(), 9);
        assert_eq!(r.params[0], 0.0);
        assert_eq!(r.params[8], 1.0);
        let chords: Vec<f64> = r
            .points
            .windows(2)
            .map(|w| dist_pt_pt(w[0], w[1]))
            .collect();
        let aver = chords.iter().sum::<f64>() / 8.0;
        assert!(chords.iter().all(|c| (c - aver).abs() <= 1e-6 * aver));
        assert!(matches!(
            c.eval_even_spaced_pts(0.0, 1.0, 1, 1e-6),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn max_second_derivative_of_line_is_small() {
        let c = line3(2);
        assert!(c.max_2nd_deriv().unwrap() < 1e-9 + 100.0);
        let a = arc();
        assert!(a.max_2nd_deriv().unwrap() > 0.0);
    }

    #[test]
    fn planar_offset_of_circle() {
        let a = arc();
        let (o1, _) = a
            .planar_offset_derivs(0.5, 0.5, Vec3::new(0.0, 0.0, 1.0), Side::Left)
            .unwrap();
        let d = a.derivs(0.5, Side::Left, 1).unwrap();
        // Offsetting a unit circle outward/inward scales the tangent by 1 -+ 0.5.
        let ratio = o1.length() / d[1].length();
        assert!((ratio - 1.5).abs() < 1e-9 || (ratio - 0.5).abs() < 1e-9);
    }

    #[test]
    fn extensions_keep_the_original_curve() {
        let c = line3(3);
        for cont in [Continuity::G1, Continuity::G2, Continuity::Cmax] {
            for end in [CurveEnd::Start, CurveEnd::End] {
                let q = c
                    .extend_by_dist_at_depth(0.5, ToleranceKind::Relative, end, cont, 0)
                    .unwrap();
                for u in [0.1, 0.5, 0.9] {
                    let a = c.eval(u, Side::Left).unwrap();
                    let b = q.eval(u, Side::Left).unwrap();
                    assert!((a - b).length() < 1e-6, "{cont:?} {end:?} {u}");
                }
                let par = if end == CurveEnd::Start { -0.4 } else { 1.4 };
                let q = c.extend_by_param_dist_at_depth(par, end, cont, 0).unwrap();
                let (a, b) = q.param_bounds();
                assert!(a == par || b == par, "{cont:?} {end:?}");
            }
        }
        assert!(matches!(
            c.extend_by_dist_at_depth(
                1.0,
                ToleranceKind::Absolute,
                CurveEnd::End,
                Continuity::G1,
                51
            ),
            Err(SolidError::NotConverged { .. })
        ));
        assert_eq!(Continuity::from_flag(4), Some(Continuity::Cmax));
        assert_eq!(CurveEnd::from_flag(2).map(CurveEnd::flag), Some(2));
    }

    /// Fuzz regressions: a degree near `i64::MAX` overflowed the index arithmetic of
    /// the extension routines, and a vanishing `NL_G2` extension searched practically
    /// forever.
    #[test]
    fn extensions_reject_huge_degree_and_vanishing_g2_distance() {
        let c = line3(3);
        for p in [1usize << 31, i64::MAX as usize, usize::MAX] {
            let h = Curve::new(c.cpts().to_vec(), p, c.knots().to_vec()).unwrap();
            for cont in [Continuity::G1, Continuity::G2, Continuity::Cmax] {
                let r =
                    h.extend_by_dist_at_depth(0.5, ToleranceKind::Relative, CurveEnd::End, cont, 0);
                assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
                let r = h.extend_by_param_dist_at_depth(-0.5, CurveEnd::Start, cont, 0);
                assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
            }
        }
        for end in [CurveEnd::Start, CurveEnd::End] {
            let r =
                c.extend_by_dist_at_depth(1e-300, ToleranceKind::Relative, end, Continuity::G2, 0);
            assert!(matches!(r, Err(SolidError::NotConverged { .. })), "{r:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
