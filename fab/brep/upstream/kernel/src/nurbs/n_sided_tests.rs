
    use super::*;
    use crate::math::det;
    use crate::math::Vec3;
    use crate::nurbs::math::CPoint;

    /// The polynomial curve of degree `p` on `points` with clamped uniform knots.
    fn spline(points: &[[f64; 3]], p: usize) -> BSplineCurve {
        let n = points.len();
        let mut knots = vec![0.0; p + 1];
        for i in 1..n - p {
            knots.push(i as f64 / (n - p) as f64);
        }
        knots.extend(vec![1.0; p + 1]);
        let pw = points
            .iter()
            .map(|q| CPoint::from_point(Vec3::new(q[0], q[1], q[2])))
            .collect();
        BSplineCurve::from_gw_nurb(3, &Curve::new(pw, p, knots).unwrap())
    }

    /// The corners of a regular pentagon of radius 10 in z = 0.
    fn pentagon() -> Vec<[f64; 3]> {
        (0..5)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 5.0;
                [10.0 * det::cos(a), 10.0 * det::sin(a), 0.0]
            })
            .collect()
    }

    #[test]
    fn a_pentagon_of_lines_is_filled_flat() {
        let p = pentagon();
        let lines: Vec<BSplineCurve> = (0..5).map(|i| spline(&[p[i], p[(i + 1) % 5]], 1)).collect();
        let f = n_sided(&lines, 1e-6).unwrap().unwrap();
        assert_eq!(f.patches.len(), 5);
        assert!(
            f.bound <= 1e-9 && f.joins <= 1e-9,
            "{} {}",
            f.bound,
            f.joins
        );
        // planar data, planar patches: every control point in z = 0
        for s in &f.patches {
            for c in s.nurb.as_ref().unwrap().rows().flatten() {
                assert!(c.z.abs() < 1e-9, "{c:?}");
            }
        }
    }

    #[test]
    fn rational_curves_are_refused() {
        let p = pentagon();
        let mut curves: Vec<BSplineCurve> =
            (0..5).map(|i| spline(&[p[i], p[(i + 1) % 5]], 1)).collect();
        let pw = vec![
            CPoint::new(p[0][0], p[0][1], 0.0, 1.0),
            CPoint::new(2.0 * p[1][0], 2.0 * p[1][1], 0.0, 2.0),
        ];
        curves[0] =
            BSplineCurve::from_gw_nurb(3, &Curve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap());
        assert_eq!(
            n_sided(&curves, 1e-6).unwrap().unwrap_err(),
            NSidedRefusal::Rational
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
