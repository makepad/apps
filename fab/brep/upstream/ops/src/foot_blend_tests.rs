
    use solidcore::geom::vector3d::Point3;
    use solidcore::kernel::Kernel;
    use solidcore::query::api_queries::edge_closest_point;

    use super::*;
    use crate::body::make_box;
    use crate::boolean::{boolean, BooleanOp};

    /// A wall standing on a plate, as one body, and its order (the kernel's own lists).
    fn ell() -> (Body, Order) {
        let plate = make_box([0.0, 0.0, 0.0], [20.0, 10.0, 2.0]).unwrap();
        let wall = make_box([0.0, 0.0, 0.0], [2.0, 10.0, 12.0]).unwrap();
        let body = boolean(plate, wall, BooleanOp::Union).unwrap().unwrap();
        let order = {
            let b = body.lock();
            Order {
                split_edges: 0,
                faces: b.face_list().to_vec(),
                edges: b.edge_list().to_vec(),
                vertices: b.vertex_list().to_vec(),
            }
        };
        (body, order)
    }

    /// The index in `order` of the edge through `p`.
    fn edge_at(body: &Body, order: &Order, p: [f64; 3]) -> usize {
        let k = Kernel::default();
        let b = body.lock();
        let p = Point3::new(p[0], p[1], p[2]);
        order
            .edges
            .iter()
            .position(|&e| {
                edge_closest_point(&k, &b, e, p).is_ok_and(|c| c.closest.distance < 1e-9)
            })
            .unwrap()
    }

    /// Along the inside corner of a wall on a plate, a foot blend with 3 mm legs and no sagitta
    /// is the triangular prism under the chord: half of 3 × 3, 10 mm long, so 45 mm³; the body
    /// it was built along is unchanged.
    #[test]
    fn a_chord_foot_blend_in_a_corner_is_the_prism_under_its_chord() {
        let (body, order) = ell();
        let before = body.volume(1e-8).unwrap();
        let corner = edge_at(&body, &order, [2.0, 5.0, 2.0]);
        let bead = foot_blend_body(&body, &order, corner, [3.0, 3.0], 0.0).unwrap();
        let v = bead.volume(1e-8).unwrap();
        assert!((v - 45.0).abs() < 1e-6, "{v}");
        assert!(
            (body.volume(1e-8).unwrap() - before).abs() < 1e-9,
            "the body is only read"
        );
    }

    /// Legs that are not positive numbers, a sagitta that is no number and an index past the
    /// edges are refused before the kernel is asked.
    #[test]
    fn foot_blend_body_refuses_bad_arguments() {
        let (body, order) = ell();
        let corner = edge_at(&body, &order, [2.0, 5.0, 2.0]);
        for (legs, sagitta) in [
            ([0.0, 3.0], 0.0),
            ([3.0, f64::NAN], 0.0),
            ([3.0, 3.0], f64::INFINITY),
        ] {
            assert!(matches!(
                foot_blend_body(&body, &order, corner, legs, sagitta),
                Err(Error::Argument)
            ));
        }
        assert!(matches!(
            foot_blend_body(&body, &order, order.edges.len(), [3.0, 3.0], 0.0),
            Err(Error::Argument)
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
