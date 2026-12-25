
    use super::*;
    use crate::boolean::api_brep::boolean_difference;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;

    #[test]
    fn cancellation_status_enclosing_shell_boxes_do_not_become_missing_candidates() {
        let mut k = Kernel::default();
        let outer = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let inner = create_box(&mut k, Point3::new(2.0, 2.0, 2.0), 2.0, 2.0, 2.0).unwrap();
        let original = boolean_difference(&mut k, outer, inner).unwrap();
        for error in [
            SolidError::cancelled("shell-box"),
            SolidError::unported("shell-box", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "shell-box",
                entity: crate::error::EntityRef::Face(crate::topology::FaceId::from_index(0)),
            },
        ] {
            let mut b = original.clone_standing_for_self().unwrap();
            let mut reached = 0;
            let result = put_enclosing_shells_first_with_bbox(&mut k, &mut b, |_, _, _| {
                reached += 1;
                Err(error.clone())
            });
            assert_eq!(reached, 1, "the hollow box must reach a closed-shell box");
            assert_eq!(result, Err(error));
        }
    }

    #[test]
    fn nan_shell_box_volume_does_not_panic_and_places_enclosing_shell_first() {
        let mut k = Kernel::default();
        let outer = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let inner_a = create_box(&mut k, Point3::new(2.0, 2.0, 2.0), 2.0, 2.0, 2.0).unwrap();
        let inner_b = create_box(&mut k, Point3::new(10.0, 10.0, 10.0), 3.0, 3.0, 3.0).unwrap();
        let step = boolean_difference(&mut k, outer, inner_a).unwrap();
        let mut b = boolean_difference(&mut k, step, inner_b).unwrap();
        let infinite = b.infinite_region();
        let r = regions(&b, None)
            .unwrap()
            .into_iter()
            .find(|&r| Some(r) != infinite)
            .unwrap();
        // Rotate the shell list so a smaller/inner shell starts first if needed,
        // and assign a NaN-volume box (0.0 * inf) to one shell plus distinct finite
        // boxes to the others to trigger Rust's sort_by total-order check.
        let shells = b.region(r).unwrap().shells.clone();
        assert!(shells.len() >= 3, "expected outer shell and two voids");
        let outer_shell = shells[0];
        b.region_mut(r).unwrap().shells.rotate_left(1);
        let rotated = b.region(r).unwrap().shells.clone();
        let nan_box = crate::geom::extent3d::Extent3d::from_points(
            Point3::ZERO,
            Point3::new(0.0, f64::INFINITY, 1.0),
        );
        let nan_vol = nan_box.size().x * nan_box.size().y * nan_box.size().z;
        assert!(nan_vol.is_nan(), "expected NaN volume, got {nan_vol}");
        let before = containment_tests();
        let res = put_enclosing_shells_first_with_bbox(&mut k, &mut b, |_, _, s| {
            let idx = rotated.iter().position(|&x| x == s).unwrap_or(0);
            if s == outer_shell {
                Ok(crate::geom::extent3d::Extent3d::from_points(
                    Point3::ZERO,
                    Point3::new(20.0, 20.0, 20.0),
                ))
            } else if idx == 0 {
                Ok(nan_box)
            } else {
                let side = 2.0 + idx as f64;
                Ok(crate::geom::extent3d::Extent3d::from_points(
                    Point3::ZERO,
                    Point3::new(side, side, side),
                ))
            }
        });
        assert_eq!(res, Ok(()));
        assert_eq!(b.region(r).unwrap().shells[0], outer_shell);
        assert_eq!(containment_tests() - before, shells.len() - 1);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
