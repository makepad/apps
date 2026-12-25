
    use super::{point_segment_distance, polyline_fraction_at, polyline_point_at, segment_side};
    use crate::Aabb2;
    use crate::vec_geom::Vec3Geom;
    use cad_values::{Vec2, Vec3};

    /// #38663: how far a point is from a segment and on which side of it, and the distance to a
    /// box that tells a run of segments is farther off.
    #[test]
    fn a_point_beside_a_segment_has_a_distance_and_a_side() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
        for (p, distance, side) in [
            (Vec2::new(4.0, 3.0), 3.0, 1.0),
            (Vec2::new(4.0, -3.0), 3.0, -1.0),
            (Vec2::new(13.0, 4.0), 5.0, 1.0),
            (Vec2::new(-3.0, -4.0), 5.0, -1.0),
            (Vec2::new(12.0, 0.0), 2.0, 1.0),
        ] {
            assert!((point_segment_distance(p, a, b) - distance).abs() < 1e-12);
            assert!((segment_side(p, a, b) - side).abs() < 1e-12);
            let mut bounds = Aabb2::EMPTY;
            assert_eq!(bounds.distance2_to(p), f64::INFINITY);
            bounds.add(a);
            bounds.add(b);
            assert!((bounds.distance2_to(p) - distance * distance).abs() < 1e-12);
        }
        assert!((point_segment_distance(Vec2::new(3.0, 4.0), a, a) - 5.0).abs() < 1e-12);
    }

    /// A drawing leader on an edge's polyline (#22195): the fraction of its length nearest a
    /// picked point, and the point a fraction along it, are each other's inverse and measure by
    /// length.
    #[test]
    fn polyline_fraction_and_point_measure_by_length() {
        let line = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(10.0, 30.0, 0.0),
        ];
        let f = polyline_fraction_at(&line, Vec3::new(12.0, 10.0, 5.0)).unwrap();
        assert!((f - 0.5).abs() < 1e-12, "{f}");
        let p = polyline_point_at(&line, f).unwrap();
        assert!(p.dist(Vec3::new(10.0, 10.0, 0.0)) < 1e-12, "{p:?}");
        assert_eq!(
            polyline_fraction_at(&line, Vec3::new(-5.0, 1.0, 0.0)),
            Some(0.0)
        );
        assert_eq!(polyline_point_at(&line, 2.0), Some(line[2]));
        let still = [Vec3::new(1.0, 1.0, 1.0); 2];
        assert_eq!(polyline_fraction_at(&still, Vec3::new(0.0, 0.0, 0.0)), None);
        assert_eq!(polyline_point_at(&still, 0.5), None);
        assert_eq!(polyline_point_at(&line, f64::NAN), None);
    }

    /// #33928: a point between two samples' planes is read linearly between them; one before
    /// the first plane, or past the last, has no stop.
    #[test]
    fn a_point_between_two_stations_stops_between_them() {
        let line: Vec<Vec3> = (0..=10)
            .map(|k| Vec3::new(f64::from(k) * 10.0, 0.0, 0.0))
            .collect();
        let tangents = vec![Vec3::new(1.0, 0.0, 0.0); line.len()];
        let (total, stop, reached) =
            super::polyline_stop_between(&line, &tangents, 10, Vec3::new(99.9, 5.0, 0.0));
        assert!((total - 100.0).abs() < 1e-12 && (reached - 90.0).abs() < 1e-12);
        assert!(stop.is_some_and(|s| (s - 99.9).abs() < 1e-9), "{stop:?}");
        assert_eq!(
            super::polyline_stop_between(&line, &tangents, 10, Vec3::new(85.0, 0.0, 0.0)).1,
            None
        );
        assert_eq!(
            super::polyline_stop_between(&line, &tangents, 0, Vec3::new(5.0, 0.0, 0.0)),
            (100.0, None, 0.0)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
