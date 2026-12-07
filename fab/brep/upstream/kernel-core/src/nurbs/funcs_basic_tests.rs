
    use super::*;

    fn quad() -> CurveFunction {
        // f = 1 - 2u + 3u^2 ... as a degree-2 Bezier with values 1, 0, 2.
        CurveFunction::new(vec![1.0, 0.0, 2.0], 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
    }

    #[test]
    fn curve_eval_matches_bernstein() {
        let c = quad();
        for &u in &[0.0, 0.25, 0.5, 1.0] {
            let b = [(1.0 - u) * (1.0 - u), 2.0 * u * (1.0 - u), u * u];
            let want = b[0] * 1.0 + b[1] * 0.0 + b[2] * 2.0;
            let got = c.eval(u, Side::Left).unwrap();
            assert!((got - want).abs() < 1e-14, "u={u}: {got} vs {want}");
        }
    }

    #[test]
    fn curve_derivs() {
        let c = quad();
        // f(u) = (1-u)^2 + 2u^2 = 1 - 2u + 3u^2; f' = -2 + 6u; f'' = 6.
        let d = c.derivs(0.5, Side::Left, 3).unwrap();
        assert_eq!(d.len(), 4);
        assert!((d[0] - 0.75).abs() < 1e-14);
        assert!((d[1] - 1.0).abs() < 1e-14);
        assert!((d[2] - 6.0).abs() < 1e-14);
        assert_eq!(d[3], 0.0);
    }

    #[test]
    fn curve_param_out_of_bounds() {
        let c = quad();
        assert!(matches!(
            c.eval(1.5, Side::Left),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
        ));
        assert!(matches!(
            c.derivs(-0.1, Side::Right, 1),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
        ));
    }

    #[test]
    fn curve_short_values_is_invalid_input() {
        let c = CurveFunction::new(vec![1.0], 1, vec![0.0, 0.0, 0.5, 1.0, 1.0]).unwrap();
        assert!(matches!(
            c.eval(0.75, Side::Left),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn curve_sizing_and_compact() {
        let mut slot = None;
        let c = CurveFunction::size_arrays(&mut slot, 3, 2, 6).unwrap();
        assert_eq!(c.array_sizes(), (3, 6));
        assert_eq!(c.degree(), 2);
        assert_eq!(c.values(), &[0.0; 4]);
        // Shrink: allowed, storage kept.
        let c = CurveFunction::size_arrays(&mut slot, 2, 1, 4).unwrap();
        assert_eq!(c.array_sizes(), (2, 4));
        assert_eq!(c.storage(), (4, 7));
        // Grow beyond the indices in use: storage error.
        assert!(matches!(
            CurveFunction::size_arrays(&mut slot, 3, 1, 4),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Storage))
        ));
        let c = slot.as_mut().unwrap();
        c.compact();
        assert_eq!(c.storage(), (3, 5));
        assert!(c.set_size_indices(3, 1, 4).is_err());
        assert!(c.set_arrays(vec![1.0; 2], vec![0.0; 5]).is_err());
        c.set_arrays(vec![1.0; 3], vec![0.0; 5]).unwrap();
        assert_eq!(c.values(), &[1.0; 3]);
        assert!(c.is_sized(2, 4).is_ok());
        assert!(c.is_sized(3, 4).is_err());
    }

    #[test]
    fn surface_eval_bilinear() {
        let s = SurfaceFunction::new(
            vec![vec![0.0, 1.0], vec![2.0, 4.0]],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let f = s.eval(0.5, 0.25, Side::Left, Side::Right).unwrap();
        // (1-u)(1-v)*0 + (1-u)v*1 + u(1-v)*2 + uv*4
        let want = 0.5 * 0.25 * 1.0 + 0.5 * 0.75 * 2.0 + 0.5 * 0.25 * 4.0;
        assert!((f - want).abs() < 1e-14);
        assert!(matches!(
            s.eval(0.5, 2.0, Side::Left, Side::Left),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
        ));
    }

    #[test]
    fn surface_sizing() {
        let mut slot = None;
        let s = SurfaceFunction::size_arrays(&mut slot, 2, 3, 1, 2, 4, 6).unwrap();
        assert_eq!(s.array_sizes(), (2, 3, 4, 6));
        assert_eq!(s.degrees(), (1, 2));
        assert_eq!(s.rows().count(), 3);
        assert!(SurfaceFunction::size_arrays(&mut slot, 2, 4, 1, 2, 4, 6).is_err());
        let s = SurfaceFunction::size_arrays(&mut slot, 1, 1, 1, 1, 3, 3).unwrap();
        assert_eq!(s.array_sizes(), (1, 1, 3, 3));
        assert_eq!(s.u_knots().len(), 4);
        assert!(s.is_sized(1, 1, 3, 3).is_ok());
        assert!(s.is_sized(1, 1, 3, 4).is_err());
        assert!(s.set_size_indices(3, 1, 1, 1, 3, 3).is_err());
        assert!(SurfaceFunction::new(vec![vec![1.0], vec![]], 0, 0, vec![0.0], vec![0.0]).is_err());
    }

    #[test]
    fn curve_sizing_rejects_unrepresentable_allocations_without_changing_slot() {
        for last in [usize::MAX, isize::MAX as usize / size_of::<f64>()] {
            for (n, m) in [(last, 0), (0, last)] {
                let mut slot = None;
                assert!(matches!(
                    CurveFunction::size_arrays(&mut slot, n, 1, m),
                    Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
                ));
                assert!(slot.is_none());
            }
        }
    }

    #[test]
    fn surface_sizing_rejects_unrepresentable_allocations_without_changing_slot() {
        for last in [usize::MAX, isize::MAX as usize / size_of::<f64>()] {
            for (n, m, r, s) in [
                (last, 0, 0, 0),
                (0, last, 0, 0),
                (0, 0, last, 0),
                (0, 0, 0, last),
            ] {
                let mut slot = None;
                assert!(matches!(
                    SurfaceFunction::size_arrays(&mut slot, n, m, 1, 1, r, s),
                    Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
                ));
                assert!(slot.is_none());
            }
        }
    }

    #[test]
    fn surface_sizing_checks_the_whole_grid_before_allocating_rows() {
        // Each row and the row table fit separately, but the complete grid does not.
        let side = 1_usize << (usize::BITS / 2);
        for (n, m) in [(1, isize::MAX as usize / 16), (side - 1, side - 1)] {
            let mut slot = None;
            assert_eq!(
                SurfaceFunction::size_arrays(&mut slot, n, m, 1, 1, 0, 0),
                Err(SolidError::nurbs(OP_SRF_SIZE_ARRAYS, NurbsFailure::Memory))
            );
            assert!(slot.is_none());
        }
    }

    #[test]
    fn oversized_requests_preserve_existing_functions_and_storage_errors() {
        let mut curve = Some(quad());
        let original_curve = curve.clone();
        assert!(matches!(
            CurveFunction::size_arrays(&mut curve, usize::MAX, 0, 0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Storage))
        ));
        assert_eq!(curve, original_curve);

        let mut surface = None;
        SurfaceFunction::size_arrays(&mut surface, 1, 1, 1, 1, 3, 3).unwrap();
        let original_surface = surface.clone();
        assert!(matches!(
            SurfaceFunction::size_arrays(&mut surface, 0, 0, 0, 0, usize::MAX, 0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Storage))
        ));
        assert_eq!(surface, original_surface);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
