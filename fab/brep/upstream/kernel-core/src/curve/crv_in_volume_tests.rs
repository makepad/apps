
    use super::*;
    use crate::geom::transform::Transform;

    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;
    use crate::surface::bend_volume::BendVolume;
    use crate::surface::volume::VolumeKind;
    use crate::topology::database_io::InputStream;

    /// A clamped cubic with one interior knot at 0.5 on `[0, 1]`.
    fn base() -> Curve {
        let mut cur = allocate_nurb_curve(4, 3, 8).unwrap();
        for (i, p) in cur.cpts_mut().iter_mut().enumerate() {
            p.x = i as f64;
            p.y = (i * i) as f64 * 0.1;
            p.z = 0.0;
            p.w = -f64::MAX;
        }
        cur.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]);
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    fn civ(owner: u64) -> CrvInVolume {
        CrvInVolume::new(
            base(),
            true,
            Volume::new(VolumeKind::Bend(BendVolume::new())),
            0,
            owner,
        )
        .unwrap()
    }

    fn cached(owner: u64) -> CrvInVolume {
        let mut c = civ(owner);
        c.set_breaks_cache(
            false,
            vec![0.0, 0.25, 0.5, 1.0],
            vec![
                ContinuityType::Discontinuous,
                ContinuityType::C1,
                ContinuityType::G1,
                ContinuityType::Discontinuous,
            ],
        );
        c
    }

    #[test]
    fn huge_derivative_orders_are_rejected() {
        // fuzz: `n = usize::MAX` overflowed the output size (capacity overflow panic)
        let c = civ(0);
        for n in [crate::curve::MAX_EVAL_DERIVS + 1, 1 << 31, usize::MAX] {
            assert!(matches!(
                c.evaluate(&Kernel::default(), 0.3, n, true, false),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn construct_and_flags() {
        let c = CrvInVolume::new(
            base(),
            false,
            Volume::new(VolumeKind::Bend(BendVolume::new())),
            3,
            0,
        )
        .unwrap();
        assert_eq!(c.owner_flag(), 3);
        assert!(c.owns_curve() && c.owns_volume());
        let c = CrvInVolume::new(
            base(),
            false,
            Volume::new(VolumeKind::Bend(BendVolume::new())),
            1,
            4,
        )
        .unwrap();
        assert_eq!(c.owner_flag(), 5);
        assert!(!c.owns_curve() && !c.owns_volume());
        assert_eq!(c.copy().unwrap().owner_flag(), 0);
        assert!(c.need_breaks());
        assert!(c.is_kind_of(CrvInVolume::TYPE) && c.is_kind_of(crate::curve::curve::p2::TYPE));
        assert_eq!(c.natural_interval().max(), 1.0);
        assert_eq!(c.type_string(), "SmCrvInVolume_TYPE");
    }

    #[test]
    fn generate_mults_from_cache() {
        let c = cached(3);
        assert_eq!(
            c.generate_mults(&[0.0, 0.25, 0.5, 1.0]).unwrap(),
            vec![3, 1, 2, 3]
        );
        // a knot that is not a break gets 0; conts indexed by the matched break (WR-33):
        // 0.5 is break 2, G1 -> 2
        assert_eq!(c.generate_mults(&[0.1, 0.5]).unwrap(), vec![0, 2]);
        // past the last break
        let err = c.generate_mults(&[2.0]).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::KnotPastBreaks { knot: 2.0 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        // a cache marked out of date, and one loaded with an undefined continuity
        let mut stale = cached(3);
        stale.set_breaks_cache(
            true,
            vec![0.0, 1.0],
            vec![ContinuityType::Discontinuous, ContinuityType::Discontinuous],
        );
        assert_eq!(
            stale.generate_mults(&[0.0]).unwrap_err().curve_failure(),
            Some(&CurveFailure::BreaksNotCurrent)
        );
        let mut undefined = cached(3);
        undefined.set_breaks_cache(
            false,
            vec![0.0, 0.5, 1.0],
            vec![
                ContinuityType::Discontinuous,
                ContinuityType::Undefined,
                ContinuityType::Discontinuous,
            ],
        );
        assert_eq!(
            undefined
                .generate_mults(&[0.5])
                .unwrap_err()
                .curve_failure(),
            Some(&CurveFailure::ContinuityUndefined { at: 0.5 })
        );
        let k = &Kernel::default();
        let (kn, m) = c
            .knots_ref(k, Some(&Extent1d::from_min_max(0.2, 0.6)))
            .unwrap();
        assert_eq!(kn, vec![0.25, 0.5]);
        // breaks 1 (C1 -> 1) and 2 (G1 -> 2)
        assert_eq!(m, vec![1, 2]);
        assert_eq!(c.number_natural_knots_ref(k).unwrap(), 9);
    }

    #[test]
    fn uncached_knots_classify_against_the_volume() {
        let k = &Kernel::default();
        let mut c = civ(3);
        // GetKnots classifies the base curve (no longer deferred on ReSet)
        let r = c.knots(k, None);
        assert!(!matches!(r, Err(SolidError::Unported { .. })), "{r:?}");
        // the bend volume evaluates (a default bend divides by its zero neutral
        // distance)
        assert_eq!(c.evaluate(k, 0.5, 2, true, true).unwrap().len(), 3);
        assert!(c.evaluate_point(k, 0.5).is_ok());
    }

    #[test]
    fn edits() {
        let k = Kernel::default();
        let mut c = cached(3);
        c.edit_parameterization(&k, &Extent1d::from_min_max(0.0, 2.0))
            .unwrap();
        assert_eq!(c.breaks(), &[0.0, 0.5, 1.0, 2.0]);
        let mut ivl = Extent1d::from_min_max(0.25, 1.5);
        c.trim(&k, &mut ivl, TrimMode::Notify).unwrap();
        assert!(c.need_breaks() && c.breaks().is_empty());
        let mut d = cached(0);
        let err = d.trim(&k, &mut ivl, TrimMode::Notify).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Trim
            })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        assert_eq!(
            d.reverse_parameterization(&k, &ivl)
                .unwrap_err()
                .curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Reparametrise
            })
        );
        let (min, conts) = cached(3).continuities_at(&k, &[0.0, 1.0], 0.5).unwrap();
        assert_eq!(min, ContinuityType::CInfinity);
        assert_eq!(conts.len(), 2);
    }

    #[test]
    fn read_stops_at_the_volume() {
        let text = "1 Has knots flag\n Begin\nObject Type 14033\nCurve Dim 3\n";
        let mut db = DatabaseReader::with_stream(FileType::Ascii, InputStream::new(text.into()));
        assert!(CrvInVolume::read_from_db(&Kernel::default(), &mut db, 0).is_err());
    }

    /// A clamped cubic on `[0, 1]` with simple interior knots at `0.25`, `0.75` and a
    /// triple (`C0`) interior knot at `0.5`, mapped by the identity `Transform` volume.
    fn mixed_cubic_in_identity_volume() -> CrvInVolume {
        let mut cur = allocate_nurb_curve(8, 3, 12).unwrap();
        for (i, p) in cur.cpts_mut().iter_mut().enumerate() {
            p.x = i as f64;
            p.y = ((i * i) % 5) as f64 * 0.2;
            p.z = (i % 3) as f64 * 0.1;
            p.w = -f64::MAX;
        }
        let ks = cur.knots_mut();
        ks[0..4].fill(0.0);
        ks[4] = 0.25;
        ks[5..8].fill(0.5);
        ks[8] = 0.75;
        ks[9..13].fill(1.0);
        let curve = Curve::from(BSplineCurve::from_nurb(cur, 3, false));
        let vol = Volume::new(VolumeKind::Transform(Transform::IDENTITY));
        CrvInVolume::new(curve, true, vol, 3, 0).unwrap()
    }

    #[test]
    fn wr33_cached_sub_interval_knots_and_curve_dispatch() {
        let k_fix = Kernel::default();

        let mut c = mixed_cubic_in_identity_volume();
        let (all_kn, uncached_m) = c.knots(&k_fix, None).unwrap();
        assert_eq!(all_kn, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(uncached_m, vec![4, 1, 3, 1, 4]);
        let expected_conts = [
            ContinuityType::Discontinuous,
            ContinuityType::C1C2,
            ContinuityType::C0,
            ContinuityType::C1C2,
            ContinuityType::Discontinuous,
        ];
        assert_eq!(c.conts(), expected_conts.as_slice());

        let (_, cached_fix) = c.knots(&k_fix, None).unwrap();
        assert_eq!(cached_fix, vec![3, 1, 2, 1, 3]);

        // Sub-interval `[0.2, 0.6]` selects `0.25` (`bi = 1`) and `0.5` (`bi = 2`).
        let sub_a = Extent1d::from_min_max(0.2, 0.6);

        let (kn_fix, m_fix) = c.knots(&k_fix, Some(&sub_a)).unwrap();
        assert_eq!(kn_fix, vec![0.25, 0.5]);
        assert_eq!(m_fix, vec![1, 2]);
        let (_, m_ref_fix) = c.knots_ref(&k_fix, Some(&sub_a)).unwrap();
        assert_eq!(m_ref_fix, vec![1, 2]);

        // Sub-interval `[0.4, 0.8]` selects `0.5` (`bi = 2`) and `0.75` (`bi = 3`).
        let sub_b = Extent1d::from_min_max(0.4, 0.8);
        let (kb_fix, mb_fix) = c.knots(&k_fix, Some(&sub_b)).unwrap();
        assert_eq!(kb_fix, vec![0.5, 0.75]);
        assert_eq!(mb_fix, vec![2, 1]);

        // `Curve::knots` and `Curve::knots_with_status` forward `k` to `knots_ref`.
        let wrapped = Curve::from(c);
        let (_, mw_fix) = wrapped.knots(&k_fix, Some(&sub_a)).unwrap();
        assert_eq!(mw_fix, vec![1, 2]);
        let ws = wrapped.knots_with_status(&k_fix, Some(&sub_b)).unwrap();
        assert!(ws.status.is_ok());
        assert_eq!(ws.knots, vec![0.5, 0.75]);
        assert_eq!(ws.mults, vec![2, 1]);
    }

    #[test]
    fn wr33_generate_mults_subsets_and_non_break_queries() {
        let mut c = civ(3);
        let breaks = vec![0.0, 0.2, 0.5, 0.8, 1.0];
        let conts = vec![
            ContinuityType::Discontinuous,
            ContinuityType::CInfinity,
            ContinuityType::C1,
            ContinuityType::G1,
            ContinuityType::Discontinuous,
        ];
        c.set_breaks_cache(false, breaks.clone(), conts);

        // Full break list: all 4 multiplicity tiers (`3, 0, 1, 2, 3`).
        assert_eq!(c.generate_mults(&breaks).unwrap(), vec![3, 0, 1, 2, 3]);

        // Trailing subset `[0.5, 0.8, 1.0]` (`bi = 2, 3, 4`).
        let tail = [0.5, 0.8, 1.0];
        assert_eq!(c.generate_mults(&tail).unwrap(), vec![1, 2, 3]);

        // Interleaved non-break parameters (`0.1`, `0.35`) get `0` and shift `ii`.
        let mixed = [0.1, 0.2, 0.35, 0.5, 0.8];
        let mix_fix = c.generate_mults(&mixed).unwrap();
        assert_eq!(mix_fix, vec![0, 0, 0, 1, 2]);

        // More query points than cached breaks (`ii = 5 >= conts.len()`, `bi = 3`).
        let many = [0.05, 0.1, 0.15, 0.3, 0.4, 0.8];
        let many_fix = c.generate_mults(&many).unwrap();
        assert_eq!(many_fix, vec![0, 0, 0, 0, 0, 2]);
    }

    #[test]
    fn wr33_near_break_tolerance_and_repeated_queries() {
        let c = cached(3);
        let near = [0.25 - 0.5 * EFF_ZERO, 0.5 + 0.5 * EFF_ZERO];
        let near_fix = c.generate_mults(&near).unwrap();
        assert_eq!(near_fix, vec![1, 2]);

        // Repeated query parameters keep matching `bi` without advancing past the end.
        let q_mid = [0.5, 0.5];
        let q_end = [1.0, 1.0];
        let rep_mid = c.generate_mults(&q_mid).unwrap();
        let rep_end = c.generate_mults(&q_end).unwrap();
        assert_eq!(rep_mid, vec![2, 2]);
        assert_eq!(rep_end, vec![3, 3]);

        let empty_fix = c.generate_mults(&[]).unwrap();
        assert!(empty_fix.is_empty());
    }

    #[test]
    fn wr33_error_conditions() {
        let k = Kernel::default();

        // Uncached curve (`need_breaks == true`) -> `SM_ERR`.
        let uncached = civ(3);
        let unc_fix = uncached.generate_mults(&[0.0]);
        assert_eq!(
            unc_fix.unwrap_err().curve_failure(),
            Some(&CurveFailure::BreaksNotCurrent)
        );

        // Mismatched cache lengths -> `SM_ERR`, and empty `mults` on `knots_ref`.
        let mut mismatch = civ(3);
        mismatch.set_breaks_cache(false, vec![0.0, 1.0], vec![ContinuityType::C1]);
        let mis_res = mismatch.generate_mults(&[0.0]).unwrap_err();
        assert_eq!(
            mis_res.curve_failure(),
            Some(&CurveFailure::BreaksNotCurrent)
        );
        assert_eq!(
            crate::error::upstream_status(&mis_res),
            Some(crate::error::SM_ERR)
        );
        let (m_kn, m_mu) = mismatch.knots_ref(&k, None).unwrap();
        assert_eq!(m_kn, vec![0.0, 1.0]);
        assert!(m_mu.is_empty());

        // Parameter past the last break -> `SM_ERR`.
        let ok_cached = cached(3);
        let past_fix = ok_cached.generate_mults(&[0.5, 1.5]);
        assert_eq!(
            past_fix.unwrap_err().curve_failure(),
            Some(&CurveFailure::KnotPastBreaks { knot: 1.5 })
        );

        // `Undefined` continuity at `bi = 2`: `conts[2]` is checked and fails
        // (`knots_ref` keeps partial mults).
        let mut undef = civ(3);
        let u_conts = vec![
            ContinuityType::Discontinuous,
            ContinuityType::C1,
            ContinuityType::Undefined,
            ContinuityType::Discontinuous,
        ];
        undef.set_breaks_cache(false, vec![0.0, 0.25, 0.5, 1.0], u_conts);
        let sub_q = [0.25, 0.5];
        let u_err = undef.generate_mults(&sub_q);
        assert_eq!(
            u_err.unwrap_err().curve_failure(),
            Some(&CurveFailure::ContinuityUndefined { at: 0.5 })
        );
        let u_one = undef.generate_mults(&[0.25]).unwrap();
        assert_eq!(u_one, vec![1]);
        let sub_ivl = Extent1d::from_min_max(0.2, 0.6);
        let (u_kn, u_mu) = undef.knots_ref(&k, Some(&sub_ivl)).unwrap();
        assert_eq!(u_kn, vec![0.25, 0.5]);
        assert_eq!(u_mu, vec![1, 0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
