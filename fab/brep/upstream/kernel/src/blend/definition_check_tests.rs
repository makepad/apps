
    use super::*;

    #[test]
    fn every_kind_s_code_reads_back() {
        let corners = [
            CornerKind::Ball,
            CornerKind::Setback,
            CornerKind::End,
            CornerKind::Join,
            CornerKind::Mitre,
            CornerKind::Swept,
            CornerKind::Mixed,
            CornerKind::Chamfer,
            CornerKind::Pinned,
        ];
        let mut kinds = vec![
            BlendFaceKind::Round,
            BlendFaceKind::ExactRound,
            BlendFaceKind::Chamfer,
            BlendFaceKind::Offset,
        ];
        kinds.extend(corners.map(BlendFaceKind::Corner));
        for kind in kinds {
            assert_eq!(BlendFaceKind::from_code(kind.code()), Some(kind));
        }
        assert_eq!(BlendFaceKind::from_code(0), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
