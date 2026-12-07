
    use super::*;
    use crate::math::det;
    use crate::nurbs::math::NOW;

    /// Bicubic-by-quadratic surface over a 5 x 4 net with interior knots.
    fn sample() -> Surface {
        let net: Net = (0..5)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let (x, y) = (f64::from(i), f64::from(j));
                        CPoint::new(x, y, det::sin(x * 0.7 - y * 0.3), NOW)
                    })
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        Surface::new(net, 3, 2, u, v).unwrap()
    }

    #[test]
    fn insert_knot_grows_net_and_keeps_ends() {
        let s = sample();
        let out = insert_knot(&s, 0.7, 2, Direction::U).unwrap();
        assert_eq!(out.n(), 6);
        assert_eq!(out.r(), 10);
        assert_eq!(
            out.u_knots(),
            &[0.0, 0.0, 0.0, 0.0, 0.4, 0.7, 0.7, 1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(out.cpt(0, 0).unwrap(), s.cpt(0, 0).unwrap());
        assert_eq!(out.cpt(6, 3).unwrap(), s.cpt(4, 3).unwrap());
        let v = insert_knot(&s, 0.25, 1, Direction::V).unwrap();
        assert_eq!(v.m(), 4);
        assert_eq!(v.v_knots(), &[0.0, 0.0, 0.0, 0.25, 0.5, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn insert_knot_errors() {
        let s = sample();
        let par = |r: Result<Surface>| {
            matches!(
                r,
                Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
            )
        };
        assert!(par(insert_knot(&s, 0.0, 1, Direction::U)));
        assert!(par(insert_knot(&s, 1.5, 1, Direction::U)));
        assert!(par(insert_knot(&s, 0.4, 3, Direction::U)));
        assert!(matches!(
            insert_knot(&s, 0.5, 1, Direction::UV),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::CallFailed))
        ));
    }

    #[test]
    fn split_halves_meet() {
        let s = sample();
        let (l, r) = split(&s, 0.6, Direction::U).unwrap();
        assert_eq!(*l.u_knots().last().unwrap(), 0.6);
        assert_eq!(r.u_knots()[0], 0.6);
        for j in 0..=s.m() {
            let a = l.cpt(l.n(), j).unwrap();
            let b = r.cpt(0, j).unwrap();
            assert!((a.x - b.x).abs() < 1e-12 && (a.z - b.z).abs() < 1e-12);
        }
        let (l, r) = split(&s, 0.5, Direction::V).unwrap();
        // 0.5 is a simple knot: one fewer shared row than at a new parameter.
        assert_eq!(l.m() + r.m(), s.m() + s.q() - 1);
    }

    #[test]
    fn decompose_counts_spans() {
        let s = sample();
        let pts = decompose_to_bez(&s).unwrap();
        assert_eq!(pts.len(), 2);
        assert!(pts.iter().all(|row| row.len() == 2));
        let b = &pts[1][1];
        assert_eq!(b.u_knots(), &[0.4, 0.4, 0.4, 0.4, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(b.v_knots(), &[0.5, 0.5, 0.5, 1.0, 1.0, 1.0]);
        assert_eq!(b.cpt(3, 2).unwrap(), s.cpt(4, 3).unwrap());
    }

    #[test]
    fn iso_curve_boundary_and_interior() {
        let s = sample();
        let c = extract_iso_crv(&s, 0.0, Direction::U).unwrap();
        assert_eq!(c.n(), s.n());
        assert_eq!(c.cpts()[2], s.cpt(2, 0).unwrap());
        let c = extract_iso_crv(&s, 0.3, Direction::V).unwrap();
        assert_eq!(c.n(), s.m());
        assert_eq!(c.knots(), s.v_knots());
    }

    #[test]
    fn insert_knots_matches_repeated_insert_knot() {
        let s = sample();
        let a = insert_knots(&s, &[0.7], Direction::U).unwrap();
        let b = insert_knot(&s, 0.7, 1, Direction::U).unwrap();
        assert_eq!(a.u_knots(), b.u_knots());
        for i in 0..=a.n() {
            for j in 0..=a.m() {
                let (x, y) = (a.cpt(i, j).unwrap(), b.cpt(i, j).unwrap());
                assert!((x.x - y.x).abs() < 1e-12 && (x.z - y.z).abs() < 1e-12);
            }
        }
        assert!(matches!(
            insert_knots(&s, &[], Direction::U),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn extract_patch_whole_and_part() {
        let s = sample();
        let whole = extract_patch(&s, Rectangle::new(0.0, 1.0, 0.0, 1.0)).unwrap();
        assert_eq!(whole.u_knots(), s.u_knots());
        assert_eq!(whole.v_knots(), s.v_knots());
        let part = extract_patch(&s, Rectangle::new(0.2, 0.8, 0.1, 0.9)).unwrap();
        assert_eq!(part.u_knots()[0], 0.2);
        assert_eq!(*part.v_knots().last().unwrap(), 0.9);
        assert!(matches!(
            extract_patch(&s, Rectangle::new(0.5, 0.5, 0.0, 1.0)),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn absurd_degrees_and_sizes_are_errors() {
        // fuzz (nlib.srf_tool_p1..p4): a degree of i64::MAX overflowed the index
        // arithmetic, and scratch arrays sized from it aborted on allocation.
        let s = sample();
        let huge = i64::MAX as usize;
        let (u, v) = (s.u_knots().to_vec(), s.v_knots().to_vec());
        let bad = Surface::new(s.cpts(), huge, s.q(), u, v).unwrap();
        assert!(insert_knot(&bad, 0.5, 1, Direction::U).is_err());
        assert!(decompose_to_bez(&bad).is_err());
        assert!(insert_knot(&s, 0.5, usize::MAX >> 1, Direction::U).is_err());
        assert!(zeros1::<f64>(isize::MAX - 1, "t").is_err());
        // Byte counts past isize::MAX, so the reservation fails on every target; sizes
        // the OS merely cannot back (2^40 x 2^40) are granted lazily on macOS and the
        // zero fill then commits terabytes.
        assert!(zeros2::<f64>(1 << 61, 0, "t").is_err());
        assert!(zeros2::<f64>(0, 1 << 61, "t").is_err());
        assert!(twice(isize::MAX, "t").is_err());
        assert!(degree(DEGREE_RANGE_MAX + 1, "t").is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
