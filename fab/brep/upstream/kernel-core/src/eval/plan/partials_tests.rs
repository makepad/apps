
    use crate::math::det;
use super::*;

    /// Within `tol`, relative to the larger length (at least 1).
    fn close(a: Vec3, b: Vec3, tol: f64) -> bool {
        a.dist(b) <= tol * (1.0 + a.len().max(b.len()))
    }

    fn quarter_cylinder() -> EvalSurface {
        // A rational quadratic quarter circle of radius 2 in u, a line 3 long in v: exact.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        EvalSurface::nurbs(
            [2, 1],
            [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
            [3, 2],
            vec![
                [2.0, 0.0, 0.0, 1.0],
                [2.0 * w, 2.0 * w, 0.0, w],
                [0.0, 2.0, 0.0, 1.0],
                [2.0, 0.0, 3.0, 1.0],
                [2.0 * w, 2.0 * w, 3.0 * w, w],
                [0.0, 2.0, 3.0, 1.0],
            ],
        )
    }

    #[test]
    fn a_parameter_line_uses_the_end_span_and_leaves_an_interior_knot_to_its_caller() {
        let ctrl = [0.0, 1.0].into_iter().flat_map(|y| [-1.0, 0.0, 2.0].map(|x| [x, y, 0.0, 1.0])).collect();
        let s = EvalSurface::nurbs([1, 1], [vec![-1.0, -1.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]], [3, 2], ctrl);
        for (u, speed) in [(-1.0, 1.0), (-0.25, 1.0), (0.25, 2.0), (1.0, 2.0)] {
            let d = s.spline_line_derivatives([u, 0.0], [1.0, -1.0]).unwrap();
            assert_eq!(d, [Vec3::new(speed, -1.0, 0.0), Vec3::ZERO, Vec3::ZERO]);
        }
        assert!(s.spline_line_derivatives([0.0, 0.0], [1.0, -1.0]).is_none());
    }

    #[test]
    fn every_partial_is_the_derivative_of_the_order_below() {
        let line = EvalCurve { degree: 1, knots: vec![0.0, 0.0, 1.0, 1.0], ctrl: vec![[2.0, 0.0, 0.0, 1.0], [3.0, 0.0, 1.0, 1.0]] };
        let cubic = EvalSurface::nurbs(
            [3, 2],
            [vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
            [4, 3],
            (0..12).map(|k| [k as f64 * 0.7, (k * k) as f64 * 0.1, (k % 5) as f64, 1.0 + 0.1 * (k % 3) as f64]).collect(),
        );
        let surfaces = [
            quarter_cylinder(),
            cubic,
            EvalSurface::Revolved {
                profile: line,
                origin: Vec3::ZERO,
                axis: Vec3::Z,
                transform: [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, -1.0, 2.0], [0.0, 1.0, 0.0, 3.0]],
                swap: true,
            },
        ];
        let h = 1e-4;
        for s in &surfaces {
            let (u, v) = (0.37, 0.61);
            let d = s.partials(u, v).unwrap();
            let (p, su, sv) = s.derivs(u, v).unwrap();
            assert!(close(d[0][0], p, 1e-12) && close(d[1][0], su, 1e-12) && close(d[0][1], sv, 1e-12), "{s:?}");
            let (up, um) = (s.partials(u + h, v).unwrap(), s.partials(u - h, v).unwrap());
            let (vp, vm) = (s.partials(u, v + h).unwrap(), s.partials(u, v - h).unwrap());
            for (i, j) in orders().filter(|(i, j)| i + j < MAX_PARTIAL_ORDER) {
                let du = (up[i][j] - um[i][j]) * (0.5 / h);
                let dv = (vp[i][j] - vm[i][j]) * (0.5 / h);
                assert!(close(du, d[i + 1][j], 1e-5), "d/du of ({i},{j}): {du:?} vs {:?}", d[i + 1][j]);
                assert!(close(dv, d[i][j + 1], 1e-5), "d/dv of ({i},{j}): {dv:?} vs {:?}", d[i][j + 1]);
            }
        }
    }

    #[test]
    fn a_rational_quarter_circle_has_the_circles_derivatives() {
        // On the circle of radius 2, the speed varies, but |r'| r'' and the curvature 1/2 do not:
        // check the curvature (|r' × r''| / |r'|³) and its derivative (zero) from the table.
        let s = quarter_cylinder();
        for u in [0.0, 0.2, 0.5, 0.9, 1.0] {
            let d = s.partials(u, 0.4).unwrap();
            assert!((det::hypot(d[0][0].x, d[0][0].y) - 2.0).abs() < 1e-12);
            let (r1, r2) = (d[1][0], d[2][0]);
            let k = r1.cross(r2).len() / det::powi(r1.len(), 3);
            assert!((k - 0.5).abs() < 1e-12, "{k}");
            assert!(d[0][2].len() < 1e-12 && d[1][1].z.abs() < 1e-12);
        }
    }

    #[test]
    fn hostile_parameters_give_none() {
        let s = quarter_cylinder();
        assert!(s.partials(f64::NAN, 0.0).is_none());
        assert!(s.partials(0.0, f64::INFINITY).is_none());
        let c = EvalCurve { degree: 2, knots: vec![0.0; 3], ctrl: vec![[0.0; 4]; 3] };
        assert!(c.derivatives(0.5, 2).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
