
    use super::*;

    /// #13790: `SetFilletParameters` refuses a G^n section of an order outside 2 to 4 with
    /// a typed blend failure that keeps the `SM_ERR_INVALID_INPUT` status of the bare
    /// `Upstream` it replaced.
    #[test]
    fn an_invalid_gn_order_is_a_named_invalid_input() {
        let mut k = Kernel::default();
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let edge = crate::topology::brep::p1::edges(&body, None).unwrap()[0];
        let mut session =
            crate::blend::fillet_executive::session::FilletSession::new(&mut k, &mut body).unwrap();
        let error = session
            .prepare_constant_radius_edges(&mut k, &[edge], 1.0, 2, 9, 0.5)
            .unwrap_err();
        assert!(
            matches!(
                error.blend_failure(),
                Some(&BlendFailure::GnSectionInvalid { order: 9, .. })
            ),
            "{error:?}"
        );
        assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR_INVALID_INPUT));
        assert_eq!(
            error.upstream_status(),
            Some(crate::error::SM_ERR_INVALID_INPUT)
        );
        assert_eq!(error.operation(), OP);
    }

    #[test]
    fn linear_law_edge_map_defaults() {
        let law = FilletLaw::linear(1.0, 2.0, None);
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.0, 1.0));
        let map = Extent1d::from_min_max(0.25, 0.75);
        let law = FilletLaw::linear(1.0, 2.0, Some(&map));
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.25, 0.75));
        let short = Extent1d::from_min_max(0.5, 0.5);
        let law = FilletLaw::linear(1.0, 2.0, Some(&short));
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.0, 1.0));
    }

    #[test]
    fn bspline_law_keeps_curve_and_edge_map() {
        let curve = || {
            BSplineCurve::create_line_segment(
                3,
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(4.0, 0.0, 0.0),
            )
            .unwrap()
        };
        let map = Extent1d::from_min_max(0.25, 0.75);
        let law = FilletLaw::bspline(curve(), &map);
        assert!(matches!(
            law.kind,
            FilletLawKind::BSpline {
                extended_law: None,
                ..
            }
        ));
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.25, 0.75));
        let short = Extent1d::from_min_max(0.5, 0.5);
        let law = FilletLaw::bspline(curve(), &short);
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.0, 1.0));
    }

    #[test]
    fn elliptical_law_is_quadratic() {
        let law = FilletLaw::bspline_elliptical(1.0, 2.0, 3.0, PI / 2.0, 0.0, 0.0, None).unwrap();
        let FilletLawKind::BSpline { law_curve, .. } = &law.kind else {
            panic!("not a B-spline law");
        };
        assert_eq!(law_curve.degree().unwrap(), 2);
    }

    #[test]
    fn single_list_classification() {
        assert_eq!(single(1, 3), Some(true));
        assert_eq!(single(3, 3), Some(false));
        assert_eq!(single(2, 3), None);
        assert_eq!(single(1, 1), Some(true));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
