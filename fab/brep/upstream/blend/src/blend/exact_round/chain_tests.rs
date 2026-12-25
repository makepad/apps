
    use super::*;

    fn line(start: V3, end: V3) -> Curve {
        Curve::Line { start, end }
    }

    /// A round along a 10 mm line reaching 1 mm: an edge 5 mm away leaves the body clear, and
    /// so does a face 3 mm under the line; a face 0.5 mm under it, whose own edges (not given:
    /// a slot's ceiling whose walls run far to either side) stay out of reach, does not.
    #[test]
    fn a_face_within_reach_with_its_edges_out_of_it_is_not_clear() {
        let rounded = line([0.0; 3], [10.0, 0.0, 0.0]);
        let far = line([0.0, 5.0, 0.0], [10.0, 5.0, 0.0]);
        let edges = [
            EdgeShape {
                curve: &rounded,
                form: None,
                interval: [0.0, 1.0],
                vertices: [0, 1],
            },
            EdgeShape {
                curve: &far,
                form: None,
                interval: [0.0, 1.0],
                vertices: [2, 3],
            },
        ];
        let under = |depth: f64| Surface::Plane {
            origin: [-2.0, -3.0, -depth],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
        };
        let face = |s| FaceShape {
            surface: s,
            net: None,
            domain: [[0.0, 14.0], [0.0, 6.0]],
            vertices: vec![4, 5, 6, 7],
        };
        let reach = [(0, 1.0)];
        assert!(clear_of_the_rest(&edges, &[], &reach, 1e-7));
        let deep = under(3.0);
        assert!(clear_of_the_rest(&edges, &[face(&deep)], &reach, 1e-7));
        let shallow = under(0.5);
        assert!(!clear_of_the_rest(&edges, &[face(&shallow)], &reach, 1e-7));
        // a face at a rounded edge's vertex is the round's own (its cap, its sides)
        let mut own = face(&shallow);
        own.vertices.push(1);
        assert!(clear_of_the_rest(&edges, &[own], &reach, 1e-7));
    }

    /// Knots out of order are no spline: no point, not a panic.
    #[test]
    fn a_spline_on_knots_out_of_order_has_no_point() {
        let h = [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]];
        assert!(spline_at(&[1.0, 1.0, 0.0, 0.0], &h, 0.5).is_none());
        assert!(spline_at(&[0.0, 0.0, 1.0, 1.0], &h, 0.5).is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
