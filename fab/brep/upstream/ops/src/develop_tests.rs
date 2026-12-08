
    #![allow(clippy::unwrap_used)]
    use super::*;
    use solidcore::eval::{Curve, Surface as KSurface};

    /// A folded face that lists an edge twice is refused, not written with the edge twice.
    #[test]
    fn a_folded_face_listing_an_edge_twice_is_refused() {
        let edge = |a: u32, b: u32| kfold::FoldedEdge {
            curve: Curve::Line {
                start: [0.0, 0.0, 0.0],
                end: [1.0, 0.0, 0.0],
            },
            interval: [0.0, 1.0],
            vertices: [a, b],
            forward: true,
            bound: 0.0,
        };
        let face = |loops: Vec<Vec<u32>>| kfold::FoldedFace {
            surface: KSurface::Plane {
                origin: [0.0, 0.0, 0.0],
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [0.0, 1.0, 0.0],
            },
            domain: [[0.0, 1.0], [0.0, 1.0]],
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            edges: vec![edge(0, 1), edge(1, 0)],
            loops,
            forward: true,
        };
        assert_eq!(canonical(face(vec![vec![0, 1]])).unwrap().edges.len(), 2);
        assert_eq!(
            canonical(face(vec![vec![0, 1, 0]])).unwrap_err(),
            Error::Exception
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
