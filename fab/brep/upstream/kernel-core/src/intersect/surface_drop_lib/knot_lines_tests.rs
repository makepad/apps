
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
        Surface::from(patch_net(fold_degrees, jump))
    }

    /// [`patch`]'s B-spline surface.
    fn patch_net(fold_degrees: f64, jump: bool) -> BSplineSurface {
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
        BSplineSurface::from_data(7, 4, 3, 2, 11, 7, &net, &u, &v).unwrap()
    }

    /// #25729: a procedural blend has the lines of its net. Here its net is [`patch`]
    /// folded just under half a degree a side, with `Su` doubling across `u = 1`; its
    /// definition is a round between two squares that the net does not follow, so the
    /// net, not the definition, answers only inside a net scope. There a point 3e-10 before
    /// the `u = 1` line (as far as the foot round's crease ended before its net's line) is
    /// put on it, as on the net itself. In an exact scope the net does not answer, and
    /// the point keeps its parameter.
    #[test]
    fn a_procedural_blend_has_the_lines_of_its_net() {
        use crate::geom::vector3d::Point3;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::surface::procedural_blend::{BlendDefinitionInput, NetScope, ProceduralBlend};
        let k = Kernel::default();
        let whole = Extent2d::from_bounds(0.0, 0.0, 4.0, 2.0);
        let square = |z: f64| {
            Surface::from(
                BSplineSurface::create_bilinear_surface(
                    Point3::new(0.0, 0.0, z),
                    Point3::new(10.0, 0.0, z),
                    Point3::new(0.0, 10.0, z),
                    Point3::new(10.0, 10.0, z),
                )
                .unwrap(),
            )
        };
        let line =
            || BSplineCurve::create_line_segment(3, Point3::new(0.0, 0.0, 0.0), Point3::X).unwrap();
        let (s0, s1) = (square(0.0), square(1.0));
        let (leader, seed0, seed1) = (line(), line(), line());
        let input = BlendDefinitionInput {
            supports: [&s0, &s1],
            sides: [1.0, -1.0],
            offsets: [2.0, 2.0],
            law: None,
            order: 1,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed0, &seed1],
            bound: 1e-6,
            chamfer: None,
        };
        let blend = Surface::from(
            ProceduralBlend::create(&k, &patch_net(0.499, true), &input, |_, w| w < 1.0).unwrap(),
        );
        let lines = KnotLines::of(&blend, &whole).unwrap();
        assert_eq!(lines, KnotLines::of(&patch(0.499, true), &whole).unwrap());
        assert_eq!(
            (lines.u.as_slice(), lines.v.as_slice()),
            (&[1.0][..], &[1.0][..])
        );

        let near = Point2::new(1.0 - 3.0e-10, 0.25);
        {
            let _scope = NetScope::new(&k);
            let (settled, on) = lines.settle(&k, &blend, near).unwrap();
            assert_eq!((settled.x, settled.y, on), (1.0, 0.25, [true, false]));
        }
        let _exact = NetScope::exact(&k);
        assert_eq!(lines.settle(&k, &blend, near).unwrap(), (near, [false; 2]));
    }

    const U_LINE: KnotLine = KnotLine {
        direction: SurfParamType::U,
        knot: 1.0,
    };
    const V_LINE: KnotLine = KnotLine {
        direction: SurfParamType::V,
        knot: 1.0,
    };

    #[test]
    fn knot_line_collection_polls_cancellation() {
        let mut k = Kernel::default();
        k.set_cancel_token(crate::kernel::CancelToken::after_polls(2));
        let domain = Extent2d::from_bounds(0.0, 0.0, 4.0, 2.0);
        assert!(matches!(
            KnotLines::for_crossing(&k, &patch(0.0, true), &domain),
            Err(crate::error::SolidError::Cancelled { .. })
        ));
    }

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

    /// #38296: two `v` lines 2e-8 apart, under the parameter zero (1.2e-8 of the knot range 2,
    /// 2.4e-8). A point on either is on that one, and a point between them on the nearer. The
    /// sheet is flat, `x = u`, and `y` rises by 1, 5 and 3 per `v` before, between and after the
    /// lines, so a derivative jumps across both.
    #[test]
    fn a_point_near_two_lines_is_put_on_the_nearer() {
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let k = Kernel::default();
        let (v1, v2) = (1.0, 1.0 + 2.0e-8);
        let y2 = 1.0 + 1.0e-7;
        let ys = [0.0, 0.5, 1.0, 1.0 + 0.5e-7, y2, y2 + 1.5, y2 + 3.0];
        let rows: Vec<Vec<CPoint>> = [0.0, 1.0]
            .iter()
            .map(|&x| ys.iter().map(|&y| CPoint::new(x, y, 0.0, NOW)).collect())
            .collect();
        let v = vec![0.0, 0.0, 0.0, v1, v1, v2, v2, 2.0, 2.0, 2.0];
        let net = NlSurface::new(rows, 1, 2, vec![0.0, 0.0, 1.0, 1.0], v).unwrap();
        let sheet = Surface::from(BSplineSurface::from_nurb(net, false));
        let lines = KnotLines::of(&sheet, &Extent2d::from_bounds(0.0, 0.0, 1.0, 2.0)).unwrap();
        assert_eq!(lines.v, vec![v1, v2]);
        for (at, knot) in [
            (v1, v1),
            (v2, v2),
            (1.0 + 0.5e-8, v1),
            (1.0 + 1.5e-8, v2),
            (1.0 - 1.0e-8, v1),
            (1.0 + 3.0e-8, v2),
        ] {
            let uv = Point2::new(0.5, at);
            let (settled, on) = lines.settle(&k, &sheet, uv).unwrap();
            assert_eq!(
                (settled.x, settled.y, on),
                (0.5, knot, [false, true]),
                "{at}"
            );
            let direction = SurfParamType::V;
            assert_eq!(
                lines.within_zero(uv),
                [None, Some(KnotLine { direction, knot })]
            );
        }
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

    /// The surface/surface trace turns a corner where it stalls beside a line across which
    /// a first derivative jumps (#18488). With `jump` one does across both lines of the
    /// patch, flat or folded; without, the patch is `C1` across them and nothing jumps. A
    /// trace stalls beside a line when its last point is within the parameter zero of it
    /// (4.8e-8 over the knot range 4) and heads for it; a point on the line, further from
    /// it, or heading away from it, stalls beside none.
    #[test]
    fn a_derivative_jumps_across_a_line_and_a_stalled_step_reaches_it() {
        let k = Kernel::default();
        let at = Point2::new(0.3, 0.6);
        assert_eq!(U_LINE.put_on(at), Point2::new(1.0, 0.6));
        assert_eq!(V_LINE.put_on(at), Point2::new(0.3, 1.0));
        for (fold_degrees, jump) in [(0.0, true), (2.0, true), (0.0, false)] {
            let surface = patch(fold_degrees, jump);
            for line in [U_LINE, V_LINE] {
                let jumps = line.jumps_at(&k, &surface, at).unwrap();
                assert_eq!(jumps, jump, "folded {fold_degrees}, {line:?}");
            }
        }

        let whole = Extent2d::from_bounds(0.0, 0.0, 4.0, 2.0);
        let flat = patch(0.0, true);
        let lines = KnotLines::of(&flat, &whole).unwrap();
        assert_eq!(KnotLines::of_trace(&k, &flat, &whole).unwrap(), lines);
        let p = |x: f64, y: f64| Point2::new(x, y);
        let ahead = |from: Point2, x: f64, y: f64| lines.ahead_within_zero(from, Vec2::new(x, y));
        assert_eq!(ahead(p(1.0 - 1e-9, 0.4), 1.0, 0.2), Some(U_LINE));
        assert_eq!(ahead(p(1.0 + 1e-9, 0.4), -1.0, 0.2), Some(U_LINE));
        assert_eq!(ahead(p(0.4, 1.0 - 1e-9), 0.0, 1.0), Some(V_LINE));
        // within the zero of both: the nearer
        assert_eq!(ahead(p(1.0 - 2e-9, 1.0 - 1e-9), 1.0, 1.0), Some(V_LINE));
        assert_eq!(ahead(p(1.0 - 1e-7, 0.4), 1.0, 0.0), None);
        assert_eq!(ahead(p(1.0, 0.4), 1.0, 0.0), None);
        assert_eq!(ahead(p(1.0 - 1e-9, 0.4), -1.0, 0.0), None);
        // a reach of its own in each direction: 1e-7 before u = 1 is within a u reach of
        // 1e-6, not within the same reach in v only
        let within =
            |from: Point2, reach: [f64; 2]| lines.ahead_within(from, Vec2::new(1.0, 0.0), reach);
        assert_eq!(within(p(1.0 - 1e-7, 0.4), [1e-6, 0.0]), Some(U_LINE));
        assert_eq!(within(p(1.0 - 1e-7, 0.4), [0.0, 1e-6]), None);
        assert_eq!(within(p(1.0 - 2e-6, 0.4), [1e-6, 1e-6]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
