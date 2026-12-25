
    use super::*;

    #[test]
    fn corner_angle_is_the_smaller() {
        assert_eq!(corner_angle(1.0), 0.5 * (crate::math::PI / 180.0));
        assert_eq!(corner_angle(1e-3), 1e-3);
    }

    /// The quadratic with x = 2 t (1 - t) `bend` + t^2 `end`: past `end` / 2 along `bend` it turns
    /// back before its end, reaching `bend^2 / (2 bend - end)`.
    fn rail(bend: f64, end: f64) -> BSplineCurve {
        use crate::nurbs::math::{CPoint, NOW};
        BSplineCurve::from_nurb(
            crate::nurbs::crv_basic::Curve::new(
                [0.0, bend, end]
                    .map(|x| CPoint::new(x, 0.0, 0.0, NOW))
                    .to_vec(),
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        )
    }

    #[test]
    fn a_strip_folds_where_one_rail_runs_back() {
        let folds = |a: &BSplineCurve, b: &BSplineCurve, tol: f64| {
            // either side of the section's plane, of any length
            let [on, off] = [2.0, -0.5]
                .map(|x| rails_fold([a, b], tol, |_| Ok(Vec3::new(x, 0.0, 0.0))).unwrap());
            assert_eq!(on, off);
            on
        };
        let on = rail(1.5, 3.0);
        // turns back by 1.125 - 1
        let back = rail(1.5, 1.0);
        assert!(folds(&on, &back, 1e-3));
        assert!(folds(&back, &on, 1e-3));
        assert!(!folds(&on, &back, 0.2));
        // slows to a stop at its end, and no further
        assert!(!folds(&on, &rail(1.0, 1.0), 1e-9));
        // both run back together: the strip does not fold
        assert!(!folds(&back, &back, 1e-3));
    }

    /// Both run on through sections square to (1, 1, 0), one along x and one along -x + 3 y: their
    /// directions lie more than a right angle apart.
    #[test]
    fn rails_that_part_steeply_do_not_fold() {
        let line = |x: f64, y: f64| {
            BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::new(x, y, 0.0)).unwrap()
        };
        let across = |_: f64| Ok(Vec3::new(1.0, 1.0, 0.0));
        assert!(!rails_fold([&line(1.0, 0.0), &line(-1.0, 3.0)], 1e-6, across).unwrap());
        assert!(rails_fold([&line(1.0, 0.0), &line(-3.0, 1.0)], 1e-6, across).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
