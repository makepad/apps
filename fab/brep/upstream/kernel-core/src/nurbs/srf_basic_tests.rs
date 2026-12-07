
    use super::*;

    #[test]
    fn clones_share_storage_until_written() {
        let a = bilinear();
        let mut b = a.clone();
        assert!(Arc::ptr_eq(&a.net, &b.net) && Arc::ptr_eq(&a.u, &b.u));
        // compress of compact storage keeps it shared
        b.compress();
        assert!(Arc::ptr_eq(&a.net, &b.net));
        let c = a.compressed_copy();
        assert!(Arc::ptr_eq(&a.net, &c.net) && Arc::ptr_eq(&a.v, &c.v));
        // a write copies only what it writes
        b.u_knots_mut()[0] = -1.0;
        assert!(!Arc::ptr_eq(&a.u, &b.u) && Arc::ptr_eq(&a.net, &b.net));
        *b.cpt_mut(1, 1).unwrap() = CPoint::ZERO;
        assert!(!Arc::ptr_eq(&a.net, &b.net));
        assert_eq!(a, bilinear());
        assert_ne!(a, b);
    }

    fn bilinear() -> Surface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 1.0, 0.0, NOW),
            ],
        ];
        Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn falloff_is_one_at_the_moved_points_and_zero_past_the_radius() {
        for shape in [FalloffShape::Linear, FalloffShape::Smooth] {
            assert_eq!(falloff_weight(shape, 0, 0), 1.0);
            assert_eq!(falloff_weight(shape, 0, 1), 0.0);
            assert_eq!(falloff_weight(shape, 3, 0), 1.0);
            assert_eq!(falloff_weight(shape, 3, 4), 0.0);
            assert_eq!(falloff_weight(shape, 3, u32::MAX), 0.0);
            let w: Vec<f64> = (0..=3).map(|d| falloff_weight(shape, 3, d)).collect();
            assert!(w.windows(2).all(|p| p[1] < p[0]), "{shape:?}: {w:?}");
        }
        // s = 1/4 at one step of radius 3
        assert_eq!(falloff_weight(FalloffShape::Linear, 3, 1), 0.75);
        assert_eq!(
            falloff_weight(FalloffShape::Smooth, 3, 1),
            1.0 - 0.0625 * 2.5
        );
    }

    #[test]
    fn displaced_points_move_by_their_fraction_of_the_delta() {
        let mut s = bilinear();
        let d = Vec3::new(0.0, 0.0, 2.0);
        // a point listed twice moves by the sum of its fractions
        s.displace_cpts(&[((1, 1), 0.5), ((0, 0), 1.0), ((1, 1), 0.25)], d)
            .unwrap();
        assert_eq!(s.cpt(0, 0).unwrap(), CPoint::new(0.0, 0.0, 2.0, NOW));
        assert_eq!(s.cpt(1, 1).unwrap(), CPoint::new(1.0, 1.0, 1.5, NOW));
        assert_eq!(s.cpt(0, 1).unwrap(), CPoint::new(0.0, 1.0, 0.0, NOW));
        assert_eq!(s.cpt(1, 0).unwrap(), CPoint::new(1.0, 0.0, 0.0, NOW));
        // a rational point keeps its weight; its weighted coordinates move by w t delta
        let mut r = bilinear();
        r.non_rat_to_rat();
        *r.cpt_mut(1, 0).unwrap() = CPoint::new(2.0, 0.0, 0.0, 2.0);
        r.displace_cpts(&[((1, 0), 1.0)], d).unwrap();
        assert_eq!(r.cpt(1, 0).unwrap(), CPoint::new(2.0, 0.0, 4.0, 2.0));
        // all or nothing: a bad move after a good one leaves the net as it was
        let before = bilinear();
        let mut t = before.clone();
        assert!(t.displace_cpts(&[((0, 0), 1.0), ((2, 0), 1.0)], d).is_err());
        assert!(t.displace_cpts(&[((0, 0), f64::NAN)], d).is_err());
        assert!(t
            .displace_cpts(&[((0, 0), 1.0)], Vec3::new(f64::INFINITY, 0.0, 0.0))
            .is_err());
        assert!(t.displace_cpts(&[((0, 0), f64::MAX)], d).is_err());
        assert_eq!(t, before);
    }

    #[test]
    fn construct_and_access() {
        let s = bilinear();
        assert_eq!(s.array_sizes(), (1, 1, 3, 3));
        assert_eq!(s.degrees(), (1, 1));
        assert!(s.is_valid().is_ok());
        assert!(!s.is_rational());
        assert_eq!(s.parameter_bounds(), Rectangle::new(0.0, 1.0, 0.0, 1.0));
        assert!(s.cpt(2, 0).is_err());
        assert!(Surface::new(vec![], 1, 1, vec![0.0], vec![0.0]).is_err());
        assert!(
            Surface::new(vec![vec![CPoint::ZERO], vec![]], 1, 1, vec![0.0], vec![0.0]).is_err()
        );
    }

    #[test]
    fn mixed_rationality_is_refused_where_built() {
        let refused = |r: Result<Surface>| matches!(r, Err(SolidError::InvalidInput { reason, .. }) if reason == MIXED_RATIONALITY);
        // A biquadratic 3 x 3 net whose weights are all `w`.
        let net = |w: f64| -> Vec<Vec<CPoint>> {
            (0..3)
                .map(|i| {
                    (0..3)
                        .map(|j| CPoint::new(f64::from(i), f64::from(j), 0.0, w))
                        .collect()
                })
                .collect()
        };
        let knots = || vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let idx = SurfaceIndices {
            n: 2,
            m: 2,
            p: 2,
            q: 2,
            r: 5,
            s: 5,
        };
        // One weighted point among non-rational ones, and one non-rational point among
        // weighted ones: at the first point, inside the net and on an edge.
        for (base, odd) in [(NOW, 2.0), (1.0, NOW)] {
            for (i, j) in [(0, 0), (1, 1), (2, 1)] {
                let mut pw = net(base);
                pw[i][j].w = odd;
                assert!(refused(Surface::new(pw.clone(), 2, 2, knots(), knots())));
                assert!(refused(Surface::with_indices(pw, knots(), knots(), idx)));
            }
        }
        // Storage past the indices in use is not part of the surface.
        let mut pw = net(NOW);
        for row in &mut pw {
            row.push(CPoint::new(0.0, 3.0, 0.0, 1.0));
        }
        pw.push(vec![CPoint::new(3.0, 0.0, 0.0, 1.0); 4]);
        let s = Surface::with_indices(pw, knots(), knots(), idx).unwrap();
        assert!(s.counts_are_valid().is_ok());
    }

    #[test]
    fn counts_and_weights() {
        let mut s = bilinear();
        s.set_size_indices(SurfaceIndices {
            n: 1,
            m: 1,
            p: 2,
            q: 1,
            r: 3,
            s: 3,
        })
        .unwrap();
        assert!(matches!(
            s.counts_are_valid(),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::SurfaceDefinition))
        ));
        let mut s = bilinear();
        s.cpt_mut(1, 1).unwrap().w = 2.0;
        assert!(matches!(
            s.counts_are_valid(),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::SurfaceDefinition))
        ));
        let mut s = bilinear();
        s.non_rat_to_rat();
        assert!(s.is_rational());
        assert!(s.weights_are_valid().is_ok());
        s.cpt_mut(0, 1).unwrap().w = 1.0e-4;
        assert!(matches!(
            s.weights_are_valid(),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Weight))
        ));
    }

    #[test]
    fn swap_and_closed_and_flat() {
        let mut s = bilinear();
        s.cpt_mut(0, 1).unwrap().z = 5.0;
        let before = s.clone();
        s.swap_uv();
        assert_eq!(s.cpt(1, 0).unwrap(), before.cpt(0, 1).unwrap());
        s.swap_uv();
        assert_eq!(s, before);
        assert!(!s.is_closed(Direction::U));
        assert!(!s.is_closed(Direction::UV));
        let f = bilinear().is_flat_cheap(1e-6).unwrap();
        assert!(f.flat);
        let f = before.is_flat_cheap(1e-6).unwrap();
        assert!(!f.flat);
    }

    #[test]
    fn reparam_and_size_arrays() {
        let mut s = bilinear();
        s.reparam_to_interval(Rectangle::new(2.0, 4.0, -1.0, 1.0), Direction::UV)
            .unwrap();
        assert_eq!(s.u_knots(), &[2.0, 2.0, 4.0, 4.0]);
        assert_eq!(s.v_knots(), &[-1.0, -1.0, 1.0, 1.0]);
        let mut slot = None;
        s.copy_into(&mut slot);
        assert_eq!(slot.as_ref(), Some(&s));
        let mut short = Surface::new(vec![vec![CPoint::ZERO]], 1, 1, vec![0.0], vec![0.0]).unwrap();
        assert!(short
            .reparam_to_interval(Rectangle::new(2.0, 4.0, 0.0, 0.0), Direction::U)
            .is_err());
        let len = s.average_len();
        assert_eq!((len.area, len.lu, len.lv), (1.0, 1.0, 1.0));
        assert!(s.equals(&slot.unwrap(), 0.0, 0.0));
    }

    /// Fuzz regression (`nlib.srf_basic` fuzz00933, fuzz00159): indices sized from
    /// `i64::MAX` / `2^32` are a memory error, not an allocation abort or panic.
    #[test]
    fn size_arrays_huge_is_a_memory_error() {
        let idx = |n| SurfaceIndices {
            n,
            m: 1,
            p: 1,
            q: 1,
            r: 3,
            s: 3,
        };
        let mut slot = None;
        assert!(size_arrays(&mut slot, idx(usize::MAX)).is_err());
        assert!(slot.is_none());
        let mut slot = Some(bilinear());
        assert!(size_arrays(&mut slot, idx(1)).is_ok());
    }

    #[test]
    fn closed_cylinder_is_not_flat() {
        let w = 0.5f64.sqrt();
        let circ = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, w),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, w),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, w),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, w),
            (1.0, 0.0, 1.0),
        ];
        let net = circ
            .iter()
            .map(|&(x, y, w)| {
                vec![
                    CPoint::new(x * w, y * w, 0.0, w),
                    CPoint::new(x * w, y * w, 3.0 * w, w),
                ]
            })
            .collect();
        let u = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let s = Surface::new(net, 2, 1, u, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(s.is_valid().is_ok());
        assert!(s.is_closed(Direction::U));
        assert!(!s.is_closed(Direction::V));
        assert!(!s.are_weights_equal());
        let f = s.is_flat_cheap(1e-3).unwrap();
        assert_eq!((f.flat, f.dir), (false, Direction::V));
        let e = s.enet(0, 1, 1, 1).unwrap();
        assert_eq!(e[1][0], Vec3::new(1.0, 1.0, 3.0));
        assert!(matches!(
            s.enet(0, 9, 0, 0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Index))
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
