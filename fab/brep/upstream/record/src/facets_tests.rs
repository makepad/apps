
    use super::*;

    #[test]
    fn sorts_interleaved_shells_and_keeps_vertex_only_contact_separate() {
        let tetra = [[0, 2, 1], [1, 2, 3], [0, 3, 2], [0, 1, 3]];
        let sheet = [0, 5, 6];
        let groups = components(&[tetra[0], sheet, tetra[1], tetra[2], tetra[3]]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].triangles, tetra);
        assert_eq!(groups[0].closure, Closure::Closed);
        assert_eq!(groups[1].triangles, [sheet]);
        assert_eq!(groups[1].closure, Closure::Open);
    }

    #[test]
    fn same_way_and_collapsed_edges_are_not_shells() {
        for triangles in [&[[2, 4, 7], [2, 4, 9]][..], &[[1, 1, 2]]] {
            assert_eq!(components(triangles)[0].closure, Closure::NonManifold);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
