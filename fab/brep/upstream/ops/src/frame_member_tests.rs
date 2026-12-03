
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_pieces_data_makes_it_again_and_other_data_is_refused() {
        let v = Vec3::new;
        let mut path = vec![
            line(v(100.0, -200.0, 0.0), v(100.0, 0.0, 0.0)).unwrap(),
            spatial_arc(
                v(100.0, 0.0, 0.0),
                v(0.0, 100.0, 0.0),
                Vec3::ZERO,
                v(0.0, 0.0, 1.0),
                100.0,
            )
            .unwrap(),
        ];
        // Picked back to front: orienting reverses both.
        path.reverse();
        orient(&mut path).unwrap();
        for p in &path {
            let data = p.data();
            let again = Piece::from_data(&data).unwrap();
            assert_eq!(&again, p);
            assert_eq!(again.data(), data);
        }
        let data = path[0].data();
        let moved = PieceData {
            a: v(0.0, 0.0, 5.0),
            ..data
        };
        assert!(matches!(
            Piece::from_data(&moved),
            Err(Failure::Geometry(Refusal::Arc))
        ));
        let data = path[1].data();
        let turned = PieceData {
            t0: -data.t1,
            ..data
        };
        assert!(matches!(
            Piece::from_data(&turned),
            Err(Failure::Geometry(Refusal::Line))
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
