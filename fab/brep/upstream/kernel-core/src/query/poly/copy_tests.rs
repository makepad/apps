
    use super::*;
    use crate::geom::attribute::Attribute;

    /// Two triangles sharing an edge, linked radially.
    fn two_triangles(k: &Kernel) -> PolyBrep {
        let mut b = PolyBrep::new(k, 1e-5);
        let r = b.add_region().unwrap();
        let s = b.add_shell(r).unwrap();
        let vs: Vec<_> = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ]
        .iter()
        .map(|p| b.add_vertex(k, Vec3::new(p[0], p[1], p[2]), 1e-5).unwrap())
        .collect();
        let mut edges = Vec::new();
        for tri in [[0, 1, 2], [1, 3, 2]] {
            let f = b.add_face(k, s, 1e-5, None).unwrap();
            let lp = b.start_poly_edge_loop(f).unwrap();
            for j in 0..3 {
                let (a, c) = (vs[tri[j]], vs[tri[(j + 1) % 3]]);
                let (pa, pc) = (b.vertex_point(a).unwrap(), b.vertex_point(c).unwrap());
                edges.push(b.add_poly_edge(k, lp, 1e-5, pa, pc, a).unwrap());
            }
            b.finish_poly_edge_loop(lp).unwrap();
        }
        // edge 1 (1->2) and edge 5 (2->1)
        b.link_radials(&[edges[1], edges[5]]).unwrap();
        b
    }

    #[test]
    fn copy_keeps_the_topology() {
        let k = Kernel::default();
        let mut b = two_triangles(&k);
        let c = b.copy(&k, None).unwrap();
        assert_eq!(c.poly_faces(None).unwrap().len(), 2);
        assert_eq!(c.poly_vertices().len(), 4);
        let edges = c.poly_edges(None).unwrap();
        assert_eq!(edges.len(), 6);
        let l1 = c.edge_links(edges[1]).unwrap();
        assert_eq!(l1.next_radial, edges[5]);
        assert_eq!(c.edge_links(edges[5]).unwrap().next_radial, edges[1]);
        // the source normals were cached by FromPolyBrep
        let f = b.poly_faces(None).unwrap()[0];
        assert!(b.face_max_deviation(f).unwrap() > -1.0);
        assert!(!c.ok_back_ptrs());
    }

    #[test]
    fn copy_takes_the_lasting_attributes() {
        let k = Kernel::default();
        let mut b = two_triangles(&k);
        let mut store = AttributeStore::new();
        let keep = store.insert(Attribute::long(7, 3, Behavior::Copy)).unwrap();
        let temp = store.insert(Attribute::long(8, 4, Behavior::Temp)).unwrap();
        store.add_attribute(ObjectKey(1), keep).unwrap();
        store.add_attribute(ObjectKey(1), temp).unwrap();
        let attrs = PolyCopyAttributes {
            store: &mut store,
            source: ObjectKey(1),
            copy: ObjectKey(2),
        };
        poly_brep_copy(&k, &mut b, Some(attrs)).unwrap();
        assert_eq!(store.attributes(ObjectKey(2)), vec![keep]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
