
    use super::*;
    use crate::geom::vector2d::Point2;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as Nurb;
    use std::f64::consts::FRAC_1_SQRT_2;

    fn surface(net: Vec<Vec<CPoint>>, p: usize, q: usize, u: Vec<f64>, v: Vec<f64>) -> Surface {
        Surface::from(BSplineSurface::from_nurb(
            Nurb::new(net, p, q, u, v).unwrap(),
            true,
        ))
    }

    fn whole(u1: f64, v1: f64) -> Extent2d {
        Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(u1, v1))
    }

    /// The unit square of the plane `z = 0`, its natural normal `+z`.
    fn square() -> Surface {
        let at = |x: f64, y: f64| CPoint::new(x, y, 0.0, 1.0);
        surface(
            vec![
                vec![at(0.0, 0.0), at(0.0, 1.0)],
                vec![at(1.0, 0.0), at(1.0, 1.0)],
            ],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
    }

    /// The wall over the quarter of the ellipse `x^2 / 100 + y^2 / 4 = 1` from `(10, 0)` to
    /// `(0, 2)`, `z` from 0 to 10: an exact rational quadratic, its natural normal outward.
    fn quarter_wall() -> Surface {
        let w = FRAC_1_SQRT_2;
        let row = |x: f64, y: f64, w: f64| {
            vec![
                CPoint::new(x * w, y * w, 0.0, w),
                CPoint::new(x * w, y * w, 10.0 * w, w),
            ]
        };
        surface(
            vec![row(10.0, 0.0, 1.0), row(10.0, 2.0, w), row(0.0, 2.0, 1.0)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
    }

    fn bound(surf: &Surface, uv: &Extent2d, point: Point4, side: f64) -> f64 {
        let k = Kernel::default();
        let patches = patches_of(&k, surf, uv).unwrap().unwrap();
        patches
            .iter()
            .map(|patch| patch_bound(patch, point, side).unwrap())
            .fold(0.0, f64::max)
    }

    #[test]
    fn a_point_under_a_plane_is_behind_it_and_one_over_it_is_in_front_by_its_height() {
        let (plane, uv) = (square(), whole(1.0, 1.0));
        // (q - a) . n = -1 all over: behind, exactly
        assert_eq!(bound(&plane, &uv, [0.3, 0.4, -1.0, 1.0], 1.0), up(0.0));
        // (q - a) . n = 1 all over: in front by 1, to the rounding of one quotient
        let over = bound(&plane, &uv, [0.3, 0.4, 1.0, 1.0], 1.0);
        assert!((1.0..=1.0 + 1e-12).contains(&over), "{over}");
        // the same point in other homogeneous coordinates
        let doubled = bound(&plane, &uv, [0.6, 0.8, 2.0, 2.0], 1.0);
        assert!((1.0..=1.0 + 1e-12).contains(&doubled), "{doubled}");
        // seen from the other side the two change places
        assert_eq!(bound(&plane, &uv, [0.3, 0.4, 1.0, 1.0], -1.0), up(0.0));
        let under = bound(&plane, &uv, [0.3, 0.4, -1.0, 1.0], -1.0);
        assert!((1.0..=1.0 + 1e-12).contains(&under), "{under}");
        // a point of the plane is on every tangent plane: zero exactly
        assert_eq!(bound(&plane, &uv, [5.0, -7.0, 0.0, 1.0], 1.0), up(0.0));
    }

    #[test]
    fn the_next_quarter_of_an_ellipse_is_behind_every_tangent_plane_of_this_one() {
        let (wall, uv) = (quarter_wall(), whole(1.0, 1.0));
        let w = FRAC_1_SQRT_2;
        // the control points of the quarter from (0, 2) to (-10, 0), at the top: the first is
        // the wall's own corner, the second lies on the wall's tangent plane there
        // (y = 2), the third inside the ellipse's tangent lines; the data's own rounding
        // (10 w as a double) is all that can be in front
        for point in [
            [0.0, 2.0, 10.0, 1.0],
            [-10.0 * w, 2.0 * w, 10.0 * w, w],
            [-10.0, 0.0, 10.0, 1.0],
        ] {
            let b = bound(&wall, &uv, point, 1.0);
            assert!(b <= 1e-14, "{point:?}: {b}");
        }
        // the quarter before it, from (0, -2) to (10, 0), likewise: its middle control point
        // (10, -2) lies on the tangent plane x = 10
        for point in [[10.0 * w, -2.0 * w, 0.0, w], [0.0, -2.0, 0.0, 1.0]] {
            let b = bound(&wall, &uv, point, 1.0);
            assert!(b <= 1e-14, "{point:?}: {b}");
        }
        // (20, 0) is 10 in front of the tangent plane x = 10: the bound is no less
        let front = bound(&wall, &uv, [20.0, 0.0, 5.0, 1.0], 1.0);
        assert!(front >= 10.0, "{front}");
        // and from inside (an inward offset) the next quarter is in front: (-10, 0) is 20
        // from the tangent plane x = 10
        let inside = bound(&wall, &uv, [-10.0, 0.0, 10.0, 1.0], -1.0);
        assert!(inside >= 20.0, "{inside}");
    }

    #[test]
    fn a_form_whose_patches_would_be_computed_is_not_read() {
        // a C1 knot at 1/2 in a quadratic: the Bezier patches are not the control points
        let at = |x: f64, y: f64| vec![CPoint::new(x, y, 0.0, 1.0), CPoint::new(x, y, 1.0, 1.0)];
        let spline = surface(
            vec![at(0.0, 0.0), at(1.0, 0.0), at(2.0, 1.0), at(3.0, 3.0)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        );
        let k = Kernel::default();
        assert!(patches_of(&k, &spline, &whole(1.0, 1.0)).unwrap().is_none());
        // a box past the form's knots names points no patch holds
        assert!(patches_of(&k, &quarter_wall(), &whole(1.0, 10.0))
            .unwrap()
            .is_none());
        // the quarter wall is read as its one patch
        let patches = patches_of(&k, &quarter_wall(), &whole(1.0, 1.0))
            .unwrap()
            .unwrap();
        assert_eq!(patches.len(), 1);
    }

    #[test]
    fn the_determinant_s_expansion_along_two_rows_is_the_determinant() {
        // rows e1, e2, e3, e4 in turn through every column order: the six minors' signs
        let unit = |at: usize| {
            let mut row = [0.0; 4];
            row[at] = 1.0;
            row
        };
        let det = |rows: [usize; 4]| {
            let [a, b, c, q] = rows.map(unit);
            let zero = [0.0; 4];
            let minors = middle_minors(&difference(&b, &zero), &difference(&c, &zero)).unwrap();
            let mut sum: Exact = Vec::new();
            for (([r, s], _, sign), minor) in MINORS.iter().zip(&minors) {
                let first = expansion::sub(
                    &expansion::product(a[*r], q[*s]).unwrap(),
                    &expansion::product(a[*s], q[*r]).unwrap(),
                );
                let first = expansion::scale(&first, *sign).unwrap();
                expansion::add_mul_into(&mut sum, &first, minor).unwrap();
            }
            expansion::sign(&sum)
        };
        assert_eq!(det([0, 1, 2, 3]), 1);
        assert_eq!(det([1, 0, 2, 3]), -1);
        assert_eq!(det([3, 1, 2, 0]), -1);
        assert_eq!(det([1, 2, 3, 0]), -1);
        assert_eq!(det([2, 3, 0, 1]), 1);
        assert_eq!(det([3, 2, 1, 0]), 1);
        assert_eq!(det([0, 2, 1, 3]), -1);
        assert_eq!(det([0, 0, 2, 3]), 0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
