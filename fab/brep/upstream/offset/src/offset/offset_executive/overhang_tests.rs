
    use super::*;

    /// The segment from (0, 0, 0) to (1, 1, 0), by its two ends as a line's hull points, lies
    /// on the plane x = y, square to the XY plane at 45 degrees: its axis-aligned box would
    /// reach (1, 0, 0), 1/sqrt(2) off that plane, but its ends are on it. Moved 0.001 off the
    /// plane it is off by 0.001, outside a tolerance of 1e-6 and inside one of 0.01.
    #[test]
    fn a_line_on_an_oblique_plane_is_on_it_by_its_ends() {
        let n = Vec3::new(1.0, -1.0, 0.0) * std::f64::consts::FRAC_1_SQRT_2;
        let on = Point3::new(0.0, 0.0, 0.0);
        let ends = [
            (Point3::new(0.0, 0.0, 0.0), 0.0),
            (Point3::new(1.0, 1.0, 0.0), 0.0),
        ];
        assert!(points_on_plane(&ends, on, n, 1e-6));
        let off = n * 0.001;
        let moved = ends.map(|(p, e)| (p + off, e));
        assert!(!points_on_plane(&moved, on, n, 1e-6));
        assert!(points_on_plane(&moved, on, n, 0.01));
        // a point's own error counts along the normal
        assert!(!points_on_plane(
            &[(Point3::new(0.5, 0.5, 0.0), 1e-6)],
            on,
            n,
            1e-6
        ));
        // a NaN is off the plane
        assert!(!points_on_plane(
            &[(Point3::new(f64::NAN, 0.0, 0.0), 0.0)],
            on,
            n,
            1.0
        ));
    }

    /// The pyramid on the square of side 2 centred at the origin, its apex 1 above the centre:
    /// the slant edge from the base corner (1, -1, 0) to the apex (0, 0, 1) lies on its side
    /// face's plane x + z = 1, of normal (1, 0, 1)/sqrt(2). The edge's axis-aligned box reaches
    /// (0, -1, 0), off that plane by |0 + 0 - 1|/sqrt(2) = 0.707, so the edge is on the plane by
    /// its line's ends, not by its box. The plane moved 0.001 along its normal misses it.
    #[test]
    fn a_pyramids_slant_edge_is_on_its_side_faces_plane() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_pyramid(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            2.0,
            1.0,
        )
        .unwrap();
        let (foot, apex) = (Point3::new(1.0, -1.0, 0.0), Point3::new(0.0, 0.0, 1.0));
        let at = |v: Option<VertexId>| v.map(|v| b.vertex(v).unwrap().point);
        let near = |p: Option<Point3>, q: Point3| p.is_some_and(|p| (p - q).length() < 1e-9);
        let slant = b
            .edges()
            .ids()
            .find(|&e| {
                let s = at(edge::start_vertex(&b, e).unwrap());
                let t = at(edge::end_vertex(&b, e).unwrap());
                (near(s, foot) && near(t, apex)) || (near(s, apex) && near(t, foot))
            })
            .unwrap();
        let n = Vec3::new(1.0, 0.0, 1.0) * std::f64::consts::FRAC_1_SQRT_2;
        assert!(edge_on_plane(&k, &b, slant, apex, n, 1e-6).unwrap());
        assert!(!edge_on_plane(&k, &b, slant, apex + n * 0.001, n, 1e-6).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
