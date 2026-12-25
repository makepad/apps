
    use super::*;

    #[test]
    fn an_arc_is_bounded_by_its_extent_not_by_its_three_points() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let [a, m, b] = arc_three_points(Vec3::new(0.0, 0.0, 5.0), 10.0, 0.0, 270.0, up);
        assert!(is_arc(a, m, b));
        let (lo, hi) = xy_bounds(&arc_extremes(a, m, b)).unwrap_or_default();
        for (got, want) in [(lo[0], -10.0), (lo[1], -10.0), (hi[0], 10.0), (hi[1], 10.0)] {
            assert!((got - want).abs() < 1e-9, "{lo:?} {hi:?}");
        }
        // The three points alone give a narrower box.
        let (plo, phi) = xy_bounds(&[a, m, b]).unwrap_or_default();
        assert!(phi[0] - plo[0] < 19.0);
        // A quarter arc has no extreme inside it beyond its ends.
        let [a, m, b] = arc_three_points(Vec3::new(0.0, 0.0, 0.0), 10.0, 10.0, 80.0, up);
        let (lo, hi) = xy_bounds(&arc_extremes(a, m, b)).unwrap_or_default();
        assert!(hi[1] < 10.0 && lo[0] > 0.0, "{lo:?} {hi:?}");
    }

    #[test]
    fn a_nearly_straight_run_is_not_an_arc_and_a_full_turn_is_two_halves() {
        // 100 mm with a bulge of 1e-8: a radius of about 2.5e9, outside what a sketch accepts.
        let up = Vec3::new(0.0, 0.0, 1.0);
        let (a, b) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 0.0, 0.0));
        let m = bulge_midpoint(a, b, 1e-8, up).unwrap_or(a);
        assert!(!is_arc(a, m, b), "{m:?}");
        let m = bulge_midpoint(a, b, 0.5, up).unwrap_or(a);
        assert!(is_arc(a, m, b));
        // 0 to 360, equal angles and a CIRCLE (0, 0) are all full turns; 0 to 359 is one arc.
        let c = Vec3::new(1.0, 2.0, 3.0);
        for (from, to) in [(0.0, 360.0), (30.0, 30.0), (0.0, 0.0)] {
            let halves = dxf_arc_pieces(c, 5.0, from, to, up);
            assert_eq!(halves.len(), 2, "{from} {to}");
            assert!(halves.iter().all(|[s, m, e]| is_arc(*s, *m, *e)));
        }
        assert_eq!(dxf_arc_pieces(c, 5.0, 0.0, 359.0, up).len(), 1);
    }

    #[test]
    fn three_collinear_or_equal_points_are_not_an_arc() {
        let (a, b) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0));
        assert!(!is_arc(a, Vec3::new(1.0, 0.0, 0.0), b));
        assert!(!is_arc(a, a, b));
        assert!(is_arc(a, Vec3::new(1.0, 1.0, 0.0), b));
    }

    #[test]
    fn the_default_extrusion_leaves_a_point_and_a_flipped_one_mirrors_it() {
        let p = Vec3::new(1.0, 2.0, 5.0);
        assert_eq!(ocs_to_world(p, Vec3::new(0.0, 0.0, 1.0)), p);
        let w = ocs_to_world(p, Vec3::new(0.0, 0.0, -1.0));
        assert!(
            (w.x + 1.0).abs() < 1e-12 && (w.y - 2.0).abs() < 1e-12 && (w.z + 5.0).abs() < 1e-12,
            "{w:?}"
        );
        assert_eq!(
            ocs_to_world(p, Vec3::new(0.0, 0.0, 0.0)),
            p,
            "no direction is the default"
        );
    }

    #[test]
    fn a_sideways_extrusion_uses_world_z_for_the_x_axis() {
        // Normal along +X: the arbitrary axis algorithm gives Ax = Z x N = (0, 1, 0), Ay = N x Ax = (0, 0, 1).
        let w = ocs_to_world(Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 0.0, 0.0));
        assert!(
            (w.x - 3.0).abs() < 1e-12 && (w.y - 1.0).abs() < 1e-12 && (w.z - 2.0).abs() < 1e-12,
            "{w:?}"
        );
    }

    #[test]
    fn an_arc_and_a_bulge_give_their_middle_points() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        // Quarter circle of radius 2 about (1, 1, 5), from 0 to 90 degrees.
        let [a, m, b] = arc_three_points(Vec3::new(1.0, 1.0, 5.0), 2.0, 0.0, 90.0, up);
        let r2 = 2.0f64.sqrt();
        assert!(
            (a.x - 3.0).abs() < 1e-9 && (a.y - 1.0).abs() < 1e-9 && (a.z - 5.0).abs() < 1e-12,
            "{a:?}"
        );
        assert!(
            (m.x - (1.0 + r2)).abs() < 1e-9 && (m.y - (1.0 + r2)).abs() < 1e-9,
            "{m:?}"
        );
        assert!(
            (b.x - 1.0).abs() < 1e-9 && (b.y - 3.0).abs() < 1e-9,
            "{b:?}"
        );
        // An end angle below the start sweeps through zero: 270 to 90 goes through 0.
        let [_, m, _] = arc_three_points(Vec3::new(0.0, 0.0, 0.0), 1.0, 270.0, 90.0, up);
        assert!((m.x - 1.0).abs() < 1e-9 && m.y.abs() < 1e-9, "{m:?}");
        // A semicircle (bulge 1) from (0,0) to (2,0) counter-clockwise passes below the chord.
        let m =
            bulge_midpoint(Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), 1.0, up).unwrap();
        assert!(
            (m.x - 1.0).abs() < 1e-9 && (m.y + 1.0).abs() < 1e-9,
            "{m:?}"
        );
        assert!(
            bulge_midpoint(Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0), 1.0, up).is_none()
        );
    }

    #[test]
    fn points_are_scaled_boxed_and_placed_about_a_pivot() {
        let mut pts = vec![Vec3::new(100.0, 0.0, 1.0), Vec3::new(110.0, 4.0, 3.0)];
        assert_eq!(xy_bounds(&pts), Some(([100.0, 0.0], [110.0, 4.0])));
        place_points(&mut pts, [105.0, 2.0, 0.0], 2.0, 0.0, [0.0, 0.0, 0.0]);
        assert_eq!(
            pts,
            vec![Vec3::new(-10.0, -4.0, 2.0), Vec3::new(10.0, 4.0, 6.0)]
        );
        scale_points(&mut pts, 0.5);
        assert_eq!(
            pts,
            vec![Vec3::new(-5.0, -2.0, 1.0), Vec3::new(5.0, 2.0, 3.0)]
        );
        assert_eq!(xy_bounds(&Vec::<Vec3>::new()), None);
        assert_eq!(bounds(&Vec::<Vec3>::new()), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
