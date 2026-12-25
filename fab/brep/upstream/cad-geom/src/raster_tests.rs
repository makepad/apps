
    use super::cover_triangle;

    fn covered(corners: [[f32; 2]; 3], size: usize) -> Vec<(usize, usize, [f32; 3], f32)> {
        let mut out = Vec::new();
        cover_triangle(corners, size, size, |x, y, w, area| {
            out.push((x, y, w, area));
        });
        out
    }

    #[test]
    fn two_triangles_sharing_an_edge_cover_each_pixel_on_it_once() {
        // A 4 × 4 square split along its diagonal, whose pixel centres (0.5, 0.5) ... lie on it.
        let mut hits = [0u8; 16];
        for half in [
            [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0]],
            [[0.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
        ] {
            for (x, y, _, _) in covered(half, 4) {
                hits[y * 4 + x] += 1;
            }
        }
        assert_eq!(
            hits, [1; 16],
            "every pixel once, those on the shared diagonal included"
        );
    }

    #[test]
    fn weights_follow_the_corners_whichever_way_round_they_run() {
        let one = [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]];
        let other = [one[0], one[2], one[1]];
        let (a, b) = (covered(one, 8), covered(other, 8));
        assert_eq!(a.len(), b.len());
        for ((xa, ya, wa, area_a), (xb, yb, wb, area_b)) in a.iter().zip(&b) {
            assert_eq!((xa, ya, area_a), (xb, yb, area_b));
            assert_eq!(
                *wa,
                [wb[0], wb[2], wb[1]],
                "each corner keeps its own weight"
            );
            assert!(
                (wa.iter().sum::<f32>() - area_a).abs() <= 1e-4,
                "the weights sum to twice the area"
            );
        }
        // At pixel (0, 0), centre (0.5, 0.5), the corner at the origin weighs most.
        let (_, _, w, _) = a
            .iter()
            .find(|(x, y, _, _)| (*x, *y) == (0, 0))
            .copied()
            .unwrap();
        assert!(w[0] > w[1] && w[0] > w[2], "{w:?}");
    }

    #[test]
    fn a_flat_or_unfinite_triangle_covers_nothing() {
        for corners in [
            [[0.0, 0.0], [2.0, 2.0], [4.0, 4.0]],
            [[0.0, 0.0], [f32::NAN, 0.0], [0.0, 4.0]],
            [[0.0, 0.0], [f32::INFINITY, 0.0], [0.0, 4.0]],
        ] {
            let mut n = 0;
            assert_eq!(cover_triangle(corners, 8, 8, |_, _, _, _| n += 1), 0);
            assert_eq!(n, 0, "{corners:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
