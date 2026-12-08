
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;

    fn cubic() -> Curve {
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [3.0, -1.0, 1.0],
            [4.0, 1.0, 0.0],
            [6.0, 0.0, 2.0],
        ];
        let mut cur = allocate_nurb_curve(4, 3, 8).unwrap();
        for (d, s) in cur.cpts_mut().iter_mut().zip(pts) {
            *d = CPoint::new(s[0], s[1], s[2], NOW);
        }
        cur.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]);
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    #[test]
    fn type_queries() {
        let c: CurveCache<u32> = CurveCache::new(
            cubic(),
            Extent1d::from_min_max(0.0, 1.0),
            CurveCacheOptions::default(),
        );
        assert_eq!(c.type_code(), 14100);
        assert_eq!(c.type_string(), "SmCurveCache_TYPE");
        assert!(c.is_kind_of(TYPE));
        assert!(!c.is_kind_of(14000));
        assert_eq!(c.span_count(), 0);
        assert!(c.tree().is_none());
    }

    #[test]
    fn splits_stop_at_the_bound() {
        // a longest span no span passes and no minimum parametric ratio: the halving
        // would only stop at `SM_EFF_ZERO_SQRT` spans (millions of them); it stops at
        // MAX_TESS_SPLITS
        let k = Kernel::default();
        let opts = CurveCacheOptions {
            chord_height_tolerance: 0.01,
            max_3d_distance: 1e-9,
            min_parametric_ratio: 0.0,
            ..CurveCacheOptions::default()
        };
        let mut c: CurveCache<u32> =
            CurveCache::new(cubic(), Extent1d::from_min_max(0.0, 1.0), opts);
        assert!(matches!(
            c.tessellate(&k),
            Err(SolidError::InvalidInput {
                reason: "tessellation needs more than MAX_TESS_SPLITS splits",
                ..
            })
        ));
    }

    #[test]
    fn needs_a_tolerance() {
        let k = Kernel::default();
        let mut c: CurveCache<u32> = CurveCache::new(
            cubic(),
            Extent1d::from_min_max(0.0, 1.0),
            CurveCacheOptions::default(),
        );
        assert!(matches!(
            c.tessellate(&k),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn spans_cover_the_interval() {
        let k = Kernel::default();
        for (full, aux) in [(false, false), (false, true), (true, true)] {
            let opts = CurveCacheOptions {
                chord_height_tolerance: 0.01,
                angle_tol_deg: 10.0,
                make_full_tree: full,
                compute_aux_tree_data: aux,
                ..CurveCacheOptions::default()
            };
            let mut c: CurveCache<u32> =
                CurveCache::new(cubic(), Extent1d::from_min_max(0.0, 1.0), opts);
            c.tessellate(&k).unwrap();
            let n = c.span_count();
            assert!(n > 2);
            let first = c.span(0).unwrap().interval();
            let last = c.span(n - 1).unwrap().interval();
            assert_eq!(first.min(), 0.0);
            assert_eq!(last.max(), 1.0);
            for w in c.spans().windows(2) {
                assert_eq!(w[0].interval().max(), w[1].interval().min());
            }
            let tree = c.tree().unwrap();
            let top = tree.node(tree.top_node().unwrap()).unwrap();
            assert!(top.bbox.min().x <= 0.0 && top.bbox.max().x >= 6.0);
            if aux {
                let a = tree.curve_aux(top).unwrap();
                assert_eq!(a.left, 0);
                if full {
                    assert_eq!(a.right as usize, n - 1);
                    assert_eq!(c.continuities().len(), 3);
                }
            }
        }
    }

    #[test]
    fn hermite_spans() {
        let k = Kernel::default();
        let h = HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 3.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(3.0, -3.0, 0.0),
            3,
        );
        let opts = CurveCacheOptions {
            chord_height_tolerance: 0.001,
            ..CurveCacheOptions::default()
        };
        let mut c: CurveCache<u32> =
            CurveCache::new(Curve::from(h), Extent1d::from_min_max(0.0, 1.0), opts);
        c.tessellate(&k).unwrap();
        assert!(c.span_count() > 1);
        let s = c.span(0).unwrap();
        assert_eq!(s.aux.ends[0], Vec3::new(0.0, 0.0, 0.0));
    }

    #[test]
    fn split_segment_halves() {
        let k = &Kernel::default();
        let h = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        let segs = build_bezier_spans(k, &h, &[0.0, 1.0]).unwrap();
        let (a, b) = split_segment(k, &segs[0], &h).unwrap();
        assert_eq!(a.knots()[7], 0.5);
        assert_eq!(b.knots()[0], 0.5);
        assert_eq!(a.cpts()[3].x, 0.5);
        assert_eq!(b.cpts()[3].x, 1.0);
    }

    #[test]
    fn polygon_skips_shared_vertices() {
        let k = &Kernel::default();
        let h = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        let segs = build_bezier_spans(k, &h, &[0.0, 0.5, 1.0]).unwrap();
        let poly = bezier_polygon(&segs, 0, 1).unwrap();
        assert_eq!(poly.len(), 7);
        assert!(bezier_polygon(&segs, 0, 2).is_err());
        // one knot spans nothing
        let err = build_bezier_spans(k, &h, &[0.5]).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::TooFewKnots { knots: 1 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        // the span measure takes a B-spline span only
        let err = compute_constants(
            k,
            &h,
            &h,
            Extent1d::from_min_max(0.0, 1.0),
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            true,
        )
        .unwrap_err();
        assert_eq!(err.curve_failure(), Some(&CurveFailure::SpanNotBSpline));
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }
    #[test]
    fn query_cache_preserves_native_decomposition_and_stops_only_optional_work() {
        use crate::geom::context::ProofWork;
        use crate::prism::sheet::READ_WORK;

        let ordinary = Kernel::default();
        let options = CurveCacheOptions {
            chord_height_tolerance: 0.01,
            angle_tol_deg: 10.0,
            make_full_tree: true,
            compute_aux_tree_data: true,
            ..CurveCacheOptions::default()
        };
        let make_cache = || -> CurveCache<u32> {
            CurveCache::new(cubic(), Extent1d::from_min_max(0.0, 1.0), options)
        };
        let mut plain = make_cache();
        plain.tessellate(&ordinary).unwrap();

        let work = ProofWork::new(READ_WORK);
        let query = ordinary.optional_proof_view(&work).unwrap();
        let mut observed = make_cache();
        observed.tessellate(&query).unwrap();
        assert!(!work.is_disabled());
        assert_eq!(observed.spans(), plain.spans());
        assert_eq!(observed.parents(), plain.parents());
        assert_eq!(observed.continuities(), plain.continuities());
        assert_eq!(
            format!("{:?}", observed.tree()),
            format!("{:?}", plain.tree())
        );

        let exhausted = ProofWork::new(READ_WORK);
        let stopped_query = ordinary.optional_proof_view(&exhausted).unwrap();
        exhausted.disable();
        assert!(matches!(
            make_cache().tessellate(&stopped_query),
            Err(SolidError::OutOfFuel { .. })
        ));
        let mut after_stop = make_cache();
        after_stop.tessellate(&ordinary).unwrap();
        assert_eq!(after_stop.spans(), plain.spans());
        assert_eq!(after_stop.parents(), plain.parents());
    }

    #[test]
    fn disjoint_query_cache_keeps_no_spans_and_the_shared_allowance() {
        use crate::geom::context::ProofWork;
        let ordinary = Kernel::default();
        let options = CurveCacheOptions {
            chord_height_tolerance: 0.01,
            make_full_tree: true,
            ..CurveCacheOptions::default()
        };
        let make_cache =
            |interval| -> CurveCache<u32> { CurveCache::new(cubic(), interval, options) };
        let outside = Extent1d::from_min_max(2.0, 3.0);
        let plain = make_cache(outside).tessellate(&ordinary).unwrap_err();
        assert_eq!(plain.curve_failure(), Some(&CurveFailure::NoSpans));
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let query = ordinary.optional_proof_view(&work).unwrap();
        let observed = make_cache(outside).tessellate(&query).unwrap_err();
        assert_eq!(observed.curve_failure(), Some(&CurveFailure::NoSpans));
        assert!(!work.is_disabled());
        make_cache(Extent1d::from_min_max(0.0, 1.0))
            .tessellate(&query)
            .unwrap();
        assert!(!work.is_disabled());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
