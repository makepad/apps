
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn clones_share_storage_until_written() {
        let a = line2();
        let mut b = a.clone();
        assert!(Arc::ptr_eq(&a.pw, &b.pw) && Arc::ptr_eq(&a.u, &b.u));
        b.compress();
        assert!(Arc::ptr_eq(&a.pw, &b.pw));
        b.knots_mut()[0] = -1.0;
        assert!(!Arc::ptr_eq(&a.u, &b.u) && Arc::ptr_eq(&a.pw, &b.pw));
        b.cpts_mut()[0] = CPoint::ZERO;
        assert!(!Arc::ptr_eq(&a.pw, &b.pw));
        assert_eq!(a, line2());
        assert_ne!(a, b);
    }

    /// A curve's digest is worked out once and kept with it ([`DigestMemo`]), and every write
    /// drops it: a written curve gets the digest of its new content (the digest a fresh curve
    /// of that content gets), while a clone taken before the write keeps the old one, as it
    /// keeps the old storage. Each writing method drops it, not only the storage's.
    #[test]
    fn a_written_curve_is_digested_anew_and_its_clone_keeps_its_digest() {
        use crate::geom::content::content_id;
        let fresh = |c: &Curve| {
            content_id(&Curve::new(c.cpts().to_vec(), c.degree(), c.knots().to_vec()).unwrap())
        };
        let a = arc();
        let before = content_id(&a).unwrap();
        assert_eq!(content_id(&a), Some(before), "the kept digest");
        assert_eq!(
            format!("{a:?}"),
            format!("{:?}", arc()),
            "the memo shows in Debug"
        );
        assert_eq!(a, arc(), "the memo counts in equality");
        let mut b = a.clone();
        assert_eq!(content_id(&b), Some(before));
        b.cpts_mut()[1].z = 0.5;
        assert_ne!(
            content_id(&b),
            Some(before),
            "a written curve kept its old digest"
        );
        assert_eq!(content_id(&b), fresh(&b));
        assert_eq!(content_id(&a), Some(before), "the clone lost its digest");
        let mut c = a.clone();
        c.knots_mut()[3] = 0.9;
        assert_ne!(content_id(&c), Some(before));
        assert_eq!(content_id(&c), fresh(&c));
        let mut d = a.clone();
        d.reparam_to_interval(Interval::new(0.0, 2.0)).unwrap();
        assert_ne!(content_id(&d), Some(before));
        assert_eq!(content_id(&d), fresh(&d));
        let mut e = a.clone();
        e.rat_to_non_rat();
        assert_ne!(content_id(&e), Some(before));
        assert_eq!(content_id(&e), fresh(&e));
        assert_eq!(
            content_id(&arc()),
            Some(before),
            "equal content, equal digest"
        );
    }

    fn line2() -> Curve {
        Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(2.0, 0.0, 0.0, NOW),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    fn arc() -> Curve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        Curve::new(
            vec![
                CPoint::new(1.0, 0.0, 0.0, 1.0),
                CPoint::new(w, w, 0.0, w),
                CPoint::new(0.0, 1.0, 0.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn size_arrays_allocates_zeroed_exact_storage() {
        for (n, p, m) in [(0, 0, 0), (2, 2, 5), (1, usize::MAX, 3)] {
            let mut slot = None;
            let curve = size_arrays(&mut slot, n, p, m).unwrap();
            assert_eq!(curve.array_sizes(), (n, m));
            assert_eq!(curve.degree(), p);
            assert_eq!(curve.storage(), (n + 1, m + 1));
            assert_eq!(curve.cpts(), vec![CPoint::ZERO; n + 1]);
            assert_eq!(curve.knots(), vec![0.0; m + 1]);
            assert!(slot.is_some());
        }
    }

    #[test]
    fn size_arrays_rejects_overflow_and_over_budget_without_inserting() {
        let oversized_n = limits::MAX_ALLOC_BYTES / size_of::<CPoint>();
        let oversized_m = limits::MAX_ALLOC_BYTES / size_of::<f64>();
        for (n, m) in [
            (usize::MAX, 0),
            (0, usize::MAX),
            (oversized_n, 0),
            (0, oversized_m),
        ] {
            let mut slot = None;
            assert_eq!(
                size_arrays(&mut slot, n, 2, m),
                Err(SolidError::nurbs(
                    "nurbs::crv_basic::size_arrays",
                    NurbsFailure::Memory
                ))
            );
            assert!(slot.is_none());
        }
    }

    #[test]
    fn size_arrays_reuses_existing_storage_and_preserves_storage_errors() {
        let original = line2();
        let mut slot = Some(original.clone());
        let pw = slot.as_ref().unwrap().pw.as_ptr();
        let u = slot.as_ref().unwrap().u.knots.as_ptr();
        let curve = size_arrays(&mut slot, 1, usize::MAX, 3).unwrap();
        assert_eq!(curve.array_sizes(), (1, 3));
        assert_eq!(curve.degree(), usize::MAX);
        assert_eq!(curve.storage(), original.storage());
        assert_eq!(curve.pw, original.pw);
        assert_eq!(curve.u, original.u);
        assert_eq!(curve.pw.as_ptr(), pw);
        assert_eq!(curve.u.knots.as_ptr(), u);

        let unchanged = slot.clone();
        for (n, m) in [(2, 3), (1, 4), (usize::MAX, 3), (1, usize::MAX)] {
            assert!(matches!(
                size_arrays(&mut slot, n, 0, m),
                Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Storage))
            ));
            assert_eq!(slot, unchanged);
        }
    }

    #[test]
    fn accessors() {
        let c = line2();
        assert_eq!(c.array_sizes(), (2, 5));
        assert_eq!(c.degree(), 2);
        assert_eq!(c.param_bounds(), (0.0, 1.0));
        assert!(c.is_3d());
        assert!(!c.is_rational());
        assert!(c.is_sized(2, 5).is_ok());
        assert!(c.is_sized(3, 5).is_err());
        assert_eq!(c.knot_vector().unwrap().last_index(), 5);
    }

    /// `N_CrvCountsAreValid`: one dimension and rationality for every point, and
    /// `n + p + 1 = m`.
    #[test]
    fn counts_are_valid_refuses_mixed_points_and_counts() {
        let code = |c: &Curve| match c.counts_are_valid() {
            Ok(()) => None,
            Err(e) => match e.nurbs_failure() {
                Some(failure) => Some(*failure),
                None => panic!("{e:?}"),
            },
        };
        assert_eq!(code(&line2()), None);
        assert_eq!(code(&arc()), None);
        for (i, pw) in [
            CPoint::new(1.0, 0.0, 0.0, 1.0),
            CPoint::new(1.0, 0.0, NOZ, NOW),
        ]
        .into_iter()
        .enumerate()
        {
            let mut c = line2();
            c.cpts_mut()[1 + i] = pw;
            assert_eq!(code(&c), Some(NurbsFailure::CurveDefinition), "{pw:?}");
        }
        let short =
            Curve::new(line2().cpts().to_vec(), 2, vec![0.0, 0.0, 0.0, 1.0, 1.0]).expect("curve");
        assert_eq!(code(&short), Some(NurbsFailure::CurveDefinition));
    }

    /// The degree and weight checks name the value and the limit.
    #[test]
    fn degree_and_weight_failures_carry_the_values() {
        // a degree above the largest the routines handle
        let p = MAX_DEGREE + 1;
        let pts = vec![CPoint::new(0.0, 0.0, 0.0, 1.0); p + 1];
        let mut u = vec![0.0; p + 1];
        u.extend(vec![1.0; p + 1]);
        let high = Curve::new(pts, p, u).expect("curve");
        let e = high.counts_are_valid().unwrap_err();
        assert_eq!(
            e,
            SolidError::nurbs(
                "nurbs::crv_basic::Curve::counts_are_valid",
                NurbsFailure::DegreeTooHigh {
                    given: p,
                    max: MAX_DEGREE
                }
            )
        );
        assert_eq!(
            e.to_string(),
            format!(
                "nurbs::crv_basic::Curve::counts_are_valid: degree {p} is above the largest degree, {MAX_DEGREE}"
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));

        // a rational curve with a weight outside [WEIGHT_MIN, WEIGHT_MAX]
        let mut a = arc();
        a.cpts_mut()[1] = CPoint::new(1.0, 1.0, 0.0, -2.0);
        assert_eq!(
            a.weights_are_valid().unwrap_err(),
            SolidError::nurbs(
                "nurbs::crv_basic::Curve::weights_are_valid",
                NurbsFailure::WeightOutOfRange {
                    index: 1,
                    weight: -2.0,
                    min: WEIGHT_MIN,
                    max: WEIGHT_MAX
                }
            )
        );
    }

    #[test]
    fn predicates() {
        let c = line2();
        assert!(c.is_line(1e-6));
        assert!(!c.is_closed());
        assert!(!c.is_degen());
        assert!(c.is_in_z0_plane());
        let a = arc();
        assert!(a.is_rational());
        assert!(!a.is_line(1e-6));
        assert!(!a.are_weights_equal());
        assert!(a.weights_are_valid().is_ok());
        let pl = a.is_planar(1e-6).unwrap();
        assert!(pl.flat);
        let (pp, nn) = pl.plane.unwrap();
        assert!(pp.z.abs() < 1e-12);
        assert!((nn.z.abs() - 1.0).abs() < 1e-12);
        assert!(!line2().is_planar(1e-6).unwrap().flat);
    }

    #[test]
    fn conversions_and_copy() {
        let mut c = arc();
        let mut dst = None;
        c.copy_into(&mut dst).unwrap();
        assert_eq!(dst.as_ref().unwrap().cpts(), c.cpts());
        c.make_non_rat();
        assert!(!c.is_rational());
        c.prune_rat(true);
        assert!(!c.is_3d());
        let mut small = Some(Curve::new(vec![CPoint::ZERO], 0, vec![0.0]).unwrap());
        assert!(arc().copy_into(&mut small).is_err());
    }

    #[test]
    fn num_denom_round_trip() {
        let a = arc();
        let (mut num, mut den) = (None, None);
        a.num_and_denom(&mut num, &mut den).unwrap();
        let mut back = None;
        curve_from_num_and_denom(num.as_ref().unwrap(), den.as_ref(), &mut back).unwrap();
        assert_eq!(back.unwrap(), a);
    }

    #[test]
    fn reparam() {
        let mut c = line2();
        c.reparam_to_interval(Interval::new(2.0, 4.0)).unwrap();
        assert_eq!(c.knots(), &[2.0, 2.0, 2.0, 4.0, 4.0, 4.0]);
    }

    #[test]
    fn conic() {
        let d = conic_data(ConicType::Quadratic, 0.0, 90.0).unwrap();
        assert_eq!((d.n, d.p, d.m), (2, 2, 5));
        let d = conic_data(ConicType::Quadratic, 0.0, 0.0).unwrap();
        assert_eq!(d.ae, 360.0);
        assert_eq!(d.n, 8);
        assert!(conic_data(ConicType::Quartic, f64::NAN, 1.0).is_err());
    }

    #[test]
    fn compatible_and_coincident() {
        let mut a = line2();
        let mut b = line2();
        assert!(curves_are_compatible(&[a.clone(), b.clone()]));
        assert!(!curves_are_compatible(&[a.clone(), arc()]));
        assert!(curves_are_coincident(&mut a, &mut b, 1e-6).unwrap());
        let mut c = arc();
        let mut d = line2();
        assert!(!curves_are_coincident(&mut c, &mut d, 1e-6).unwrap());
    }

    #[test]
    fn optional_conic_work_prices_actual_turns_without_a_maximum_turn_reservation() {
        use crate::geom::context::ProofWork;
        let work = ProofWork::new(128);
        let got = conic_data_with_work(ConicType::Quadratic, 0.0, 360.0, Some(&work)).unwrap();
        assert_eq!(
            got,
            ConicData {
                ae: 360.0,
                n: 8,
                p: 2,
                m: 11
            }
        );
        assert!(!work.is_disabled());
        let short = ProofWork::new(128);
        assert!(matches!(
            conic_data_with_work(ConicType::Quadratic, 0.0, 360.0 * 10_000.0, Some(&short)),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(short.is_disabled());
        assert!(matches!(
            conic_data_with_work(ConicType::Quadratic, 0.0, 90.0, Some(&short)),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert_eq!(conic_data(ConicType::Quadratic, 0.0, 360.0).unwrap(), got);
    }

    #[test]
    fn active_cpts_range_isolates_single_span_and_handles_discontinuity_knots() {
        // 4-span degree-1 polyline: knots [0, 0, 1, 2, 3, 4, 4], 5 control points.
        let pts: Vec<CPoint> = (0..5)
            .map(|i| CPoint::new(f64::from(i), 0.0, 0.0, NOW))
            .collect();
        let mut poly = Curve::new(pts, 1, vec![0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0]).unwrap();
        assert!(poly.knots_are_nondecreasing());
        assert_eq!(poly.active_cpts_range(0.0, 1.0), Some((0, 1)));
        assert_eq!(poly.active_cpts_range(1.0, 2.0), Some((1, 2)));
        assert_eq!(poly.active_cpts_range(2.25, 2.75), Some((2, 3)));
        assert_eq!(poly.active_cpts_range(1.5, 3.5), Some((1, 4)));
        assert_eq!(poly.active_cpts_range(4.0, 4.0), Some((3, 4)));
        assert_eq!(poly.active_cpts_range(-0.1, 1.0), None);
        assert_eq!(poly.active_cpts_range(2.0, 4.1), None);

        // Mutating a knot out of order invalidates the cached non-decreasing prefix.
        poly.knots_mut()[3] = 0.5;
        assert!(!poly.knots_are_nondecreasing());
        assert_eq!(poly.active_cpts_range(0.0, 1.0), None);

        // Discontinuous degree-1 curve with multiplicity p+1 = 2 at u = 1.0.
        let jump_pts = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
            CPoint::new(10.0, 0.0, 0.0, NOW),
            CPoint::new(11.0, 0.0, 0.0, NOW),
        ];
        let jump = Curve::new(jump_pts, 1, vec![0.0, 0.0, 1.0, 1.0, 2.0, 2.0]).unwrap();
        assert_eq!(jump.active_cpts_range(0.0, 1.0), Some((0, 3)));
        assert_eq!(jump.active_cpts_range(1.0, 1.0), Some((0, 3)));
        assert_eq!(jump.active_cpts_range(1.0, 2.0), Some((2, 3)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
