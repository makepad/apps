
    use super::*;

    fn plane(face: usize, n: [f64; 3], d: f64) -> FacePlane {
        FacePlane {
            face,
            n: Vec3::new(n[0], n[1], n[2]),
            d,
        }
    }

    /// A chamfer along the top front edge of a 10-unit cube, 1 unit each way: the corner is the
    /// cube's edge, on the chamfer's outward side, so the wedge is added and is the gap.
    #[test]
    fn a_chamfer_on_a_block_edge_is_a_wedge_added() {
        let p = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let edges = [
            (p(0.0, 0.0, 9.0), p(10.0, 0.0, 9.0)),
            (p(0.0, 1.0, 10.0), p(10.0, 1.0, 10.0)),
        ];
        let n = Vec3::new(0.0, -1.0, 1.0) * std::f64::consts::FRAC_1_SQRT_2;
        let planes = [
            plane(0, [0.0, -1.0, 0.0], 0.0),
            plane(1, [0.0, 0.0, 1.0], 10.0),
            plane(2, [-1.0, 0.0, 0.0], 0.0),
            plane(3, [1.0, 0.0, 0.0], 10.0),
        ];
        let w = wedge(edges, GapFace::Plane { n }, &planes, 1e-9).unwrap();
        assert!(w.add);
        assert_eq!(w.faces, vec![Some(0), Some(1), Some(2), Some(3), None]);
        assert_eq!(w.segment, None);
        // the wedge holds the cube's edge and not the chamfer's far side
        let inside = |q: Vec3| w.sides.iter().all(|(n, d)| n.dot(q) <= d + 1e-12);
        assert!(inside(p(5.0, 0.0, 10.0)));
        assert!(inside(p(5.0, 0.25, 9.75)));
        assert!(!inside(p(5.0, 1.0, 9.0)));
    }

    /// Two straight edges that are not parallel are no gap between walls.
    #[test]
    fn edges_not_parallel_are_no_wedge() {
        let p = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let edges = [
            (p(0.0, 0.0, 9.0), p(10.0, 0.0, 9.0)),
            (p(0.0, 1.0, 10.0), p(10.0, 2.0, 10.0)),
        ];
        let n = Vec3::new(0.0, -1.0, 1.0);
        assert_eq!(wedge(edges, GapFace::Plane { n }, &[], 1e-9), None);
        assert_eq!(wedge(edges, GapFace::Plane { n }, &[], f64::NAN), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
