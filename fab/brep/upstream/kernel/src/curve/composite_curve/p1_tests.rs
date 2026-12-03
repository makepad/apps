
    use super::*;
    use crate::curve::arc::ArcDefinition;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::curve::line::Line;
    use crate::curve::path::PathPiece;
    use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData, KnotType};

    fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::from_array(a), Vec3::from_array(b)).unwrap(),
        )
    }

    fn normal_req() -> BoundingBoxRequest {
        BoundingBoxRequest {
            normal: true,
            pseudo: false,
            polar: false,
        }
    }

    fn normal_and_pseudo_req() -> BoundingBoxRequest {
        BoundingBoxRequest {
            normal: true,
            pseudo: true,
            polar: false,
        }
    }

    fn line_on_interval(start: [f64; 3], end: [f64; 3], min: f64, max: f64) -> Curve {
        let ivl = Extent1d::from_min_max(min, max);
        Curve::from(
            Line::create_line_segment(
                3,
                Vec3::from_array(start),
                Vec3::from_array(end),
                Some(&ivl),
            )
            .unwrap(),
        )
    }

    fn polyline_on_knots(points: &[[f64; 3]], knots: &[f64]) -> Curve {
        let pts: Vec<Point3> = points.iter().copied().map(Vec3::from_array).collect();
        let mut mults = vec![1; knots.len()];
        *mults.first_mut().unwrap() = 2;
        *mults.last_mut().unwrap() = 2;
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &pts,
                form: BSplineCurveForm::PolylineForm,
                knot_multiplicities: &mults,
                knots,
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        )
    }

    fn assert_encloses_joined_samples(
        bbox: &Extent3d,
        pseudo: Option<&PseudoBox>,
        joined: &BSplineCurve,
        min: f64,
        max: f64,
    ) {
        let steps = 16_u32;
        for step in 0..=steps {
            let alpha = f64::from(step) / f64::from(steps);
            let t = min + alpha * (max - min);
            let pt = joined.evaluate_point(t).unwrap();
            assert!(
                bbox.contains_point(pt, 1e-9),
                "normal bbox {bbox:?} missed point {pt:?} at t = {t}"
            );
            if let Some(pb) = pseudo {
                assert!(
                    pb.contains_point(pt, 1e-9),
                    "pseudo bbox {pb:?} missed point {pt:?} at t = {t}"
                );
            }
        }
    }

    #[test]
    fn set_segment_rejects_excessive_nesting_without_changing_composite() {
        use crate::surface::surface::p2::MAX_GEOMETRY_NESTING;

        let base = line([0.0; 3], [1.0, 0.0, 0.0]);
        let mut composite =
            CompositeCurve::with_curves(3, vec![base.clone()], false, None, None).unwrap();
        let mut curve = base;
        for _ in 0..MAX_GEOMETRY_NESTING {
            curve = Curve::from(
                CompositeCurve::with_curves(3, vec![curve], false, None, None).unwrap(),
            );
        }
        let mut segment = composite.segment(0).unwrap().clone();
        segment.curve = curve;
        let before = format!("{composite:?}");
        assert!(matches!(
            composite.set_segment(0, segment),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(format!("{composite:?}"), before);
        let mut segment = composite.segment(0).unwrap().clone();
        segment.same_sense = false;
        assert!(composite.set_segment(1, segment.clone()).is_err());
        composite.set_segment(0, segment).unwrap();
        assert!(!composite.segment(0).unwrap().same_sense);
    }

    #[test]
    fn segment_b_spline_edits_in_place_and_keeps_the_owner() {
        let owner = ObjectRef {
            type_code: 7,
            key: attribute::ObjectKey(3),
        };
        let mut owned = line([0.0; 3], [1.0, 0.0, 0.0]);
        let _ = owned.set_owner(Some(owner), None);
        let mut composite = CompositeCurve::with_curves(3, vec![owned], false, None, None).unwrap();
        *composite.segment_b_spline_mut(0).unwrap() =
            BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::Y).unwrap();
        let curve = &composite.segment(0).unwrap().curve;
        assert_eq!(curve.owner(), Some(owner));
        let CurveKind::BSpline(b) = curve.kind() else {
            panic!("segment kind changed");
        };
        assert_eq!(b.evaluate_point(1.0).unwrap(), Vec3::Y);
        assert!(composite.segment_b_spline_mut(1).is_none());
    }

    #[test]
    fn natural_interval_stacks_segments() {
        let c = CompositeCurve::with_curves(
            3,
            vec![
                line([0.0; 3], [1.0, 0.0, 0.0]),
                line([1.0, 0.0, 0.0], [1.0, 2.0, 0.0]),
            ],
            false,
            None,
            None,
        )
        .unwrap();
        let a = c.segments()[0].curve.natural_interval();
        let b = c.segments()[1].curve.natural_interval();
        let ivl = c.natural_interval();
        assert_eq!(ivl.min(), a.min());
        assert_eq!(ivl.max(), a.max() + b.length());
        assert!(CompositeCurve::new(3).natural_interval().is_init());
    }

    #[test]
    fn gaps_follow_upstream() {
        let curves = vec![
            line([0.0; 3], [1.0, 0.0, 0.0]),
            line([1.0, 0.0, 0.0], [2.0, 0.0, 0.0]),
        ];
        let c = CompositeCurve::with_curves(
            3,
            curves.clone(),
            true,
            Some(&[true, false]),
            Some(&[0.1, 0.2]),
        )
        .unwrap();
        assert_eq!(c.segments()[0].gap_start, 0.2);
        assert_eq!(c.segments()[1].gap_start, 0.1);
        assert!(!c.segments()[1].same_sense);
        let o = CompositeCurve::with_curves(3, curves, false, None, Some(&[0.1, 0.2])).unwrap();
        assert_eq!(o.segments()[0].gap_start, BIG_DOUBLE);
        assert!(CompositeCurve::with_curves(3, vec![], true, None, Some(&[])).is_err());
    }

    #[test]
    fn breaks() {
        let mut v = vec![0.0, 1.0, 2.0, 3.0];
        trim_first_break(&mut v, 1.5);
        assert_eq!(v, vec![1.5, 2.0, 3.0]);
        let mut v = vec![0.0, 1.0, 2.0, 3.0];
        trim_last_break(&mut v, 2.0);
        assert_eq!(v, vec![0.0, 1.0, 2.0]);
        let mut v = vec![0.0, 1.0];
        insert_sorted_breaks(&mut v, 0.5);
        insert_sorted_breaks(&mut v, 1.0);
        assert_eq!(v, vec![0.0, 0.5, 1.0]);
        let mut v = vec![0.0, 1.0];
        trim_first_break(&mut v, 5.0);
        assert_eq!(v, vec![5.0]);
    }

    #[test]
    fn build_square() {
        let k = &Kernel::default();
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let curves = vec![
            line(pts[0], pts[1]),
            line(pts[2], pts[3]),
            line(pts[2], pts[1]),
            line(pts[3], pts[0]),
        ];
        let r = CompositeCurve::build_composites_from_curves(k, curves.clone(), 1e-6, 0.0).unwrap();
        assert_eq!(r.composites.len(), 1);
        assert!(r.composites[0].is_closed());
        assert_eq!(r.composites[0].num_segments(), 4);
        assert!(r.unused.is_empty());
        // the caller's tolerances: not positive, and a line distance not above it
        let err =
            CompositeCurve::build_composites_from_curves(k, curves.clone(), 0.0, 0.0).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::SamePointToleranceNotPositive { tolerance: 0.0 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        let err = CompositeCurve::build_composites_from_curves(k, curves, 1e-6, 1e-7).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::LineDistanceNotAboveTolerance {
                distance: 1e-7,
                tolerance: 1e-6
            })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        // a composite has no evaluation of its own
        let square = &r.composites[0];
        let err = CurveEvaluate::evaluate(square, k, 0.5, 0, false, false).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::NoEvaluationOfItsOwn)
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        assert_eq!(
            CurveEvaluate::evaluate_point(square, k, 0.5)
                .unwrap_err()
                .curve_failure(),
            Some(&CurveFailure::NoEvaluationOfItsOwn)
        );
        // the corner builder does not build a curve-extension corner
        let err = create_corner(
            k,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.1, 0.0),
            Vec3::X,
            Vec3::new(1.1, 0.0, 0.0),
            Vec3::Y,
            OffsetCornerType::CurveExtension,
            0.1,
            1e-6,
        )
        .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::CornerByCurveExtension)
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    #[test]
    fn orientation_of_square() {
        let k = &Kernel::default();
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let curves = vec![
            line(pts[0], pts[1]),
            line(pts[1], pts[2]),
            line(pts[2], pts[3]),
            line(pts[3], pts[0]),
        ];
        let o = CompositeCurve::compute_projected_loop_orientation(
            k,
            &curves,
            &[true; 4],
            Vec3::new(0.0, 0.0, 1.0),
            None,
        )
        .unwrap();
        assert_eq!(o, OrientType::Same);
        let o = CompositeCurve::compute_projected_loop_orientation(
            k,
            &curves,
            &[true; 4],
            Vec3::new(0.0, 0.0, -1.0),
            None,
        )
        .unwrap();
        assert_eq!(o, OrientType::Opposite);
    }

    #[test]
    fn hermite_copy_fails() {
        let h = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            3,
        ));
        let c = CompositeCurve::with_curves(3, vec![h], false, None, None).unwrap();
        assert!(c.copy(&Kernel::default()).is_err());
        assert!(is_kind_of(TYPE));
        assert!(region_is_kind_of(REGION_TYPE));
    }

    #[test]
    fn wr34_first_segment_non_zero_start_and_sub_interval() {
        let k_fixed = Kernel::default();

        let seg0 = line_on_interval([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 5.0, 7.0);
        let seg1 = line_on_interval([2.0, 0.0, 0.0], [2.0, 3.0, 0.0], 0.0, 3.0);
        let c = CompositeCurve::with_curves(3, vec![seg0, seg1], false, None, None).unwrap();
        let full_ivl = c.natural_interval();
        assert_eq!(full_ivl, Extent1d::from_min_max(5.0, 10.0));

        let joined = c.clone().make_composite_nurb().unwrap();
        assert_eq!(joined.natural_interval(), full_ivl);

        // Fixed WR-34 stacks [5, 7] then [7, 10] and maps each overlap back onto its segment.
        let fixed_full = c
            .calculate_bounding_box(&k_fixed, &full_ivl, normal_and_pseudo_req(), false)
            .unwrap();
        let full_box = fixed_full.normal.unwrap();
        assert!((full_box.min() - Vec3::new(0.0, 0.0, 0.0)).length() < 1e-12);
        assert!((full_box.max() - Vec3::new(2.0, 3.0, 0.0)).length() < 1e-12);
        assert_encloses_joined_samples(&full_box, fixed_full.pseudo.as_ref(), &joined, 5.0, 10.0);

        let via_curve = Curve::from(c.clone())
            .calculate_bounding_box(&k_fixed, &full_ivl, normal_req(), false)
            .unwrap()
            .normal
            .unwrap();
        assert_eq!(via_curve, full_box);

        for (lo, hi, exp_min, exp_max) in [
            (5.5, 6.5, Vec3::new(0.5, 0.0, 0.0), Vec3::new(1.5, 0.0, 0.0)),
            (6.5, 8.5, Vec3::new(1.5, 0.0, 0.0), Vec3::new(2.0, 1.5, 0.0)),
            (7.5, 9.5, Vec3::new(2.0, 0.5, 0.0), Vec3::new(2.0, 2.5, 0.0)),
        ] {
            let sub = Extent1d::from_min_max(lo, hi);
            let res = c
                .calculate_bounding_box(&k_fixed, &sub, normal_and_pseudo_req(), false)
                .unwrap();
            let b = res.normal.unwrap();
            assert!((b.min() - exp_min).length() < 1e-12);
            assert!((b.max() - exp_max).length() < 1e-12);
            assert_encloses_joined_samples(&b, res.pseudo.as_ref(), &joined, lo, hi);
        }
    }

    #[test]
    fn wr34_multi_segment_non_zero_starts_5_7_and_10_13() {
        let k_fixed = Kernel::default();

        let seg0 = polyline_on_knots(
            &[[0.0, 0.0, 0.0], [1.0, 2.0, 0.0], [2.0, 0.0, 0.0]],
            &[5.0, 6.0, 7.0],
        );
        let seg1 = polyline_on_knots(
            &[
                [2.0, 0.0, 0.0],
                [3.0, -4.0, 0.0],
                [4.0, 5.0, 0.0],
                [5.0, 1.0, 0.0],
            ],
            &[10.0, 11.0, 12.0, 13.0],
        );
        let c = CompositeCurve::with_curves(3, vec![seg0.clone(), seg1.clone()], false, None, None)
            .unwrap();
        let full_ivl = c.natural_interval();
        assert_eq!(full_ivl, Extent1d::from_min_max(5.0, 10.0));
        let joined = c.clone().make_composite_nurb().unwrap();

        // Fixed WR-34 covers both segments on [5, 10] and maps sub-intervals to exact knot spans.
        let fixed_full = c
            .calculate_bounding_box(&k_fixed, &full_ivl, normal_and_pseudo_req(), false)
            .unwrap();
        let full_box = fixed_full.normal.unwrap();
        assert!((full_box.min() - Vec3::new(0.0, -4.0, 0.0)).length() < 1e-12);
        assert!((full_box.max() - Vec3::new(5.0, 5.0, 0.0)).length() < 1e-12);
        assert_encloses_joined_samples(&full_box, fixed_full.pseudo.as_ref(), &joined, 5.0, 10.0);

        // [7.2, 7.8] maps to seg1 [10.2, 10.8], strictly inside knot span [10, 11].
        let span1 = c
            .calculate_bounding_box(
                &k_fixed,
                &Extent1d::from_min_max(7.2, 7.8),
                normal_and_pseudo_req(),
                false,
            )
            .unwrap();
        let span1_box = span1.normal.unwrap();
        assert!(span1_box.max().y <= 1e-12);
        assert_encloses_joined_samples(&span1_box, span1.pseudo.as_ref(), &joined, 7.2, 7.8);

        // [8.2, 8.8] maps to seg1 [11.2, 11.8], strictly inside knot span [11, 12].
        let span2 = c
            .calculate_bounding_box(
                &k_fixed,
                &Extent1d::from_min_max(8.2, 8.8),
                normal_and_pseudo_req(),
                false,
            )
            .unwrap();
        let span2_box = span2.normal.unwrap();
        assert_encloses_joined_samples(&span2_box, span2.pseudo.as_ref(), &joined, 8.2, 8.8);

        // Three segments: add seg2 on [-4, -2] occupying composite span [10, 12].
        let seg2 = line_on_interval([5.0, 1.0, 0.0], [5.0, 1.0, 6.0], -4.0, -2.0);
        let c3 = CompositeCurve::with_curves(3, vec![seg0, seg1, seg2], false, None, None).unwrap();
        assert_eq!(c3.natural_interval(), Extent1d::from_min_max(5.0, 12.0));
        let joined3 = c3.clone().make_composite_nurb().unwrap();
        let seg2_sub = c3
            .calculate_bounding_box(
                &k_fixed,
                &Extent1d::from_min_max(10.5, 11.5),
                normal_and_pseudo_req(),
                false,
            )
            .unwrap();
        let seg2_box = seg2_sub.normal.unwrap();
        assert!((seg2_box.min() - Vec3::new(5.0, 1.0, 1.5)).length() < 1e-12);
        assert!((seg2_box.max() - Vec3::new(5.0, 1.0, 4.5)).length() < 1e-12);
        assert_encloses_joined_samples(&seg2_box, seg2_sub.pseudo.as_ref(), &joined3, 10.5, 11.5);
    }

    #[test]
    fn wr34_reversed_same_sense_false_segment_sub_interval() {
        let k_fixed = Kernel::default();

        // Single reversed Line segment on [5, 8]: composite t = 5 starts at u = 8 -> (3, 6, 0).
        let single_rev = CompositeCurve::with_curves(
            3,
            vec![line_on_interval([0.0, 0.0, 0.0], [3.0, 6.0, 0.0], 5.0, 8.0)],
            false,
            Some(&[false]),
            None,
        )
        .unwrap();
        let joined_single = single_rev.clone().make_composite_nurb().unwrap();
        assert!(
            (joined_single.evaluate_point(5.0).unwrap() - Vec3::new(3.0, 6.0, 0.0)).length()
                < 1e-12
        );

        let sub_single = Extent1d::from_min_max(5.0, 5.5);

        let fixed_single = single_rev
            .calculate_bounding_box(&k_fixed, &sub_single, normal_and_pseudo_req(), false)
            .unwrap();
        let fixed_single_box = fixed_single.normal.unwrap();
        assert!((fixed_single_box.min() - Vec3::new(2.5, 5.0, 0.0)).length() < 1e-12);
        assert!((fixed_single_box.max() - Vec3::new(3.0, 6.0, 0.0)).length() < 1e-12);
        assert_encloses_joined_samples(
            &fixed_single_box,
            fixed_single.pseudo.as_ref(),
            &joined_single,
            5.0,
            5.5,
        );

        // Two segments: forward seg0 on [5, 7] and reversed multi-span seg1 on [10, 13].
        // Seg1 has u = 13 at (2, 0, 0) meeting seg0's end, u = 11 at (2, 4, 0), u = 10 at (2, -6, 2).
        let seg0 = polyline_on_knots(&[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]], &[5.0, 7.0]);
        let seg1 = polyline_on_knots(
            &[[2.0, -6.0, 2.0], [2.0, 4.0, 0.0], [2.0, 0.0, 0.0]],
            &[10.0, 11.0, 13.0],
        );
        let comp_rev =
            CompositeCurve::with_curves(3, vec![seg0, seg1], false, Some(&[true, false]), None)
                .unwrap();
        let joined_rev = comp_rev.clone().make_composite_nurb().unwrap();
        assert_eq!(
            comp_rev.natural_interval(),
            Extent1d::from_min_max(5.0, 10.0)
        );

        // [7.2, 8.8] maps in reverse to u in [11.2, 12.8], strictly inside knot span [11, 13].
        let rev_span_hi = comp_rev
            .calculate_bounding_box(
                &k_fixed,
                &Extent1d::from_min_max(7.2, 8.8),
                normal_and_pseudo_req(),
                false,
            )
            .unwrap();
        let rev_hi_box = rev_span_hi.normal.unwrap();
        assert!(rev_hi_box.min().y >= -1e-12);
        assert!(rev_hi_box.max().z <= 1e-12);
        assert_encloses_joined_samples(
            &rev_hi_box,
            rev_span_hi.pseudo.as_ref(),
            &joined_rev,
            7.2,
            8.8,
        );

        // [9.2, 9.8] maps in reverse to u in [10.2, 10.8], strictly inside knot span [10, 11].
        let sub_lo = Extent1d::from_min_max(9.2, 9.8);

        let rev_span_lo = comp_rev
            .calculate_bounding_box(&k_fixed, &sub_lo, normal_and_pseudo_req(), false)
            .unwrap();
        let rev_lo_box = rev_span_lo.normal.unwrap();
        assert_encloses_joined_samples(
            &rev_lo_box,
            rev_span_lo.pseudo.as_ref(),
            &joined_rev,
            9.2,
            9.8,
        );
    }

    #[test]
    fn wr34_disjoint_degenerate_and_empty_queries() {
        let k_fixed = Kernel::default();

        let empty = CompositeCurve::new(3);
        let any_ivl = Extent1d::from_min_max(0.0, 10.0);
        assert!(empty
            .calculate_bounding_box(&k_fixed, &any_ivl, normal_req(), false)
            .unwrap()
            .normal
            .unwrap()
            .is_init());

        let seg0 = line_on_interval([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], 5.0, 7.0);
        let seg1 = line_on_interval([2.0, 3.0, 0.0], [2.0, 0.0, 0.0], 0.0, 3.0);
        let c = CompositeCurve::with_curves(3, vec![seg0, seg1], false, Some(&[true, false]), None)
            .unwrap();
        assert_eq!(c.natural_interval(), Extent1d::from_min_max(5.0, 10.0));

        // [0.0, 2.5] lies strictly below [5.0, 10.0]: default spuriously hits shifted
        // seg1 [2.0, 5.0], whereas fixed WR-34 leaves the box uninitialised.
        let below = Extent1d::from_min_max(0.0, 2.5);
        assert!(c
            .calculate_bounding_box(&k_fixed, &below, normal_req(), false)
            .unwrap()
            .normal
            .unwrap()
            .is_init());
        assert!(c
            .calculate_bounding_box(
                &k_fixed,
                &Extent1d::from_min_max(10.5, 12.0),
                normal_req(),
                false,
            )
            .unwrap()
            .normal
            .unwrap()
            .is_init());

        // Degenerate seam query [7.0, 7.0] hits seg0's end (u = 7) and reversed seg1's
        // end (u = 3), both at (2, 0, 0).
        let seam = c
            .calculate_bounding_box(&k_fixed, &Extent1d::from_value(7.0), normal_req(), false)
            .unwrap()
            .normal
            .unwrap();
        assert!((seam.min() - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-12);
        assert!((seam.max() - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-12);

        // An empty nested CompositeCurve segment has negative interval length and is skipped
        // without corrupting the composite offsets of later segments.
        let with_empty_seg = CompositeCurve::with_curves(
            3,
            vec![
                Curve::from(CompositeCurve::new(3)),
                line_on_interval([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 5.0, 7.0),
            ],
            false,
            None,
            None,
        )
        .unwrap();
        let nested_box = with_empty_seg
            .calculate_bounding_box(
                &k_fixed,
                &Extent1d::from_min_max(5.0, 7.0),
                normal_req(),
                false,
            )
            .unwrap()
            .normal
            .unwrap();
        assert!((nested_box.min() - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-12);
        assert!((nested_box.max() - Vec3::new(4.0, 5.0, 6.0)).length() < 1e-12);
    }

    /// [`proved_closer`] for the point `above` the middle of `orig` (a line along x at
    /// y = z = 0), offset `d`: the solved distance, upstream's answer and the proof's.
    fn closer_above(k: &Kernel, orig: &Curve, d: f64, above: f64) -> (bool, bool) {
        let t = orig.natural_interval().evaluate(0.5);
        let foot = orig.evaluate_point(k, t).unwrap();
        let p = foot + Vec3::new(0.0, above, 0.0);
        let solved = p.distance(foot);
        let cutoff = d * (1.0 - EFF_ZERO);
        let proved = proved_closer(k, orig, Some(t), p, solved, cutoff).unwrap();
        (solved < cutoff, proved)
    }

    #[test]
    fn a_point_is_closer_to_a_curve_only_where_its_rounding_proves_it() {
        // #18514: a line 1000 from the origin, an offset of 0.0175 above its middle.
        // `crv_point_error` bounds the line's points (degree 1: 2p + 2 = 4 levels) by
        // e = 16 * 4 * eps * 1010 = 1.4e-11. A point 3e-12 of the offset (5e-14) inside it
        // is below upstream's cutoff `d (1 - 1e-12)` (d - 1.75e-14), but not proved
        // closer: the bound is 2e. 1.5e inside is not proved either (d + 0.5e with the
        // bound); 2.5e inside is (d - 0.5e), so a bound of e or 3e fails a row. Four e
        // inside are proved, and so is half the offset.
        let k = Kernel::default();
        let orig = line([1000.0, 0.0, 0.0], [1010.0, 0.0, 0.0]);
        let e = orig
            .point_error_bound(orig.natural_interval().evaluate(0.5))
            .unwrap();
        let expected = 16.0 * 4.0 * f64::EPSILON * 1010.0;
        assert!((e - expected).abs() <= 1e-3 * expected, "{e}");
        let d = 0.0175;
        for (above, upstream, proved) in [
            (d, false, false),
            (d * (1.0 - 3e-12), true, false),
            (d - e, true, false),
            (d - 1.5 * e, true, false),
            (d - 2.5 * e, true, true),
            (d - 4.0 * e, true, true),
            (0.5 * d, true, true),
        ] {
            assert_eq!(
                closer_above(&k, &orig, d, above),
                (upstream, proved),
                "{above}"
            );
        }
        // The issue's curves are arcs: rational quadratics, whose bound carries their
        // weights. A quarter arc of radius 9 about (1000, 0, 0), from 45 to 135 degrees, has
        // control points up to x = 1000 + 9 / sqrt 2 and weights 1 and 1 / sqrt 2:
        // e = 16 * 6 * eps * (1000 + 9 / sqrt 2) * sqrt 2 = 3.0e-11, the same two rows.
        let arc = ArcDefinition {
            centre: Point3::new(1000.0, 0.0, 0.0),
            axis: Vec3::Z,
            reference: Vec3::X,
            radius: 9.0,
            start: std::f64::consts::FRAC_PI_4,
            end: 3.0 * std::f64::consts::FRAC_PI_4,
        };
        let orig = PathPiece::of_arc(&k, &arc).unwrap().curve().clone();
        assert!(matches!(orig.kind(), CurveKind::Ellipse(_)));
        let e = orig
            .point_error_bound(orig.natural_interval().evaluate(0.5))
            .unwrap();
        let sqrt2 = std::f64::consts::SQRT_2;
        let expected = 16.0 * 6.0 * f64::EPSILON * (1000.0 + 9.0 / sqrt2) * sqrt2;
        assert!((e - expected).abs() <= 1e-3 * expected, "{e}");
        for (above, upstream, proved) in [
            (d, false, false),
            (d - 1.5 * e, true, false),
            (d - 2.5 * e, true, true),
        ] {
            assert_eq!(
                closer_above(&k, &orig, d, above),
                (upstream, proved),
                "arc {above}"
            );
        }
        // An offset of 10 from a line 100 from the origin: upstream's margin, 1e-11, is wider
        // than the bound, 2 * 16 * 4 * eps * 110 = 3.1e-12. A point 1e-12 inside, kept
        // upstream, is kept; one 4e-12 past upstream's cutoff is dropped, as upstream drops it.
        let orig = line([100.0, 0.0, 0.0], [110.0, 0.0, 0.0]);
        let d = 10.0;
        assert_eq!(closer_above(&k, &orig, d, d - 1e-12), (false, false));
        let past = d * (1.0 - EFF_ZERO) - 4e-12;
        assert_eq!(closer_above(&k, &orig, d, past), (true, true));
        // A curve kind with no point error bound (a composite) keeps upstream's test.
        let composite = Curve::from(
            CompositeCurve::with_curves(
                3,
                vec![line([0.0; 3], [10.0, 0.0, 0.0])],
                false,
                None,
                None,
            )
            .unwrap(),
        );
        assert!(composite.point_error_bound(5.0).is_none());
        let p = Vec3::new(5.0, 0.0175 * (1.0 - 3e-12), 0.0);
        let solved = p.y;
        let cutoff = 0.0175 * (1.0 - EFF_ZERO);
        assert!(proved_closer(&k, &composite, Some(5.0), p, solved, cutoff).unwrap());
        let p = Vec3::new(5.0, 0.0175, 0.0);
        assert!(!proved_closer(&k, &composite, Some(5.0), p, p.y, cutoff).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
