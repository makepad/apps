
    use super::*;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    fn k() -> Kernel {
        Kernel::default()
    }

    #[test]
    fn lazy_transform_matches_materialized_transform() {
        let k = k();
        let mut lazy = SurfOfExtrusion::new(
            &k,
            arc_gen(),
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        assert!(lazy.base().gw_nurb().is_none());
        lazy.transform(&k, &Axis2Placement::IDENTITY, None).unwrap();
        assert!(lazy.base().gw_nurb().is_none());
        assert!(lazy
            .transform(
                &k,
                &Axis2Placement::IDENTITY,
                Some(Vec3::new(2.0, 3.0, 2.0))
            )
            .is_err());
        assert!(lazy.base().gw_nurb().is_none());

        let mut ready = lazy.clone_exact();
        ready.make_nurb(&k).unwrap();
        let mut transform = Axis2Placement::IDENTITY;
        transform.translate(Vec3::new(3.0, -2.0, 1.0));
        lazy.transform(&k, &transform, None).unwrap();
        ready.transform(&k, &transform, None).unwrap();
        assert!(lazy.base().gw_nurb().is_some());
        assert_eq!(lazy.origin(), ready.origin());
        for uv in [
            Point2::new(0.0, 0.0),
            Point2::new(0.25, 0.75),
            Point2::new(1.0, 1.0),
        ] {
            assert_eq!(
                lazy.base().evaluate_point(uv).unwrap(),
                ready.base().evaluate_point(uv).unwrap()
            );
        }
    }

    #[test]
    fn kept_made_nurb_is_bit_identical_to_a_fresh_one() {
        use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
        use crate::surface::surface::{Surface, SurfaceKind};
        let k = k();
        let lazy = SurfOfExtrusion::new(
            &k,
            arc_gen(),
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        assert!(lazy.base().gw_nurb().is_none());
        let surf = Surface::from(lazy);
        // a lazy exact copy: makes its own NURB afresh
        let fresh = |surf: &Surface| {
            let SurfaceKind::SurfOfExtrusion(e) = surf.kind() else {
                panic!("an extrusion");
            };
            let mut c = e.clone_exact();
            c.base.nurb.take();
            Surface::from(c)
        };
        let eval = |surf: &Surface, uv: Point2| -> Vec<u64> {
            let mut out = Vec::new();
            let p = surf.evaluate_point(&k, uv).unwrap();
            out.extend([p.x, p.y, p.z].map(f64::to_bits));
            let flags = EvaluateFlags::default();
            for row in surf.evaluate(&k, uv, 2, 2, flags).unwrap() {
                for v in row {
                    out.extend([v.x, v.y, v.z].map(f64::to_bits));
                }
            }
            out
        };
        let uvs = [
            Point2::new(0.0, 0.0),
            Point2::new(0.25, 0.75),
            Point2::new(0.6, 0.1),
            Point2::new(1.0, 1.0),
        ];
        for round in 0..2 {
            for &uv in &uvs {
                assert_eq!(
                    eval(&surf, uv),
                    eval(&fresh(&surf), uv),
                    "round {round} at {uv:?}"
                );
            }
        }
        // the made NURB is kept on the extrusion itself (no side memo), as upstream
        // keeps it on the object
        assert!(!surf.has_made_nurb());
        let SurfaceKind::SurfOfExtrusion(e) = surf.kind() else {
            panic!("an extrusion");
        };
        assert!(e.base().gw_nurb().is_some(), "the made NURB is kept");
        // a copy carries it (the copy constructor copies the source's NURB)
        let SurfaceKind::SurfOfExtrusion(c) = surf.clone().into_kind() else {
            panic!("an extrusion");
        };
        assert!(c.base().gw_nurb().is_some());
    }

    /// A planar quadratic B-spline in the z = 0 plane.
    fn arc_gen() -> Curve {
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
            CPoint::new(2.0, 0.0, 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    #[test]
    fn tangent_extrusions_share_only_the_common_ruling() {
        use crate::surface::bspline_coincide::extrusion::tangent_end;
        let k = k();
        // Sweep along X. The profiles run in opposite parameter directions
        // and their common edge only spans the overlap of the two sweeps.
        let profile = |x: f64, mid: f64, width: f64, height: f64, reverse: bool| {
            let mut poles = vec![
                CPoint::new(x, 0., 0., NOW),
                CPoint::new(x, mid, 0., NOW),
                CPoint::new(x, width, height, NOW),
            ];
            if reverse {
                poles.reverse();
            }
            let net = NurbCurve::new(poles, 2, vec![2., 2., 2., 4., 4., 4.]).unwrap();
            Curve::from(BSplineCurve::from_nurb(net, 3, false))
        };
        let a = profile(0., 1., 2., 4., false);
        let b = profile(3., 0.5, 1., 1.00003, true);
        let x = Vec3::new(1., 0., 0.);
        let tol = 5e-6;
        assert_eq!(tangent_end(&a, x, &b, -x, tol), Some([2., 4.]));
        assert_eq!(tangent_end(&b, -x, &a, x, tol), Some([4., 2.]));
        // A shorter copy and a gap below tolerance cannot certify separation.
        for h in [1., 1.000001] {
            let close = profile(3., 0.5, 1., h, true);
            assert_eq!(tangent_end(&a, x, &close, -x, tol), None);
        }
        // (u+u², 2.25u²) is tangent to z=y² at 0 but crosses again at u=1/2.
        let crossing = profile(3., 0.5, 2., 2.25, false);
        assert_eq!(tangent_end(&a, x, &crossing, -x, tol), None);

        let domain = Extent2d::from_bounds(2., 0., 4., 2.);
        let a = SurfOfExtrusion::new(&k, a, Vec3::ZERO, x, domain, false).unwrap();
        let b = SurfOfExtrusion::new(&k, b, 3. * x, -x, domain, true).unwrap();
        for (first, second) in [(&a, &b), (&b, &a)] {
            let r = first
                .intersect_with_surf_of_extrusion(&k, second, Some(tol))
                .unwrap();
            assert!(!r.needs_more_intersections);
            assert_eq!(r.curve_types, [TsectCurveType::Tangent]);
            let [line] = r.curves_3d.as_slice() else {
                panic!("expected one ruling")
            };
            let span = line.natural_interval();
            let start = line.evaluate_point(&k, span.min()).unwrap();
            let end = line.evaluate_point(&k, span.max()).unwrap();
            assert!((start == x && end == 2. * x) || (start == 2. * x && end == x));
        }
    }

    /// The same walls as the plain B-spline surfaces a record holds (#36877).
    #[test]
    fn tangent_b_spline_walls_share_only_the_common_ruling() {
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        use crate::surface::surf_of_extrusion::p2::tangent_ruling;
        use crate::surface::surface::Surface;
        let k = k();
        // The profile (0, 0), (0, mid), (width, height) swept from x = from
        // to x = from + 2.
        let wall = |from: f64, mid: f64, width: f64, height: f64| {
            let row = |x: f64| {
                vec![
                    CPoint::new(x, 0., 0., NOW),
                    CPoint::new(x, mid, 0., NOW),
                    CPoint::new(x, width, height, NOW),
                ]
            };
            let net = NurbSurface::new(
                vec![row(from), row(from + 2.)],
                1,
                2,
                vec![0., 0., 1., 1.],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap();
            Surface::from(BSplineSurface::from_nurb(net, false))
        };
        let a = wall(0., 1., 2., 4.);
        // half as wide, 3e-5 above a's y^2 at its far end
        let b = wall(1., 0.5, 1., 1.00003);
        for (first, second) in [(&a, &b), (&b, &a)] {
            let r = tangent_ruling(&k, first, second, Some(5e-6))
                .unwrap()
                .unwrap();
            assert_eq!(r.curve_types, [TsectCurveType::Tangent]);
            // the ruling y = z = 0 over the shared x in [1, 2]
            let span = r.curves_3d[0].natural_interval();
            let start = r.curves_3d[0].evaluate_point(&k, span.min()).unwrap();
            let end = r.curves_3d[0].evaluate_point(&k, span.max()).unwrap();
            assert_eq!(start.x.min(end.x), 1.);
            assert_eq!(start.x.max(end.x), 2.);
        }
        // coincident walls have no certified gap
        let same = wall(1., 0.5, 1., 1.);
        assert!(tangent_ruling(&k, &a, &same, Some(5e-6)).unwrap().is_none());
    }

    /// check-once: a face whose surface is an extrusion (a plane or cylinder fillet's round
    /// among them) has a content digest, so the incremental body check keeps it clean: the same
    /// for its copy, another for another extrusion.
    #[test]
    fn an_extrusion_surface_has_a_digest() {
        use crate::geom::content::{Content, Digest};
        use crate::surface::surface::Surface;
        let k = k();
        let extruded = |along: Vec3| {
            Surface::from(
                SurfOfExtrusion::new(
                    &k,
                    arc_gen(),
                    Point3::ZERO,
                    along,
                    Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                    false,
                )
                .unwrap(),
            )
        };
        let digest = |s: &Surface| {
            let mut d = Digest::new();
            s.content(&mut d).map(|()| d.finish())
        };
        let a = extruded(Vec3::new(0.0, 0.0, 2.0));
        let id = digest(&a);
        assert!(id.is_some(), "an extrusion of a spline has a digest");
        assert_eq!(id, digest(&a.clone()), "its copy has the same");
        assert_ne!(
            id,
            digest(&extruded(Vec3::new(0.0, 0.0, 3.0))),
            "another extrusion"
        );
    }

    #[test]
    fn canonical_extrusion_makes_a_lazy_line_nurb() {
        let k = k();
        let line = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0), 3);
        assert!(line.base().gw_nurb().is_none());
        let mut s = SurfOfExtrusion::create_canonical(&k, Curve::from(line), Vec3::Z).unwrap();
        assert!(s.base().gw_nurb().is_some());
        assert!(gen_base(s.gen().unwrap()).unwrap().gw_nurb().is_some());
        s.adjust_step_uv_domain(&k, &Extent2d::from_bounds(0.0, -2.0, 1.0, 3.0))
            .unwrap();
        let p = s.evaluate_step_point(&k, Point2::new(0.25, 0.5)).unwrap();
        assert!((p - Vec3::new(0.25, 0.0, 0.75)).length() < 1e-12);

        let line = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0), 3);
        let s = SurfOfExtrusion::new(
            &k,
            Curve::from(line),
            Vec3::ZERO,
            Vec3::Z,
            Extent2d::from_bounds(-0.5, -2.0, 2.0, 3.0),
            true,
        )
        .unwrap();
        assert!(s.base().gw_nurb().is_some());
        assert!((s.curve_point - Vec3::new(-0.5, 0.0, -0.5)).length() < 1e-12);
    }

    #[test]
    fn canonical_perpendicular_extrusion() {
        let k = k();
        let s = SurfOfExtrusion::create_canonical(&k, arc_gen(), Vec3::new(0.0, 0.0, 2.0)).unwrap();
        assert_eq!(s.orientation(), CurveOrientType::Perpendicular);
        assert!(s.is_kind_of(SurfOfExtrusion::TYPE).unwrap());
        assert_eq!(s.type_string(), "SmSurfOfExtrusion");
        let d = s.step_uv_domain();
        assert_eq!(d.min().y, -INFINITE_PARAMETER);
        let p = s.evaluate_step_point(&k, Point2::new(0.5, 1.0)).unwrap();
        assert!((p.z - 2.0).abs() < 1e-12);
        let ders = s.evaluate_step(&k, Point2::new(0.5, 1.0), 2, 2).unwrap();
        assert_eq!(ders.len(), 9);
        assert_eq!(ders[1], Vec3::new(0.0, 0.0, 2.0));
        assert!(s.evaluate_step(&k, Point2::new(0.5, 1.0), 6, 6).is_err());
        // order 5 of a B-spline generator: upstream overruns sm_CrvDerivs' rows (UB-80,
        // UB-33); the port evaluates it
        let d5 = s.evaluate_step(&k, Point2::new(0.5, 1.0), 5, 5).unwrap();
        assert_eq!(d5.len(), 36);
        assert_eq!(d5[1], Vec3::new(0.0, 0.0, 2.0));
    }

    /// WR-61: the unit X line swept along Z, with the analytic domain `domain`.
    fn step_clamp_line_surface(k: &Kernel, domain: Extent2d, swap_uv: bool) -> SurfOfExtrusion {
        let line = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3);
        SurfOfExtrusion::new(k, Curve::from(line), Point3::ZERO, Vec3::Z, domain, swap_uv).unwrap()
    }

    /// WR-61: a line that already has its NURB (`CreateLineSegment`), so the finite
    /// constructor does not trim the generator's own STEP interval to the surface's U
    /// interval: the surface can hold a U domain that is a strict subset of `[0, 1]`.
    fn step_clamp_owned_line_surface(k: &Kernel, domain: Extent2d) -> SurfOfExtrusion {
        let line =
            Line::create_line_segment(3, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), None).unwrap();
        SurfOfExtrusion::new(k, Curve::from(line), Point3::ZERO, Vec3::Z, domain, false).unwrap()
    }

    #[test]
    fn step_evaluators_clamp_to_the_surface_domain() {
        let k = k();

        // V outside the domain [0, 3] of the unit X line swept along Z: the parameters
        // are clamped to the surface's domain (WR-61); the pinned C++ extrapolates with
        // the caller's `crUV`, to (0.5, 0, 4).
        let s = step_clamp_line_surface(&k, Extent2d::from_bounds(0.0, 0.0, 1.0, 3.0), false);
        assert_eq!(s.anal_uv_domain, Extent2d::from_bounds(0.0, 0.0, 1.0, 3.0));
        assert_eq!(s.step_uv_domain(), s.anal_uv_domain);
        assert_eq!(
            s.evaluate_step_point(&k, Point2::new(0.5, 4.0)).unwrap(),
            Vec3::new(0.5, 0.0, 3.0)
        );

        // A generator whose own STEP interval is [0, 1] under a surface U domain of
        // [0.2, 0.8]: u = 0.9 is inside the generator and outside the surface, and the
        // clamp is the surface's.
        let s = step_clamp_owned_line_surface(&k, Extent2d::from_bounds(0.2, 0.0, 0.8, 3.0));
        assert_eq!(s.anal_uv_domain, Extent2d::from_bounds(0.2, 0.0, 0.8, 3.0));
        assert_eq!(
            gen_step_interval(s.gen().unwrap()).unwrap(),
            Extent1d::from_min_max(0.0, 1.0)
        );
        assert_eq!(
            s.evaluate_step_point(&k, Point2::new(0.9, 1.0)).unwrap(),
            Vec3::new(0.8, 0.0, 1.0)
        );

        // The matrix: position and the pure derivatives, both coordinates clamped; an
        // entry upstream does not write keeps the caller's value and a short array is
        // refused.
        let mut d = vec![Vec3::new(9.0, 9.0, 9.0); 4];
        s.evaluate_step_into(&k, Point2::new(0.9, 4.0), 1, 1, &mut d)
            .unwrap();
        assert_eq!(d[0], Vec3::new(0.8, 0.0, 3.0));
        assert_eq!(d[1], Vec3::Z);
        assert_eq!(d[2], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(d[3], Vec3::new(9.0, 9.0, 9.0), "untouched entry");
        let mut short = [Vec3::ZERO; 3];
        assert_eq!(
            s.evaluate_step_into(&k, Point2::new(0.9, 4.0), 2, 2, &mut short)
                .unwrap_err(),
            SolidError::invalid_input(OP_EVAL_STEP, "derivative array too short")
        );

        // A missing generator and an order above the limit keep their exact errors.
        let empty = SurfOfExtrusion::empty();
        assert_eq!(
            empty
                .evaluate_step_point(&k, Point2::new(0.5, 0.5))
                .unwrap_err(),
            SolidError::surface(OP_GEN, SurfaceFailure::SurfaceWithoutGenerator)
        );
        assert_eq!(
            empty
                .evaluate_step(&k, Point2::new(0.5, 0.5), 0, 0)
                .unwrap_err(),
            SolidError::surface(OP_GEN, SurfaceFailure::SurfaceWithoutGenerator)
        );
        assert_eq!(
            s.evaluate_step(&k, Point2::new(0.5, 0.5), 6, 0)
                .unwrap_err(),
            SolidError::surface(
                OP_EVAL_STEP,
                SurfaceFailure::DerivativeOrderTooHigh { max: MAX_DERIV }
            )
        );
        assert_eq!(
            s.evaluate_step(&k, Point2::new(0.5, 0.5), 0, 6)
                .unwrap_err(),
            SolidError::surface(
                OP_EVAL_STEP,
                SurfaceFailure::DerivativeOrderTooHigh { max: MAX_DERIV }
            )
        );

        // A copy of a surface without generator and a non-uniform scale are the caller's.
        assert_eq!(
            empty.copy().unwrap_err(),
            SolidError::surface(OP_COPY, SurfaceFailure::SurfaceWithoutGenerator)
        );
        let mut scaled = s.clone();
        assert_eq!(
            scaled
                .transform(
                    &k,
                    &Axis2Placement::IDENTITY,
                    Some(Vec3::new(1.0, 2.0, 1.0))
                )
                .unwrap_err(),
            SolidError::surface(OP_XFORM, SurfaceFailure::ScaleNotUniform)
        );

        // Reparameterising a surface without generator: the NURB is not made, and the
        // make's missing generator is the cause.
        let mut unmade = SurfOfExtrusion::empty();
        let mut unit = Extent2d::new();
        unit.add_point(Point2::new(0.0, 0.0));
        unit.add_point(Point2::new(1.0, 1.0));
        let e = unmade.reparameterize(&k, &unit).unwrap_err();
        assert_eq!(e.operation(), OP_REPARAM);
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NurbNotMade));
        assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(
            e.cause().and_then(SolidError::surface_failure),
            Some(&SurfaceFailure::SurfaceWithoutGenerator)
        );
    }

    #[test]
    fn step_clamp_reads_the_analytic_domain_with_out_of_bounds_off() {
        let k = k();

        // V outside [0, 3] on the unit X line swept along Z.
        let s = step_clamp_line_surface(&k, Extent2d::from_bounds(0.0, 0.0, 1.0, 3.0), false);
        assert_eq!(
            s.evaluate_step_point(&k, Point2::new(0.5, 4.0)).unwrap(),
            Vec3::new(0.5, 0.0, 3.0)
        );

        // U outside the surface's [0.2, 0.8] but inside the generator's [0, 1]: the
        // clamp is the surface's.
        let s = step_clamp_owned_line_surface(&k, Extent2d::from_bounds(0.2, 0.0, 0.8, 3.0));
        assert_eq!(s.anal_uv_domain, Extent2d::from_bounds(0.2, 0.0, 0.8, 3.0));
        assert_eq!(
            gen_step_interval(s.gen().unwrap()).unwrap(),
            Extent1d::from_min_max(0.0, 1.0)
        );
        assert_eq!(
            s.evaluate_step_point(&k, Point2::new(0.9, 1.0)).unwrap(),
            Vec3::new(0.8, 0.0, 1.0)
        );
        assert_eq!(
            s.evaluate_step_point(&k, Point2::new(0.9, 4.0)).unwrap(),
            Vec3::new(0.8, 0.0, 3.0)
        );

        // The matrix: position and the pure derivatives, both coordinates clamped.
        let d = s.evaluate_step(&k, Point2::new(0.9, 4.0), 2, 2).unwrap();
        assert_eq!(d.len(), 9);
        assert_eq!(d[0], Vec3::new(0.8, 0.0, 3.0));
        assert_eq!(d[1], Vec3::Z);
        assert_eq!(d[2], Vec3::ZERO);
        assert_eq!(d[3], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(d[4], Vec3::ZERO);
        assert_eq!(d[6], Vec3::ZERO);

        // `SwapUV` does not decide which domain the clamp reads (upstream ignores it
        // in both bodies).
        let swapped = step_clamp_line_surface(&k, Extent2d::from_bounds(0.0, 0.0, 1.0, 3.0), true);
        assert_eq!(
            swapped
                .evaluate_step_point(&k, Point2::new(0.5, 4.0))
                .unwrap(),
            Vec3::new(0.5, 0.0, 3.0)
        );

        // In-domain and exact-boundary parameters are evaluated as given: the line's
        // point `(u, 0, v)` and its matrix, unclamped.
        for uv in [
            Point2::new(0.5, 1.5),
            Point2::new(0.2, 0.0),
            Point2::new(0.8, 3.0),
            Point2::new(0.2, 3.0),
            Point2::new(0.8, 0.0),
            Point2::new(0.5, 3.0),
        ] {
            let at = Vec3::new(uv.x, 0.0, uv.y);
            assert_eq!(
                s.evaluate_step_point(&k, uv).unwrap(),
                at,
                "point at {uv:?}"
            );
            let d = s.evaluate_step(&k, uv, 2, 2).unwrap();
            assert_eq!(d[0], at, "matrix at {uv:?}");
            assert_eq!(d[1], Vec3::Z, "matrix at {uv:?}");
            assert_eq!(d[3], Vec3::new(1.0, 0.0, 0.0), "matrix at {uv:?}");
        }

        // Out-of-bounds evaluation extrapolates, unclamped.
        let mut oob = step_clamp_owned_line_surface(&k, Extent2d::from_bounds(0.2, 0.0, 0.8, 3.0));
        oob.set_out_of_bounds_enabled(true);
        assert_eq!(
            oob.evaluate_step_point(&k, Point2::new(0.9, 4.0)).unwrap(),
            Vec3::new(0.9, 0.0, 4.0)
        );
    }

    #[test]
    fn step_clamp_overrides_the_generator_flag() {
        // A B-spline generator whose own out-of-bounds flag is on under a surface
        // whose flag is off: `EvaluateSTEP` evaluates a copy with the surface's flag,
        // `EvaluateSTEPPoint` the generator itself.
        let mut g = arc_gen();
        gen_base_mut(&mut g)
            .unwrap()
            .set_out_of_bounds_enabled(true);
        let k = k();
        let s = SurfOfExtrusion::new(
            &k,
            g,
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        assert!(gen_base(s.gen().unwrap())
            .unwrap()
            .is_out_of_bounds_enabled());
        assert!(!s.is_out_of_bounds_enabled());
        // u = 1.5 is outside both domains: both evaluators clamp it to u = 1 first, so
        // the generator's flag does not change the point (the pinned C++ extrapolates
        // the generator for the point, to the quadratic's Bernstein form at 1.5,
        // (3, -1.5, 1)).
        assert_eq!(
            s.evaluate_step_point(&k, Point2::new(1.5, 0.5)).unwrap(),
            Vec3::new(2.0, 0.0, 1.0)
        );
        assert_eq!(
            s.evaluate_step(&k, Point2::new(1.5, 0.5), 1, 1).unwrap()[0],
            Vec3::new(2.0, 0.0, 1.0)
        );

        // The same generator with its flag off gives the same point.
        let k_off = Kernel::default();
        let s_off = SurfOfExtrusion::new(
            &k_off,
            arc_gen(),
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        assert!(!gen_base(s_off.gen().unwrap())
            .unwrap()
            .is_out_of_bounds_enabled());
        assert_eq!(
            s_off
                .evaluate_step_point(&k_off, Point2::new(1.5, 0.5))
                .unwrap(),
            Vec3::new(2.0, 0.0, 1.0)
        );
    }

    #[test]
    fn conversions_round_trip() {
        let k = k();
        let mut s = SurfOfExtrusion::new(
            &k,
            arc_gen(),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 1.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 3.0),
            true,
        )
        .unwrap();
        s.make_nurb(&k).unwrap();
        assert_eq!(s.orientation(), CurveOrientType::Independent);
        let n = s
            .convert_uv_from_step_to_nurbs(&k, Point2::new(0.25, 1.5))
            .unwrap();
        let back = s.convert_uv_from_nurbs_to_step(&k, n).unwrap();
        assert!((back.x - 0.25).abs() < 1e-12 && (back.y - 1.5).abs() < 1e-12);
        assert!(s.approx_eq(&k, &s.copy().unwrap()).unwrap());
    }

    #[test]
    fn conversions_need_the_nurb() {
        let k = Kernel::default();
        let mut s = SurfOfExtrusion::new(
            &k,
            arc_gen(),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 1.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 3.0),
            false,
        )
        .unwrap();
        assert!(s
            .convert_uv_from_step_to_nurbs(&k, Point2::new(0.25, 1.5))
            .is_err());
        assert!(s
            .convert_uv_from_nurbs_to_step(&k, Point2::new(0.25, 1.5))
            .is_err());
        s.make_nurb(&k).unwrap();
        assert!(s
            .convert_uv_from_step_to_nurbs(&k, Point2::new(0.25, 1.5))
            .is_ok());
    }

    #[test]
    fn empty_surface_has_no_generator() {
        let s = SurfOfExtrusion::empty();
        assert!(s.copy().is_err());
        assert!(s.max_analytic_domain(&k()).is_err());
    }

    fn full_circle(k: &Kernel) -> Curve {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let e = Ellipse::new_circle(
            k,
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent1d::from_min_max(0.0, 360.0),
            1.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        Curve::from(e)
    }

    /// A closed planar B-spline (degree 1 square) in the z = 0 plane.
    fn closed_gen() -> Curve {
        let pw = vec![
            CPoint::new(1.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 1.0, 0.0, NOW),
            CPoint::new(-1.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, -1.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 1, vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    #[test]
    fn seam_inversion_follows_the_guess() {
        let k = k();
        for (gen, seam) in [(full_circle(&k), false), (closed_gen(), true)] {
            let s = SurfOfExtrusion::create_canonical(&k, gen, Vec3::new(0.0, 0.0, 2.0)).unwrap();
            assert_eq!(s.orientation(), CurveOrientType::Perpendicular);
            let dom = s.step_uv_domain();
            let p = Point3::new(1.0, 0.0, 0.5);
            let (uv, loc) = s.step_inversion(&k, &dom, p, 1e-6, None).unwrap();
            let want = if seam {
                LocationType::USeam
            } else {
                LocationType::Interior
            };
            assert_eq!(loc, want);
            assert!((uv.y - 0.25).abs() < 1e-9);
            let (uv, _) = s
                .step_inversion(&k, &dom, p, 1e-6, Some(Point2::new(300.0, 0.0)))
                .unwrap();
            if seam {
                assert_eq!(uv.x, dom.max().x);
            }
            assert!(s
                .step_inversion(&k, &dom, Point3::new(2.0, 0.0, 0.5), 1e-6, None)
                .is_err());
        }
    }

    #[test]
    fn directrix_spans_the_extrusion() {
        let k = k();
        let mut s = SurfOfExtrusion::new(
            &k,
            arc_gen(),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Extent2d::from_bounds(0.0, -1.0, 1.0, 2.0),
            false,
        )
        .unwrap();
        s.make_nurb(&k).unwrap();
        let d = s
            .create_directrix_from_point(&k, Point3::new(1.0, 0.5, 0.25), 1e-6)
            .unwrap();
        let a = d.evaluate_point(d.natural_interval().min()).unwrap();
        let b = d.evaluate_point(d.natural_interval().max()).unwrap();
        assert!((a.z + 1.0).abs() < 1e-12 && (b.z - 2.0).abs() < 1e-12);
        // a non-isotropic scale is refused, an isotropic one scales the vector
        assert!(s
            .transform(
                &k,
                &Axis2Placement::IDENTITY,
                Some(Vec3::new(1.0, 2.0, 1.0))
            )
            .is_err());
        s.transform(
            &k,
            &Axis2Placement::IDENTITY,
            Some(Vec3::new(2.0, 2.0, 2.0)),
        )
        .unwrap();
        assert_eq!(s.extrusion_vector(), Vec3::new(0.0, 0.0, 2.0));
    }

    /// A closed tangent-continuous cubic in the z = 0 plane (periodic).
    fn periodic_gen() -> Curve {
        let pw = vec![
            CPoint::new(1.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
            CPoint::new(-1.0, 1.0, 0.0, NOW),
            CPoint::new(-1.0, -1.0, 0.0, NOW),
            CPoint::new(1.0, -1.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
        ];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 1.0, 1.0];
        let cur = NurbCurve::new(pw, 3, knots).unwrap();
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    /// `GetDegree` makes a lazy extrusion's NURB first: a straight generator extruded is
    /// bilinear, so a long step on it crosses no seam (`sm_CrossedSeamOrPole`), and it is
    /// no analytic-low-degree surface for the cache tolerances unless its NURB says so.
    #[test]
    fn lazy_extrusion_degree_callers_see_the_made_nurb() {
        use crate::surface::surface::p1::crossed_seam_or_pole;
        use crate::surface::surface::Surface;
        let k = k();
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(2.0, 1.0, 0.0, NOW),
        ];
        let line = NurbCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(line, 1, false));
        let lazy = SurfOfExtrusion::new(
            &k,
            gen,
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        assert!(lazy.base().gw_nurb().is_none());
        let surf = Surface::from(lazy);
        assert_eq!(
            surf.degree(SurfParamType::U),
            0,
            "the stored base has no NURB"
        );
        assert_eq!(surf.degree_with_nurb(&k, SurfParamType::U).unwrap(), 1);
        assert_eq!(surf.degree_with_nurb(&k, SurfParamType::V).unwrap(), 1);
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let crossed = crossed_seam_or_pole(
            &k,
            &surf,
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 1.0),
            &dom,
        )
        .unwrap();
        assert!(!crossed, "bilinear: never a seam");
    }

    /// `GetKnots` makes a lazy extrusion's NURB first, also through a STEP surface's
    /// base `GetDegree`: `knots_with_nurb` answers the made NURB's knots.
    #[test]
    fn lazy_extrusion_knots_read_the_made_nurb() {
        use crate::surface::surface::{StepSurface, Surface};
        let k = k();
        let lazy = SurfOfExtrusion::new(
            &k,
            arc_gen(),
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        assert!(lazy.base().gw_nurb().is_none());
        let made = lazy.clone_exact().base_with_nurb(&k).unwrap().into_owned();
        let surf = Surface::from(lazy.clone_exact());
        for param in [SurfParamType::U, SurfParamType::V] {
            let want = made.knots(param, None).unwrap();
            if param == SurfParamType::U {
                assert!(surf.knots(param, None).is_err(), "the stored base has none");
            }
            assert_eq!(surf.knots_with_nurb(&k, param, None).unwrap(), want);
            // the made NURB is kept: the stored base now answers it too
            assert_eq!(surf.knots(param, None).ok(), Some(want));
        }
        // a STEP surface's knots: its domain ends, each `degree + 1` times
        let step = Surface::from(StepSurface::new(Surface::from(lazy), true).unwrap());
        let (_, mults) = step.knots_with_nurb(&k, SurfParamType::U, None).unwrap();
        let degree = made.degree(SurfParamType::U);
        assert!(degree > 0);
        assert!(mults.iter().all(|&m| m == degree + 1), "{mults:?}");
    }

    /// The virtual `GetKnots` of `SurfaceMaxDistanceBetween` (through `SurfaceEvaluate`),
    /// `SnapToKnots` and `GetDomainWithContinuity` make a lazy extrusion's NURB first
    /// instead of failing on the NURB-less base.
    #[test]
    fn lazy_extrusion_knot_callers_make_the_nurb() {
        use crate::geom::geom_utility::p2::ContinuityType;
        use crate::math::Vec2;
        use crate::surface::surface::p2::SurfaceEvaluate;
        use crate::surface::surface::Surface;
        let k = k();
        let lazy = SurfOfExtrusion::new(
            &k,
            arc_gen(),
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            false,
        )
        .unwrap();
        assert!(lazy.base().gw_nurb().is_none());
        let made = lazy.clone_exact().base_with_nurb(&k).unwrap().into_owned();
        let surf = Surface::from(lazy.clone_exact());
        assert!(
            surf.knots(SurfParamType::U, None).is_err(),
            "the stored base has none"
        );
        for param in [SurfParamType::U, SurfParamType::V] {
            let want = made.knots(param, None).unwrap();
            assert_eq!(
                SurfaceEvaluate::knots(&surf, &k, param, None).unwrap(),
                want
            );
        }
        let (u_knots, _) = made.knots(SurfParamType::U, None).unwrap();
        let first = u_knots[0];
        let snapped = surf
            .snap_to_knots(&k, Point2::new(first + 1e-12, 0.5), 1e-9)
            .unwrap();
        assert_eq!(snapped.x, first);
        let dom = surf
            .domain_with_continuity(
                &k,
                ContinuityType::G1,
                Point2::new(0.5, 0.5),
                Vec2::new(1.0, 0.0),
            )
            .unwrap();
        assert!(dom.min().x <= 0.5 && dom.max().x >= 0.5, "{dom:?}");
    }

    #[test]
    fn seam_drop_keeps_the_inward_end() {
        let k = k();
        let s = SurfOfExtrusion::create_canonical(&k, periodic_gen(), Vec3::new(0.0, 0.0, 2.0))
            .unwrap();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let drop = |v: Option<Vec3>| {
            s.drop_point_fast::<CurveHandle>(
                &k,
                &dom,
                SolverOperation::Intersect,
                Point3::new(1.0, 0.0, 0.2),
                v,
                1e-6,
                None,
                SolutionRequested::All,
                None,
            )
            .unwrap()
        };
        let all = drop(None);
        assert_eq!(all.len(), 2);
        let ins = drop(Some(Vec3::new(0.0, 1.0, 0.0)));
        let outs = drop(Some(Vec3::new(0.0, -1.0, 0.0)));
        assert_eq!(ins.len(), 1);
        assert_eq!(outs.len(), 1);
        assert_eq!(ins.as_slice()[0].start.parameters[0], 0.0);
        assert_eq!(outs.as_slice()[0].start.parameters[0], 1.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
