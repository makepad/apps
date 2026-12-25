
    use super::*;
    use crate::curve::composite_curve::CompositeCurve;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::object::ObjectRef;
    use crate::geom::vector2d::Vec2;
    use crate::surface::curve_bounded_surface::CurveBoundedSurface;

    fn plane(scale: f64) -> Surface {
        Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(scale, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn wrap(basis: Surface, curves3d: Vec<Curve>, curvesuv: Vec<Curve>) -> Surface {
        Surface::from(CurveBoundedSurface::new(basis, curves3d, curvesuv, true).unwrap())
    }

    #[test]
    fn curve_bounded_given_is_defined_and_base_continuity_fails_test_4() {
        let k = Kernel::default();
        let surface = wrap(wrap(plane(1.0), vec![], vec![]), vec![], vec![]);
        let mut list = AssertArray::new();
        assert!(surface
            .assert_valid(&k, Some(&mut list), LEVEL_GIVEN, ObjectKey(1))
            .unwrap());
        assert!(list.is_empty());
        assert!(!list.last_add());
        // The inherited base check reaches `sm_AssertTestSurface4`, whose
        // `CalculateContinuities` fails here (a curve-bounded surface's generic `GetKnots`
        // fails) without writing its output. Upstream reads that output uninitialised;
        // the fork fails test 4 instead (tangency-labs/smlib 21dcf69, WR-663), so the
        // surface is reported invalid.
        for level in [0, 1, 2] {
            assert!(!surface.assert_valid(&k, None, level, ObjectKey(1)).unwrap());
        }
    }

    #[test]
    fn curve_bounded_failing_basis_retains_default_label_and_distinct_identities() {
        let k = Kernel::default();
        let surface = wrap(
            wrap(wrap(plane(-1.0), vec![], vec![]), vec![], vec![]),
            vec![],
            vec![],
        );
        let mut list = AssertArray::new();
        assert!(!surface
            .assert_valid(&k, Some(&mut list), LEVEL_GIVEN, ObjectKey(u64::MAX))
            .unwrap());
        assert_eq!(list.len(), 4);
        let nested = list
            .reports()
            .iter()
            .filter(|r| r.reporting_type == CURVE_BOUNDED_SURFACE_TYPE)
            .collect::<Vec<_>>();
        assert_eq!(nested.len(), 3);
        assert!(nested
            .iter()
            .all(|r| r.test_index == 0 && r.name == "Unknown_Assert"));
        assert_eq!(
            nested
                .iter()
                .map(|r| r.reporter)
                .collect::<BTreeSet<_>>()
                .len(),
            3
        );
        assert!(!list.last_add());
    }

    #[test]
    fn curve_bounded_checks_both_boundary_lists_without_reports() {
        let k = Kernel::default();
        for uv in [false, true] {
            let dim = if uv { 2 } else { 3 };
            let mut curve =
                Curve::from(CompositeCurve::with_curves(dim, vec![], false, None, None).unwrap());
            curve.set_owner(
                Some(ObjectRef {
                    type_code: PLANE_TYPE,
                    key: crate::geom::attribute::ObjectKey(99),
                }),
                None,
            );
            let (curves3d, curvesuv) = if uv {
                (vec![], vec![curve])
            } else {
                (vec![curve], vec![])
            };
            let surface = wrap(plane(1.0), curves3d, curvesuv);
            {
                let level = LEVEL_GIVEN;
                assert!(!surface.assert_valid(&k, None, level, ObjectKey(1)).unwrap());
                // The failed boundary check (test 1 or 2) is labelled from
                // `sAssertCurveBoundedSurface_list`; upstream's label lookup has no case
                // for the class and reads its one-entry default list out of bounds.
                let mut list = AssertArray::new();
                assert!(!surface
                    .assert_valid(&k, Some(&mut list), level, ObjectKey(1))
                    .unwrap());
                let test = if uv { 2 } else { 1 };
                let report = list
                    .reports()
                    .iter()
                    .find(|r| r.reporting_type == CURVE_BOUNDED_SURFACE_TYPE)
                    .unwrap();
                assert_eq!(report.test_index, test);
                assert_eq!(report.name, "UNKNOWN");
                let boundaries = if uv { "UVBoundaries" } else { "3DBoundaries" };
                assert_eq!(
                    report.message.as_deref(),
                    Some(
                        format!("Contained {boundaries} curve must pass its AssertValid tests")
                            .as_str()
                    )
                );
            }
        }
    }

    #[test]
    fn curve_bounded_identity_callback_keeps_accumulated_roots_separate() {
        let k = Kernel::default();
        let surface = wrap(wrap(plane(-1.0), vec![], vec![]), vec![], vec![]);
        let mut list = AssertArray::new();
        let mut next = 1000;
        for root in [1, 2] {
            let mut allocate = |_| {
                let key = ObjectKey(next);
                next += 1;
                Ok(key)
            };
            assert!(!surface
                .assert_valid_with_keys(
                    &k,
                    Some(&mut list),
                    LEVEL_GIVEN,
                    ObjectKey(root),
                    &mut allocate
                )
                .unwrap());
        }
        assert_eq!(list.len(), 6);
        let mut invalid_keys = |_| Ok(ObjectKey(1));
        assert!(surface
            .assert_valid_with_keys(&k, None, LEVEL_GIVEN, ObjectKey(1), &mut invalid_keys)
            .is_err());
    }

    #[test]
    fn curve_bounded_validity_depth_is_explicitly_bounded() {
        let k = Kernel::default();
        let surface = plane(1.0);
        let mut allocate = |_| Ok(ObjectKey(2));
        let mut walk = ContainedChecks {
            allocate: &mut allocate,
            root: ObjectKey(1),
            assigned: BTreeSet::new(),
            ordinal: 0,
            depth: MAX_GEOMETRY_NESTING + 1,
        };
        assert!(surface
            .assert_valid_with_walk(&k, None, 0, ObjectKey(1), &mut walk, None)
            .is_err());
    }

    #[test]
    fn plane_certified_fast_path_matches_full_validator() {
        let k = Kernel::default();
        let make_plane = |size: f64, nurb: bool| -> Surface {
            let dom = Extent2d::from_bounds(0.0, 0.0, size, size);
            let mut p = Plane::new(Vec3::ZERO, Vec3::X, Vec3::Y, Vec2::new(1.0, 1.0), &dom);
            if nurb {
                p.make_nurb().unwrap();
            }
            Surface::from(p)
        };

        // 1. Clean plane with NURB: fast path certifies valid, clears last_add, and matches
        //    the reference validator (`memoize_curve_caches = false`) in verdict and reports.
        let clean = make_plane(10.0, true);
        let SurfaceKind::Plane(clean_p) = clean.kind() else {
            panic!("expected plane");
        };
        assert!(clean_plane_with_nurb_valid(&k, &clean, clean_p).unwrap());
        let mut list = AssertArray::new();
        list.set_last_add(true);
        let fast_ok = clean
            .assert_valid(&k, Some(&mut list), 2, ObjectKey(1))
            .unwrap();
        let k_full = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let mut full_list = AssertArray::new();
        full_list.set_last_add(true);
        let full_ok = clean
            .assert_valid(&k_full, Some(&mut full_list), 2, ObjectKey(1))
            .unwrap();
        assert!(fast_ok);
        assert_eq!(fast_ok, full_ok);
        assert!(list.is_empty());
        assert_eq!(list.len(), full_list.len());
        assert!(!list.last_add());
        assert_eq!(list.last_add(), full_list.last_add());

        // 1b. Cancellation is propagated before clearing last_add or returning valid.
        let mut k_cancel = Kernel::default();
        let cancel = crate::kernel::CancelToken::new();
        cancel.cancel();
        k_cancel.set_cancel_token(cancel);
        let mut cancel_list = AssertArray::new();
        cancel_list.set_last_add(true);
        assert!(matches!(
            clean.assert_valid(&k_cancel, Some(&mut cancel_list), 2, ObjectKey(1)),
            Err(SolidError::Cancelled { .. })
        ));
        assert!(cancel_list.last_add());

        // 2. Plane without NURB: fast path declines so lazy NURB creation still runs.
        let no_nurb = make_plane(10.0, false);
        let SurfaceKind::Plane(no_nurb_p) = no_nurb.kind() else {
            panic!("expected plane");
        };
        assert!(!clean_plane_with_nurb_valid(&k, &no_nurb, no_nurb_p).unwrap());
        assert!(no_nurb.assert_valid(&k, None, 2, ObjectKey(2)).unwrap());
        assert!(no_nurb_p.base().gw_nurb().is_some());

        // 3. Tiny plane: fast path declines; full validator runs.
        let tiny = make_plane(1.0e-7, true);
        let SurfaceKind::Plane(tiny_p) = tiny.kind() else {
            panic!("expected plane");
        };
        assert!(!clean_plane_with_nurb_valid(&k, &tiny, tiny_p).unwrap());
        let mut tiny_list = AssertArray::new();
        let _ = tiny
            .assert_valid(&k, Some(&mut tiny_list), 2, ObjectKey(3))
            .unwrap();

        // 4. Invalid owner type: fast path declines and full validator reports test 0.
        let mut bad_owner = make_plane(10.0, true);
        bad_owner.set_owner(Some(ObjectRef {
            type_code: 999_999,
            key: crate::geom::attribute::ObjectKey(7),
        }));
        let SurfaceKind::Plane(bad_owner_p) = bad_owner.kind() else {
            panic!("expected plane");
        };
        assert!(!clean_plane_with_nurb_valid(&k, &bad_owner, bad_owner_p).unwrap());
        let mut bad_list = AssertArray::new();
        assert!(!bad_owner
            .assert_valid(&k, Some(&mut bad_list), 2, ObjectKey(4))
            .unwrap());
        assert!(!bad_list.is_empty());

        // 5. Negative UV scale: fast path declines and full validator fails test 3.
        let neg_dom = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut neg_plane =
            Plane::new(Vec3::ZERO, Vec3::X, Vec3::Y, Vec2::new(-1.0, 1.0), &neg_dom);
        neg_plane.make_nurb().unwrap();
        let neg_scale = Surface::from(neg_plane);
        let SurfaceKind::Plane(neg_p) = neg_scale.kind() else {
            panic!("expected plane");
        };
        assert!(!clean_plane_with_nurb_valid(&k, &neg_scale, neg_p).unwrap());
        assert!(!neg_scale.assert_valid(&k, None, 2, ObjectKey(5)).unwrap());

        // 6. Mismatched NURB corner (translated NURB): fast path declines and full validator fails test 5.
        let mut shifted_plane = Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
        );
        shifted_plane.make_nurb().unwrap();
        shifted_plane
            .base_mut()
            .transform(
                &Axis2Placement::new(Vec3::new(0.0, 0.0, 1.0), Vec3::X, Vec3::Y),
                None,
            )
            .unwrap();
        let shifted = Surface::from(shifted_plane);
        let SurfaceKind::Plane(shifted_p) = shifted.kind() else {
            panic!("expected plane");
        };
        assert!(!clean_plane_with_nurb_valid(&k, &shifted, shifted_p).unwrap());
        assert!(!shifted.assert_valid(&k, None, 2, ObjectKey(6)).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
