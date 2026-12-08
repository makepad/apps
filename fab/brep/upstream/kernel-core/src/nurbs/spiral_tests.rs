
    use super::*;

    fn spec(num_points: i64, tol: f64) -> SpiralSpec {
        SpiralSpec {
            height: 10.0,
            rad0: 2.0,
            rad1: 2.0,
            num_turns: 5.0,
            hand: Hand::Right,
            num_points,
            tol,
        }
    }

    #[test]
    fn fits_helix_to_tolerance() {
        let r = approx_spiral(&spec(0, 1e-3)).unwrap();
        assert!(r.tol < 1e-3);
        let c = &r.curve;
        assert_eq!(c.degree(), 3);
        assert_eq!(i64::try_from(c.n()).unwrap(), r.num_points + 1);
        let p0 = c.cpts()[0];
        assert_eq!((p0.x, p0.y, p0.z), (2.0, 0.0, 0.0));
        let pe = c.eval(1.0, Side::Right).unwrap();
        assert!((pe.z - 10.0).abs() < 1e-12);
        assert!(((pe.x * pe.x + pe.y * pe.y).sqrt() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn fixed_point_count_and_hand() {
        let r = approx_spiral(&spec(9, 1e-3)).unwrap();
        assert_eq!(r.num_points, 9);
        assert_eq!(r.curve.n(), 10);
        let mut s = spec(9, 1e-3);
        s.hand = Hand::Left;
        let l = approx_spiral(&s).unwrap();
        for (a, b) in r.curve.cpts().iter().zip(l.curve.cpts()) {
            assert_eq!(a.x, b.x);
            assert_eq!(a.y, -b.y);
            assert_eq!(a.z, b.z);
        }
        assert_eq!(Hand::from_flag(1), Hand::Right);
        assert_eq!(Hand::from_flag(0), Hand::Left);
        assert_eq!(Hand::from_flag(2), Hand::Left);
    }

    #[test]
    fn input_errors() {
        let err = |s: SpiralSpec| approx_spiral(&s).unwrap_err();
        let nl = SolidError::nurbs(OP, NurbsFailure::Input);
        assert_eq!(
            err(SpiralSpec {
                height: 0.0,
                ..spec(0, 1e-3)
            }),
            nl
        );
        assert_eq!(
            err(SpiralSpec {
                rad0: -1.0,
                ..spec(0, 1e-3)
            }),
            nl
        );
        assert_eq!(
            err(SpiralSpec {
                rad0: 0.0,
                rad1: 5e-8,
                ..spec(0, 1e-3)
            }),
            nl
        );
        assert_eq!(
            err(SpiralSpec {
                num_turns: 0.0,
                ..spec(0, 1e-3)
            }),
            nl
        );
        // Fewer than 1/8 turn: zero spans, one point.
        assert!(matches!(
            err(SpiralSpec {
                num_turns: 1e-4,
                ..spec(0, 1e-3)
            })
            .nurbs_failure(),
            Some(NurbsFailure::Input)
        ));
    }

    #[test]
    fn span_limit_reports_incremented_count() {
        let r = approx_spiral(&SpiralSpec {
            num_turns: 124.0,
            tol: 1e-9,
            ..spec(0, 1e-3)
        })
        .unwrap();
        assert_eq!(
            r.curve.n(),
            usize::try_from(CURVE_CPT_LIMIT - 6 + 2).unwrap()
        );
        assert!(r.num_points > CURVE_CPT_LIMIT - 6 + 1);
    }

    #[test]
    fn volume_rejects_control_points_above_allocation_ceiling() {
        const COUNT: usize = crate::limits::MAX_ALLOC_BYTES / size_of::<CPoint>() + 1;
        assert_eq!(
            allocate_nurb_volume([COUNT - 1, 0, 0], [0; 3], [0; 3]).unwrap_err(),
            too_big()
        );
    }

    #[test]
    fn volume_rejects_knots_above_allocation_ceiling() {
        const COUNT: usize = crate::limits::MAX_ALLOC_BYTES / size_of::<f64>() + 1;
        for dir in 0..3 {
            let mut knot_hi = [0; 3];
            knot_hi[dir] = COUNT - 1;
            assert_eq!(
                allocate_nurb_volume([0; 3], [0; 3], knot_hi).unwrap_err(),
                too_big()
            );
        }
    }

    #[test]
    fn volume_allocate_and_copy() {
        let mut v = allocate_nurb_volume([1, 2, 3], [1, 2, 3], [3, 5, 7]).unwrap();
        assert_eq!(v.cpts().len(), 2 * 3 * 4);
        assert!(v.cpts().iter().all(|c| *c == CPoint::default()));
        assert_eq!(v.knots(2).len(), 8);
        assert!(v.knots(3).is_empty());
        *v.cpt_mut(1, 2, 3).unwrap() = CPoint::new(1.0, 2.0, 3.0, 4.0);
        v.knots_mut(0)[3] = 1.0;
        let c = copy_nurb_volume(&v);
        assert_eq!(c, v);
        assert_eq!(c.cpt(1, 2, 3), Some(CPoint::new(1.0, 2.0, 3.0, 4.0)));
        assert_eq!(c.cpts().last().copied(), c.cpt(1, 2, 3));
        assert_eq!(c.cpt(2, 0, 0), None);
        assert_eq!(c.degrees(), [1, 2, 3]);
        assert_eq!(c.cp_hi(), [1, 2, 3]);
        assert!(allocate_nurb_volume([usize::MAX, 0, 0], [0; 3], [0; 3]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
