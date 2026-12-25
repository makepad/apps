
    use super::*;

    fn id(i: u32) -> FaceId {
        FaceId::from_index(i)
    }

    /// Three faces in a row and one apart: the row is one piece with its two splits, whichever
    /// face it is asked for, and the face apart is a piece without a split.
    #[test]
    fn a_piece_is_every_face_the_splits_lead_to() {
        let e = EdgeId::from_index;
        let splits = [(e(7), [id(2), id(3)]), (e(5), [id(1), id(2)])];
        for i in 1..=3 {
            let (faces, edges) = piece(&splits, id(i));
            assert_eq!(faces, BTreeSet::from([id(1), id(2), id(3)]));
            assert_eq!(edges, BTreeSet::from([e(5), e(7)]));
        }
        assert_eq!(
            piece(&splits, id(4)),
            (BTreeSet::from([id(4)]), BTreeSet::new())
        );
    }

    /// Two walls beside one open face. A join that gives one of them its crossing is kept, one
    /// that takes a crossing away or changes nothing for a wall without one is not, and one of
    /// faces that held every crossing is.
    #[test]
    fn a_join_is_kept_only_where_no_wall_loses_its_crossing() {
        let pieces = BTreeSet::from([id(0)]);
        let met = |first: bool, second: bool| {
            [(8, first), (9, second)].map(|(wall, held)| Met {
                open: id(0),
                wall: id(wall),
                held,
            })
        };
        let keeps = |before: [Met; 2], after: [Met; 2]| improves(&before, &after, &pieces);
        assert!(keeps(met(false, false), met(true, true)));
        assert!(keeps(met(false, false), met(true, false)));
        assert!(keeps(met(true, true), met(true, true)));
        assert!(!keeps(met(true, false), met(false, true)));
        assert!(!keeps(met(false, true), met(false, true)));
        assert!(!keeps(met(true, true), met(false, true)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
