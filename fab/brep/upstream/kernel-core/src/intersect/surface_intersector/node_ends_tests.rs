
    use super::*;
    use crate::error::SolidError;

    /// #35763 review: the cleanup gives way on every error but a cancellation. An unported
    /// evaluation, a preparation a read-only solve asks for, or any other status leaves the
    /// traced curves (`None`), so the step never fails an intersection main completed; a
    /// cancellation (or a spent work budget) still goes up.
    #[test]
    fn the_node_end_step_gives_way_on_every_error_but_a_cancellation() {
        let unported = SolidError::Unported {
            upstream: "SmCurve::Evaluate",
            unit: "geom.curve",
        };
        let preparation = SolidError::PreparationRequired {
            operation: "a read-only solve",
        };
        let invalid = SolidError::invalid_input("intersect::node_ends", "a bad curve");
        for e in [unported, preparation, invalid] {
            let what = e.to_string();
            assert!(matches!(soft::<u8>(Err(e)), Ok(None)), "{what}");
        }
        assert!(matches!(soft(Ok(7_u8)), Ok(Some(7))));
        assert!(soft::<u8>(Err(SolidError::cancelled("a stop"))).is_err());
    }

    /// solidcraft#38458: a line in a face's domain meets the side its direction runs to first, on
    /// that side exactly; one that stands still meets none. A point is off the sides only by more
    /// than its rounding.
    #[test]
    fn a_line_in_a_domain_meets_the_side_ahead_of_it() {
        let dom = Extent2d::from_bounds(-1.0, 0.0, 3.0, 0.7);
        let from = Point3::new(1.0, 0.1, 0.0);
        let (at, step) = first_side(from, Vec3::new(0.5, -0.1, 0.0), &dom).unwrap();
        assert_eq!((at.y, step), (0.0, 1.0));
        assert!((at.x - 1.5).abs() < 1e-15);
        let (at, step) = first_side(from, Vec3::new(-4.0, 0.1, 0.0), &dom).unwrap();
        assert_eq!((at.x, step), (-1.0, 0.5));
        assert!(first_side(from, Vec3::ZERO, &dom).is_none());
        assert!(off_the_sides(from, &dom));
        assert!(!off_the_sides(at, &dom));
        assert!(!off_the_sides(Point3::new(1.0, 1e-14, 0.0), &dom));
    }

    /// #35763 review: a check that cannot run does not verify a curve, so the new curve is not
    /// taken on it (`false`); a check that ran gives its own answer, and a cancellation goes up.
    #[test]
    fn a_check_that_cannot_run_does_not_pass_a_curve() {
        let unported = SolidError::Unported {
            upstream: "SmBSplineCurve::AssertValid",
            unit: "nurbs.b_spline_curve",
        };
        assert!(!verified(Err(unported)).unwrap());
        assert!(!verified(Err(SolidError::PreparationRequired {
            operation: "a check"
        }))
        .unwrap());
        assert!(verified(Ok(true)).unwrap());
        assert!(!verified(Ok(false)).unwrap());
        assert!(verified(Err(SolidError::cancelled("a stop"))).is_err());
    }

    /// solidcraft#36869: at a node where two ends run on into each other, a new end keeps the
    /// pair (what [`NodeEnds::Paired`] asks): one of the two may not turn off the other, and a third end may not turn onto their
    /// line. A lone end may turn, also to meet another lone end (solidcore#3774: a trace whose
    /// last step points anywhere). An end elsewhere counts for nothing.
    #[test]
    fn a_new_end_leaves_the_pairs_at_a_node_as_they_were() {
        let end = |curve: usize, x: f64, degrees: f64| {
            let a = degrees.to_radians();
            End {
                curve,
                start: false,
                point: Point3::new(x, 0.0, 0.0),
                outward: Some(Vec3::new(
                    crate::math::det::cos(a),
                    crate::math::det::sin(a),
                    0.0,
                )),
            }
        };
        let tol = 1e-6;
        // 0 and 1 run on into each other; 2 and 3 are alone; 4 is elsewhere, opposite to 2
        let ends = [
            end(0, 0.0, 0.0),
            end(1, 0.0, 180.0),
            end(2, 0.0, 60.0),
            end(3, 0.0, 265.0),
            end(4, 1.0, 240.0),
        ];
        let keeps = |curve, degrees| keeps_pairs(&end(curve, 0.0, degrees), &ends, tol);
        assert!(keeps(0, 0.2) && keeps(1, 180.2));
        assert!(!keeps(0, 0.3) && !keeps(1, 160.0) && !keeps(0, 180.0));
        assert!(!keeps(2, 0.0) && !keeps(2, 180.0) && !keeps(3, 359.7));
        assert!(keeps(2, 60.0) && keeps(2, 85.0) && keeps(3, 240.0));
        // two that are 0.4 degrees off each other may turn by 0.05 each
        let loose = [end(0, 0.0, 0.0), end(1, 0.0, 180.4)];
        let keeps = |curve, degrees| keeps_pairs(&end(curve, 0.0, degrees), &loose, tol);
        assert!(keeps(0, -0.04) && keeps(1, 180.44));
        assert!(!keeps(0, -0.1) && !keeps(1, 180.5));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
