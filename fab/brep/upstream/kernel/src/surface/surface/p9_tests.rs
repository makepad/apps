
    use super::*;
    fn plane() -> Surface {
        let net = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| CPoint::new(f64::from(i) / 2.0, f64::from(j) / 2.0, 0.0, NOW))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let n = crate::nurbs::srf_basic::Surface::new(net, 2, 2, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(n, false))
    }
    #[test]
    fn plane_splits_and_natural_boundaries() {
        let s = plane();
        let k = Kernel::default();
        let domain = s.natural_uv_domain_if_built();
        for direction in [SurfParamType::U, SurfParamType::V] {
            assert_eq!(
                s.find_tessellation_splits(&k, direction, &domain, 0.01, 10.0, 0.0, false)
                    .unwrap(),
                vec![0.0, 1.0]
            );
            let (a, b) = s
                .create_iso_boundaries(&k, direction, 0.01)
                .unwrap()
                .unwrap();
            let a = a.evaluate_point(&k, 0.5).unwrap();
            let b = b.evaluate_point(&k, 0.5).unwrap();
            if direction == SurfParamType::U {
                assert_eq!((a.x, b.x), (0.0, 1.0));
            } else {
                assert_eq!((a.y, b.y), (0.0, 1.0));
            }
        }
        assert!(s
            .create_iso_boundaries(&k, SurfParamType::Unknown, 0.01)
            .unwrap()
            .is_none());
    }
    #[test]
    fn excessive_split_count_returns_error_before_allocating() {
        let s = plane();
        let k = Kernel::default();
        assert!(s
            .find_tessellation_splits(
                &k,
                SurfParamType::U,
                &s.natural_uv_domain_if_built(),
                0.01,
                0.0,
                1e-100,
                false
            )
            .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
