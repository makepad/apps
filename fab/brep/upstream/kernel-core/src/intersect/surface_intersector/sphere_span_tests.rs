
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::vector2d::Point2;
    use crate::kernel::Kernel;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
    use crate::surface::sphere::Sphere;

    fn ball(k: &Kernel) -> Surface {
        Surface::from(
            Sphere::create_canonical(
                k,
                &Axis2Placement::new(
                    Vec3::new(1.0, -2.0, 3.0),
                    Vec3::new(0.0, 0.6, 0.8),
                    Vec3::new(1.0, 0.0, 0.0),
                ),
                6.0,
            )
            .unwrap(),
        )
    }

    /// The point at `t` of the Hermite span `[p0, d0, p1, d1]` on `[0, 1]`.
    fn hermite([p0, d0, p1, d1]: [Vec3; 4], t: f64) -> Vec3 {
        let (t2, t3) = (t * t, t * t * t);
        p0 * (2.0 * t3 - 3.0 * t2 + 1.0)
            + d0 * (t3 - 2.0 * t2 + t)
            + p1 * (-2.0 * t3 + 3.0 * t2)
            + d1 * (t3 - t2)
    }

    /// A UV span on the ball from `a` to `b` (its chord as both derivatives) and the 3D
    /// Hermite span through the image's end points with the chain-rule derivatives.
    fn spans(k: &Kernel, s: &Surface, a: Point2, b: Point2) -> ([Vec3; 4], [Vec3; 4]) {
        let d = b - a;
        let image = |p: Point2| {
            let m = s.evaluate(k, p, 1, 1, EvaluateFlags::default()).unwrap();
            (m[0][0], m[1][0] * d.x + m[0][1] * d.y)
        };
        let ((p0, d0), (p1, d1)) = (image(a), image(b));
        let lift = |p: Point2| Vec3::new(p.x, p.y, 0.0);
        let dv = Vec3::new(d.x, d.y, 0.0);
        ([lift(a), dv, lift(b), dv], [p0, d0, p1, d1])
    }

    /// The largest distance between the image and the 3D span at `n + 1` parameters.
    fn sampled(k: &Kernel, s: &Surface, uv: [Vec3; 4], xyz: [Vec3; 4], n: u32) -> f64 {
        (0..=n)
            .map(|i| {
                let t = f64::from(i) / f64::from(n);
                let q = hermite(uv, t);
                let p = s.evaluate_point(k, Point2::new(q.x, q.y)).unwrap();
                p.distance(hermite(xyz, t))
            })
            .fold(0.0, f64::max)
    }

    /// Whether the certificate is sound on the span: at the tolerance `tol` it certifies
    /// with a bound holding every sampled distance, and at 0.99 of the largest sampled
    /// distance (below the true largest) it does not.
    fn sound(k: &Kernel, s: &Surface, uv: [Vec3; 4], xyz: [Vec3; 4], tol: f64) -> f64 {
        let seen = sampled(k, s, uv, xyz, 4000);
        match sphere_span_image(s, uv, xyz, tol) {
            SpanImage::Certified(bound) => {
                assert!(seen <= bound && bound <= tol, "{seen} {bound} {tol}");
            }
            other => panic!("{other:?}, sampled {seen}, tolerance {tol}"),
        }
        assert!(
            matches!(
                sphere_span_image(s, uv, xyz, 0.99 * seen),
                SpanImage::NotCertified(_)
            ),
            "certified below the sampled {seen}"
        );
        seen
    }

    /// The bound holds the sampled distances and is at most the tolerance, on spans inside
    /// one patch, across a knot, and near a pole; below the largest sampled distance there
    /// is no certificate.
    #[test]
    fn the_bound_holds_every_sampled_distance() {
        let k = &Kernel::default();
        let s = ball(k);
        let cases = [
            (Point2::new(0.05, 0.3), Point2::new(0.1, 0.4)),
            (Point2::new(0.23, 0.48), Point2::new(0.27, 0.52)),
            (Point2::new(0.6, 0.97), Point2::new(0.62, 0.999)),
            (Point2::new(0.77, 0.15), Point2::new(0.73, 0.17)),
        ];
        for (a, b) in cases {
            let (uv, xyz) = spans(k, &s, a, b);
            let seen = sound(k, &s, uv, xyz, 1e-2);
            assert!(seen < 1e-2 / 4.0, "{a:?} {b:?}: sampled {seen}");
        }
    }

    /// A span asked again is answered from the surface's memo with what certifying it again
    /// gives, certified or not; an exact copy shares the memo, a clone starts empty; a kernel
    /// that does not memoise keeps nothing; a plane is not kept.
    #[test]
    fn a_kept_span_certificate_is_the_fresh_one() {
        let on = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let s = ball(&on);
        let (uv, xyz) = spans(&on, &s, Point2::new(0.05, 0.3), Point2::new(0.1, 0.4));
        for tol in [1e-2, 1e-9] {
            let fresh = sphere_span_image(&s, uv, xyz, tol);
            assert_eq!(sphere_span_image_kept(&on, &s, uv, xyz, tol), fresh);
            assert_eq!(sphere_span_image_kept(&on, &s, uv, xyz, tol), fresh);
        }
        assert!(matches!(
            sphere_span_image(&s, uv, xyz, 1e-2),
            SpanImage::Certified(_)
        ));
        assert!(matches!(
            sphere_span_image(&s, uv, xyz, 1e-9),
            SpanImage::NotCertified(_)
        ));
        assert_eq!(s.continuity_memo().sphere_spans().len(), 2);
        let copy = s.clone_for_evaluation().unwrap();
        assert_eq!(copy.continuity_memo().sphere_spans().len(), 2);
        assert_eq!(s.clone().continuity_memo().sphere_spans().len(), 0);
        let t = ball(&off);
        let _ = sphere_span_image_kept(&off, &t, uv, xyz, 1e-2);
        assert_eq!(t.continuity_memo().sphere_spans().len(), 0);
    }

    /// A span whose UV Hermite crosses the seam u = 0, so the evaluator clamps part of it to
    /// u = 0: the bound holds the clamped image's distances, and below them there is no
    /// certificate.
    #[test]
    fn a_span_crossing_the_seam_is_bounded_with_its_clamp() {
        let k = &Kernel::default();
        let s = ball(k);
        let (uv, xyz) = spans(k, &s, Point2::new(0.01, 0.4), Point2::new(-0.01, 0.42));
        let seen = sampled(k, &s, uv, xyz, 4000);
        assert!(seen > 1e-3, "the clamp moves the image: {seen}");
        sound(k, &s, uv, xyz, 1.0);
    }

    /// Spans reaching the pole v = 1 and running past it: the bound holds the clamped
    /// image's distances, and below them there is no certificate.
    #[test]
    fn a_span_reaching_the_pole_is_bounded_with_its_clamp() {
        let k = &Kernel::default();
        let s = ball(k);
        let (uv, xyz) = spans(k, &s, Point2::new(0.3, 0.98), Point2::new(0.31, 1.0));
        sound(k, &s, uv, xyz, 1e-2);
        let (uv, xyz) = spans(k, &s, Point2::new(0.3, 0.98), Point2::new(0.31, 1.02));
        sound(k, &s, uv, xyz, 1.0);
    }

    /// A UV span whose second control point leaves the domain far behind (as the #16669
    /// span's did, u = −18.5) is not certified, though its ends are on the 3D span.
    #[test]
    fn a_span_whose_uv_image_leaves_the_curve_is_not_certified() {
        let k = &Kernel::default();
        let s = ball(k);
        let (mut uv, xyz) = spans(k, &s, Point2::new(0.97, 0.9), Point2::new(0.99, 0.99));
        uv[1] = Vec3::new(-30.0, uv[1].y, 0.0);
        assert!(sampled(k, &s, uv, xyz, 2000) > 0.1);
        assert!(matches!(
            sphere_span_image(&s, uv, xyz, 1e-2),
            SpanImage::NotCertified(_)
        ));
    }

    /// A tolerance of zero on a span so short that every point's distance encloses 0: no
    /// point is off, and the bisection ends at its depth bound.
    #[test]
    fn a_zero_tolerance_ends_at_the_depth_bound() {
        let k = &Kernel::default();
        let s = ball(k);
        let (uv, xyz) = spans(
            k,
            &s,
            Point2::new(0.2, 0.3),
            Point2::new(0.2 + 1e-7, 0.3 + 1e-7),
        );
        assert_eq!(
            sphere_span_image(&s, uv, xyz, 0.0),
            SpanImage::NotCertified(Refusal::Depth)
        );
    }

    /// The net's homogeneous control points, enclosed.
    fn enclosed(net: &Nurbs) -> Vec<Ivl> {
        net.pw.iter().copied().map(Ivl::from).collect()
    }

    /// The canonical sphere's net is C¹ across its four double knots (three in u, one in
    /// v): `joints` finds each, with a derivative jump of rounding size.
    #[test]
    fn the_canonical_net_is_c1_at_its_double_knots() {
        let k = &Kernel::default();
        let s = ball(k);
        let SurfaceKind::Sphere(sphere) = s.kind() else {
            panic!("a sphere")
        };
        let net = Nurbs::of(sphere.base().base()).unwrap();
        let pw = enclosed(&net);
        let ju = joints(&net, &pw, true).unwrap();
        let jv = joints(&net, &pw, false).unwrap();
        assert_eq!((ju.len(), jv.len()), (3, 1), "{ju:?} {jv:?}");
        for j in ju.iter().chain(&jv) {
            assert!(j.jump < 1e-12, "{j:?}");
        }
    }

    /// A quadratic net (degree 1 across) whose double knot at u = 1/2 joins two straight
    /// spans: C¹ when the knots split the two spans' lengths alike, refused when they do
    /// not (unequal arcs: the speed jumps) or when the spans turn a corner.
    #[test]
    fn a_net_that_is_only_c0_at_a_double_knot_is_refused() {
        let net = |u: Vec<f64>, pts: [[f64; 3]; 5]| {
            let mut pw = Vec::new();
            for p in pts {
                for dz in [0.0, 1.0] {
                    pw.extend([p[0], p[1], p[2] + dz, 1.0]);
                }
            }
            Nurbs {
                p: 2,
                q: 1,
                nu: 5,
                nv: 2,
                u,
                v: vec![0.0, 0.0, 1.0, 1.0],
                pw,
            }
        };
        let straight = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
        ];
        let even = net(vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0], straight);
        let j = joints(&even, &enclosed(&even), true).unwrap();
        assert!(j.len() == 1 && j[0].jump < 1e-12, "{j:?}");
        let uneven = net(vec![0.0, 0.0, 0.0, 0.25, 0.25, 1.0, 1.0, 1.0], straight);
        assert!(joints(&uneven, &enclosed(&uneven), true).is_none());
        let corner = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [2.0, 2.0, 0.0],
        ];
        let turned = net(vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0], corner);
        assert!(joints(&turned, &enclosed(&turned), true).is_none());
    }

    /// Other surface kinds get no certificate.
    #[test]
    fn a_plane_is_not_a_sphere() {
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let z = [Vec3::ZERO; 4];
        assert_eq!(sphere_span_image(&s, z, z, 1.0), SpanImage::NotASphere);
        assert_eq!(sphere_span_sweep(&s, z, z), SpanSweep::NotASphere);
        let mut uv = [Vec3::ZERO; 4];
        assert_eq!(
            fit_monotone_sweep(&Kernel::default(), &s, &mut uv, &z, 1.0).unwrap(),
            Ok(SweepFit::default())
        );
    }

    /// The least of the UV Hermite span's sweep derivative `u'` at `n + 1` parameters, as a
    /// share of its chord `u(1) − u(0)`: negative where it turns back.
    fn least_rate(uv: [Vec3; 4], n: u32) -> f64 {
        let du = |t: f64| {
            let [p0, d0, p1, d1] = uv;
            let (t2,) = (t * t,);
            p0.x * (6.0 * t2 - 6.0 * t)
                + d0.x * (3.0 * t2 - 4.0 * t + 1.0)
                + p1.x * (-6.0 * t2 + 6.0 * t)
                + d1.x * (3.0 * t2 - 2.0 * t)
        };
        let chord = uv[2].x - uv[0].x;
        (0..=n)
            .map(|i| du(f64::from(i) / f64::from(n)) / chord)
            .fold(f64::INFINITY, f64::min)
    }

    /// #17110: next to a pole a UV span whose sweep handle overshoots its chord turns back in
    /// u (sampled `u' < 0`) while its image stays within the tolerance of the 3D span, whose
    /// longitude is monotone: the image certificate accepts it, the sweep certificate does
    /// not. The same span with its chord as both handles is monotone.
    #[test]
    fn a_span_zigzagging_in_u_next_to_a_pole_turns_back() {
        let k = &Kernel::default();
        let s = ball(k);
        let (mut uv, xyz) = spans(k, &s, Point2::new(0.30, 0.995), Point2::new(0.32, 0.996));
        assert_eq!(sphere_span_sweep(&s, uv, xyz), SpanSweep::Monotone);
        assert!(least_rate(uv, 1000) > 0.0);
        uv[1].x *= 6.0;
        assert!(least_rate(uv, 1000) < 0.0, "the span turns back");
        assert!(
            matches!(
                sphere_span_image(&s, uv, xyz, 1e-2),
                SpanImage::Certified(_)
            ),
            "the image certificate does not see it"
        );
        assert_eq!(sphere_span_sweep(&s, uv, xyz), SpanSweep::TurnsBack);
        // a start tangent of 2.99 chords (handle offset 0.997 of the chord; the end handle
        // is a third of it): the polygon is not monotone, but the span is (the derivative's
        // vertex stays positive)
        uv[1].x = 0.02 * 2.99;
        assert_eq!(sphere_span_sweep(&s, uv, xyz), SpanSweep::Monotone);
    }

    /// No constraint where the 3D span's longitude turns (a span leaving a meridian and
    /// coming back to it, its 3D tangents the chain rule of its UV tangents), nor on a span
    /// ending at the pole v = 1, though both UV spans turn back in u.
    #[test]
    fn a_turning_span_and_a_span_to_the_pole_are_free() {
        let k = &Kernel::default();
        let s = ball(k);
        let image = |p: Point2, d: Vec3| {
            let m = s.evaluate(k, p, 1, 1, EvaluateFlags::default()).unwrap();
            (m[0][0], m[1][0] * d.x + m[0][1] * d.y)
        };
        let (a, b) = (Point2::new(0.3, 0.5), Point2::new(0.3, 0.6));
        let (da, db) = (Vec3::new(0.05, 0.1, 0.0), Vec3::new(-0.05, 0.1, 0.0));
        let ((p0, d0), (p1, d1)) = (image(a, da), image(b, db));
        let uv = [Vec3::new(a.x, a.y, 0.0), da, Vec3::new(b.x, b.y, 0.0), db];
        assert_eq!(sphere_span_sweep(&s, uv, [p0, d0, p1, d1]), SpanSweep::Free);
        let (mut uv, xyz) = spans(k, &s, Point2::new(0.30, 0.995), Point2::new(0.32, 1.0));
        uv[1].x *= 6.0;
        assert!(least_rate(uv, 1000) < 0.0);
        assert_eq!(sphere_span_sweep(&s, uv, xyz), SpanSweep::Free);
    }

    /// The sign test of a quadratic's Bernstein coefficients: either side of the interior
    /// vertex touching zero (`b_1² = b_0 b_2`, which the outward rounding leaves undecided),
    /// and a NaN certifies nothing.
    #[test]
    fn the_sign_test_holds_either_side_of_the_vertex() {
        let q = |a: f64, b: f64, c: f64| keeps_sign([Ivl::from(a), Ivl::from(b), Ivl::from(c)]);
        assert!(q(1.0, 2.0, 0.5));
        assert!(q(1.0, -0.9, 1.0));
        assert!(q(4.0, -2.0 + 1e-12, 1.0));
        assert!(!q(4.0, -2.0, 1.0));
        assert!(!q(4.0, -2.0 - 1e-12, 1.0));
        assert!(!q(-1e-300, 1.0, 1.0));
        assert!(!q(f64::NAN, 1.0, 1.0));
        // a constant sweep coordinate is monotone: equal points differ by exactly 0
        let c = Ivl::from(9.261_725_223_348_444);
        assert_eq!(difference(c, c), Ivl::from(0.0));
        assert!(keeps_sign([difference(c, c); 3]));
        assert!(difference(Ivl::from(1.0), Ivl::from(1e-30)).lo < 1.0);
        assert!(!q(1.0, f64::NAN, 1.0));
        // a falling sweep stalled at its start (#17686 gate: a meridian span of the
        // thickened pole cap whose first handle sits on its point) keeps one sign
        let e = -2.775_557_561_562_891_4e-17;
        assert!(keeps_either_sign([
            Ivl::from(0.0),
            Ivl::from(e),
            Ivl::from(e)
        ]));
        assert!(keeps_either_sign([
            Ivl::from(0.0),
            Ivl::from(-e),
            Ivl::from(-e)
        ]));
        assert!(!keeps_either_sign([
            Ivl::from(1.0),
            Ivl::from(-3.0),
            Ivl::from(1.0)
        ]));
    }

    /// Cubic Bezier chains of the UV and 3D Hermite spans through the UV points `pts` of the
    /// ball (chord handles, chain-rule 3D tangents of the same chords), joined end to end,
    /// each span of parameter length 1: one 3D tangent per point, from the mean chord.
    fn chain(k: &Kernel, s: &Surface, pts: &[Point2]) -> (Vec<Vec3>, Vec<Vec3>) {
        let n = pts.len();
        let tangent = |i: usize| {
            let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(n - 1)]);
            let span = ((i + 1).min(n - 1) - i.saturating_sub(1)) as f64;
            (b - a) / span
        };
        let (mut uv, mut xyz) = (Vec::new(), Vec::new());
        for (i, &p) in pts.iter().enumerate() {
            let d = tangent(i);
            let m = s.evaluate(k, p, 1, 1, EvaluateFlags::default()).unwrap();
            let (q, dq) = (m[0][0], m[1][0] * d.x + m[0][1] * d.y);
            let (pu, du) = (Vec3::new(p.x, p.y, 0.0), Vec3::new(d.x, d.y, 0.0));
            if i > 0 {
                uv.push(pu - du / 3.0);
                xyz.push(q - dq / 3.0);
            }
            uv.push(pu);
            xyz.push(q);
            if i + 1 < n {
                uv.push(pu + du / 3.0);
                xyz.push(q + dq / 3.0);
            }
        }
        (uv, xyz)
    }

    /// #17110: a chain next to a pole whose middle handles overshoot in u is refitted: the
    /// spans that turned back are monotone in u after the fit, every refitted span's image
    /// is certified within the tolerance of its 3D span, the points and the 3D chain are
    /// unchanged, and the joint keeps its handles collinear (G1). A chain that is already
    /// monotone is left as it is.
    #[test]
    fn a_zigzagging_chain_next_to_a_pole_is_refitted_monotone() {
        let k = &Kernel::default();
        let s = ball(k);
        let pts = [
            Point2::new(0.30, 0.995),
            Point2::new(0.32, 0.996),
            Point2::new(0.33, 0.997),
        ];
        let (mut uv, xyz) = chain(k, &s, &pts);
        let before = uv.clone();
        assert_eq!(
            fit_monotone_sweep(k, &s, &mut uv, &xyz, 1e-2).unwrap(),
            Ok(SweepFit::default())
        );
        assert_eq!(uv, before);
        // the middle joint's u handles overshoot the second span's chord
        let q = uv[3];
        uv[2].x = q.x - 0.06;
        uv[4].x = q.x + 0.06 * (uv[4].y - q.y) / (q.y - uv[2].y);
        let span = |c: &[Vec3], j: usize| [c[3 * j], c[3 * j + 1], c[3 * j + 2], c[3 * j + 3]];
        assert_eq!(
            sphere_bezier_sweep(&s, span(&uv, 1), span(&xyz, 1)),
            SpanSweep::TurnsBack
        );
        let zig = uv.clone();
        let fitted = fit_monotone_sweep(k, &s, &mut uv, &xyz, 1e-2)
            .unwrap()
            .unwrap();
        assert!(fitted.refitted >= 1 && fitted.bound > 0.0 && fitted.bound <= 1e-2);
        for j in 0..2 {
            assert_eq!(
                sphere_bezier_sweep(&s, span(&uv, j), span(&xyz, j)),
                SpanSweep::Monotone
            );
            assert!(matches!(
                sphere_bezier_image(&s, span(&uv, j), span(&xyz, j), 1e-2),
                SpanImage::Certified(_)
            ));
        }
        for i in [0, 3, 6] {
            assert_eq!(uv[i], zig[i], "point {i} moved");
        }
        for i in [1, 2, 4, 5] {
            assert_eq!(uv[i].y, zig[i].y, "the v handle {i} moved");
        }
        let (l, r) = (uv[3] - uv[2], uv[4] - uv[3]);
        assert!((l.x * r.y - l.y * r.x).abs() <= 1e-15, "G1 at the joint");
    }

    /// #17110: a chain next to a pole whose points run back in u at the middle joint while
    /// the 3D curve's longitude keeps running one way keeps the points' turn at that joint
    /// and has every span refitted monotone; the 3D chain is the chain of the monotone
    /// points, the UV chain's middle point moved back past the first.
    #[test]
    fn a_chain_whose_points_run_back_in_u_keeps_the_turn_at_the_joint() {
        let k = &Kernel::default();
        let s = ball(k);
        let pts = [
            Point2::new(0.30, 0.995),
            Point2::new(0.32, 0.996),
            Point2::new(0.34, 0.997),
        ];
        let (mut uv, xyz) = chain(k, &s, &pts);
        // the middle point and its handles move back in u by 0.03: the first span's chord
        // turns negative, the second's stays positive
        for p in &mut uv[2..=4] {
            p.x -= 0.03;
        }
        let joints = [uv[0], uv[3], uv[6]];
        let fit = fit_monotone_sweep(k, &s, &mut uv, &xyz, 1.0)
            .unwrap()
            .unwrap();
        assert!(fit.refitted > 0 && fit.bound <= 1.0);
        assert_eq!([uv[0], uv[3], uv[6]], joints);
        // the first span runs back in u, the second forward: the turn is at the joint
        assert!(uv[3].x < uv[0].x && uv[6].x > uv[3].x);
        for j in 0..2 {
            let q = [uv[3 * j], uv[3 * j + 1], uv[3 * j + 2], uv[3 * j + 3]];
            let h = [xyz[3 * j], xyz[3 * j + 1], xyz[3 * j + 2], xyz[3 * j + 3]];
            assert_eq!(sphere_bezier_sweep(&s, q, h), SpanSweep::Monotone);
        }
    }

    /// #17110 (review of #17686): a chain end whose only handle points back in u with
    /// no offset across it gets the factor 0, which would put the handle on the end point
    /// (a zero derivative there): refused (`Degenerate`), as at an interior joint.
    #[test]
    fn a_chain_end_whose_handle_collapses_is_refused() {
        let k = &Kernel::default();
        let s = ball(k);
        let pts = [
            Point2::new(0.30, 0.995),
            Point2::new(0.32, 0.996),
            Point2::new(0.34, 0.997),
        ];
        let (mut uv, xyz) = chain(k, &s, &pts);
        uv[1] = Vec3::new(uv[0].x - 0.005, uv[0].y, 0.0);
        let q = [uv[0], uv[1], uv[2], uv[3]];
        let h = [xyz[0], xyz[1], xyz[2], xyz[3]];
        assert_eq!(sphere_bezier_sweep(&s, q, h), SpanSweep::TurnsBack);
        assert_eq!(
            fit_monotone_sweep(k, &s, &mut uv, &xyz, 1.0).unwrap(),
            Err(SweepRefusal::Degenerate)
        );
        // with an offset across the sweep the same end is refitted
        let (mut uv, xyz) = chain(k, &s, &pts);
        uv[1] = Vec3::new(uv[0].x - 0.005, uv[0].y + 1e-4, 0.0);
        assert!(fit_monotone_sweep(k, &s, &mut uv, &xyz, 1.0)
            .unwrap()
            .is_ok());
    }

    /// The fit polls the kernel's cancellation and reports it apart from its refusals.
    #[test]
    fn a_cancelled_fit_is_cancelled_not_refused() {
        let mut kernel = Kernel::default();
        let s = ball(&kernel);
        let pts = [Point2::new(0.30, 0.995), Point2::new(0.32, 0.996)];
        let (mut uv, xyz) = chain(&kernel, &s, &pts);
        uv[1].x = uv[0].x - 0.005;
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        kernel.set_cancel_token(token);
        let error = fit_monotone_sweep(&kernel, &s, &mut uv, &xyz, 1.0).unwrap_err();
        assert!(error.is_cancelled());
    }

    /// A refit that cannot keep the image within the tolerance is refused: far from the
    /// pole, the refit's u parametrization differs from the 3D span's by a share of the
    /// chord, about 0.1 on the ball, past the tolerance of 1e-3 that the span with its
    /// chord handles meets.
    #[test]
    fn a_refit_off_the_3d_curve_is_refused() {
        let k = &Kernel::default();
        let s = ball(k);
        let (uv, xyz) = spans(k, &s, Point2::new(0.30, 0.5), Point2::new(0.32, 0.5));
        let mut b = [uv[0], uv[0] + uv[1] * 2.0, uv[2] - uv[3] / 3.0, uv[2]];
        let h = [xyz[0], xyz[0] + xyz[1] / 3.0, xyz[2] - xyz[3] / 3.0, xyz[2]];
        let chord = [uv[0], uv[0] + uv[1] / 3.0, uv[2] - uv[3] / 3.0, uv[2]];
        assert!(matches!(
            sphere_bezier_image(&s, chord, h, 1e-3),
            SpanImage::Certified(_)
        ));
        assert_eq!(sphere_bezier_sweep(&s, b, h), SpanSweep::TurnsBack);
        assert!(matches!(
            fit_monotone_sweep(k, &s, &mut b, &h, 1e-3).unwrap(),
            Err(SweepRefusal::Off(_))
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
