
    use super::*;
    use crate::geom::vector2d::Vec2;
    use crate::math::det;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;

    /// A patch over `[0, 4] x [0, 2]`, cubic in u with the knot 1 three times (a `C0`
    /// line) and the knot 2 once (smooth), quadratic in v with the knot 1 twice (a `C0`
    /// line). With `jump`, `Su` doubles across `u = 1` and `Sv` across `v = 1`; without,
    /// both are the same on the two sides. Its net is the plane `z = 0` folded about the
    /// control points' row on `u = 1` (`x = 3`): each side rises `fold_degrees` from the
    /// plane, so the normals on the two sides of that line are twice that apart.
    fn patch(fold_degrees: f64, jump: bool) -> Surface {
        let rise = det::tan(fold_degrees.to_radians());
        let step = if jump { 2.0 } else { 1.0 };
        let net: Vec<Vec<CPoint>> = (0..8_i32)
            .map(|i| {
                let x = f64::from(i.min(3)) + step * f64::from((i - 3).max(0));
                (0..5_i32)
                    .map(|j| {
                        let y = f64::from(j.min(2)) + step * f64::from((j - 2).max(0));
                        CPoint::new(x, y, rise * (x - 3.0).abs(), NOW)
                    })
                    .collect()
            })
            .collect();
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 4.0, 4.0, 4.0, 4.0];
        let v = [0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        Surface::from(BSplineSurface::from_data(7, 4, 3, 2, 11, 7, &net, &u, &v).unwrap())
    }

    const U_LINE: KnotLine = KnotLine {
        direction: SurfParamType::U,
        knot: 1.0,
    };
    const V_LINE: KnotLine = KnotLine {
        direction: SurfParamType::V,
        knot: 1.0,
    };

    /// The lines are the interior knots of multiplicity at least the degree, inside the
    /// drop domain; a parameter within the parameter zero of one (1.2e-8 of the knot
    /// range) is put on it, and one past that is not.
    #[test]
    fn the_lines_are_the_c0_knots_inside_the_domain() {
        let k = Kernel::default();
        let whole = Extent2d::from_bounds(0.0, 0.0, 4.0, 2.0);
        let flat = patch(0.0, true);
        let lines = KnotLines::of(&flat, &whole).unwrap();
        assert_eq!(lines.u, vec![1.0]);
        assert_eq!(lines.v, vec![1.0]);

        let near = Point2::new(1.0 + 4.0e-8, 1.0 - 2.0e-8);
        let (settled, on) = lines.settle(&k, &flat, near).unwrap();
        assert_eq!((settled.x, settled.y, on), (1.0, 1.0, [true, true]));
        let off = Point2::new(1.0 + 6.0e-8, 2.0 - 1.0e-9);
        assert_eq!(lines.settle(&k, &flat, off).unwrap(), (off, [false; 2]));
        let on_u = Point2::new(1.0, 0.3);
        assert_eq!(
            lines.settle(&k, &flat, on_u).unwrap(),
            (on_u, [true, false])
        );
        assert!(lines.is_within_zero(U_LINE, near));
        assert!(!lines.is_within_zero(U_LINE, off));

        // a domain that ends on the u line has only the v line; no other kind has lines
        let part = Extent2d::from_bounds(1.0, 0.0, 4.0, 2.0);
        let lines = KnotLines::of(&flat, &part).unwrap();
        assert_eq!((lines.u.len(), lines.v.len()), (0, 1));
        let plane = Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &whole,
        ));
        assert_eq!(KnotLines::of(&plane, &whole).unwrap(), KnotLines::none());
    }

    /// A point is put on a line only where the surface is smooth across it and a first
    /// derivative jumps. The patch folded about `u = 1` by just under half a degree a
    /// side (its normals there just under one degree apart) is smooth, and a point near
    /// that line is put on it. Folded by 2 degrees a side it is creased: the point keeps
    /// its parameter and is on no line, also when it is exactly on the knot. The `v = 1`
    /// line of the same patch stays flat and keeps its points. Where the derivatives of
    /// the two sides agree the surface is `C1` across its knot lines, and a point is on
    /// none of them.
    #[test]
    fn a_point_is_put_on_a_line_only_where_the_surface_turns_the_uv_curve() {
        let k = Kernel::default();
        let whole = Extent2d::from_bounds(0.0, 0.0, 4.0, 2.0);
        let near = Point2::new(1.0 - 3.0e-8, 1.0 + 1.0e-8);
        let exact = Point2::new(1.0, 0.25);
        for (fold_degrees, smooth) in [(0.0, true), (0.499, true), (2.0, false)] {
            let surface = patch(fold_degrees, true);
            let lines = KnotLines::of(&surface, &whole).unwrap();
            let (settled, on) = lines.settle(&k, &surface, near).unwrap();
            let want_u = if smooth { 1.0 } else { near.x };
            assert_eq!(
                (settled.x, settled.y, on),
                (want_u, 1.0, [smooth, true]),
                "folded {fold_degrees}"
            );
            assert_eq!(
                lines.settle(&k, &surface, exact).unwrap(),
                (exact, [smooth, false]),
                "folded {fold_degrees}"
            );
        }
        let c1 = patch(0.0, false);
        let lines = KnotLines::of(&c1, &whole).unwrap();
        assert_eq!((lines.u.len(), lines.v.len()), (1, 1));
        assert_eq!(lines.settle(&k, &c1, near).unwrap(), (near, [false; 2]));
        assert_eq!(lines.settle(&k, &c1, exact).unwrap(), (exact, [false; 2]));
    }

    /// A step crosses the line its two ends are strictly on the two sides of, the first
    /// one it reaches; an end on a line is on neither side of it.
    #[test]
    fn a_step_crosses_the_first_line_between_its_ends() {
        let whole = Extent2d::from_bounds(0.0, 0.0, 4.0, 2.0);
        let lines = KnotLines::of(&patch(0.0, true), &whole).unwrap();
        let step = |a: [f64; 2], b: [f64; 2]| {
            lines.crossed(Point2::new(a[0], a[1]), Point2::new(b[0], b[1]))
        };
        assert_eq!(step([0.5, 0.2], [3.0, 0.4]), Some(U_LINE));
        assert_eq!(step([3.0, 0.4], [0.5, 0.2]), Some(U_LINE));
        // both lines between the ends: u = 1 at a fifth of the way, v = 1 at half
        assert_eq!(step([0.5, 0.5], [3.0, 1.5]), Some(U_LINE));
        assert_eq!(step([0.9, 0.2], [1.4, 1.8]), Some(U_LINE));
        assert_eq!(step([0.2, 0.9], [1.8, 1.4]), Some(V_LINE));
        // the smooth knot u = 2 is no line, and an end on a line does not cross it
        assert_eq!(step([1.5, 0.2], [3.0, 0.4]), None);
        assert_eq!(step([1.0, 0.2], [3.0, 0.4]), None);
        assert_eq!(step([0.5, 0.2], [1.0, 0.4]), None);
        assert_eq!(U_LINE.offset(Point2::new(0.5, 7.0)), -0.5);
        assert_eq!(V_LINE.offset(Point2::new(7.0, 1.25)), 0.25);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
