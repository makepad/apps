
    use super::*;
    use crate::boolean::api_brep::boolean_difference;
    use crate::kernel::UpstreamFixes;
    use crate::primitive::api_primitives::{create_box, create_cylinder};
    use crate::query::contact::interiors_disjoint;

    fn kernel() -> Kernel {
        Kernel {
            fixes: UpstreamFixes::all(),
            ..Kernel::default()
        }
    }

    fn make_box(k: &mut Kernel, min: [f64; 3], size: [f64; 3]) -> Brep {
        create_box(
            k,
            Point3::new(min[0], min[1], min[2]),
            size[0],
            size[1],
            size[2],
        )
        .unwrap()
    }

    fn slotted_plate(k: &mut Kernel) -> Brep {
        let outer = make_box(k, [-20.0, -20.0, 0.0], [50.0, 50.0, 10.0]);
        let slot = make_box(k, [0.0, 0.0, -2.0], [10.0, 10.0, 14.0]);
        boolean_difference(k, outer, slot).unwrap()
    }

    fn hollow_cube(k: &mut Kernel, half_outer: f64, half_inner: f64) -> Brep {
        let outer = make_box(
            k,
            [-half_outer, -half_outer, -half_outer],
            [2.0 * half_outer, 2.0 * half_outer, 2.0 * half_outer],
        );
        let inner = make_box(
            k,
            [-half_inner, -half_inner, -half_inner],
            [2.0 * half_inner, 2.0 * half_inner, 2.0 * half_inner],
        );
        boolean_difference(k, outer, inner).unwrap()
    }

    #[test]
    fn flush_tenon_in_slot_with_3e5_vertex_shift_is_certified_disjoint() {
        let mut k = kernel();
        let mut plate = slotted_plate(&mut k);
        let mut tenon = make_box(&mut k, [0.0, 0.0, 3e-5], [10.0, 10.0, 10.0]);
        let v = interiors_disjoint(&k, &mut plate, &mut tenon).unwrap();
        assert_eq!(v, Verdict::Yes);
    }

    #[test]
    fn tenon_penetrating_slot_wall_is_rejected_even_sub_tolerance() {
        let mut k = kernel();
        for depth in [0.5, 3e-5, 5e-6] {
            let mut plate = slotted_plate(&mut k);
            let mut tenon = make_box(&mut k, [-depth, 0.0, 0.0], [10.0, 10.0, 10.0]);
            let v = interiors_disjoint(&k, &mut plate, &mut tenon).unwrap();
            assert_eq!(v, Verdict::No, "depth {depth} must be detected as overlap");
        }
    }

    #[test]
    fn crossing_bars_with_no_vertex_inside_are_rejected() {
        let mut k = kernel();
        let mut a = make_box(&mut k, [-10.0, -2.0, 0.0], [20.0, 4.0, 5.0]);
        let mut b = make_box(&mut k, [-2.0, -10.0, -1.0], [4.0, 20.0, 7.0]);
        let v = interiors_disjoint(&k, &mut a, &mut b).unwrap();
        assert_eq!(v, Verdict::No);
    }

    #[test]
    fn identical_coinciding_boxes_are_rejected() {
        let mut k = kernel();
        let mut a = make_box(&mut k, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let mut b = make_box(&mut k, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let v = interiors_disjoint(&k, &mut a, &mut b).unwrap();
        assert_eq!(v, Verdict::No);
    }

    #[test]
    fn flush_boxes_and_small_gap_boxes_are_certified_disjoint() {
        let mut k = kernel();
        for gap in [0.0, 3e-5] {
            let mut a = make_box(&mut k, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
            let mut b = make_box(&mut k, [10.0 + gap, 0.0, 3e-5], [10.0, 10.0, 10.0]);
            let v = interiors_disjoint(&k, &mut a, &mut b).unwrap();
            assert_eq!(v, Verdict::Yes, "gap {gap}");
        }
    }

    #[test]
    fn curved_overlap_without_separating_plane_is_undecided() {
        let mut k = kernel();
        let mut a = make_box(&mut k, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let mut cyl = create_cylinder(&mut k, Point3::new(0.0, 5.0, 0.0), 2.0, 10.0).unwrap();
        let v = interiors_disjoint(&k, &mut a, &mut cyl).unwrap();
        assert_eq!(v, Verdict::Undecided);
    }

    /// Concentric hollow cubes A (wall 2..4) and B (wall 1..3) have strictly separated
    /// boundaries (1 mm apart) yet overlap in material across 2..3: neither `meets` nor
    /// `interiors_disjoint` may certify them disjoint.
    #[test]
    fn concentric_hollow_cubes_with_separated_boundaries_are_not_disjoint() {
        let mut k = kernel();
        let mut a = hollow_cube(&mut k, 4.0, 2.0);
        let mut b = hollow_cube(&mut k, 3.0, 1.0);
        let contact = crate::query::contact::meets(&k, &mut a, &mut b, 1e-9).unwrap();
        assert_eq!(contact.verdict, Verdict::Yes);
        let disjoint = interiors_disjoint(&k, &mut a, &mut b).unwrap();
        assert_eq!(disjoint, Verdict::No);
    }

    /// Two boxes with a tiny positive penetration (5e-7 mm) must never be certified disjoint.
    #[test]
    fn tiny_slab_penetration_is_not_certified_disjoint() {
        let mut k = kernel();
        let mut a = make_box(&mut k, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let mut b = make_box(&mut k, [10.0 - 5e-7, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let v = interiors_disjoint(&k, &mut a, &mut b).unwrap();
        assert_ne!(v, Verdict::Yes);
    }

    /// Exceeding the segment-pair budget in `polygons_2d_interiors_overlap` returns `Ok(None)`
    /// rather than deciding from incomplete events.
    #[test]
    fn polygon_overlap_budget_exhaustion_returns_none() {
        let k = kernel();
        let ring = |n: usize, r: f64, ox: f64| -> Vec<Vec<[f64; 2]>> {
            let pts = (0..n)
                .map(|i| {
                    let ang = std::f64::consts::TAU * (i as f64) / (n as f64);
                    [ox + r * det::cos(ang), r * det::sin(ang)]
                })
                .collect();
            vec![pts]
        };
        let a = ring(300, 1.0, 0.0);
        let b = ring(300, 1.0, 5.0);
        // 300 * 300 = 90_000 > MAX_SEG_PAIRS (65_536)
        let res = polygons_2d_interiors_overlap(&k, &a, &b, 1e-9).unwrap();
        assert_eq!(res, None);
    }

    /// An 18 mm tenon flush inside an 18 mm square window of a plate that also has circular
    /// bolt holes outside the overlap region is certified disjoint, while a 0.05 mm wall
    /// penetration is rejected as `Verdict::No`.
    #[test]
    fn flush_tenon_in_window_of_plate_with_bolt_holes_is_certified_disjoint() {
        let mut k = kernel();
        let make_plate = |k: &mut Kernel| {
            let outer = make_box(k, [-40.0, -40.0, 0.0], [100.0, 100.0, 12.0]);
            let window = make_box(k, [0.0, 0.0, -2.0], [18.0, 18.0, 16.0]);
            let with_window = boolean_difference(k, outer, window).unwrap();
            let hole1 = create_cylinder(k, Point3::new(-20.0, 9.0, -2.0), 3.0, 16.0).unwrap();
            let with_h1 = boolean_difference(k, with_window, hole1).unwrap();
            let hole2 = create_cylinder(k, Point3::new(38.0, 9.0, -2.0), 3.0, 16.0).unwrap();
            boolean_difference(k, with_h1, hole2).unwrap()
        };

        let mut plate = make_plate(&mut k);
        let mut tenon = make_box(&mut k, [0.0, 0.0, 3e-5], [18.0, 18.0, 12.0]);
        assert_eq!(
            interiors_disjoint(&k, &mut plate, &mut tenon).unwrap(),
            Verdict::Yes
        );

        let mut plate = make_plate(&mut k);
        let mut penetrating = make_box(&mut k, [-0.05, 0.0, 0.0], [18.0, 18.0, 12.0]);
        assert_eq!(
            interiors_disjoint(&k, &mut plate, &mut penetrating).unwrap(),
            Verdict::No
        );
    }

    /// A spacer rotated 180 degrees with a through bolt hole flush against a side plate with
    /// a matching hole is certified disjoint by exact analytic half-space separation, while a
    /// sub-micron or 0.05 mm penetration is never certified disjoint.
    #[test]
    fn flush_plates_with_holes_on_contact_face_and_180_rotation_certify_disjoint() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::topology::brep::p5::transform;

        let mut k = kernel();
        let make_drilled_block = |k: &mut Kernel, z0: f64, height: f64| {
            let block = make_box(k, [-20.0, -20.0, z0], [40.0, 40.0, height]);
            let bore =
                create_cylinder(k, Point3::new(0.0, 0.0, z0 - 2.0), 3.0, height + 4.0).unwrap();
            boolean_difference(k, block, bore).unwrap()
        };

        let mut plate = make_drilled_block(&mut k, 0.0, 10.0);
        let mut spacer = make_drilled_block(&mut k, 10.0, 5.0);
        // Rotate spacer 180 degrees around Z using sin(pi)/cos(pi) to exercise transform rounding.
        let (s, c) = det::sin_cos(std::f64::consts::PI);
        let rot_180 = Axis2Placement::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(c, s, 0.0),
            Vec3::new(-s, c, 0.0),
        );
        transform(&mut k, &mut spacer, &rot_180, None, false).unwrap();
        assert_eq!(
            interiors_disjoint(&k, &mut plate, &mut spacer).unwrap(),
            Verdict::Yes
        );

        for depth in [5e-7, 0.05] {
            let mut plate = make_drilled_block(&mut k, 0.0, 10.0);
            let mut pen = make_drilled_block(&mut k, 10.0 - depth, 5.0);
            assert_ne!(
                interiors_disjoint(&k, &mut plate, &mut pen).unwrap(),
                Verdict::Yes,
                "penetration {depth} must never be certified disjoint"
            );
        }
    }

    /// A dowel pin seated flush inside a matching cylindrical bore is certified disjoint by
    /// exact coaxial-cylinder separation, while radial interference, eccentricity, or a blind
    /// bore floor penetration is never certified disjoint.
    #[test]
    fn coaxial_dowel_pin_in_matching_bore_certifies_disjoint_and_rejects_interference() {
        let mut k = kernel();
        let make_bored_plate = |k: &mut Kernel| {
            let block = make_box(k, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
            let bore = create_cylinder(k, Point3::new(0.0, 0.0, -2.0), 3.0, 14.0).unwrap();
            let with_bore = boolean_difference(k, block, bore).unwrap();
            let other_hole = create_cylinder(k, Point3::new(12.0, 0.0, -2.0), 2.0, 14.0).unwrap();
            boolean_difference(k, with_bore, other_hole).unwrap()
        };

        // Flush dowel pin (r = 3) in matching bore (r = 3).
        let mut plate = make_bored_plate(&mut k);
        let mut pin = create_cylinder(&mut k, Point3::new(0.0, 0.0, -5.0), 3.0, 20.0).unwrap();
        assert_eq!(
            interiors_disjoint(&k, &mut plate, &mut pin).unwrap(),
            Verdict::Yes
        );

        // Oversized pin (r = 3.01) -> real radial interference.
        let mut plate = make_bored_plate(&mut k);
        let mut oversize =
            create_cylinder(&mut k, Point3::new(0.0, 0.0, -5.0), 3.01, 20.0).unwrap();
        assert_ne!(
            interiors_disjoint(&k, &mut plate, &mut oversize).unwrap(),
            Verdict::Yes
        );

        // Eccentric pin (5e-4 mm off axis) -> real crescent overlap.
        let mut plate = make_bored_plate(&mut k);
        let mut eccentric =
            create_cylinder(&mut k, Point3::new(5e-4, 0.0, -5.0), 3.0, 20.0).unwrap();
        assert_ne!(
            interiors_disjoint(&k, &mut plate, &mut eccentric).unwrap(),
            Verdict::Yes
        );

        // Dowel pin tangent to a planar side plate (x = 10, pin centered at x = 13, r = 3).
        let mut side = make_box(&mut k, [0.0, -20.0, 0.0], [10.0, 40.0, 10.0]);
        let mut tangent_pin =
            create_cylinder(&mut k, Point3::new(13.0, 0.0, -2.0), 3.0, 14.0).unwrap();
        assert_eq!(
            interiors_disjoint(&k, &mut side, &mut tangent_pin).unwrap(),
            Verdict::Yes
        );

        // Dowel pin penetrating the side plate by 1e-4 mm must never be certified disjoint.
        let mut side = make_box(&mut k, [0.0, -20.0, 0.0], [10.0, 40.0, 10.0]);
        let mut biting_pin =
            create_cylinder(&mut k, Point3::new(13.0 - 1e-4, 0.0, -2.0), 3.0, 14.0).unwrap();
        assert_ne!(
            interiors_disjoint(&k, &mut side, &mut biting_pin).unwrap(),
            Verdict::Yes
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
