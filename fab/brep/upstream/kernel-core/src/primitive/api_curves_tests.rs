
    use super::*;
    use crate::error::SM_ERR;

    /// `TestSmRemoveCurveKnots` (`tests/SM_API_test/src/TestSmCurves.cpp:1122`): the
    /// interior knot of a straight degree 1 polyline goes, leaving the four clamped end
    /// knots; a bent one stays.
    #[test]
    fn remove_curve_knots_of_a_straight_polyline() {
        let k = Kernel::default();
        let make = |y: f64| {
            Curve::from(
                create_canonical_curve(&CanonicalCurveParams {
                    points: &[p(0.0, 0.0, 0.0), p(1.0, y, 0.0), p(2.0, 0.0, 0.0)],
                    knots: &[0.0, 0.5, 1.0],
                    knot_multiplicities: &[2, 1, 2],
                    weights: None,
                    degree: 1,
                    form: BSplineCurveForm::Unspecified,
                })
                .unwrap(),
            )
        };
        let knot_count = |c: &Curve| match c.kind() {
            CurveKind::BSpline(b) => b.gw_nurb().unwrap().knots().len(),
            _ => panic!("not a B-spline"),
        };
        let mut straight = make(0.0);
        remove_curve_knots(&k, &mut straight).unwrap();
        assert_eq!(knot_count(&straight), 4);
        let mut bent = make(1.0);
        remove_curve_knots(&k, &mut bent).unwrap();
        assert_eq!(knot_count(&bent), 5);
    }

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    #[test]
    fn line_segment_and_zero_direction() {
        assert!(create_line_segment(p(0.0, 0.0, 0.0), p(10.0, 10.0, 0.0)).is_ok());
        assert!(matches!(
            create_line(p(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.0)),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(create_line(p(0.0, 0.0, 0.0), Vec3::new(1.0, 2.0, 0.0)).is_ok());
    }

    #[test]
    fn ellipse_radius_checks() {
        let k = Kernel::default();
        assert!(create_ellipse(&k, p(0.0, 0.0, 0.0), -2.0, 1.0).is_err());
        let far = p(0.0, 1.0e16, 0.0);
        assert!(create_ellipse(&k, far, 0.5, 1.0e10).is_ok());
        assert!(matches!(
            create_ellipse(&k, far, 1.0e10, 0.5),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn circle_bounds() {
        let k = Kernel::default();
        let c = p(0.0, 0.0, 0.0);
        assert!(create_circle(c, EFF_ZERO).is_err());
        assert!(create_analytic_circle(&k, c, EFF_ZERO).is_err());
        assert!(create_circle(c, 2.0 * EFF_ZERO).is_ok());
        assert!(create_analytic_circle(&k, c, 2.0 * EFF_ZERO).is_ok());
        assert!(create_circle(p(1.0e18, 0.0, 0.0), 1.0).is_err());
        assert!(create_circle(c, 10.0).is_ok());
        assert!(create_arc(c, 10.0, 0.0, 135.0).is_ok());
    }

    #[test]
    fn rectangle_and_polygon() {
        let c = p(0.0, 0.0, 0.0);
        assert_eq!(
            create_rectangle(c, 10.0, 6.0).map(|v| v.len()).ok(),
            Some(4)
        );
        // corners that coincide in double precision: the side keeps the line's error
        let side = |e: &SolidError| {
            e.upstream_status() == Some(SM_ERR)
                && e.primitive_failure() == Some(&PrimitiveFailure::PolygonSideNotMade)
                && e.cause().is_some()
        };
        assert!(matches!(
            create_rectangle(p(0.0, 1.0e10, 0.0), 10.0, 1.0e-9),
            Err(ref e) if side(e)
        ));
        assert!(matches!(
            create_rectangle(c, f64::NAN, 6.0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(
            create_regular_polygon(c, 6, 5.0).map(|v| v.len()).ok(),
            Some(6)
        );
        assert!(matches!(
            create_regular_polygon(p(1.0e10, 1.0e10, 0.0), 5, 1.5e-6),
            Err(ref e) if side(e)
        ));
        assert!(create_regular_polygon(c, 6, f64::INFINITY).is_err());
    }

    #[test]
    fn curves() {
        let pts = [
            p(0.0, 0.0, 0.0),
            p(10.0, -3.0, 0.0),
            p(20.0, 3.0, 0.0),
            p(30.0, -6.0, 0.0),
        ];
        let c = create_curve(&pts).unwrap();
        assert_eq!(c.knot_type(), KnotType::Unspecified);
        for keep in 0..4 {
            assert!(create_curve(&pts[..keep]).is_err());
        }
        let two = [p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0)];
        assert!(create_canonical_curve(&CanonicalCurveParams {
            points: &two,
            knots: &[0.0, 1.0],
            knot_multiplicities: &[4, 4],
            weights: None,
            degree: 3,
            form: BSplineCurveForm::Unspecified,
        })
        .is_err());
    }

    #[test]
    fn helix_valid_and_invalid() {
        let base = HelixParams {
            origin: p(0.0, 0.0, 0.0),
            height: 10.0,
            radius_start: 2.0,
            radius_end: 2.0,
            num_turns: 5.0,
            right_handed: true,
            tolerance: 1.0e-3,
        };
        assert!(create_helix(&base).is_ok());
        for bad in [
            HelixParams {
                height: 0.0,
                ..base
            },
            HelixParams {
                radius_start: f64::NAN,
                ..base
            },
            HelixParams {
                num_turns: 125.0,
                ..base
            },
            HelixParams {
                tolerance: 1.0e-9,
                ..base
            },
            HelixParams {
                origin: p(1.0e19, 0.0, 0.0),
                ..base
            },
        ] {
            assert!(matches!(
                create_helix(&bad),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn a_long_helix_reaches_the_smallest_tolerance_over_its_documented_turns() {
        // #30906: radius 5, pitch 1. The fit stopped at 994 spans, about 66 a turn at
        // 15 turns, and the deviation (radius times the fourth power of the angle per
        // span) passed 1e-6 from 15 turns on.
        for tolerance in [1.0e-6, 1.0e-5, 1.0e-4] {
            for num_turns in [1.0, 10.0, 15.0, 20.0, 30.0, 60.0, 124.0, 124.25] {
                let helix = HelixParams {
                    origin: p(0.0, 0.0, 0.0),
                    height: num_turns,
                    radius_start: 5.0,
                    radius_end: 5.0,
                    num_turns,
                    right_handed: true,
                    tolerance,
                };
                let r = create_helix(&helix);
                assert!(r.is_ok(), "{tolerance:e}, {num_turns} turns: {:?}", r.err());
            }
        }
    }

    #[test]
    fn polygon_with_absurd_side_count_is_an_error() {
        // fuzz regression (primitive.api_curves fuzz00060): 2^32 sides exhausted
        // memory segment by segment
        let c = p(1.0, 2.0, 3.0);
        // (beyond the 47-bit address space, so no test machine can grant it)
        assert!(create_regular_polygon(c, 1 << 47, 5.0).is_err());
        assert!(create_regular_polygon(c, u64::MAX, 5.0).is_err());
    }

    #[test]
    fn create_curve_and_segments_degenerate_inputs_do_not_panic() {
        assert!(matches!(
            create_curve(&[]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_curve(&[p(0.0, 0.0, 0.0)]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_curve(&[p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0), p(2.0, 0.0, 0.0)]),
            Err(SolidError::InvalidInput { .. })
        ));

        assert_eq!(segments(&[], "test_op").unwrap().len(), 0);

        assert!(create_rectangle(p(0.0, 0.0, 0.0), 0.0, 10.0).is_err());
        assert!(create_rectangle(p(0.0, 0.0, 0.0), f64::NAN, 10.0).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
