
    use super::*;

    /// An operation's history over one operand, its one edge made from `origins`.
    fn joining(origins: Vec<EdgeOrigin>) -> History {
        History {
            operands: 1,
            faces: Vec::new(),
            edges: vec![EdgeProv {
                faces: Vec::new(),
                origins,
            }],
        }
    }

    /// A blend of that edge: one face from it.
    fn blend_of_edge_0() -> History {
        History {
            operands: 1,
            faces: vec![FaceProv {
                origins: vec![FaceOrigin::Edge {
                    operand: 0,
                    edge: 0,
                }],
                change: Change::Generated,
            }],
            edges: Vec::new(),
        }
    }

    #[test]
    fn a_blend_of_an_edge_joined_from_pieces_is_a_blend_of_each_piece() {
        let pieces = vec![
            EdgeOrigin::Edge {
                operand: 0,
                edge: 2,
            },
            EdgeOrigin::Edge {
                operand: 0,
                edge: 4,
            },
        ];
        let composed = blend_of_edge_0().substituted(0, &joining(pieces)).unwrap();
        assert_eq!(
            composed.faces[0].origins,
            vec![
                FaceOrigin::Edge {
                    operand: 0,
                    edge: 2
                },
                FaceOrigin::Edge {
                    operand: 0,
                    edge: 4
                },
            ]
        );
        // an edge the inner operation made from nothing still has no lineage to blend
        assert!(
            blend_of_edge_0()
                .substituted(0, &joining(Vec::new()))
                .is_err()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
