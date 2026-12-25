
    use super::*;

    #[test]
    fn interpolates_its_points_and_their_slope() {
        // A helix with a fourth coordinate rising linearly: the cubic passes through every
        // point and follows the curve between them.
        let at = |t: f64| [t.det_cos(), t.det_sin(), 0.3 * t, 2.0 * t];
        let params: Vec<f64> = (0..=24).map(|k| f64::from(k) * 0.25).collect();
        let points: Vec<[f64; 4]> = params.iter().map(|&t| at(t)).collect();
        let Ok(c) = CurveN::interpolate(&params, &points, 3) else { panic!("interpolates") };
        for (t, p) in params.iter().zip(&points) {
            let Some((q, _)) = c.eval(*t) else { panic!("evaluates") };
            assert!(q.iter().zip(p).all(|(a, b)| (a - b).abs() < 1e-9), "{t}");
        }
        let Some((q, d)) = c.eval(2.6) else { panic!("evaluates") };
        let w = at(2.6);
        assert!(q.iter().zip(w).all(|(a, b)| (a - b).abs() < 1e-3), "{q:?} vs {w:?}");
        assert!((d[3] - 2.0).abs() < 1e-6 && (d[2] - 0.3).abs() < 1e-3, "{d:?}");
        assert!(CurveN::interpolate(&[0.0, 0.0, 1.0, 2.0], &points[..4], 3).is_err(), "repeated parameter");
    }

    #[test]
    fn cubic_nurbs_matches_the_geom_surface() {
        // Cross-check the plan evaluator (the kernel's, solidcore::eval::plan) against `bspline::NurbsSurface::eval` on a weighted patch.
        let knots = [vec![0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0]];
        let (nu, nv) = (5, 4);
        let mut pts = Vec::new();
        let mut wts = Vec::new();
        for j in 0..nv {
            for i in 0..nu {
                pts.push(Vec3::new(i as f64, j as f64, ((i * 7 + j * 3) % 5) as f64 * 0.3));
                wts.push(1.0 + ((i + 2 * j) % 3) as f64 * 0.25);
            }
        }
        let Ok(reference) = NurbsSurface::new([3, 2], knots.clone(), &pts, &wts) else { panic!("valid surface") };
        use cad_geom::vec_geom::Vec3Geom as _;
        let ctrl = reference.homogeneous().iter().map(|h| [h.x, h.y, h.z, h.w]).collect();
        let s = crate::plan::EvalSurface::nurbs([3, 2], knots, [nu, nv], ctrl);
        for i in 0..=8 {
            for j in 0..=8 {
                let (u, v) = (i as f64 / 8.0, j as f64 / 4.0);
                let Ok(want) = reference.eval(u, v) else { panic!("in domain") };
                let Some((p, du, dv)) = s.derivs(u, v) else { panic!("evaluates") };
                assert!(p.dist(want) <= 1e-12, "({u}, {v}): {p:?} vs {want:?}");
                // Derivatives against central differences (one-sided at the domain ends).
                let h = 1e-6;
                let fd = |a: (f64, f64), b: (f64, f64)| {
                    let (Some(pa), Some(pb)) = (s.derivs(a.0, a.1), s.derivs(b.0, b.1)) else { panic!("evaluates") };
                    (pb.0 - pa.0) * (1.0 / (b.0 - a.0 + b.1 - a.1))
                };
                let fu = fd((u.max(h) - h, v), ((u + h).min(1.0), v));
                let fv = fd((u, v.max(h) - h), (u, (v + h).min(2.0)));
                assert!(du.dist(fu) <= 1e-4 * (1.0 + du.len()), "du at ({u}, {v}): {du:?} vs {fu:?}");
                assert!(dv.dist(fv) <= 1e-4 * (1.0 + dv.len()), "dv at ({u}, {v}): {dv:?} vs {fv:?}");
            }
        }
    }

    #[test]
    fn hostile_curve_n_and_span_of_bounds_return_none_without_panicking() {
        for knots in [
            vec![0.0, f64::NAN, 1.0, 1.0],
            vec![0.0, 0.0, f64::NAN, 1.0],
            vec![0.0, 1.0, 0.0, 1.0],
        ] {
            let c = CurveN {
                degree: 1,
                knots,
                ctrl: vec![[0.0; 3], [1.0; 3]],
            };
            assert_eq!(c.eval(0.5), None);
        }
        let nan_knots = [0.0, f64::NAN, 1.0, 1.0];
        assert_eq!(span_of(nan_knots.len(), &|i| nan_knots.get(i).copied(), 1, 2, 0.5), None);
        let slightly_inverted = [0.0, 1.0, 1.0 - f64::EPSILON, 1.0];
        assert_eq!(
            span_of(slightly_inverted.len(), &|i| slightly_inverted.get(i).copied(), 1, 2, 1.0),
            None
        );

        let interior_nan = CurveN {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, f64::NAN, 1.0, 1.0, 1.0],
            ctrl: vec![[0.0; 3]; 4],
        };
        assert_eq!(interior_nan.eval(0.5), None);
        assert_eq!(ArcLength::of(&interior_nan), None);

        let decreasing_interior = CurveN {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 0.8, 0.2, 1.0, 1.0, 1.0],
            ctrl: vec![[0.0; 3]; 5],
        };
        assert_eq!(decreasing_interior.eval(0.5), None);
        assert_eq!(ArcLength::of(&decreasing_interior), None);

        let distant_nan = CurveN {
            degree: 1,
            knots: vec![0.0, 0.0, 0.2, 0.3, 0.4, 0.5, 0.6, f64::NAN, 0.8, 0.9, 1.0, 1.0],
            ctrl: vec![[0.0; 3]; 10],
        };
        assert_eq!(distant_nan.eval(0.1), None);
        assert_eq!(ArcLength::of(&distant_nan), None);

        let distant_decreasing = CurveN {
            degree: 1,
            knots: vec![0.0, 0.0, 0.2, 0.3, 0.4, 0.5, 0.7, 0.6, 0.8, 0.9, 1.0, 1.0],
            ctrl: vec![[0.0; 3]; 10],
        };
        assert_eq!(distant_decreasing.eval(0.1), None);
        assert_eq!(ArcLength::of(&distant_decreasing), None);

        let valid = CurveN {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            ctrl: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0]],
        };
        assert!(valid.eval(0.5).is_some());
        assert!(ArcLength::of(&valid).is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
