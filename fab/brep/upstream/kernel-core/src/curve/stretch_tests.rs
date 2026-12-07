
    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    /// Five points 1 apart along x: pivot 0, handle 4.
    fn row() -> Vec<Point3> {
        (0..5).map(|i| p(f64::from(i), 0.0, 0.0)).collect()
    }

    #[test]
    fn the_pivot_stays_the_handle_moves_whole_and_halfway_moves_half() {
        let d = Vec3::new(0.0, 2.0, 0.0);
        let out = stretch_points(&row(), &[0, 1, 2, 3, 4], 0, 4, d, Stretch::Linear, None).unwrap();
        for (i, q) in out.iter().enumerate() {
            let want = p(i as f64, 2.0 * i as f64 / 4.0, 0.0);
            assert!(q.distance(want) < 1e-12, "{i}: {q:?}");
        }
    }

    #[test]
    fn without_falloff_every_picked_point_moves_whole() {
        let d = Vec3::new(1.0, 1.0, 1.0);
        let out = stretch_points(&row(), &[1, 3], 0, 4, d, Stretch::None, None).unwrap();
        assert!(out[1].distance(p(2.0, 1.0, 1.0)) < 1e-12);
        assert!(out[3].distance(p(4.0, 1.0, 1.0)) < 1e-12);
        assert_eq!((out[0], out[2], out[4]), (row()[0], row()[2], row()[4]));
    }

    #[test]
    fn kept_in_a_plane_an_off_plane_drag_stays_in_it() {
        let d = Vec3::new(0.0, 1.0, 3.0);
        let out = stretch_points(
            &row(),
            &[1, 2, 3, 4],
            0,
            4,
            d,
            Stretch::Linear,
            Some(Vec3::new(0.0, 0.0, 2.0)),
        )
        .unwrap();
        assert!(out.iter().all(|q| q.z.abs() < 1e-12), "{out:?}");
        assert!(out[4].distance(p(4.0, 1.0, 0.0)) < 1e-12, "{out:?}");
    }

    #[test]
    fn bad_picks_are_refused() {
        let d = Vec3::new(0.0, 1.0, 0.0);
        assert!(stretch_points(&row(), &[9], 0, 4, d, Stretch::Linear, None).is_err());
        assert!(stretch_points(&row(), &[1], 2, 2, d, Stretch::Linear, None).is_err());
        let same = vec![p(0.0, 0.0, 0.0); 3];
        assert!(stretch_points(&same, &[1], 0, 2, d, Stretch::Linear, None).is_err());
        assert!(stretch_points(&row(), &[1], 0, 4, d, Stretch::Linear, Some(Vec3::ZERO)).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
