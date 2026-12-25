
    use super::*;

    #[test]
    fn cubic_tensor_reproduces_an_affine_patch_and_keeps_axis_order() {
        let parameter = [0.0, 0.25, 0.75, 1.0];
        let p = |u: f64, v: f64| [u, 2.0 * v, 3.0 * u - v];
        let samples: Vec<_> = parameter
            .into_iter()
            .flat_map(|u| parameter.map(|v| p(u, v)))
            .collect();
        let fit = cubic_tensor(&samples, &parameter, |s| *s).unwrap();
        assert_eq!(fit.knots, [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        for (i, control) in fit.controls.into_iter().enumerate() {
            let want = p((i % 4) as f64 / 3.0, (i / 4) as f64 / 3.0);
            let gap = control
                .iter()
                .zip(want)
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f64>();
            assert!(gap < 1e-24);
        }
        assert!(curve(&[0.0, 0.0, 1.0], &[[0.0]; 3], 2).is_err());
    }

    #[test]
    fn a_closed_fit_of_high_odd_degree_on_a_short_range_is_solved() {
        // Nine points on evenly spaced parameters, of degree 5 to 9, on [0, 1] and on a range a
        // thousand times shorter. Each end-derivative row is scaled by the parameter step once
        // per derivative level; scaling it again for the levels before (step^(k(k+1)/2) at
        // level k) left the degree-9 rows below the solve's pivot floor and refused the fit.
        let points: Vec<[f64; 2]> = (0..9)
            .map(|i| [i as f64, ((3 * i) % 5) as f64 - 2.0])
            .collect();
        for degree in [5, 7, 9] {
            for scale in [1.0, 1e-3] {
                let parameters: Vec<f64> = (0..=9).map(|i| scale * i as f64 / 9.0).collect();
                let fit = closed_curve(&parameters, &points, degree)
                    .unwrap_or_else(|e| panic!("degree {degree}, scale {scale}: {e}"));
                let count = fit.controls.len();
                assert_eq!(count, points.len() + degree);
                for (&t, p) in parameters.iter().zip(points.iter().chain([&points[0]])) {
                    let span = span_of(&fit.knots, degree, count, t);
                    let [values, _] = basis_ders(&fit.knots, span, degree, t).unwrap();
                    let mut at = [0.0; 2];
                    for (j, value) in values.iter().take(degree + 1).enumerate() {
                        let c = fit.controls[span - degree + j];
                        at[0] += value * c[0];
                        at[1] += value * c[1];
                    }
                    let gap = (at[0] - p[0]).abs() + (at[1] - p[1]).abs();
                    assert!(
                        gap < 1e-9,
                        "degree {degree}, scale {scale}, {t}: {at:?} not {p:?}"
                    );
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
