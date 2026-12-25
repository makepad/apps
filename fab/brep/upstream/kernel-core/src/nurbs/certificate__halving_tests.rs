
    #![allow(clippy::unwrap_used)] // test helpers
    use super::*;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;

    /// The plane z = 0 as `(100 u, 10 v, 0)`, bilinear, in `spans` even spans along u.
    fn plane(spans: u32) -> Surface {
        lifted(spans, spans + 1, 0.0)
    }

    /// [`plane`] with its control points from column `from` on lifted to `z`: the same patches
    /// below `u = (from - 1) / spans`, others above it.
    fn lifted(spans: u32, from: u32, z: f64) -> Surface {
        let n = f64::from(spans);
        let mut u = vec![0.0];
        u.extend((0..=spans).map(|i| f64::from(i) / n));
        u.push(1.0);
        let net = (0..=spans)
            .map(|i| {
                let x = 100.0 * f64::from(i) / n;
                let z = if i >= from { z } else { 0.0 };
                vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 10.0, z, NOW)]
            })
            .collect();
        let nurb =
            crate::nurbs::srf_basic::Surface::new(net, 1, 1, u, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// [`plane`] in `spans` even spans along u and `rows` along v.
    fn grid(spans: u32, rows: u32) -> Surface {
        let (n, m) = (f64::from(spans), f64::from(rows));
        let knots = |n: u32| {
            let mut k = vec![0.0];
            k.extend((0..=n).map(|i| f64::from(i) / f64::from(n)));
            k.push(1.0);
            k
        };
        let net = (0..=spans)
            .map(|i| {
                let x = 100.0 * f64::from(i) / n;
                (0..=rows)
                    .map(|j| CPoint::new(x, 10.0 * f64::from(j) / m, 0.0, NOW))
                    .collect()
            })
            .collect();
        let nurb =
            crate::nurbs::srf_basic::Surface::new(net, 1, 1, knots(spans), knots(rows)).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The line y = 5 on the plane, from x = 0 to 100, with x = 50 t + 50 t^2: a rail whose
    /// parameter runs at a speed of its own, 50 at its start and 150 at its end.
    fn rail() -> NurbCurve {
        let pw = [[0.0, 5.0], [25.0, 5.0], [100.0, 5.0]]
            .iter()
            .map(|&[x, y]| CPoint::new(x, y, 0.0, NOW))
            .collect();
        NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
    }

    /// The bound of the span between the rail's ends on the plane in `spans` spans.
    fn bound_on(spans: u32) -> f64 {
        bound_over(&plane(spans))
    }

    /// The bound of the span between the rail's ends on `surf`.
    fn bound_over(surf: &Surface) -> f64 {
        let k = Kernel::default();
        let nurb = rail();
        let rail_curve = crate::curve::curve::Curve::from(BSplineCurve::from_gw_nurb(3, &nurb));
        let start = Point3::new(0.0, 5.0, 0.0);
        let spans = RailSpans::about(&nurb, start).unwrap();
        let a = Node {
            t: 0.0,
            uv: Point2::new(0.0, 0.5),
        };
        let b = Node {
            t: 1.0,
            uv: Point2::new(1.0, 0.5),
        };
        let patches = BezierPatches::of(&k, surf).unwrap();
        span_bound(&k, surf, &patches, &rail_curve, &spans, start, a, b, 0.01).unwrap()
    }

    /// The bound on `surf` of the rail's span from `t = 0.1` to `0.2`, x from 5.5 to 12, its
    /// nodes the rail's points there on [`plane`].
    fn short_span_on(surf: &Surface) -> f64 {
        short_span_reaching(surf).0
    }

    /// [`short_span_on`]'s bound by [`bound_reaching`] ([`span_bound`]'s own), with the count of
    /// patches it translated.
    fn short_span_reaching(surf: &Surface) -> (f64, usize) {
        let k = Kernel::default();
        let nurb = rail();
        let rail_curve = crate::curve::curve::Curve::from(BSplineCurve::from_gw_nurb(3, &nurb));
        let start = Point3::new(5.5, 5.0, 0.0);
        let spans = RailSpans::about(&nurb, start).unwrap();
        let a = Node {
            t: 0.1,
            uv: Point2::new(0.055, 0.5),
        };
        let b = Node {
            t: 0.2,
            uv: Point2::new(0.12, 0.5),
        };
        let patches = BezierPatches::of(&k, surf).unwrap();
        let rail_at = |t| rail_curve.evaluate_point(&k, t);
        bound_reaching(&k, surf, &patches, &rail_at, &spans, start, a, b, 0.01).unwrap()
    }

    /// A span's correspondence runs between its nodes, here x from 5.5 to 12 on the plane in 64
    /// spans of 1.5625: it meets only the patches from x = 4.6875 to 12.5. The bound is made
    /// from the patches it meets, so it is the same bits on a plane whose patches past x = 48.4
    /// are lifted 1000 off it (#25084: a railed loft's one wall holds every span's patches,
    /// and each span's bound took all of them).
    #[test]
    fn a_span_is_bounded_by_the_patches_it_meets_alone() {
        let flat = short_span_on(&plane(64));
        let far_lifted = short_span_on(&lifted(64, 32, 1000.0));
        assert!(flat.is_finite(), "not bounded: {flat}");
        assert_eq!(
            flat.to_bits(),
            far_lifted.to_bits(),
            "{flat} against {far_lifted}"
        );
    }

    /// A piece is cut once at each knot line it crosses: from u = 0.055 to 0.12 on the plane in
    /// 64 spans it crosses the lines at 4/64, 5/64, 6/64 and 7/64, so it is cut into 5 parts
    /// from its start to its end through those lines, each of some length. A line is the end of
    /// the patch before it and the start of the one after it (and of every patch across the
    /// surface's other direction): a part between two cuts at the same line is a point, already
    /// an end of the parts either side of it, and bounding it again only spends work (#25084: 95%
    /// of the pieces a railed loft's one wall bounded were such points).
    #[test]
    fn a_piece_is_cut_once_at_each_knot_line_it_crosses() {
        let k = Kernel::default();
        let patches = BezierPatches::of(&k, &plane(64)).unwrap();
        let rects = patches.rectangles().unwrap();
        let seg = Segment {
            uv0: Point2::new(0.055, 0.5),
            t0: 0.0,
            uv1: Point2::new(0.12, 0.5),
            t1: 1.0,
            depth: 0,
        };
        let parts = cut(seg, &knot_lines(&rects), &[], false).unwrap();
        let ends: Vec<f64> = parts.iter().map(|p| p.uv1.x).collect();
        assert_eq!(ends, [4.0 / 64.0, 5.0 / 64.0, 6.0 / 64.0, 7.0 / 64.0, 0.12]);
        assert_eq!(parts.first().unwrap().uv0.x, 0.055);
        for w in parts.windows(2) {
            assert_eq!(w[0].uv1.x, w[1].uv0.x, "the parts follow on");
        }
    }

    /// A rail knot a rounding inside a piece's end (#32511, from review): the piece is
    /// bounded on the one rail span at its middle, so it must not reach past the knot into the
    /// next span, however little. It was dropped as the end itself with `merge_close`, and the
    /// sliver beyond the knot bounded on the next span's polynomial, extrapolated. It is cut
    /// there with `merge_close` as without.
    #[test]
    fn a_rail_knot_within_rounding_of_a_pieces_end_still_cuts_it() {
        let k = Kernel::default();
        let patches = BezierPatches::of(&k, &plane(64)).unwrap();
        let lines = knot_lines(&patches.rectangles().unwrap());
        let seg = Segment {
            uv0: Point2::new(0.11, 0.5),
            t0: 0.0,
            uv1: Point2::new(0.12, 0.5),
            t1: 1.0,
            depth: 0,
        };
        for knot in [1e-12, 1.0 - 1e-12] {
            for merge_close in [false, true] {
                let parts = cut(seg, &lines, &[knot], merge_close).expect("cut at the knot");
                assert_eq!(parts.len(), 2, "{knot} {merge_close}");
                assert_eq!((parts[0].t0, parts[0].t1), (0.0, knot));
                assert_eq!((parts[1].t0, parts[1].t1), (knot, 1.0));
                assert_eq!(parts[0].uv1, parts[1].uv0);
            }
        }
    }

    /// A pcurve's cut (`merge_close`) at a rail knot whose point in the surface's parameters lies
    /// a rounding off a knot line is moved onto the line: otherwise a later piece from there
    /// would cross the line a rounding from its end, and the pcurve would have two knots a
    /// rounding apart. Without `merge_close` the point stays on the line between the ends.
    #[test]
    fn a_pcurve_cut_moves_onto_a_knot_line_within_rounding() {
        let k = Kernel::default();
        let patches = BezierPatches::of(&k, &plane(64)).unwrap();
        let lines = knot_lines(&patches.rectangles().unwrap());
        // just past the line u = 8 / 64 all along, crossing no line
        let seg = Segment {
            uv0: Point2::new(0.125 + 1e-11, 0.25),
            t0: 0.0,
            uv1: Point2::new(0.125 + 3e-11, 0.75),
            t1: 1.0,
            depth: 0,
        };
        let moved = cut(seg, &lines, &[0.5], true).expect("cut at the rail knot");
        assert_eq!(moved.len(), 2);
        assert_eq!(moved[0].uv1, Point2::new(0.125, 0.5));
        assert_eq!((moved[0].t1, moved[1].t0), (0.5, 0.5));
        assert_eq!(moved[0].uv1, moved[1].uv0);
        let kept = cut(seg, &lines, &[0.5], false).expect("cut at the rail knot");
        assert!(kept[0].uv1.x > 0.125, "{:?}", kept[0].uv1);
    }

    /// The rail from x = 0 to 100 crosses the 255 knot lines of a plane in 256 spans along u, and
    /// each line is an edge of the 129 patches across v on either side of it: cut once at each
    /// line, the span is 256 pieces, well inside [`MAX_SEGMENTS`], and bounded. Cut once for every
    /// patch edge at a line, 2 * 129 times, it was 65 791 parts, points between equal cuts but
    /// each spending the budget, past [`MAX_SEGMENTS`] and not proved: an infinite bound.
    #[test]
    fn a_span_across_many_patch_rows_is_bounded() {
        let bound = bound_over(&grid(256, 129));
        assert!(bound.is_finite(), "not bounded: {bound}");
    }

    /// The same span translates only the patches it meets, the 5 from x = 4.6875 to 12.5 of the
    /// plane's 64 (#25084: each span of a railed loft's one wall translated every patch of the
    /// wall about its point).
    #[test]
    fn a_span_translates_only_the_patches_it_meets() {
        let (bound, reached) = short_span_reaching(&plane(64));
        assert!(bound.is_finite(), "not bounded: {bound}");
        assert_eq!(reached, 5, "patches translated");
    }

    /// Between two nodes on the rail, its ends, the line in (u, v) runs at an even speed and
    /// the rail's parameter at its own, so the correspondence slides along the rail by
    /// `100 tau - (50 tau + 50 tau^2) = 50 tau (1 - tau)`, 12.5 at its middle. The piece is cut
    /// at each of the plane's 63 knot lines, and each cut's node, on the line and at the rail's
    /// parameter there, is off the rail by that slide: every piece has an end farther than the
    /// tolerance from the rail. A piece's bound holds the distance at its ends, so no
    /// halving brings such a piece within the tolerance: the bound is of the pieces as cut, at
    /// least the 12.5 of the middle node and finite, not the budget of pieces spent on
    /// halvings that cannot lower it (#25084: a four-rail loft's skin, its knot lines close
    /// together along its rails, spent the budget on such spans round after round).
    #[test]
    fn a_piece_with_an_end_off_the_rail_is_not_halved() {
        let bound = bound_on(64);
        assert!(bound.is_finite(), "the halvings spent the budget");
        assert!(bound >= 12.5, "below the middle node's distance: {bound}");
    }

    /// The same span on the plane in one span: no knot line, so every piece's ends are the
    /// rail's own points (its ends, then each halving's node, the rail's middle projected onto
    /// the plane, exact here). Each halving quarters the slide, a quadratic in `tau`, so after
    /// `d` halvings a piece's slide is at most `12.5 / 4^d` and its Bernstein coefficients at
    /// most twice that: within the tolerance 0.01 from `d = 6`, well inside [`MAX_HALVINGS`].
    /// The pieces are still halved to the tolerance where their ends lie on the rail.
    #[test]
    fn a_piece_with_its_ends_on_the_rail_is_halved_within_the_tolerance() {
        let bound = bound_on(1);
        assert!(bound <= 0.01, "not halved within the tolerance: {bound}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
