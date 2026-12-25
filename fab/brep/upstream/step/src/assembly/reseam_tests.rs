
    use super::*;

    // De Boor evaluation of a homogeneous quadratic line, independent of reseaming.
    fn point(knots: &[f64], line: &[[f64; 4]], t: f64) -> [f64; 4] {
        let k = knots.iter().rposition(|&u| u <= t).unwrap().min(line.len() - 1);
        let mut work = [line[k - 2], line[k - 1], line[k]];
        for r in 1..=2 {
            for j in (r..=2).rev() {
                let i = k - 2 + j;
                let alpha = (t - knots[i]) / (knots[i + 3 - r] - knots[i]);
                let prev = work[j - 1];
                for (w, p) in work[j].iter_mut().zip(prev) {
                    *w = (1.0 - alpha) * p + alpha * *w;
                }
            }
        }
        work[2]
    }

    #[test]
    fn reseam_at_full_interior_multiplicity_preserves_patch() {
        let pi = std::f64::consts::PI;
        let knots = [0.0, 0.0, 0.0, pi, pi, pi, 2.0 * pi, 2.0 * pi, 2.0 * pi];
        let lines: Lines = [0.0, 0.5]
            .into_iter()
            .map(|z| {
                [[0.0, 0.0, z, 1.0], [1.0, 1.0, z, 1.0], [2.0, 0.0, z, 1.0], [2.0, 0.0, z, 1.0], [1.0, -1.0, z, 1.0], [0.0, 0.0, z, 1.0]].to_vec()
            })
            .collect();
        for at in [pi, f64::from_bits(pi.to_bits() + 1)] {
            let mut moved = lines.clone();
            let result = reseam_direction(&knots, &mut moved, at).expect("continuous full-multiplicity seam");
            assert_eq!(result[0], pi);
            assert!(result.windows(4).all(|w| w[0] != w[3]));
            for (old, new) in lines.iter().zip(&moved) {
                for t in [0.0, 0.25 * pi, 0.75 * pi, pi, 1.25 * pi, 1.75 * pi] {
                    let shifted = if t < pi { t + 2.0 * pi } else { t };
                    for (a, b) in point(&knots, old, t).into_iter().zip(point(&result, new, shifted)) {
                        assert!((a - b).abs() < 32.0 * f64::EPSILON, "{a} vs {b}");
                    }
                }
            }
        }
        let mut broken = lines;
        broken[1][3][0] += 0.25;
        assert!(reseam_direction(&knots, &mut broken, pi).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
