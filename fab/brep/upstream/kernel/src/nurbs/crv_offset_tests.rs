
    use super::*;
    use crate::nurbs::math::CPoint;

    fn cubic() -> Curve {
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, crate::nurbs::math::NOW),
            CPoint::new(1.0, 2.0, 0.0, crate::nurbs::math::NOW),
            CPoint::new(3.0, -1.0, 0.0, crate::nurbs::math::NOW),
            CPoint::new(4.0, 1.0, 0.0, crate::nurbs::math::NOW),
            CPoint::new(6.0, 0.5, 0.0, crate::nurbs::math::NOW),
        ];
        Curve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]).unwrap()
    }

    #[test]
    fn line_offset_is_exact() {
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, crate::nurbs::math::NOW),
            CPoint::new(2.0, 0.0, 0.0, crate::nurbs::math::NOW),
        ];
        let c = Curve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let q = c
            .offset_pt_sampling(
                Vec3::new(0.0, 0.0, 1.0),
                0.5,
                3,
                false,
                OffsetParam::Inherited,
                1e-4,
            )
            .unwrap();
        let e = q.cpts()[0].to_euclid();
        assert_eq!((e.x, e.y), (0.0, 0.5));
    }

    #[test]
    fn freeform_offset_stays_at_distance() {
        let c = cubic();
        let b = Vec3::new(0.0, 0.0, 1.0);
        for par in [
            OffsetParam::Inherited,
            OffsetParam::Fit(ParamMethod::ChordLength),
            OffsetParam::Fit(ParamMethod::Uniform),
        ] {
            for tan in [false, true] {
                let q = c.offset_pt_sampling(b, 0.1, 3, tan, par, 1e-4).unwrap();
                assert_eq!(q.knots()[0], 0.0);
                assert_eq!(*q.knots().last().unwrap(), 1.0);
                // Start point is the offset of the start point.
                let (p0, t0) = c.eval_tangent(0.0, Side::Left).unwrap();
                let o = pt_along_vector(p0, 0.1, b.cross(t0));
                let s = q.cpts()[0].to_euclid();
                assert!((s - o).length() < 1e-3, "{par:?} {tan}");
            }
        }
    }

    #[test]
    fn bad_tolerance_and_normal() {
        let c = cubic();
        let b = Vec3::new(0.0, 0.0, 1.0);
        let e = c.offset_pt_sampling(b, 0.1, 3, false, OffsetParam::Inherited, 0.0);
        assert!(matches!(
            e,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Numerical))
        ));
        let e = c.offset_pt_sampling(b, 0.1, 3, false, OffsetParam::Inherited, -1.0);
        assert!(matches!(e, Err(SolidError::InvalidInput { .. })));
        let e = c.offset_pt_sampling(
            Vec3::new(0.0, 0.0, 0.0),
            0.1,
            3,
            false,
            OffsetParam::Inherited,
            1e-3,
        );
        assert!(matches!(
            e,
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Geometry))
        ));
    }

    /// Fuzz regression: a negative weight (a pole) asked for 727 541 samples, and the
    /// quadratic knot removal then ran practically forever; a huge `deg` overflowed.
    #[test]
    fn sample_count_and_degree_are_bounded() {
        // The case of fuzz00366 (sweep `--fuzz 2000`): control point 5 has weight -1.
        let pw = [
            [0.36951137312380355, 1.7382532204389758, 0.5628709619734076],
            [12.952027085779179, -4.973752671925807, 0.7789347719917435],
            [33.302360218733476, -11.741039188433287, 0.9741795453940191],
            [29.8611057374012, -9.406174233113662, 0.6244556071267372],
            [79.77072958426271, -24.682018234069655, 1.2060780576480667],
            [104.66389854976843, -26.779962001231308, -1.0],
            [83.46567157568222, -19.803719016019436, 0.8313196531928522],
            [119.10887201469666, -24.546586356911348, 1.0094490993583305],
        ]
        .iter()
        .map(|&[x, y, w]| CPoint::new(x, y, 0.0, w))
        .collect();
        let u = vec![
            0.0,
            0.0,
            0.0,
            0.0,
            0.28545366853925924,
            0.5532644864792337,
            0.7403247015519675,
            0.8424203210022205,
            1.0,
            1.0,
            1.0,
            1.0,
        ];
        let c = Curve::new(pw, 3, u).unwrap();
        // HANG-44 addendum 2026-10-29: still refused under the input-scaled bound (5
        // segments, floor 13 each, so the bound is 16 384), before any sampling.
        let clock = std::time::Instant::now();
        let r = c.offset_pt_sampling(
            Vec3::new(0.0, 0.0, 1.0),
            0.0,
            3,
            false,
            OffsetParam::Inherited,
            0.11799393559359235,
        );
        let took = clock.elapsed();
        eprintln!("fuzz00366 refused in {took:?}");
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
        let r = cubic().offset_pt_sampling(
            Vec3::new(0.0, 0.0, 1.0),
            0.1,
            1 << 32,
            false,
            OffsetParam::Inherited,
            0.01,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
    }

    /// #2372: a fired cancel token ends the sampling and the knot removal with
    /// `Cancelled`; an unfired one leaves the offset bit for bit as without one.
    #[test]
    fn a_cancel_token_ends_the_offset_and_an_unfired_one_changes_nothing() {
        let b = Vec3::new(0.0, 0.0, 1.0);
        let par = OffsetParam::Inherited;
        let plain = cubic()
            .offset_pt_sampling(b, 0.1, 3, false, par, 1e-4)
            .unwrap();
        let token = crate::kernel::CancelToken::new();
        let unfired = cubic()
            .offset_pt_sampling_cancellable(b, 0.1, 3, false, par, 1e-4, Some(&token))
            .unwrap();
        assert_eq!(plain, unfired);
        token.cancel();
        let r = cubic().offset_pt_sampling_cancellable(b, 0.1, 3, false, par, 1e-4, Some(&token));
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
        // the knot removal on its own
        let r = plain.remove_knots_deriv_constraints_cancellable(
            1e-4,
            ConstrainedEnds::Both,
            0,
            Some(&token),
        );
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
    }

    /// HANG-44 addendum 2026-10-29: the bound scales with the segment count and the
    /// tolerance, never drops below the former cap and never exceeds the ceiling.
    #[test]
    fn sample_bound_is_input_scaled() {
        assert_eq!(offset_sample_bound(5, 13), MAX_OFFSET_SAMPLES);
        assert_eq!(offset_sample_bound(60, 301), 4 * 60 * 301);
        assert_eq!(offset_sample_bound(127, 301), MAX_OFFSET_SAMPLES_ANY);
        assert_eq!(
            offset_sample_bound(usize::MAX, isize::MAX),
            MAX_OFFSET_SAMPLES_ANY
        );
        assert_eq!(offset_sample_bound(0, 0), MAX_OFFSET_SAMPLES);
    }

    /// A tiny tolerance asks for about 72 000 samples per segment even on a gentle
    /// curve: refused at once by the ceiling.
    #[test]
    fn tiny_tolerance_is_refused_quickly() {
        let clock = std::time::Instant::now();
        let r = cubic().offset_pt_sampling(
            Vec3::new(0.0, 0.0, 1.0),
            0.1,
            3,
            false,
            OffsetParam::Inherited,
            1e-12,
        );
        let took = clock.elapsed();
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    }

    

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
