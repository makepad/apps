
    use super::*;
    use crate::nurbs::b_spline_surface::p1::BSplineSurface;
    use crate::nurbs::math::CPoint;

    /// The plane `S(u, v) = (su u, sv v, 0)` over `[0, 1]^2` as a bilinear B-spline: its
    /// partials are `(su, 0, 0)` and `(0, sv, 0)` everywhere.
    fn plane(su: f64, sv: f64, budget: f64) -> MoveBound {
        let pw = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(0.0, sv, 0.0, 1.0),
            ],
            vec![
                CPoint::new(su, 0.0, 0.0, 1.0),
                CPoint::new(su, sv, 0.0, 1.0),
            ],
        ];
        let s =
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &pw, &[0., 0., 1., 1.], &[0., 0., 1., 1.])
                .expect("plane");
        MoveBound::of(&Kernel::default(), &Surface::from(s), budget).expect("bound")
    }

    const DOM: Extent2d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);

    /// A two-span polygon whose middle knot is at `knot`, with neighbours `a` and `b`,
    /// mapped to a side of the domain: `side` 0..4 is v = 0, v = 1, u = 0, u = 1, the
    /// polygon given for v = 0 (`x` along, `y` across).
    fn poly(side: usize, a: (f64, f64), knot: (f64, f64), b: (f64, f64)) -> Vec<Point3> {
        let pts = [(0.1, 0.3), (0.2, 0.2), a, knot, b, (0.8, 0.2), (0.9, 0.3)];
        pts.iter().map(|&(x, y)| map(side, x, y)).collect()
    }

    fn map(side: usize, x: f64, y: f64) -> Point3 {
        match side {
            0 => Point3::new(x, y, 0.0),
            1 => Point3::new(x, 1.0 - y, 0.0),
            2 => Point3::new(y, x, 0.0),
            _ => Point3::new(1.0 - y, x, 0.0),
        }
    }

    /// `(along, across)` of a mapped point.
    fn unmap(side: usize, p: Point3) -> (f64, f64) {
        match side {
            0 => (p.x, p.y),
            1 => (p.x, 1.0 - p.y),
            2 => (p.y, p.x),
            _ => (p.y, 1.0 - p.x),
        }
    }

    const TOL: f64 = 1e-6;

    fn bounded(p: &mut [Point3], knots: &[f64], dom: &Extent2d, b: &MoveBound) -> Result<bool> {
        fix_boundary_curves_bounded(&Kernel::default(), p, knots, dom, TOL, TOL, b)
    }

    fn fix(p: &mut [Point3], knots: &[f64], b: &MoveBound) -> bool {
        bounded(p, knots, &DOM, b).expect("fix")
    }

    /// A curve along the boundary (neighbours a little off it) is flattened onto it as
    /// upstream flattens it: an exact isoline, on every side.
    #[test]
    fn an_isoline_is_snapped_on_every_side() {
        for side in 0..4 {
            let b = plane(10.0, 10.0, 1e-5);
            let mut p = poly(side, (0.4, 1e-7), (0.5, 0.5e-6), (0.6, -1e-7));
            assert!(fix(&mut p, &[0.0, 1.0, 2.0], &b));
            for (i, q) in p.iter().enumerate().take(5).skip(2) {
                let (_, c) = unmap(side, *q);
                assert!((c - 0.5e-6).abs() < 1e-15, "side {side} point {i}: {c}");
            }
        }
    }

    /// A curve reaching the boundary at a shallow angle, whose next span's cross tangent
    /// was zeroed: flattening would move it too far, so the next neighbour goes onto the
    /// line through the previous one and the knot (C1 with the spacing), on every side.
    #[test]
    fn a_shallow_arrival_is_made_collinear_on_every_side() {
        for side in 0..4 {
            let b = plane(100.0, 100.0, 1e-5);
            let (hp, hn) = (9.0, 0.05);
            let mut p = poly(side, (0.45, 9e-6), (0.5, 1e-7), (0.501, 1e-7));
            let before_a = p[2];
            assert!(fix(&mut p, &[0.0, hp, hp + hn], &b));
            assert_eq!(p[2], before_a, "side {side}: the previous neighbour stays");
            let (_, a) = unmap(side, p[2]);
            let (_, k) = unmap(side, p[3]);
            let (_, n) = unmap(side, p[4]);
            assert!(
                ((n - k) * hp - (k - a) * hn).abs() < 1e-9 * hp * (k - a).abs(),
                "side {side}: not C1"
            );
            assert!(n >= 0.0, "side {side}: left the domain");
            // the along coordinate is untouched
            assert_eq!(unmap(side, p[4]).0, 0.501);
        }
    }

    /// Where neither choice fits the budget, nothing moves.
    #[test]
    fn nothing_moves_past_the_budget() {
        let b = plane(100.0, 100.0, 1e-12);
        let mut p = poly(0, (0.45, 9e-6), (0.5, 1e-7), (0.55, 5e-6));
        let before = p.clone();
        assert!(fix(&mut p, &[0.0, 1.0, 2.0], &b));
        assert_eq!(p, before);
    }

    /// Upstream's flatten is kept as upstream makes it only where its move is proved within
    /// the budget, and that bound is counted (reported for the deviation); past the budget
    /// the rule replaces it, never keeping an unbounded move. On every side.
    #[test]
    fn upstreams_flatten_is_kept_only_bounded_and_counted() {
        for side in 0..4 {
            let knots = [0.0, 1.0, 2.0];
            let traced = poly(side, (0.45, 2e-6), (0.5, 1e-7), (0.55, 2e-6));
            let mut upstream = traced.clone();
            assert!(fix_boundary_curves(&mut upstream, &DOM, TOL, TOL).expect("upstream"));
            assert_ne!(traced, upstream);
            // the flatten moves each neighbour 1.9e-6 across, its bound 2 (4/9) 100 1.9e-6
            // = 1.7e-4 at most: within a 1e-3 budget, so kept and counted
            let b = plane(100.0, 100.0, 1e-3);
            let mut p = traced.clone();
            assert!(fix(&mut p, &knots, &b));
            assert_eq!(p, upstream, "side {side}");
            let spent = b.spent();
            assert!(spent > 0.0 && spent <= 1e-3, "side {side}: {spent}");
            // past a 1e-6 budget (CodeRabbit's scale-100 case): neither the flatten nor a
            // collinear move fits, so nothing moves and nothing is spent
            let b = plane(100.0, 100.0, 1e-6);
            let mut p = traced.clone();
            assert!(fix(&mut p, &knots, &b));
            assert_eq!(p, traced, "side {side}");
            assert!(!b.refused(), "side {side}");
            assert_eq!(b.spent(), 0.0);
        }
    }

    /// The cancel token is polled: a cancelled kernel stops the fix-up with `Cancelled`.
    #[test]
    fn a_cancelled_fix_up_returns_cancelled() {
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        token.cancel();
        let b = plane(100.0, 100.0, 1e-3);
        let mut p = poly(0, (0.45, 2e-6), (0.5, 1e-7), (0.55, 2e-6));
        let r = fix_boundary_curves_bounded(&k, &mut p, &[0.0, 1.0, 2.0], &DOM, TOL, TOL, &b);
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
    }

    /// A net carrying a procedural definition is evaluated exactly, not through its net:
    /// it has no bound (nor does an offset of it), so the drop keeps upstream's fix-up.
    #[test]
    fn a_procedural_surface_has_no_bound() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::procedural_sweep::ProceduralSweep;
        let k = Kernel::default();
        let line = |a: [f64; 3], b: [f64; 3]| {
            let pw = [
                CPoint::new(a[0], a[1], a[2], 1.0),
                CPoint::new(b[0], b[1], b[2], 1.0),
            ];
            BSplineCurve::from_data(3, 1, 3, 1, &pw, &[0.0, 0.0, 1.0, 1.0]).expect("line")
        };
        let profile = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let path = line([0.0, 0.0, 0.0], [0.0, 0.0, 5.0]);
        let (sweep, net) = ProceduralSweep::create_path_exact(
            &profile,
            &path,
            crate::math::Vec3::new(1.0, 0.0, 0.0),
        )
        .expect("sweep");
        let bare = Surface::from(net);
        assert!(MoveBound::of(&k, &bare, 1e-3).is_some());
        let mut swept = bare.clone();
        swept.set_sweep_definition(sweep);
        assert!(swept.procedural_definition().is_some());
        assert!(MoveBound::of(&k, &swept, 1e-3).is_none());
        let off = Surface::from(OffsetSurface::new(&k, 0.5, swept, true, 0).expect("offset"));
        assert!(MoveBound::of(&k, &off, 1e-3).is_none());
    }

    /// An offset of a net with a C0 crease (`S(u, v) = (u, v, |u - 0.5|)`, the review's
    /// case) jumps across it by the normal's turn: no bound is given over a box holding the
    /// crease, so a move across it is never certified, while each side keeps its bound.
    #[test]
    fn an_offset_has_no_bound_across_a_c0_crease() {
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let pw: Vec<Vec<CPoint>> = [(0.0, 0.5), (0.5, 0.0), (1.0, 0.5)]
            .iter()
            .map(|&(u, z)| vec![CPoint::new(u, 0.0, z, 1.0), CPoint::new(u, 1.0, z, 1.0)])
            .collect();
        let net = BSplineSurface::from_data(
            2,
            1,
            1,
            1,
            4,
            3,
            &pw,
            &[0.0, 0.0, 0.5, 1.0, 1.0],
            &[0.0, 0.0, 1.0, 1.0],
        )
        .expect("crease");
        let off = Surface::from(
            OffsetSurface::new(&k, 0.1, Surface::from(net.clone()), true, 0).expect("offset"),
        );
        let b = MoveBound::of(&k, &off, 1.0).expect("bound");
        assert!(b
            .lipschitz(Ivl::new(0.4, 0.6), Ivl::new(0.2, 0.8))
            .is_none());
        assert!(b
            .lipschitz(Ivl::new(0.1, 0.4), Ivl::new(0.2, 0.8))
            .is_some());
        assert!(b
            .lipschitz(Ivl::new(0.6, 0.9), Ivl::new(0.2, 0.8))
            .is_some());
        // a move across the crease is not certified, however large the budget
        let old = [
            Point3::new(0.4, 0.5, 0.0),
            Point3::new(0.45, 0.5, 0.0),
            Point3::new(0.5, 0.5, 0.0),
            Point3::new(0.6, 0.5, 0.0),
        ];
        let mut new = old;
        new[1].x = 0.55;
        assert!(b.span_bound(old, new, &DOM).is_none());
        // the net itself is continuous across it: its bound holds
        let plain = MoveBound::of(&k, &Surface::from(net), 1.0).expect("bound");
        assert!(plain.span_bound(old, new, &DOM).is_some());
    }

    /// A polygon holding a number that is not finite is refused.
    #[test]
    fn a_nan_control_point_is_refused() {
        let b = plane(1.0, 1.0, 1e-5);
        let mut p = poly(0, (0.45, f64::NAN), (0.5, 0.0), (0.55, 0.3));
        let e = bounded(&mut p, &[0.0, 1.0, 2.0], &DOM, &b).unwrap_err();
        assert_eq!(e.intersect_failure(), Some(&IntersectFailure::NotFinite));
        assert_eq!(
            crate::error::upstream_status(&e),
            Some(crate::error::SM_ERR)
        );
        assert!(b.refused());
    }

    /// A neighbour outside the domain never stays there: with the budget for upstream's
    /// flatten, it is made as upstream makes it, its bound counted; without, the curve is
    /// refused. On every side.
    #[test]
    fn an_outside_neighbour_is_moved_in_or_the_curve_refused() {
        for side in 0..4 {
            let b = plane(100.0, 100.0, 1e-2);
            let mut p = poly(side, (0.45, -1e-5), (0.5, 1e-7), (0.55, 5e-6));
            let mut upstream = p.clone();
            assert!(fix_boundary_curves(&mut upstream, &DOM, TOL, TOL).expect("upstream"));
            assert!(fix(&mut p, &[0.0, 1.0, 2.0], &b));
            assert_eq!(p, upstream, "side {side}");
            for (i, q) in p.iter().enumerate() {
                assert!(
                    DOM.contains_point(crate::geom::vector2d::Point2::new(q.x, q.y), 0.0),
                    "side {side} point {i}: {q:?}"
                );
            }
            assert!(b.spent() > 0.0);
            let small = plane(100.0, 100.0, 1e-6);
            let mut p = poly(side, (0.45, -1e-5), (0.5, 1e-7), (0.55, 5e-6));
            let e = bounded(&mut p, &[0.0, 1.0, 2.0], &DOM, &small).unwrap_err();
            assert_eq!(
                e.intersect_failure(),
                Some(&IntersectFailure::MoveNotProved {
                    budget: small.budget
                }),
                "side {side}"
            );
            assert_eq!(
                crate::error::upstream_status(&e),
                Some(crate::error::SM_ERR)
            );
            assert!(small.refused(), "side {side}");
        }
    }

    /// A biquadratic bump over `[0, 1]^2`: curved, so its second partials are not zero.
    fn bump() -> Surface {
        let z = [[0.0, 0.3, 0.0], [0.4, 1.0, 0.2], [0.0, 0.5, 0.1]];
        let pw: Vec<Vec<CPoint>> = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        CPoint::new(
                            f64::from(i as u8) * 5.0,
                            f64::from(j as u8) * 4.0,
                            z[i][j] * 3.0,
                            1.0,
                        )
                    })
                    .collect()
            })
            .collect();
        let knots = [0., 0., 0., 1., 1., 1.];
        Surface::from(
            BSplineSurface::from_data(2, 2, 2, 2, 5, 5, &pw, &knots, &knots).expect("bump"),
        )
    }

    /// The Lipschitz bounds of a curved net and of an offset of it hold against the
    /// surfaces' own first derivatives on a grid over the box; outside the net's domain an
    /// offset has none.
    #[test]
    fn the_partial_bounds_hold_on_a_curved_net_and_its_offset() {
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let net = bump();
        let off = Surface::from(OffsetSurface::new(&k, 0.8, net.clone(), true, 0).expect("offset"));
        for s in [&net, &off] {
            let b = MoveBound::of(&k, s, 1.0).expect("bound");
            let (lu, lv) = b
                .lipschitz(Ivl::new(0.2, 0.6), Ivl::new(0.3, 0.7))
                .expect("proved");
            for i in 0..=10 {
                for j in 0..=10 {
                    let uv = crate::geom::vector2d::Point2::new(
                        0.2 + 0.04 * f64::from(i),
                        0.3 + 0.04 * f64::from(j),
                    );
                    let (_, du, dv) = s
                        .evaluate_1st_derivatives(&k, uv, true, true)
                        .expect("eval");
                    assert!(
                        du.length() <= lu && dv.length() <= lv,
                        "{uv:?}: {} {} > {lu} {lv}",
                        du.length(),
                        dv.length()
                    );
                }
            }
        }
        let b = MoveBound::of(&k, &off, 1.0).expect("bound");
        assert!(b
            .lipschitz(Ivl::new(0.9, 1.1), Ivl::new(0.3, 0.7))
            .is_none());
    }

    /// With a negative budget (the trace already over the tolerance) upstream's flatten is
    /// kept where it is proved at all, and its bound is counted: the drop's deviation, over
    /// the tolerance already, still bounds the curve. A move with no bound (outside an
    /// offset's net) is still refused.
    #[test]
    fn upstreams_proved_flatten_is_kept_and_counted_past_the_tolerance() {
        for side in 0..4 {
            let b = plane(10.0, 10.0, -1e-3);
            let mut p = poly(side, (0.4, 1e-4), (0.5, 0.0), (0.6, 2e-4));
            let mut up = p.clone();
            let changed = fix_boundary_curves(&mut up, &DOM, TOL, TOL).expect("fix");
            assert!(changed && up != p, "side {side}: upstream flattens");
            assert_eq!(fix(&mut p, &[0.0, 1.0, 2.0], &b), changed);
            assert_eq!(p, up, "side {side}");
            assert!(!b.refused());
            let spent = b.spent();
            assert!(spent > 0.0 && spent.is_finite(), "side {side}: {spent}");
        }
    }

    /// The trace may accept a short span over the tolerance, leaving a negative budget: a
    /// curve that the fix-up does not move is still output, unchanged (on a boundary knot
    /// whose neighbours are already on it, and away from the boundary).
    #[test]
    fn an_unmoved_curve_is_kept_with_a_negative_budget() {
        let b = plane(10.0, 10.0, -1e-6);
        let mut p = poly(0, (0.4, 0.0), (0.5, 0.0), (0.6, 0.0));
        let before = p.clone();
        assert!(fix(&mut p, &[0.0, 1.0, 2.0], &b));
        assert_eq!(p, before);
        assert!(!b.refused());
        let mut q = poly(0, (0.4, 0.2), (0.5, 0.25), (0.6, 0.2));
        let before = q.clone();
        assert!(!fix(&mut q, &[0.0, 1.0, 2.0], &b));
        assert_eq!(q, before);
    }

    /// A domain that is not a number is refused before anything is clamped.
    #[test]
    fn a_nan_domain_is_refused() {
        let b = plane(1.0, 1.0, 1e-5);
        let mut p = poly(0, (0.4, 0.2), (0.5, 0.25), (0.6, 0.2));
        let dom = Extent2d::from_bounds(0.0, f64::NAN, 1.0, 1.0);
        let e = bounded(&mut p, &[0.0, 1.0, 2.0], &dom, &b).unwrap_err();
        assert_eq!(e.intersect_failure(), Some(&IntersectFailure::EmptyDomain));
        assert_eq!(
            crate::error::upstream_status(&e),
            Some(crate::error::SM_ERR)
        );
        assert!(b.refused());
    }

    /// The breakpoints must match the polygon.
    #[test]
    fn a_wrong_breakpoint_count_is_refused() {
        let b = plane(1.0, 1.0, 1e-5);
        let mut p = poly(0, (0.45, 0.1), (0.5, 0.0), (0.55, 0.1));
        assert!(bounded(&mut p, &[0.0, 1.0], &DOM, &b).is_err());
    }

    /// An interior knot strictly inside the domain whose traced neighbours stay inside the
    /// domain strictly on opposite sides (an oblique monotone departure or arrival within
    /// `uv_tol` of a boundary) is never flattened where doing so would induce a cusp-scale
    /// bend, even when the budget would cover upstream's flatten; a gentle isoline with tiny
    /// monotone drift and a boundary turn at the same knot still flatten as upstream.
    #[test]
    fn a_monotone_in_domain_crossing_is_not_flattened() {
        for side in 0..4 {
            // Short oblique crossing whose flattened curvature radius is well below 2e-4:
            // knot at 2e-7 inside the boundary, neighbours at 0.0 and 4e-7, along step 1e-6.
            let b = plane(1.0, 1.0, 1e-2);
            let mut p = poly(side, (0.5 - 1e-6, 0.0), (0.5, 2e-7), (0.5 + 1e-6, 4e-7));
            let traced = p.clone();
            let mut upstream = p.clone();
            assert!(fix_boundary_curves(&mut upstream, &DOM, TOL, TOL).expect("upstream"));
            assert_ne!(
                upstream, traced,
                "side {side}: upstream flattens the monotone crossing"
            );
            let _ = fix(&mut p, &[0.0, 1.0, 2.0], &b);
            assert_eq!(
                p, traced,
                "side {side}: bounded fix-up must preserve a cusp-scale monotone crossing"
            );
            assert!(!b.refused(), "side {side}");

            // Gentle isoline with tiny monotone drift (large flattened curvature radius):
            // still flattened as upstream.
            let b_iso = plane(1.0, 1.0, 1e-2);
            let mut iso: Vec<Point3> = [
                (0.1, 0.0),
                (0.25, 0.0),
                (0.4, 1e-12),
                (0.5, 2e-12),
                (0.6, 3e-12),
                (0.75, 4e-12),
                (0.9, 4e-12),
            ]
            .iter()
            .map(|&(x, y)| map(side, x, y))
            .collect();
            let mut iso_up = iso.clone();
            assert!(fix_boundary_curves(&mut iso_up, &DOM, TOL, TOL).expect("upstream"));
            assert!(fix(&mut iso, &[0.0, 1.0, 2.0], &b_iso));
            assert_eq!(
                iso, iso_up,
                "side {side}: gentle monotone isoline still flattens"
            );

            // Boundary turn (both neighbours on the same side of the knot): still flattened.
            let b_turn = plane(1.0, 1.0, 1e-2);
            let mut turn = poly(side, (0.45, 4e-7), (0.5, 2e-7), (0.55, 4e-7));
            let mut turn_up = turn.clone();
            assert!(fix_boundary_curves(&mut turn_up, &DOM, TOL, TOL).expect("upstream"));
            assert!(fix(&mut turn, &[0.0, 1.0, 2.0], &b_turn));
            assert_eq!(
                turn, turn_up,
                "side {side}: non-monotone turn still flattens"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
