
    use super::*;
    use crate::body::make_box;

    #[test]
    fn caller_cancellation_takes_precedence_over_the_depth_budget() {
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let b = make_box([8.0, 2.0, 2.0], [10.0, 10.0, 10.0]).unwrap();
        assert!(matches!(
            a.penetration(&b, 0.001, &mut 0),
            Err(Error::OutOfFuel { .. })
        ));
        let caller = crate::cancel::CancelToken::new();
        caller.cancel();
        let result = crate::cancel::within(&caller, || a.penetration(&b, 0.001, &mut 0));
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    }

    #[test]
    fn a_local_depth_budget_stop_does_not_spend_an_extra_caller_poll() {
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let b = make_box([8.0, 2.0, 2.0], [10.0, 10.0, 10.0]).unwrap();
        let caller = crate::cancel::CancelToken::with_fuel(1);
        let result = crate::cancel::within(&caller, || a.penetration(&b, 0.001, &mut 0));
        assert!(matches!(result, Err(Error::OutOfFuel { .. })), "{result:?}");
        assert_eq!(caller.polls(), Some(1));
    }

    /// Two 10 mm cubes that share the plane y = 10: the tool's bottom face is
    /// back-to-back on the target's top, and the contact is that face's centroid.
    #[test]
    fn a_box_sitting_on_another_has_one_flush_contact() {
        let target = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let tool = make_box([0.0, 10.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let pts = flush_contact_points(&target, &tool).unwrap();
        assert_eq!(pts.len(), 1, "{pts:?}");
        let [x, y, z] = *pts.first().unwrap();
        assert!(
            (x - 5.0).abs() < 1e-6 && (y - 10.0).abs() < 1e-6 && (z - 5.0).abs() < 1e-6,
            "{pts:?}"
        );
    }

    /// Two boxes that already overlap share no back-to-back flush face.
    #[test]
    fn overlapping_boxes_have_no_flush_contact() {
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let b = make_box([5.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let pts = flush_contact_points(&a, &b).unwrap();
        assert!(pts.is_empty(), "{pts:?}");
    }

    /// Certified non-boolean interior disjointness accepts flush contact and rejects overlap.
    #[test]
    fn interiors_disjoint_distinguishes_flush_contact_from_overlap() {
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let flush = make_box([10.0, 0.0, 3e-5], [10.0, 10.0, 10.0]).unwrap();
        let overlap = make_box([9.9, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        assert_eq!(a.interiors_disjoint(&flush).unwrap(), Some(true));
        assert_eq!(a.interiors_disjoint(&overlap).unwrap(), Some(false));
    }

    /// solidcraft#33609: `flush_contact_points` must require positive-area in-plane overlap
    /// between the facing coplanar faces, not merely opposite normals on the same infinite plane.
    #[test]
    fn issue_33609_flush_contact_requires_face_overlap() {
        let target = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();

        // Exact #33609 cases: coplanar on z = 10, 10 mm and 100 mm to the side -> no contact.
        let side_10 = make_box([20.0, 0.0, 10.0], [10.0, 10.0, 10.0]).unwrap();
        assert!(
            flush_contact_points(&target, &side_10).unwrap().is_empty(),
            "10 mm aside must have no flush contact"
        );
        let side_100 = make_box([100.0, 0.0, 10.0], [10.0, 10.0, 10.0]).unwrap();
        assert!(
            flush_contact_points(&target, &side_100).unwrap().is_empty(),
            "100 mm aside must have no flush contact"
        );

        // Edge-touching only (x = 10, z = 10) and corner-touching only ((10, 10, 10)) -> no contact.
        let edge_touch = make_box([10.0, 0.0, 10.0], [10.0, 10.0, 10.0]).unwrap();
        assert!(
            flush_contact_points(&target, &edge_touch)
                .unwrap()
                .is_empty(),
            "edge-touching faces must have no flush contact"
        );
        let corner_touch = make_box([10.0, 10.0, 10.0], [10.0, 10.0, 10.0]).unwrap();
        assert!(
            flush_contact_points(&target, &corner_touch)
                .unwrap()
                .is_empty(),
            "corner-touching faces must have no flush contact"
        );

        // Tool face sitting strictly inside a through-hole of the target face (overlapping AABBs,
        // zero face overlap) -> no contact.
        let hole = make_box([2.0, 2.0, -1.0], [6.0, 6.0, 12.0]).unwrap();
        let ring = crate::boolean::boolean(
            make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap(),
            hole,
            crate::BooleanOp::Subtract,
        )
        .unwrap()
        .unwrap();
        let in_hole = make_box([3.0, 3.0, 10.0], [4.0, 4.0, 10.0]).unwrap();
        assert!(
            flush_contact_points(&ring, &in_hole).unwrap().is_empty(),
            "tool sitting inside target face hole must have no flush contact"
        );

        // Rotated 45-degree disjoint squares on z = 10 whose AABBs overlap -> no contact.
        let rot = crate::affine::rotation(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            std::f64::consts::FRAC_PI_4,
        )
        .unwrap();
        let rot_a = make_box([-2.0, -2.0, 0.0], [4.0, 4.0, 10.0]).unwrap();
        rot_a.transform(&rot).unwrap();
        let rot_b = make_box([2.2, -2.0, 10.0], [4.0, 4.0, 10.0]).unwrap();
        rot_b.transform(&rot).unwrap();
        assert!(
            flush_contact_points(&rot_a, &rot_b).unwrap().is_empty(),
            "disjoint rotated squares with overlapping AABBs must have no flush contact"
        );

        // Partial overlap where neither centroid lies inside the other face: [0,10]^2 vs [8,18]x[0,10].
        let partial = make_box([8.0, 0.0, 10.0], [10.0, 10.0, 10.0]).unwrap();
        let pts = flush_contact_points(&target, &partial).unwrap();
        assert_eq!(pts.len(), 1, "partial overlap: {pts:?}");
        let [x, y, z] = pts[0];
        assert!(
            (x - 13.0).abs() < 1e-6 && (y - 5.0).abs() < 1e-6 && (z - 10.0).abs() < 1e-6,
            "partial overlap centroid: {pts:?}"
        );

        // Asymmetric cross overlap where neither centroid ((5, 2, 10) vs (2, 5, 10)) nor any
        // vertex of either face lies inside the other: [0,10]x[1,3] vs [1,3]x[0,10] on z = 10
        // (overlap [1,3]^2, area 4 mm^2), exercising the curve-crossing midpoint path directly.
        let bar_x = make_box([0.0, 1.0, 0.0], [10.0, 2.0, 10.0]).unwrap();
        let bar_y = make_box([1.0, 0.0, 10.0], [2.0, 10.0, 10.0]).unwrap();
        let pts = flush_contact_points(&bar_x, &bar_y).unwrap();
        assert_eq!(pts.len(), 1, "cross overlap: {pts:?}");
        let [x, y, z] = pts[0];
        assert!(
            (x - 2.0).abs() < 1e-6 && (y - 5.0).abs() < 1e-6 && (z - 10.0).abs() < 1e-6,
            "cross overlap centroid: {pts:?}"
        );

        // Curved circular face: overlapping cylinder sitting on target top vs disjoint cylinder
        // grazing only at a tangent point (x = 12, R = 2 -> touches x = 10 at (10, 5, 10)).
        let overlap_cyl = crate::make_cylinder([11.0, 5.0, 10.0], 2.0, 5.0).unwrap();
        let pts = flush_contact_points(&target, &overlap_cyl).unwrap();
        assert_eq!(pts.len(), 1, "overlapping cylinder: {pts:?}");
        let [x, y, z] = pts[0];
        assert!(
            (x - 11.0).abs() < 1e-6 && (y - 5.0).abs() < 1e-6 && (z - 10.0).abs() < 1e-6,
            "overlapping cylinder centroid: {pts:?}"
        );
        let tangent_cyl = crate::make_cylinder([12.0, 5.0, 10.0], 2.0, 5.0).unwrap();
        assert!(
            flush_contact_points(&target, &tangent_cyl)
                .unwrap()
                .is_empty(),
            "tangent-only cylinder must have no flush contact"
        );
    }

    #[test]
    fn bodies_touch_along_line_distinguishes_line_from_point_and_gap() {
        let cyl_a = crate::make_cylinder([26.0, 0.0, -30.0], 5.0, 60.0).unwrap();
        // #34911: overlapping by one tolerance (0.00001 mm) over full or partial height,
        // both at x = 26 and at the origin.
        let cyl_one_tol = crate::make_cylinder([35.99999, 0.0, -30.0], 5.0, 60.0).unwrap();
        assert!(bodies_touch_along_line(&cyl_a, &cyl_one_tol, 1e-5).unwrap());

        let cyl_origin = crate::make_cylinder([0.0, 0.0, -30.0], 5.0, 60.0).unwrap();
        let cyl_origin_one_tol = crate::make_cylinder([9.99999, 0.0, -30.0], 5.0, 60.0).unwrap();
        assert!(bodies_touch_along_line(&cyl_origin, &cyl_origin_one_tol, 1e-5).unwrap());

        let cyl_short_tangent = crate::make_cylinder([36.0, 0.0, -10.0], 5.0, 20.0).unwrap();
        assert!(bodies_touch_along_line(&cyl_a, &cyl_short_tangent, 1e-5).unwrap());

        // Tilted short Ø10 discs (2 mm thick, height < radius) with axes along (1, 0, 1)/sqrt(2):
        // world-box span along the axis is [-5, 7], while the true common generator is [0, 2].
        let tilt = crate::affine::rotation(
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            std::f64::consts::FRAC_PI_4,
        )
        .unwrap();
        let disc_a = crate::make_cylinder([0.0, 0.0, 0.0], 5.0, 2.0).unwrap();
        disc_a.transform(&tilt).unwrap();
        let disc_b = crate::make_cylinder([0.0, 10.0, 0.0], 5.0, 2.0).unwrap();
        disc_b.transform(&tilt).unwrap();
        assert!(
            bodies_touch_along_line(&disc_a, &disc_b, 1e-5).unwrap(),
            "tilted short tangent discs must report line contact"
        );

        let tilted_wall = make_box([-10.0, 5.0, -1.0], [20.0, 5.0, 4.0]).unwrap();
        tilted_wall.transform(&tilt).unwrap();
        assert!(
            bodies_touch_along_line(&disc_a, &tilted_wall, 1e-5).unwrap(),
            "tilted short disc resting on a tilted plane must report line contact"
        );

        // Two separate point contacts along the same generator line must NOT read as a line:
        // a planar face on x = 5 with two pointed 45-degree teeth touching the generator (5, 0, z)
        // only at z = 2 and z = 10 (with a recess everywhere in between).
        let cyl_z = crate::make_cylinder([0.0, 0.0, -2.0], 5.0, 16.0).unwrap();
        let make_tooth = |z_tip: f64| {
            let b = make_box([5.0, 0.0, 0.0], [5.0, 2.0, 2.0]).unwrap();
            let rot_x = crate::affine::rotation(
                [5.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                -std::f64::consts::FRAC_PI_4,
            )
            .unwrap();
            b.transform(&rot_x).unwrap();
            let shift = crate::affine::translation([0.0, 0.0, z_tip]).unwrap();
            b.transform(&shift).unwrap();
            b
        };
        let backing = make_box([5.0, 1.0, 0.0], [5.0, 3.0, 12.0]).unwrap();
        let with_first = crate::boolean::boolean(backing, make_tooth(2.0), crate::BooleanOp::Union)
            .unwrap()
            .unwrap();
        let two_teeth =
            crate::boolean::boolean(with_first, make_tooth(10.0), crate::BooleanOp::Union)
                .unwrap()
                .unwrap();
        assert!(
            !bodies_touch_along_line(&cyl_z, &two_teeth, 1e-5).unwrap(),
            "two isolated vertex touches on a generator must not report line contact"
        );

        // End-to-end cylinders touching only at one point z = 30.
        let cyl_end_point = crate::make_cylinder([36.0, 0.0, 30.0], 5.0, 20.0).unwrap();
        assert!(!bodies_touch_along_line(&cyl_a, &cyl_end_point, 1e-5).unwrap());

        // Cylinders separated by more than tolerance.
        let cyl_apart = crate::make_cylinder([36.01, 0.0, -30.0], 5.0, 60.0).unwrap();
        assert!(!bodies_touch_along_line(&cyl_a, &cyl_apart, 1e-5).unwrap());

        // Two tangent spheres meet at a single point, not a line.
        let sphere_a = crate::make_sphere([0.0, 0.0, 0.0], 5.0).unwrap();
        let sphere_b = crate::make_sphere([10.0, 0.0, 0.0], 5.0).unwrap();
        assert!(!bodies_touch_along_line(&sphere_a, &sphere_b, 1e-5).unwrap());

        // Cylinder lying tangent along a planar box face meets along a line.
        let wall = make_box([31.0, -10.0, -20.0], [5.0, 20.0, 40.0]).unwrap();
        assert!(bodies_touch_along_line(&cyl_a, &wall, 1e-5).unwrap());
        assert!(bodies_touch_along_line(&wall, &cyl_a, 1e-5).unwrap());

        // Invalid tolerances are refused cleanly.
        assert!(bodies_touch_along_line(&cyl_a, &cyl_one_tol, 0.0).is_err());
        assert!(bodies_touch_along_line(&cyl_a, &cyl_one_tol, f64::NAN).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
