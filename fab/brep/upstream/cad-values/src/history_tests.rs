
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

    /// `outer` composed with `inners`, one per operand, by one [`History::substitute`] per
    /// operand, last first.
    fn per_operand(mut outer: History, inners: &[&History]) -> Option<History> {
        for (k, inner) in inners.iter().enumerate().rev() {
            outer.substitute(k, inner).ok()?;
        }
        Some(outer)
    }

    /// `outer` composed by [`History::substitute_all`], checked against [`per_operand`], and
    /// left as it was where it fails.
    fn same(outer: &History, inners: &[&History]) -> Option<History> {
        let mut all = outer.clone();
        let composed = if all.substitute_all(inners).is_ok() {
            Some(all)
        } else {
            assert_eq!(&all, outer);
            None
        };
        assert_eq!(
            composed,
            per_operand(outer.clone(), inners),
            "{outer:?} over {inners:?}"
        );
        composed
    }

    /// A small xorshift: the same histories on every run.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n.max(1) as u64) as usize
        }

        /// An operand of `count`, now and then one past them.
        fn operand(&mut self, count: usize) -> usize {
            if count == 0 || self.below(20) == 0 {
                count + self.below(2)
            } else {
                self.below(count)
            }
        }
    }

    /// A face origin on operands with `counts` (faces, edges), now and then past its operand's.
    fn origin(rng: &mut Rng, counts: &[(usize, usize)]) -> FaceOrigin {
        let k = rng.operand(counts.len());
        let (faces, edges) = counts.get(k).copied().unwrap_or((2, 2));
        let past = rng.below(20) == 0;
        let (kind, r) = (rng.below(10), rng.below(1 << 20));
        let at = |n: usize| if past { n } else { r % n.max(1) };
        match kind {
            0 => FaceOrigin::Profile { segment: r % 3 },
            1 => FaceOrigin::Cap { end: r % 2 == 1 },
            2 => FaceOrigin::Edge {
                operand: k,
                edge: at(edges),
            },
            3 => FaceOrigin::Offset {
                operand: k,
                face: at(faces),
            },
            _ => FaceOrigin::Face {
                operand: k,
                face: at(faces),
            },
        }
    }

    /// A history of `faces` faces and `edges` edges over operands with `counts`: any changes,
    /// repeated origins, meetings in any order.
    fn random(rng: &mut Rng, counts: &[(usize, usize)], faces: usize, edges: usize) -> History {
        const CHANGES: [Change; 5] = [
            Change::Kept,
            Change::Modified,
            Change::Split,
            Change::Merged,
            Change::Generated,
        ];
        let faces: Vec<FaceProv> = (0..faces)
            .map(|_| {
                let origins = (0..rng.below(4)).map(|_| origin(rng, counts)).collect();
                FaceProv {
                    origins,
                    change: CHANGES[rng.below(5)],
                }
            })
            .collect();
        let side = |rng: &mut Rng| {
            Side::new(
                (0..=rng.below(2))
                    .map(|_| origin(rng, counts))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        };
        let edges = (0..edges)
            .map(|_| {
                let origins = (0..rng.below(3))
                    .map(|_| {
                        if rng.below(2) == 0 {
                            let operand = rng.operand(counts.len());
                            let edge = rng.below(counts.get(operand).map_or(2, |c| c.1));
                            EdgeOrigin::Edge { operand, edge }
                        } else {
                            EdgeOrigin::Meet {
                                a: side(rng),
                                b: side(rng),
                            }
                        }
                    })
                    .collect();
                EdgeProv {
                    faces: vec![rng.below(faces.len()), rng.below(faces.len())],
                    origins,
                }
            })
            .collect();
        History {
            operands: counts.len(),
            faces,
            edges,
        }
    }

    #[test]
    fn every_operand_in_one_pass_composes_as_one_substitute_per_operand_does() {
        let mut rng = Rng(0x2886_5000_0001);
        let (mut composed, mut failed) = (0, 0);
        let mut changes = [false; 5];
        for _ in 0..20_000 {
            let inners: Vec<History> = (0..rng.below(5))
                .map(|_| {
                    let counts: Vec<(usize, usize)> = (0..rng.below(3))
                        .map(|_| (1 + rng.below(4), 1 + rng.below(4)))
                        .collect();
                    let (faces, edges) = (rng.below(5), rng.below(5));
                    random(&mut rng, &counts, faces, edges)
                })
                .collect();
            let counts: Vec<(usize, usize)> = inners
                .iter()
                .map(|h| (h.faces.len(), h.edges.len()))
                .collect();
            let (faces, edges) = (rng.below(7), rng.below(5));
            let outer = random(&mut rng, &counts, faces, edges);
            match same(&outer, &inners.iter().collect::<Vec<_>>()) {
                Some(history) => {
                    composed += 1;
                    for f in &history.faces {
                        changes[f.change as usize] = true;
                    }
                }
                None => failed += 1,
            }
        }
        assert!(
            composed > 2_000 && failed > 2_000 && changes == [true; 5],
            "{composed} composed, {failed} failed, {changes:?}"
        );
    }

    #[test]
    fn every_operand_in_one_pass_needs_one_history_per_operand() {
        let face = |operand, face| FaceOrigin::Face { operand, face };
        let prov = |origins: Vec<FaceOrigin>, change| FaceProv { origins, change };
        let history = |operands, faces| History {
            operands,
            faces,
            edges: Vec::new(),
        };
        let identity = history(1, vec![prov(vec![face(0, 0)], Change::Kept)]);
        let twice = history(1, vec![prov(vec![face(0, 0)], Change::Kept); 2]);
        // A Kept face from two faces of operand 1 that its operation kept from one face: one
        // origin again, still Kept.
        let outer = history(
            2,
            vec![
                prov(vec![face(1, 0), face(1, 1)], Change::Kept),
                prov(vec![face(0, 0)], Change::Kept),
            ],
        );
        let composed = same(&outer, &[&identity, &twice]).unwrap();
        assert_eq!(composed.faces[0], prov(vec![face(1, 0)], Change::Kept));
        // Not one history per operand: refused, the history left as it was.
        let mut short = outer.clone();
        assert!(short.substitute_all(&[&identity]).is_err());
        assert_eq!(short, outer);
        // No operands: the history as it is, its changes not worked out again.
        let alone = history(
            0,
            vec![prov(vec![FaceOrigin::Cap { end: true }; 2], Change::Kept)],
        );
        assert_eq!(same(&alone, &[]), Some(alone.clone()));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
