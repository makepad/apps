
    use super::*;
    use crate::nurbs::math::NOW;

    fn pt(x: f64, y: f64, z: f64) -> CPoint {
        CPoint::new(x, y, z, NOW)
    }

    /// Cubic with one interior knot at 0.5.
    fn cubic() -> Curve {
        let pw = vec![
            pt(0.0, 0.0, 0.0),
            pt(1.0, 2.0, 0.0),
            pt(2.0, -1.0, 1.0),
            pt(3.0, 3.0, 0.5),
            pt(4.0, 0.0, 2.0),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        Curve::new(pw, 3, u).unwrap()
    }

    #[test]
    fn insert_knot_adds_points_and_knots() {
        let c = cubic();
        let q = c.insert_knot(0.25, 2).unwrap();
        assert_eq!(q.n(), 6);
        assert_eq!(q.m(), 10);
        assert_eq!(
            q.knots(),
            &[0.0, 0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(q.cpts()[0], c.cpts()[0]);
        assert_eq!(q.cpts()[6], c.cpts()[4]);
    }

    #[test]
    fn insert_knot_errors() {
        let c = cubic();
        let par = |e: SolidError| matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter));
        assert!(par(c.insert_knot(0.0, 1).unwrap_err()));
        assert!(par(c.insert_knot(1.0, 1).unwrap_err()));
        assert!(par(c.insert_knot(0.5, 3).unwrap_err()));
        assert!(par(c.insert_knot(0.3, 4).unwrap_err()));
    }

    #[test]
    fn insert_then_remove_round_trips() {
        let c = cubic();
        let q = c.insert_knot(0.25, 1).unwrap();
        let r = q.remove_knot(0.25, 1, 1e-9).unwrap();
        assert_eq!(r.removed, 1);
        assert_eq!(r.curve.n(), c.n());
        assert_eq!(r.curve.knots(), c.knots());
        for (a, b) in r.curve.cpts().iter().zip(c.cpts()) {
            assert!((a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12);
        }
    }

    #[test]
    fn remove_knot_respects_tolerance() {
        let c = cubic();
        let r = c.remove_knot(0.5, 1, 1e-12).unwrap();
        assert_eq!(r.removed, 0);
        assert_eq!(r.curve, c);
        let r = c.remove_knot(0.5, 1, 1e6).unwrap();
        assert_eq!(r.removed, 1);
        assert_eq!(r.curve.n(), 3);
        assert_eq!(r.curve.knots(), &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    }

    /// With `tol` infinite the basis maximum is not searched for; the result is the one of the full
    /// search under a tolerance no bound reaches (`f64::MAX`): every removal passes either way.
    #[test]
    fn remove_knot_infinite_tolerance_equals_the_full_search() {
        let c = cubic().insert_knot(0.25, 2).unwrap();
        for (u, nu) in [(0.25, 2), (0.5, 1), (0.25, 1)] {
            let unbounded = c.remove_knot(u, nu, f64::INFINITY).unwrap();
            let searched = c.remove_knot(u, nu, f64::MAX).unwrap();
            assert_eq!(unbounded.removed, searched.removed, "u {u} nu {nu}");
            assert_eq!(unbounded.curve, searched.curve, "u {u} nu {nu}");
            assert_eq!(unbounded.removed, nu, "u {u} nu {nu}");
        }
    }

    #[test]
    fn remove_knot_rational_unit_weights() {
        let plain = cubic();
        let mut c = cubic();
        for p in c.cpts_mut() {
            p.w = 1.0;
        }
        // Unit weights: the tolerance is unchanged (wmin = 1, pmax = 0).
        let r = c.remove_knot(0.5, 1, 1.0).unwrap();
        assert_eq!(r.removed, plain.remove_knot(0.5, 1, 1.0).unwrap().removed);
    }

    #[test]
    fn split_and_extract_agree() {
        let c = cubic();
        let (l, r) = c.split(0.3).unwrap();
        assert_eq!(l.knots(), &[0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.3, 0.3]);
        assert_eq!(r.knots(), &[0.3, 0.3, 0.3, 0.3, 0.5, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(l.cpts().last(), r.cpts().first());
        let e = c.extract_seg(0.0, 0.3).unwrap();
        assert_eq!(e.knots(), l.knots());
        for (a, b) in e.cpts().iter().zip(l.cpts()) {
            assert!((a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12);
        }
        // Snapped onto the interior knot.
        let (l, _) = c.split(0.5 + 1e-9).unwrap();
        assert_eq!(l.knots().last(), Some(&0.5));
        assert!(c.split(1.0).is_err());
        assert!(matches!(
            c.extract_seg(0.5, 0.5),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn decompose_bez_gives_one_segment_per_span() {
        let c = cubic();
        let segs = c.decompose_bez().unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].knots(), &[0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.5]);
        assert_eq!(segs[1].knots(), &[0.5, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(segs[0].cpts().last(), segs[1].cpts().first());
        assert_eq!(segs[1].cpts().last(), c.cpts().last());
    }

    #[test]
    fn refine_matches_repeated_insertion() {
        let c = cubic();
        let a = c.refine(&[0.2, 0.7]).unwrap();
        let b = c.insert_knot(0.2, 1).unwrap().insert_knot(0.7, 1).unwrap();
        assert_eq!(a.knots(), b.knots());
        for (x, y) in a.cpts().iter().zip(b.cpts()) {
            assert!((x.x - y.x).abs() < 1e-12 && (x.y - y.y).abs() < 1e-12);
        }
        assert!(matches!(
            c.refine(&[]),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn elevate_degree_counts() {
        let c = cubic();
        let e = c.elevate_degree(1).unwrap();
        assert_eq!(e.degree(), 4);
        assert_eq!(e.n(), 6);
        assert_eq!(
            e.knots(),
            &[0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(e.cpts().first(), c.cpts().first());
        assert_eq!(e.cpts().last(), c.cpts().last());
        assert_eq!(c.elevate_degree(0).unwrap(), c);
        assert!(matches!(
            c.elevate_degree(15),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Degree))
        ));
    }

    #[test]
    fn remove_knot_max_err_zero_for_inserted_knot() {
        let c = cubic().insert_knot(0.25, 1).unwrap();
        let br = c.remove_knot_max_err(4, 1).unwrap();
        assert!(br < 1e-12);
        let br = cubic().remove_knot_max_err(4, 1).unwrap();
        assert!(br > 1e-3);
    }

    /// Fuzz regression: a huge degree overflowed `2 * p` in `remove_knot_max_err`.
    #[test]
    fn huge_degree_is_an_error() {
        let c = cubic();
        for p in [1usize << 31, i64::MAX as usize, usize::MAX] {
            let h = Curve::new(c.cpts().to_vec(), p, c.knots().to_vec()).unwrap();
            let r = h.remove_knot_max_err(4, 1);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
            let r = h.insert_knot(0.3, 1);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        }
    }

    /// Fuzz regression (`nlib.srf_adv_p6` sweep): a `1e-300` first interior knot makes
    /// `extract_seg(0, 1e-300)` need one knot more than upstream allocates; the port
    /// reports `InvalidInput` (upstream writes past `UQ`).
    #[test]
    fn extract_seg_over_skipped_tiny_span_is_invalid_input() {
        let pw: Vec<CPoint> = (0..6)
            .map(|i| CPoint::new(1.5 * f64::from(i), 0.0, 0.0, NOW))
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 1e-300, 6.0, 9.0, 9.0, 9.0, 9.0];
        let c = Curve::new(pw, 3, u).unwrap();
        let r = c.extract_seg(0.0, 1e-300);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
