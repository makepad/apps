
    use super::*;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::geom::vector2d::Vec2;

    fn unit() -> Extent2d {
        Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
    }

    fn pt(t: f64, uv: Point2, tan: Vec2) -> DropPt {
        let mut d = DropPt::new(t, Some(false));
        d.uv_pd = [uv, tan];
        d.on_pole = Some(false);
        d
    }

    /// The line `t len X` over `[0, 1]`: speed `len`.
    fn line(len: f64) -> Curve {
        Curve::from(Line::bounded(
            Vec3::ZERO,
            Vec3::X,
            &Extent1d::from_min_max(0.0, 1.0),
            &BoundedLineOptions {
                scale: len,
                ..BoundedLineOptions::default()
            },
        ))
    }

    /// The face 7 sliver: a span from just outside `v = 0` to the boundary whose
    /// tangent runs across it clamps to one point.
    #[test]
    fn a_span_outside_the_boundary_clamps_to_a_sliver() {
        let k = Kernel::default();
        let h = 4.2e-8;
        let start = pt(0.5 - h, Point2::new(0.25, -2.1e-8), Vec2::new(0.0, 0.5));
        let end = pt(0.5, Point2::new(0.25, 0.0), Vec2::new(0.0, 0.5));
        let c = line(1.0e-6);
        assert!(is_clamped_sliver(&k, &c, &unit(), &start, &end, 1e-9, 1e-9, 1e-5).unwrap());
    }

    /// A neighbour whose tangent leaves the domain at its clamped first point does not
    /// take over a sliver; one whose polygon lies in the domain does.
    #[test]
    fn only_a_polygon_in_the_domain_takes_over() {
        let start = pt(0.0, Point2::new(0.0, 0.0), Vec2::new(-0.3, 0.6));
        let end = pt(0.1, Point2::new(0.0, 0.05), Vec2::new(0.0, 0.5));
        assert!(polygon_in_domain(&unit(), &start, &end, 0.1).is_none());
        let start = pt(0.0, Point2::new(0.0, 0.0), Vec2::new(0.3, 0.6));
        assert!(polygon_in_domain(&unit(), &start, &end, 0.1).is_some());
        // a span of no length has no polygon
        assert!(polygon_in_domain(&unit(), &start, &start, 0.0).is_none());
    }

    /// A span on the boundary that runs along it is kept: its clamped image is long.
    #[test]
    fn a_span_along_the_boundary_is_kept() {
        let k = Kernel::default();
        let start = pt(0.0, Point2::new(0.25, 0.0), Vec2::new(0.5, 0.0));
        let end = pt(0.1, Point2::new(0.30, 0.0), Vec2::new(0.5, 0.0));
        let c = line(1.0e-6);
        assert!(!is_clamped_sliver(&k, &c, &unit(), &start, &end, 1e-9, 1e-9, 1e-5).unwrap());
    }

    /// A span that touches the boundary and leaves it into the domain is kept.
    #[test]
    fn a_span_leaving_the_boundary_inward_is_kept() {
        let k = Kernel::default();
        let start = pt(0.0, Point2::new(0.25, 0.0), Vec2::new(0.0, 0.5));
        let end = pt(0.1, Point2::new(0.25, 0.05), Vec2::new(0.0, 0.5));
        let c = line(1.0e-6);
        assert!(!is_clamped_sliver(&k, &c, &unit(), &start, &end, 1e-9, 1e-9, 1e-5).unwrap());
    }

    /// A tiny span that stays inside the domain is kept: clamping moves none of its
    /// points, so it is a genuine piece of the trim however short.
    #[test]
    fn a_tiny_span_inside_the_domain_is_kept() {
        let k = Kernel::default();
        let h = 4.2e-8;
        let start = pt(0.5 - h, Point2::new(0.25, 0.5), Vec2::new(0.0, 0.5));
        let end = pt(0.5, Point2::new(0.25, 0.5 + 2.1e-8), Vec2::new(0.0, 0.5));
        let c = line(1.0e-6);
        assert!(!is_clamped_sliver(&k, &c, &unit(), &start, &end, 1e-9, 1e-9, 1e-5).unwrap());
    }

    /// A sliver in UV whose curve piece is longer than the 3D tolerance is kept.
    #[test]
    fn a_long_curve_piece_is_kept() {
        let k = Kernel::default();
        let h = 4.2e-8;
        let start = pt(0.5 - h, Point2::new(0.25, -2.1e-8), Vec2::new(0.0, 0.5));
        let end = pt(0.5, Point2::new(0.25, 0.0), Vec2::new(0.0, 0.5));
        // a line of length 1e3 over [0, 1]: the piece is 4.2e-5 long
        let c = line(1.0e3);
        assert!(!is_clamped_sliver(&k, &c, &unit(), &start, &end, 1e-9, 1e-9, 1e-5).unwrap());
    }

    /// An end on a pole keeps the span (the dog-leg straightening owns it).
    #[test]
    fn a_restored_end_takes_the_saved_pole_flag() {
        let k = Kernel::default();
        let h = 4.2e-8;
        let start = pt(0.5 - h, Point2::new(0.25, -2.1e-8), Vec2::new(0.0, 0.5));
        let mut saved = pt(0.5, Point2::new(0.25, 0.0), Vec2::new(0.0, 0.5));
        saved.on_pole = Some(true);
        let c = line(1.0e-6);
        // the end restored from the stack, still carrying the flag of a midpoint dropped
        // off the pole: that flag alone would make the span a sliver
        let mut end = saved;
        end.on_pole = Some(false);
        assert!(is_clamped_sliver(&k, &c, &unit(), &start, &end, 1e-9, 1e-9, 1e-5).unwrap());
        // the gate takes the saved point's flag, so the span on the pole is kept
        assert_eq!(restored_pole(&end, &saved), Some(true));
        let mut gate = end;
        gate.on_pole = restored_pole(&end, &saved);
        assert!(!is_clamped_sliver(&k, &c, &unit(), &start, &gate, 1e-9, 1e-9, 1e-5).unwrap());
        // an end dropped again (or a knot-line crossing) keeps its own flag
        let mut redropped = end;
        redropped.uv_pd[0] = Point2::new(0.25, 1e-12);
        assert_eq!(restored_pole(&redropped, &saved), Some(false));
    }

    #[test]
    fn a_span_on_a_pole_is_kept() {
        let k = Kernel::default();
        let h = 4.2e-8;
        let mut start = pt(0.5 - h, Point2::new(0.25, -2.1e-8), Vec2::new(0.0, 0.5));
        start.on_pole = Some(true);
        let end = pt(0.5, Point2::new(0.25, 0.0), Vec2::new(0.0, 0.5));
        let c = line(1.0e-6);
        assert!(!is_clamped_sliver(&k, &c, &unit(), &start, &end, 1e-9, 1e-9, 1e-5).unwrap());
    }

    /// A plane `z = 0` with `uv` its `xy` coordinates over the unit square.
    fn unit_plane() -> Surface {
        Surface::from(crate::surface::plane::Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &unit(),
        ))
    }

    /// The line from `(0.25, 0.1)` to `(0.4, 0.2)` in the plane `z = h` over `[0, 1]`.
    fn line_at(h: f64) -> Curve {
        Curve::from(Line::bounded(
            Vec3::new(0.25, 0.1, h),
            Vec3::new(0.15, 0.1, 0.0),
            &Extent1d::from_min_max(0.0, 1.0),
            &BoundedLineOptions {
                scale: Vec3::new(0.15, 0.1, 0.0).length(),
                ..BoundedLineOptions::default()
            },
        ))
    }

    /// The span of the line's drop onto the plane over `a..b`: its exact image.
    fn line_span(a: f64, b: f64) -> (DropPt, DropPt) {
        let p = |t: f64| Point2::new(0.25 + 0.15 * t, 0.1 + 0.1 * t);
        let d = Vec2::new(0.15, 0.1);
        (pt(a, p(a), d), pt(b, p(b), d))
    }

    /// A stretched span keeps its ends and the neighbour's tangent scale, so the polygon
    /// made of it is the neighbour's bit for bit; on a plane its image is proved within
    /// the tolerance where the shift of parameter is small.
    #[test]
    fn a_stretched_span_keeps_its_polygon() {
        let k = Kernel::default();
        let s = unit_plane();
        let c = line_at(1.0e-7);
        let (start, end) = line_span(0.5, 0.75);
        let span = Span::new(start, end);
        let st = span
            .stretch(&k, &s, &c, &unit(), 0.5 - 4.2e-8, 0.75, (1e-9, 1e-9), 1e-5)
            .unwrap()
            .unwrap();
        assert_eq!((st.start.t, st.end.t), (0.5 - 4.2e-8, 0.75));
        assert_eq!((st.start.uv_pd, st.end.uv_pd), (start.uv_pd, end.uv_pd));
        assert_eq!(
            polygon(&st.start, &st.end, st.tangent_scale),
            polygon(&start, &end, end.t - start.t)
        );
        // stretched again over a last sliver
        let st2 = st
            .stretch(
                &k,
                &s,
                &c,
                &unit(),
                0.5 - 4.2e-8,
                0.75 + 4.2e-8,
                (1e-9, 1e-9),
                1e-5,
            )
            .unwrap()
            .unwrap();
        assert_eq!(st2.tangent_scale, end.t - start.t);
    }

    /// A span is not stretched over a range that does not keep one of its ends, where its
    /// polygon leaves the domain, or where its image is not proved within the tolerance:
    /// a curve farther from the plane than the tolerance, or a stretch whose shift of
    /// parameter moves the curve point farther than it.
    #[test]
    fn a_span_is_stretched_only_where_proved_within_the_tolerance() {
        let k = Kernel::default();
        let s = unit_plane();
        let d = unit();
        let c = line_at(1.0e-7);
        let (start, end) = line_span(0.5, 0.75);
        let span = Span::new(start, end);
        let stretch = |sp: &Span, c: &Curve, from: f64, to: f64| {
            sp.stretch(&k, &s, c, &d, from, to, (1e-9, 1e-9), 1e-5)
                .unwrap()
        };
        // both ends moved, or neither; a range inside the span's
        assert!(stretch(&span, &c, 0.4, 0.8).is_none());
        assert!(stretch(&span, &c, 0.5, 0.75).is_none());
        assert!(stretch(&span, &c, 0.6, 0.75).is_none());
        // the curve 2e-3 off the plane
        assert!(stretch(&span, &line_at(2.0e-3), 0.5 - 4.2e-8, 0.75).is_none());
        // a shift of 0.1 in parameter: the curve point moves about 0.018
        assert!(stretch(&span, &c, 0.4, 0.75).is_none());
        // a polygon leaving the domain
        let mut out = start;
        out.uv_pd = [Point2::new(0.0, 0.1), Vec2::new(-0.3, 0.5)];
        assert!(stretch(&Span::new(out, end), &c, 0.4, 0.75).is_none());
        // an end on a pole (or not known to be off one) whose polygon is no dog leg is
        // not straightened, so the stretch stands
        let mut on_pole = end;
        on_pole.on_pole = Some(true);
        assert!(stretch(&Span::new(start, on_pole), &c, 0.5 - 4.2e-8, 0.75).is_some());
        let mut unknown = start;
        unknown.on_pole = None;
        assert!(stretch(&Span::new(unknown, end), &c, 0.5 - 4.2e-8, 0.75).is_some());
        // the end in common within the tolerance band of a boundary, with the curve
        // running along it, where the flush's fix-up moves the polygon point next to it:
        // v = 0.175 within 0.2 of v = 0
        let near = span
            .stretch(&k, &s, &c, &d, 0.5 - 4.2e-8, 0.75, (1e-9, 0.2), 1e-5)
            .unwrap();
        assert!(near.is_none());
        let clear = span
            .stretch(&k, &s, &c, &d, 0.5 - 4.2e-8, 0.75, (1e-9, 0.17), 1e-5)
            .unwrap();
        assert!(clear.is_some());
    }

    /// The fix-up moves the point next to a knot in a boundary's band only where the
    /// curve runs along the boundary there (or the knot is on it) and the point does not
    /// already have the knot's coordinate.
    #[test]
    fn the_fix_up_moves_only_a_point_along_a_boundary() {
        let d = unit();
        let knot = Point2::new(0.5, 0.05);
        // in the v band, running along v = 0: moved
        assert!(fix_up_moves(&d, knot, Point2::new(0.6, 0.07), 0.0, 0.1));
        // running across it: kept
        assert!(!fix_up_moves(&d, knot, Point2::new(0.52, 0.15), 0.0, 0.1));
        // out of the band: kept
        assert!(!fix_up_moves(&d, knot, Point2::new(0.6, 0.07), 0.0, 0.04));
        // the knot on the boundary moves even a point across it
        let on = Point2::new(0.5, 0.0);
        assert!(fix_up_moves(&d, on, Point2::new(0.52, 0.15), 0.0, 0.1));
        // a point with the knot's coordinate already does not move
        assert!(!fix_up_moves(&d, knot, Point2::new(0.6, 0.05), 0.0, 0.1));
    }

    /// A dog-leg polygon is straightened where an end is on a pole or not known to be off
    /// one, so it is never stretched there; off a pole, or with no dog leg, it is not.
    #[test]
    fn a_dog_leg_on_a_pole_is_straightened() {
        // a 'z': legs (0, 0.02) either side of the middle (0.2, 0), 11 degrees off p1 p4
        let z = [
            Point2::new(0.3, 0.3),
            Point2::new(0.3, 0.32),
            Point2::new(0.5, 0.32),
            Point2::new(0.5, 0.34),
        ];
        let (start, end) = line_span(0.5, 0.75);
        let (mut pole, mut unknown) = (start, end);
        pole.on_pole = Some(true);
        unknown.on_pole = None;
        assert!(straightened(&pole, &end, z));
        assert!(straightened(&start, &unknown, z));
        assert!(!straightened(&start, &end, z));
        let straight = polygon(&start, &end, 0.25).unwrap();
        assert!(!straightened(&pole, &unknown, straight));
        // the stretch refuses it on a pole
        let k = Kernel::default();
        let tan = Vec2::new(0.0, 0.24);
        let (a, mut b) = (pt(0.5, z[0], tan), pt(0.75, z[3], tan));
        b.on_pole = Some(true);
        let span = Span::new(a, b);
        assert!(straightened(
            &a,
            &b,
            polygon(&a, &b, span.tangent_scale).unwrap()
        ));
        let st = span
            .stretch(
                &k,
                &unit_plane(),
                &line_at(1e-7),
                &unit(),
                0.4,
                0.75,
                (1e-9, 1e-9),
                1e-5,
            )
            .unwrap();
        assert!(st.is_none());
    }

    /// A B-spline whose interior knot repeats more than its degree may jump there, so it
    /// gets no centred enclosure; one repeated at most its degree times does.
    #[test]
    fn only_a_continuous_net_is_enclosed() {
        // cubic, 6 control points: interior knots are indices 4 and 5
        let clamped = [0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0];
        assert!(interior_knots_continuous(&clamped, 3, 6));
        // degree 1, 4 control points: the interior knot 0.5 twice is a jump
        let jump = [0.0, 0.0, 0.5, 0.5, 1.0, 1.0];
        assert!(!interior_knots_continuous(&jump, 1, 4));
        // one interior knot once is continuous
        assert!(interior_knots_continuous(&[0.0, 0.0, 0.5, 1.0, 1.0], 1, 3));
        // no interior knot, and a knot vector of the wrong length
        assert!(interior_knots_continuous(&[0.0, 0.0, 1.0, 1.0], 1, 2));
        assert!(!interior_knots_continuous(&[0.0, 0.0, 1.0], 1, 2));
    }

    /// The enclosure gives up past its piece budget instead of looping: a tolerance far
    /// below the boxes' rounding is never proved.
    #[test]
    fn the_enclosure_is_bounded() {
        let k = Kernel::default();
        let (start, end) = line_span(0.0, 1.0);
        let q = polygon(&start, &end, 1.0).unwrap();
        let c = line_at(0.0);
        let s = unit_plane();
        assert!(gap_within(&k, &s, &c, &unit(), q, 0.0, 1.0, 1e-5).unwrap());
        assert!(!gap_within(&k, &s, &c, &unit(), q, 0.0, 1.0, 1e-300).unwrap());
    }

    /// The line's derivative enclosure holds its slope in every parameterisation
    /// `ConvertTFromNURBSToSTEP` has: bounded or not, inside out or not, and a bounded
    /// line with a zero-length NURB domain (which maps a parameter to itself). The
    /// difference quotient over `[0, 1]` is exact here (`P = 0`, `V = X`, speed 2).
    #[test]
    fn a_line_derivative_holds_its_slope_in_every_parameterisation() {
        let bounded = |lo: f64, hi: f64, inside_out: bool| {
            Line::bounded(
                Vec3::ZERO,
                Vec3::X,
                &Extent1d::from_min_max(lo, hi),
                &BoundedLineOptions {
                    scale: 2.0,
                    inside_out,
                    ..BoundedLineOptions::default()
                },
            )
        };
        let unbounded = |inside_out: bool| Line::infinite(Vec3::ZERO, Vec3::X, 3, inside_out);
        let lines = [
            bounded(0.0, 1.0, false),
            bounded(0.0, 1.0, true),
            bounded(0.5, 0.5, false),
            bounded(0.5, 0.5, true),
            unbounded(false),
            unbounded(true),
        ];
        for line in &lines {
            let quotient = line.evaluate_point(1.0) - line.evaluate_point(0.0);
            let d = CurveNet::Line(line).derivative(Ivl::new(0.0, 1.0)).unwrap();
            assert!(
                d.x.lo <= quotient.x && quotient.x <= d.x.hi,
                "{line:?}: {quotient:?} not in {d:?}"
            );
            assert!(d.x.lo > 0.0 || d.x.hi < 0.0, "{line:?}: {d:?}");
        }
    }

    /// A first or last micro-span split off at a surface `C0` knot line whose UV polygon fits
    /// inside `uv_tol` and whose 3D curve piece fits inside `tol_3d` is recognized as a
    /// knot-line pole sliver (even when its polygon stays inside the domain), and its
    /// interior neighbour stretches over it when certified within `tol_3d`.
    #[test]
    fn a_knot_line_pole_sliver_is_detected_and_its_neighbour_stretched() {
        let k = Kernel::default();
        let d = unit();
        let s = unit_plane();
        let c = line_at(0.0);
        // Micro-span ending at t = 0.5 on a surface C0 knot line (1e-8 long in parameter & UV).
        let (lead_a, mut lead_b) = line_span(0.5 - 1e-8, 0.5);
        lead_b.on_knot_line = [false, true];
        assert!(
            is_knot_line_pole_sliver(&k, &c, &d, &lead_a, &lead_b, true, 1e-6, 1e-6, 1e-5).unwrap()
        );
        // Wrong end on knot line (tail expects start on knot, not end), or neither on knot.
        assert!(
            !is_knot_line_pole_sliver(&k, &c, &d, &lead_a, &lead_b, false, 1e-6, 1e-6, 1e-5)
                .unwrap()
        );
        let (plain_a, plain_b) = line_span(0.5 - 1e-8, 0.5);
        assert!(
            !is_knot_line_pole_sliver(&k, &c, &d, &plain_a, &plain_b, true, 1e-6, 1e-6, 1e-5)
                .unwrap()
        );
        // Tail micro-span starting at t = 0.75 on a surface C0 knot line.
        let (mut tail_a, tail_b) = line_span(0.75, 0.75 + 1e-8);
        tail_a.on_knot_line = [true, false];
        assert!(
            is_knot_line_pole_sliver(&k, &c, &d, &tail_a, &tail_b, false, 1e-6, 1e-6, 1e-5)
                .unwrap()
        );
        // Too wide in UV for `uv_tol`: not a sliver.
        assert!(
            !is_knot_line_pole_sliver(&k, &c, &d, &tail_a, &tail_b, false, 1e-10, 1e-10, 1e-5)
                .unwrap()
        );
        // An end on a pole is never dropped.
        let mut pole_b = tail_b;
        pole_b.on_pole = Some(true);
        assert!(
            !is_knot_line_pole_sliver(&k, &c, &d, &tail_a, &pole_b, false, 1e-6, 1e-6, 1e-5)
                .unwrap()
        );
        // Interior neighbour stretches across both the lead and tail knot-line slivers.
        let (mid_a, mid_b) = line_span(0.5, 0.75);
        let stretched = Span::new(mid_a, mid_b)
            .stretch(&k, &s, &c, &d, 0.5 - 1e-8, 0.75, (1e-6, 1e-6), 1e-5)
            .unwrap()
            .expect("lead stretch certified")
            .stretch(&k, &s, &c, &d, 0.5 - 1e-8, 0.75 + 1e-8, (1e-6, 1e-6), 1e-5)
            .unwrap()
            .expect("tail stretch certified");
        assert_eq!(stretched.start.t, 0.5 - 1e-8);
        assert_eq!(stretched.end.t, 0.75 + 1e-8);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
