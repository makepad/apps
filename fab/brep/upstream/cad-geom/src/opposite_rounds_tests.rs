
    use super::{RoundedEdge, Side, rounds_overlap};

    /// The edge x = 40, z = 20 of a 40 x 30 x 20 block, in two pieces that meet at y = 15, and the
    /// edge x = 0, z = 0 across from it. The pieces share one cylinder, so at no radius do their
    /// rounds run into each other. Each still runs into the round of the edge across from it once
    /// both are large enough.
    #[test]
    fn two_pieces_of_one_edge_have_one_round() {
        let side = |normal, at| Side { normal, at };
        let far = [40.0, 30.0, 20.0];
        let sides = [
            side([-1.0, 0.0, 0.0], [0.0; 3]),
            side([0.0, -1.0, 0.0], [0.0; 3]),
            side([0.0, 0.0, -1.0], [0.0; 3]),
            side([1.0, 0.0, 0.0], far),
            side([0.0, 1.0, 0.0], far),
            side([0.0, 0.0, 1.0], far),
        ];
        let mut vertices = vec![[40.0, 15.0, 20.0]];
        for x in [0.0, 40.0] {
            for y in [0.0, 30.0] {
                vertices.extend([[x, y, 0.0], [x, y, 20.0]]);
            }
        }
        let piece = |from: f64, to: f64| RoundedEdge {
            ends: [[40.0, from, 20.0], [40.0, to, 20.0]],
            normals: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        };
        let across = RoundedEdge {
            ends: [[0.0, 0.0, 0.0], [0.0, 30.0, 0.0]],
            normals: [[-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        };
        let overlap = |a: &RoundedEdge, b: &RoundedEdge, r: f64| {
            rounds_overlap(&sides, &vertices, a, b, r, 1e-6)
        };
        let (near, rest) = (piece(0.0, 15.0), piece(15.0, 30.0));
        for r in [0.1, 1.0, 5.0, 19.0, 50.0] {
            assert!(!overlap(&near, &rest, r), "radius {r}");
            assert!(!overlap(&rest, &near, r), "radius {r}");
        }
        assert!(!overlap(&near, &across, 5.0));
        assert!(overlap(&near, &across, 38.0));
        assert!(overlap(&rest, &across, 38.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
