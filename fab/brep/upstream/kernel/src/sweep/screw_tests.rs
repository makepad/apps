
    use super::*;

    /// A square section off the axis, with the screw's origin off zero (so `o + (p - o)` is not
    /// `p` in floating point for some of its corners).
    fn screw_off_zero() -> (Screw, Vec<Point3>) {
        let o = Point3::new(0.1, 0.7, 0.3);
        let m = screw_of(o, Vec3::new(0.0, 0.0, 1.0), 1.5, 2.0, 1e-4).unwrap();
        let corners = vec![
            Point3::new(5.3, 0.7, 0.1),
            Point3::new(6.1, 0.7, 0.1),
            Point3::new(6.1, 0.7, 0.9),
            Point3::new(5.3, 0.7, 0.9),
        ];
        (m, corners)
    }

    #[test]
    fn the_start_cap_and_the_walls_first_station_are_the_same_points() {
        let k = Kernel::default();
        let (mut m, corners) = screw_off_zero();
        // Some corner must be one where o + (p - o) is not p, or the test proves nothing.
        assert!(corners.iter().any(|&p| m.o + (p - m.o) != p));
        for law in [None, Some(0.25)] {
            if let Some(offset) = law {
                m.e = Vec3::new(1.0, 0.0, 0.0);
                m.angles = vec![0.0];
                m.offsets = vec![offset];
            }
            let st = Stations::new(0.0, 1.0, 4);
            let cap = m.placement(0.0);
            for &p in &corners {
                let first = path(&m, p, &st).first().copied().unwrap();
                assert_eq!(first, p + m.shift(0.0), "the wall's first station");
                let mut edge = Curve::from(
                    Line::create_line_segment(3, p, p + Vec3::new(0.0, 0.0, 1.0), None).unwrap(),
                );
                edge.transform(&k, &cap, None).unwrap();
                assert_eq!(edge.ends(&k).unwrap().start, first, "the start cap's point");
            }
        }
    }

    #[test]
    fn the_end_cap_and_the_walls_last_station_are_the_same_points() {
        let k = Kernel::default();
        let (mut m, corners) = screw_off_zero();
        // Some corner must be one where the motion's own formula is not the cap's, or the
        // test proves nothing.
        let end = m.placement(m.total);
        let formula = |m: &Screw, p: Point3| {
            m.o + m.turn(p - m.o + m.shift(m.total), m.total) + m.k * m.lift(m.total)
        };
        assert!(corners
            .iter()
            .any(|&p| formula(&m, p) != end.transform_point(p)));
        for law in [None, Some(0.25)] {
            if let Some(offset) = law {
                m.e = Vec3::new(1.0, 0.0, 0.0);
                m.angles = vec![0.0, m.total];
                m.offsets = vec![0.0, offset];
            }
            let st = Stations::new(0.5 * m.total, m.total, 4);
            let cap = m.placement(m.total);
            for &p in &corners {
                let last = path(&m, p, &st).last().copied().unwrap();
                let mut edge = Curve::from(
                    Line::create_line_segment(3, p, p + Vec3::new(0.0, 0.0, 1.0), None).unwrap(),
                );
                edge.transform(&k, &cap, None).unwrap();
                assert_eq!(edge.ends(&k).unwrap().start, last, "the end cap's point");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
