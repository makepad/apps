
    use super::*;

    #[test]
    fn a_span_advances_along_parallel_planes_only() {
        let (o, up) = (Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let above = Point3::new(30.0, 0.0, 2.0);
        let below = Point3::new(30.0, 0.0, -2.0);
        assert_eq!(span_normal((o, up), (above, up), 0.01), Some(up));
        assert_eq!(span_normal((o, up), (below, up), 0.01), Some(up * -1.0));
        // A bend's sections, a quarter turn apart, and two sections drawn on one plane.
        let side = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(span_normal((o, up), (above, side), 0.01), None);
        assert_eq!(
            span_normal((o, up), (Point3::new(30.0, 0.0, 0.0), up), 0.01),
            None
        );
    }

    /// A curve whose points stand at the heights `z` with the weights `w`, one above another
    /// only in `z`.
    fn curve(degree: usize, knots: &[f64], z: &[f64], w: &[f64]) -> Vec<SectionCurve> {
        let points = z
            .iter()
            .zip(w)
            .map(|(z, w)| [0.0, 0.0, z * w, *w])
            .collect();
        vec![SectionCurve {
            degree,
            knots: knots.to_vec(),
            points,
        }]
    }

    #[test]
    fn a_fold_between_two_knots_close_together_is_found() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let knots = [0.0, 0.0, 0.004, 0.006, 0.008, 1.0, 1.0];
        let flat = curve(1, &knots, &[0.0; 5], &[1.0; 5]);
        // 1 above the first curve but between 0.004 and 0.008, where it dips to 1 below.
        let dips = curve(1, &knots, &[1.0, 1.0, -1.0, 1.0, 1.0], &[1.0; 5]);
        let rows = [flat.clone(), dips];
        assert_eq!(folds_back(&rows, up, 0.01).unwrap(), Fold::Back);
        let over = curve(1, &knots, &[1.0; 5], &[1.0; 5]);
        assert_eq!(folds_back(&[flat, over], up, 0.01).unwrap(), Fold::Nowhere);
    }

    #[test]
    fn rows_of_unequal_weights_are_compared_point_for_point() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let flat = curve(2, &knots, &[5.0; 3], &[1.0, 3.0, 1.0]);
        // Heights over the flat curve's, weights 1, 2, 1: ((1-t)² + 4t(1-t) m + t²) over
        // ((1-t)² + 4t(1-t) + t²). For m = -0.5 that is (1 - 2t)² over it, never negative,
        // though a control value is; for m = -0.6 it is -0.1 / 1.5 at t = 0.5.
        for (middle, expected) in [(4.5, Fold::Nowhere), (4.4, Fold::Back)] {
            let bowl = curve(2, &knots, &[6.0, middle, 6.0], &[1.0, 2.0, 1.0]);
            let rows = [flat.clone(), bowl];
            assert_eq!(folds_back(&rows, up, 0.01).unwrap(), expected, "{middle}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
