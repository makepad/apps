
    use solidcore_record::brep::{Frame, Surface};

    use super::*;

    #[test]
    fn competing_floors_cannot_build_walls_from_the_same_edge() {
        for depths in [[0.45, 0.8], [0.8, 0.45]] {
            let mut asm = Assembly::new(1e-5, None);
            let vertex = asm.add_vertex([2.0, 0.0, 0.0]).unwrap();
            let circle = BCurve::Circle { frame: Frame { origin: [0.0; 3], x_axis: [1.0, 0.0, 0.0], y_axis: [0.0, 1.0, 0.0] }, radius: 2.0 };
            let (edge, _) = asm.add_edge(1, circle, [0.0, std::f64::consts::TAU], [vertex; 2]).unwrap();
            let mut shell = Vec::new();
            for (slot, depth) in depths.into_iter().enumerate() {
                let floor = Surface::Plane { origin: [0.0, 0.0, -depth], u_axis: [1.0, 0.0, 0.0], v_axis: [0.0, 1.0, 0.0] };
                let bounds = vec![Bound::Edges(vec![(edge, slot == 0)])];
                let face = asm.add_face(slot as u64 + 2, floor, bounds, Some(0), true).unwrap();
                shell.push((face, true));
            }
            let uses = HashMap::from([(edge, vec![0, 1])]);
            assert!(asm.plan_walls(0, &uses).unwrap().is_some());
            assert!(asm.plan_walls(1, &uses).unwrap().is_some());
            assert_eq!(asm.rebuild_missing_walls(std::slice::from_mut(&mut shell)).unwrap(), (0, 0.0));
            assert_eq!((asm.faces.len(), asm.edges.len(), asm.vertices.len()), (2, 1, 1));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
