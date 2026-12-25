
    use super::*;
    use crate::curve::curve::p2::Curve;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::geom::extent1d::Extent1d;
    use crate::intersect::point_class::ClassObjectKind;
    use crate::math::Vec3;
    use crate::surface::surface::Surface;
    use crate::surface::volume::Volume;

    #[derive(Clone, Copy, PartialEq)]
    struct H;
    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Curve
        }
    }
    struct G(Curve);
    impl ClassGeometry<H> for G {
        fn curve(&self, _: H) -> Option<&Curve> {
            Some(&self.0)
        }
        fn surface(&self, _: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _: H) -> Option<Point3> {
            None
        }
    }
    fn setup() -> (Kernel, G, CurveClassification<H>) {
        let k = Kernel::default();
        let range = Extent1d::from_min_max(0.0, 1.0);
        let g = G(Curve::from(Line::bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &range,
            &BoundedLineOptions::default(),
        )));
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(H), false);
        cc.set_size(&k, 1).unwrap();
        cc.at_mut(0).unwrap().set_interval(&range);
        (k, g, cc)
    }
    #[test]
    fn merge_tolerance_cannot_cover_the_full_edge() {
        let (k, g, _) = setup();
        let range = Extent1d::from_min_max(0.0, 1.0);
        // The line has exact length one. A tolerance of two provably covers
        // it; a tolerance of one quarter provably does not.
        assert!(refuse_covered_edge(&k, &g.0, &range, 0.25).is_ok());
        assert!(refuse_covered_edge(&k, &g.0, &range, 2.0)
            .unwrap_err()
            .is_edge_merge_overreach());
        assert!(refuse_covered_edge(&k, &g.0, &range, f64::NAN).is_err());
        // At zero length equality is exactly decidable, with no rounding band.
        let point = Extent1d::from_min_max(0.0, 0.0);
        assert!(refuse_covered_edge(&k, &g.0, &point, 0.0)
            .unwrap_err()
            .is_edge_merge_overreach());
    }

    /// Validity §8: a construction bounds its merge's growth, a gap at the bound is within
    /// it, and a gap with no certificate (a NaN) is past every bound. Imported data and a
    /// read-only adapter keep upstream's growth.
    #[test]
    fn a_bounded_merge_refuses_only_a_gap_past_its_bound() {
        assert!(gap_past_merge_bound(true, 2.0, 2.0).is_none());
        let over = gap_past_merge_bound(true, 2.5, 2.0).expect("a gap past the bound");
        assert!(matches!(
            over,
            BooleanFailure::EdgeMergeOverreaches { needed, limit }
                if needed == 2.5 && limit == 2.0
        ));
        assert!(gap_past_merge_bound(true, f64::NAN, 2.0).is_some());
        assert!(gap_past_merge_bound(false, 2.5, 2.0).is_none());
        assert!(gap_past_merge_bound(false, f64::NAN, 2.0).is_none());
    }

    #[test]
    fn full_interval_combines_all_three_classifications() {
        let (k, g, mut cc) = setup();
        let mut input = CurveInterval::with_interval(&k, &Extent1d::from_min_max(0.0, 1.0), None);
        input.start.set_class_object(Pc::Curve, Some(H));
        input.mid = input.start;
        input.end = input.start;
        input.start.set_t_param(0.125, false);
        input.mid.set_t_param(0.5, false);
        input.end.set_t_param(0.875, false);
        cc.insert_curve_interval(&k, &g, &input).unwrap();
        let got = cc.at(0).unwrap();
        assert_eq!(got.start.t_param(), 0.125);
        assert_eq!(got.mid.t_param(), 0.5);
        assert_eq!(got.end.t_param(), 0.875);
        assert_eq!(cc.size(), 1);
    }
    #[test]
    fn collapsed_interval_combines_start_then_end_and_preserves_sss() {
        let (k, g, mut cc) = setup();
        let mut input = CurveInterval::with_interval(&k, &Extent1d::from_min_max(0.0, 0.0), None);
        input.start.set_class_object(Pc::Curve, Some(H));
        input.start.set_t_param(0.25, false);
        input.end = input.start;
        input.end.set_t_param(0.75, false);
        input.end.set_sss_point(Vec3::new(2.0, 3.0, 4.0));
        cc.insert_curve_interval(&k, &g, &input).unwrap();
        let got = cc.at(0).unwrap();
        assert_eq!(got.start.t_param(), 0.25);
        assert_eq!(got.start.sss_point(), Vec3::new(2.0, 3.0, 4.0));
        assert_eq!(got.mid.point_class(), Pc::Unknown);
    }
    #[test]
    fn missing_curve_and_extreme_indices_return_errors() {
        let (k, g, mut cc) = setup();
        cc.set_curve(None, false);
        let input = CurveInterval::with_interval(&k, &Extent1d::from_min_max(0.25, 0.75), None);
        assert!(cc.insert_curve_interval(&k, &g, &input).is_err());
        assert!(cc.merge_interval(&k, &g, usize::MAX, false).is_err());
        assert!(matches!(
            cc.fix_end_point_class(&k, &g, usize::MAX, Vec3::ZERO),
            Err(SolidError::InvalidInput { .. })
        ));
    }
    /// A face classification object, for the WR-647 split of an F-F-F input.
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Fc {
        A,
        B,
    }
    impl ClassObject for Fc {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Face
        }
    }
    struct Gf(Curve);
    impl ClassGeometry<Fc> for Gf {
        fn curve(&self, _: Fc) -> Option<&Curve> {
            Some(&self.0)
        }
        fn surface(&self, _: Fc) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: Fc) -> Option<&Volume> {
            None
        }
        fn point(&self, _: Fc) -> Option<Point3> {
            None
        }
        fn topology_zone_tol_3d(&self, _: Fc) -> Option<f64> {
            Some(1e-6)
        }
    }

    /// WR-647: an F-F-F input over [0.25, 0.75] across [0, 0.5] and [0.5, 1], where the
    /// second interval's middle is already classified to another face. The split at the
    /// input's start is made; the split at its end is refused (the conflicting middle),
    /// so the part of [0.5, 1] beyond the input keeps its middle and end, and only its
    /// start (the shared boundary, which the input covers) takes the input's face.
    /// Upstream's combine labelled all of [0.5, 1], its end included, as on face A.
    #[test]
    fn fff_input_ending_inside_a_classified_interval_keeps_its_far_end() {
        let k = Kernel::default();
        let range = Extent1d::from_min_max(0.0, 1.0);
        let g = Gf(Curve::from(Line::bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &range,
            &BoundedLineOptions::default(),
        )));
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(Fc::A), false);
        cc.set_size(&k, 2).unwrap();
        cc.at_mut(0)
            .unwrap()
            .set_interval(&Extent1d::from_min_max(0.0, 0.5));
        cc.at_mut(1)
            .unwrap()
            .set_interval(&Extent1d::from_min_max(0.5, 1.0));
        cc.at_mut(1)
            .unwrap()
            .mid
            .set_class_object(Pc::Face, Some(Fc::B));
        let mut input = CurveInterval::with_interval(&k, &Extent1d::from_min_max(0.25, 0.75), None);
        input.start.set_class_object(Pc::Face, Some(Fc::A));
        input.mid = input.start;
        input.end = input.start;
        cc.insert_curve_interval(&k, &g, &input).unwrap();
        assert_eq!(cc.size(), 3);
        let (first, run, rest) = (*cc.at(0).unwrap(), *cc.at(1).unwrap(), *cc.at(2).unwrap());
        assert_eq!(first.interval.max(), 0.25);
        assert_eq!(first.mid.point_class(), Pc::Unknown);
        assert_eq!((run.interval.min(), run.interval.max()), (0.25, 0.5));
        assert_eq!(run.start.object(), Some(Fc::A));
        assert_eq!(run.mid.object(), Some(Fc::A));
        assert_eq!(run.end.object(), Some(Fc::A));
        assert_eq!((rest.interval.min(), rest.interval.max()), (0.5, 1.0));
        assert_eq!(rest.start.object(), Some(Fc::A));
        assert_eq!(rest.mid.object(), Some(Fc::B));
        assert_eq!(rest.end.point_class(), Pc::Unknown);
    }

    /// WR-647: an F-F-F input over [0.25, 0.75] across the unclassified [0, 0.5] and
    /// [0.5, 1] splits both at the input's ends and labels exactly [0.25, 0.75]; the outer
    /// pieces keep their unknown middles and far ends. Upstream's combine labelled all of
    /// [0, 1] as on face A.
    #[test]
    fn fff_input_inside_two_intervals_labels_only_its_extent() {
        let k = Kernel::default();
        let range = Extent1d::from_min_max(0.0, 1.0);
        let g = Gf(Curve::from(Line::bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &range,
            &BoundedLineOptions::default(),
        )));
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(Fc::A), false);
        cc.set_size(&k, 2).unwrap();
        cc.at_mut(0)
            .unwrap()
            .set_interval(&Extent1d::from_min_max(0.0, 0.5));
        cc.at_mut(1)
            .unwrap()
            .set_interval(&Extent1d::from_min_max(0.5, 1.0));
        let mut input = CurveInterval::with_interval(&k, &Extent1d::from_min_max(0.25, 0.75), None);
        input.start.set_class_object(Pc::Face, Some(Fc::A));
        input.mid = input.start;
        input.end = input.start;
        cc.insert_curve_interval(&k, &g, &input).unwrap();
        assert_eq!(cc.size(), 4);
        let got: Vec<_> = (0..4).map(|n| *cc.at(n).unwrap()).collect();
        let bounds: Vec<_> = got
            .iter()
            .map(|c| (c.interval.min(), c.interval.max()))
            .collect();
        assert_eq!(bounds, [(0.0, 0.25), (0.25, 0.5), (0.5, 0.75), (0.75, 1.0)]);
        assert_eq!(got[0].start.point_class(), Pc::Unknown);
        assert_eq!(got[0].mid.point_class(), Pc::Unknown);
        for inner in &got[1..3] {
            assert_eq!(inner.start.object(), Some(Fc::A));
            assert_eq!(inner.mid.object(), Some(Fc::A));
            assert_eq!(inner.end.object(), Some(Fc::A));
        }
        assert_eq!(got[3].mid.point_class(), Pc::Unknown);
        assert_eq!(got[3].end.point_class(), Pc::Unknown);
    }

    #[test]
    fn unclassified_merge_and_empty_homogenization_use_real_api() {
        let (k, g, mut cc) = setup();
        assert!(cc.merge_interval(&k, &g, 0, false).is_ok());
        let mut a = CurveClassification::<H>::new(&k);
        let mut b = CurveClassification::<H>::new(&k);
        assert!(a.homogenize(&k, &g, &mut b).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
