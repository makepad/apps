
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
