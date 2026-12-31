
    use super::*;
    use crate::topology::database_io::DatabaseReader;

    fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::from_array(a), Vec3::from_array(b)).unwrap(),
        )
    }

    fn square() -> CompositeCurve {
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let curves = (0..4)
            .map(|i| line(pts[i], pts[(i + 1) % 4]))
            .collect::<Vec<_>>();
        CompositeCurve::with_curves(3, curves, true, None, None).unwrap()
    }

    fn ascii(text: &str) -> DatabaseReader {
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        db
    }

    #[test]
    fn segment_new_defaults() {
        let s = CompositeCurveSegment::new(line([0.0; 3], [1.0, 0.0, 0.0]), false, 1.0, 2.0);
        assert_eq!(s.transition, ContinuityType::C0);
        assert!(!s.same_sense);
        assert!(!s.owns_curve);
        assert_eq!((s.gap_start, s.gap_end), (1.0, 2.0));
    }

    #[test]
    fn make_copy_is_equal() {
        let a = corner_attribute(1, 2, 3);
        assert_eq!(a.make_copy(), a);
        assert!(a.corner_offset);
    }

    #[test]
    fn continuity_codes_round_trip() {
        for c in 0..=13u64 {
            assert_eq!(continuity_from_code(c).map(|t| t as u64), Some(c));
        }
        assert!(continuity_from_code(14).is_none());
    }

    #[test]
    fn make_composite_nurb_joins_square() {
        let mut sq = square();
        let j = sq.make_composite_nurb().unwrap();
        let ivl = j.natural_interval();
        let p0 = j.evaluate_point(ivl.min()).unwrap();
        let p1 = j.evaluate_point(ivl.max()).unwrap();
        assert!(p0.distance(p1) < 1e-12);
    }

    #[test]
    fn make_composite_nurb_rejects_hermite() {
        let h = Curve::from(crate::curve::hermite_curve::HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        let mut c = CompositeCurve::with_curves(3, vec![h], false, None, None).unwrap();
        assert!(matches!(
            c.make_composite_nurb(),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn read_rejects_segment_without_curve() {
        let k = Kernel::default();
        let mut db = ascii("1 count\n0 closed\n2\n1\n0\n0\n0\n\n");
        assert!(matches!(
            CompositeCurve::read_from_db(&k, &mut db, 3, 30),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn read_empty_composite() {
        let k = Kernel::default();
        let mut db = ascii("0 count\n1 closed\n");
        let c = CompositeCurve::read_from_db(&k, &mut db, 2, 30).unwrap();
        assert_eq!(c.num_segments(), 0);
        assert!(c.is_closed());
        assert_eq!(c.dim(), 2);
    }

    #[test]
    fn read_rejects_unreadable_count() {
        let k = Kernel::default();
        let mut db = ascii("");
        assert!(CompositeCurve::read_from_db(&k, &mut db, 3, 30).is_err());
    }

    #[test]
    fn bow_ties_need_original_curves() {
        let k = Kernel::default();
        let mut pts = Vec::new();
        assert!(check_bow_ties(&k, &[], 1.0, 1e-3, &[], &mut pts).is_err());
    }

    #[test]
    fn bow_ties_closed_chain_has_none() {
        let k = Kernel::default();
        let sq = square();
        let refs: Vec<&Curve> = sq.segments().iter().map(|s| &s.curve).collect();
        let mut pts = vec![Vec3::new(9.0, 9.0, 9.0)];
        check_bow_ties(&k, &refs, 0.1, 1e-3, &refs, &mut pts).unwrap();
        assert!(pts.is_empty());
    }

    #[test]
    fn fix_bow_tie_without_points_is_noop() {
        let k = Kernel::default();
        let c = line([0.0; 3], [1.0, 0.0, 0.0]);
        let mut b = vec![0.0, 1.0];
        fix_bow_tie(&k, &c, &[], 0.5, &mut b).unwrap();
        assert_eq!(b, vec![0.0, 1.0]);
    }

    #[test]
    fn bad_direction_is_sm_err() {
        let k = Kernel::default();
        let sq = square();
        let p = OffsetParams {
            xsect_tol_3d: 1e-3,
            approx_tol_3d: 1e-3,
            plane_normal: Vec3::new(0.0, 0.0, 1.0),
            corner: OffsetCornerType::FilletCorner,
            trim_results: false,
            offset_distance: 0.1,
            match_parameterization: false,
        };
        let Err(err) = CompositeCurve::create_offsets_of_many_curves(&k, &[&sq], &[4], &p) else {
            panic!("direction 4: an offset was made");
        };
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::OffsetDirectionUnknown { direction: 4 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        // no curves: no offset is made
        let Err(err) = CompositeCurve::create_offsets_of_many_curves(&k, &[], &[], &p) else {
            panic!("no curves: an offset was made");
        };
        assert_eq!(err.curve_failure(), Some(&CurveFailure::NoOffsetCurve));
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        assert!(matches!(
            CompositeCurve::create_offsets_of_many_curves(&k, &[&sq], &[], &p),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn composite_offset_refuses_certified_outside_points_not_large_control_storage() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let p = OffsetParams {
            xsect_tol_3d: 1e-3,
            approx_tol_3d: 1e-3,
            plane_normal: Vec3::new(0.0, 0.0, 1.0),
            corner: OffsetCornerType::LinearExtension,
            trim_results: false,
            offset_distance: 0.1,
            match_parameterization: false,
        };
        let spline = |y: f64, end: f64| {
            let points = vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, y, 0.0, NOW),
                CPoint::new(2.0, end, 0.0, NOW),
            ];
            let nurb = NurbCurve::new(points, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
        };
        // The quadratic has y(1/2) = y_control / 2 + end / 4.
        // A control value of 1.5e150 is outside the ceiling, but its
        // entire curve stays within it (maximum 7.5e149).
        let within = spline(1.5e150, 0.0);
        assert!(!offset_curve_has_outside_point(&within));
        assert_eq!(within.evaluate_point(&k, 0.5).unwrap().y, 7.5e149);
        for curve in [
            spline(1e300, 0.0),
            spline(0.0, 1e300),
            line([0.0, 0.0, -1e300], [1.0, 0.0, 0.0]),
        ] {
            assert!(offset_curve_has_outside_point(&curve));
            let comp = CompositeCurve::with_curves(3, vec![curve], false, None, None).unwrap();
            let error = comp
                .create_trimmed_offsets(&k, OffsetDirection::RightHandSide, &p)
                .unwrap_err();
            assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
            assert_eq!(
                error.curve_failure(),
                Some(&CurveFailure::OffsetCurveOutsideModel)
            );
        }
    }

    #[test]
    fn untrimmed_square_offsets() {
        let k = Kernel::default();
        let sq = square();
        let p = OffsetParams {
            xsect_tol_3d: 1e-3,
            approx_tol_3d: 1e-3,
            plane_normal: Vec3::new(0.0, 0.0, 1.0),
            corner: OffsetCornerType::LinearExtension,
            trim_results: false,
            offset_distance: 0.1,
            match_parameterization: false,
        };
        match CompositeCurve::create_offsets_of_many_curves(&k, &[&sq], &[2], &p) {
            Ok(r) => {
                assert_eq!(r.offsets.len(), r.max_gaps.len());
                assert!(r.offsets.iter().all(|o| o.attribute.is_some()));
            }
            Err(e) => assert!(e.is_unported()),
        }
    }

    #[test]
    fn piece_ids_are_distinct_or_refused() {
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let last = (u32::MAX / 2) as usize;
        assert_eq!(piece(1, false, ivl).unwrap().id(), 2);
        assert_eq!(piece(last, true, ivl).unwrap().id(), u32::MAX);
        for analytic in [false, true] {
            assert!(piece(last + 1, analytic, ivl).is_err());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
