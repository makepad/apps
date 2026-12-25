
    use super::*;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::math::INFINITE_PARAMETER;
    use crate::nurbs::b_spline_curve::p1::NurbCircleParam;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    fn k() -> Kernel {
        Kernel::default()
    }

    /// The cubic generator of `TestSmGeneral.cpp` (`CreateCanonical` about Z).
    fn bezier() -> Curve {
        let pts = [
            [2.0, 0.0, 0.0],
            [2.5, 0.4, 0.5],
            [3.2, -0.2, 1.7],
            [2.7, 0.3, 3.0],
        ];
        let pw = pts
            .iter()
            .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
            .collect();
        let cur = NurbCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    fn cone() -> SurfOfRevolution {
        let mut l = Line::from_points(Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 3.0), 3);
        l.make_nurb().unwrap();
        SurfOfRevolution::create_canonical(
            &k(),
            Curve::from(l),
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 3.0),
            false,
        )
        .unwrap()
    }

    #[test]
    fn polar_rebuild_retains_the_original_curve_identity() {
        let mut kernel = k();
        let mut revolution = cone();
        let mut original = revolution.polar_curve.take().unwrap();
        let key = kernel
            .context
            .geometry_key(original.notify_identity_slot())
            .unwrap();
        let before = original.evaluate_point(&kernel, 0.25).unwrap();
        let original = std::cell::RefCell::new(Some(original));
        revolution
            .rebuild_polar_converter(&kernel, &|_, _, _, _| {
                Ok(original.borrow_mut().take().unwrap())
            })
            .unwrap();
        assert!(original.borrow().is_none());
        let mut moved = Vec::new();
        moved.push(revolution);
        for _ in 0..16 {
            moved.push(cone());
        }
        let retained = &moved[0];
        let curve = retained.polar_curve.as_ref().unwrap();
        assert_eq!(curve.notify_key(), Some(key));
        assert_eq!(curve.evaluate_point(&kernel, 0.25).unwrap(), before);
        assert!(retained.polar_curve().is_some());
        for copy in [
            retained.clone(),
            retained.clone_exact(),
            retained.clone_for_evaluation(0).unwrap(),
        ] {
            let copied = copy.polar_curve.as_ref().unwrap();
            assert_eq!(copied.notify_key(), None);
            assert_eq!(copied.evaluate_point(&kernel, 0.25).unwrap(), before);
        }
        assert_eq!(
            retained.polar_curve.as_ref().unwrap().notify_key(),
            Some(key)
        );
    }

    #[test]
    fn canonical_line_is_a_cone() {
        let s = cone();
        assert!(s.planar_generator());
        assert!(s.have_polar_conversion());
        assert_eq!(
            s.step_uv_domain(),
            Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0)
        );
        assert!(s.is_kind_of(SurfOfRevolution::TYPE).unwrap());
        assert!(s.is_bounded().unwrap());
        // half way up, a quarter turn: radius 1.5 at height 1.5 on the Y axis
        let p = s.evaluate_step_point(&k(), Point2::new(90.0, 0.5)).unwrap();
        assert!((p - Vec3::new(0.0, 1.5, 1.5)).length() < 1e-12);
        // the STEP domain clamps without out-of-bounds evaluation
        let q = s.evaluate_step_point(&k(), Point2::new(90.0, 2.0)).unwrap();
        assert!((q - Vec3::new(0.0, 1.0, 3.0)).length() < 1e-12);
        let (ivl, param) = s.gen_dir_param_extent();
        assert_eq!(param, SurfParamType::V);
        assert_eq!((ivl.min(), ivl.max()), (0.0, 1.0));
        let m = s.max_analytic_domain(&k()).unwrap();
        assert_eq!((m.min().x, m.max().x), (0.0, 360.0));
    }

    #[test]
    fn step_derivatives_are_per_degree() {
        let s = cone();
        let d = s.evaluate_step(&k(), Point2::new(0.0, 0.0), 1, 1).unwrap();
        assert_eq!(d.len(), 4);
        // Du at u = 0 on radius 2: 2 * PI / 180 along Y
        let du = d.get(2).copied().unwrap();
        assert!((du - Vec3::new(0.0, 2.0 * PI / 180.0, 0.0)).length() < 1e-12);
        let e = s
            .evaluate_step(&k(), Point2::new(0.0, 0.0), 4, 4)
            .unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::DerivativeOrderTooHigh { max: 3 })
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        // Boundary iso curves request pure U derivatives, despite C++'s
        // debug-only equal-order assertion. These are all defined in release.
        let sweep = s.evaluate_step(&k(), Point2::new(0.0, 0.0), 3, 0).unwrap();
        assert_eq!(sweep.len(), 4);
        assert_eq!(sweep[1], du);
        assert!((sweep[2] - Vec3::new(-2.0 * det::powi(PI / 180.0, 2), 0.0, 0.0)).length() < 1e-12);
        assert!((sweep[3] - Vec3::new(0.0, -2.0 * det::powi(PI / 180.0, 3), 0.0)).length() < 1e-12);
    }

    #[test]
    fn sweep_iso_curve_is_a_circle() {
        let s = cone();
        let iso = s
            .create_iso_parametric_curve(&k(), SurfParamType::V, 0.5, None)
            .unwrap();
        let CurveKind::Ellipse(e) = iso.curve.kind() else {
            panic!("not a circle");
        };
        assert!(e.is_circle_class());
        assert!((e.radius() - 1.5).abs() < 1e-12);
        let d = s.create_directrix_at_generator_param(&k(), 0.5).unwrap();
        assert!((d.radius - 1.5).abs() < 1e-12);
        assert!((d.axis_point - Vec3::new(0.0, 0.0, 1.5)).length() < 1e-12);
        let e = s
            .create_directrix_at_generator_param(&k(), 1.5)
            .unwrap_err();
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::ParameterOutsideGenerator)
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        // the generator direction is a B-spline
        let gen = s
            .create_iso_parametric_curve(&k(), SurfParamType::U, 0.5, None)
            .unwrap();
        assert!(matches!(gen.curve.kind(), CurveKind::BSpline(_)));
    }

    /// #32353: the profile starts `r` = 2e-5 off the axis, 4000 along it from the axis point, as
    /// a round of radius 4000 does beside one 2e-5 wider. The axis kept is the one given, and
    /// the circle its start turns in has radius `r`: both to the rounding of the start point,
    /// which is `4000 eps` (9e-13). The product with the whole vector tilted the axis by
    /// `4000 eps / r`, and `sqrt(|v|^2 - 4000^2)` steps by 4e-5.
    #[test]
    fn a_profile_starting_near_the_axis_and_far_along_it_keeps_the_axis_and_its_circle() {
        let (r, h) = (2e-5, 4000.0);
        // the axis, and a direction square to it
        let turned = [
            Vec3::new(2.0, -3.0, 6.0) / 7.0,
            Vec3::new(3.0, 6.0, 2.0) / 7.0,
        ];
        for [z, x] in [[Vec3::Z, Vec3::new(1.0, 0.0, 0.0)], turned] {
            let mut l = Line::from_points(x * r + z * h, x * h, 3);
            l.make_nurb().unwrap();
            let s = SurfOfRevolution::create_canonical(&k(), Curve::from(l), Vec3::ZERO, z, false)
                .unwrap();
            let tilt = s.position.z_axis().cross(z).length();
            assert!(tilt < 4.0 * f64::EPSILON, "the axis turned by {tilt:e}");
            let iso = s
                .create_iso_parametric_curve(&k(), SurfParamType::V, 0.0, None)
                .unwrap();
            let CurveKind::Ellipse(e) = iso.curve.kind() else {
                panic!("not a circle");
            };
            let off = (e.radius() - r).abs();
            assert!(off < 4.0 * h * f64::EPSILON, "radius {:e}", e.radius());
        }
    }

    /// #32353: a cone whose tip lies on a slanted axis, `h` along it from the axis point. The tip
    /// rounds to within `h eps` of the axis (1e-10 at 1e6), which leaves its direction from the
    /// axis to rounding alone, or none at all. Every such cone builds, about the axis given: the
    /// product with the whole vector tilted it by up to 54 degrees.
    #[test]
    fn a_cone_with_its_tip_on_a_slanted_axis_keeps_the_axis() {
        // the axis, and a direction square to it
        let z = Vec3::new(2.0, 3.0, 5.0).unitize().unwrap();
        let x = Vec3::new(3.0, -2.0, 0.0).unitize().unwrap();
        for p in [Vec3::ZERO, Vec3::new(100_000.1, -200_000.2, 50_000.3)] {
            for i in 1..=200 {
                let h = f64::from(i) * 5000.1;
                let mut l = Line::from_points(p + z * h, p + x * h, 3);
                l.make_nurb().unwrap();
                let s = SurfOfRevolution::create_canonical(&k(), Curve::from(l), p, z, false)
                    .unwrap_or_else(|e| panic!("a tip {h} along the axis: {e:?}"));
                let tilt = s.position.z_axis().cross(z).length();
                // the frame is remade where its Y is more than `EFF_ZERO` from square
                assert!(tilt < 2.0 * EFF_ZERO, "{h}: turned by {tilt:e}");
            }
        }
    }

    #[test]
    fn nurbs_to_step_round_trip() {
        let s = cone();
        let step = s
            .convert_uv_from_nurbs_to_step(&k(), Point2::new(0.0, 0.25))
            .unwrap();
        assert!(step.x.abs() < 1e-12);
        assert!((step.y - 0.25).abs() < 1e-12);
    }

    #[test]
    fn generator_rotation_and_equality() {
        let k = k();
        let s =
            SurfOfRevolution::create_canonical(&k, bezier(), Vec3::ZERO, Vec3::Z, false).unwrap();
        assert!(!s.planar_generator());
        let g = s.create_generator_from_angle(&k, 90.0).unwrap();
        let p = g.evaluate_point(&k, 0.0).unwrap();
        assert!((p - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-12);
        let c = s.clone();
        assert!(s.approx_eq(&k, &c).unwrap());
        let mut t = s.clone();
        t.toggle_swap_uv_bit();
        assert!(!s.approx_eq(&k, &t).unwrap());
        // a non-planar generator needs the general intersector
        let plane = Plane::from_normal(Vec3::ZERO, Vec3::Z);
        let (more, x) = s
            .intersect_with_plane(
                &k,
                &plane,
                &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
                None,
            )
            .unwrap();
        assert!(more && x.curves_3d.is_empty());
        // a planar one is intersected here (the plane has no owner)
        let mut plane = plane;
        plane.make_nurb().unwrap();
        let r = cone().intersect_with_plane(
            &k,
            &plane,
            &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
            None,
        );
        assert!(r.is_ok_and(|(_, x)| x.curves_3d.len() == x.curve_types.len()));
    }

    /// A lazy line generator (`Line::from_points`, no NURB yet, as upstream's two-point
    /// `SmLine`) reaches `new`'s on-plane test, where upstream's virtual `MakeNurb` makes
    /// its NURB. The profile `(1, 0, 0)`–`(2, 0, 1)` about Z is `S(u, v) = Rz(u) λ(v)`
    /// (`u` in degrees, `v` the line's parameter on `[0, 1]`): `λ(1) = (2, 0, 1)` turned by
    /// 90° is `(0, 2, 1)`, and the profile lies on the X/Z plane.
    #[test]
    fn a_lazy_line_generator_revolves_through_its_on_plane_test() {
        for fixes in [
            crate::kernel::UpstreamFixes::default(),
            crate::kernel::UpstreamFixes::all(),
        ] {
            let k = Kernel {
                fixes,
                ..Kernel::default()
            };
            let line = Line::from_points(Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 1.0), 3);
            assert!(line.base().gw_nurb().is_none());
            let s = SurfOfRevolution::create_canonical(
                &k,
                Curve::from(line),
                Vec3::ZERO,
                Vec3::Z,
                false,
            )
            .unwrap();
            assert!(s.planar_generator);
            let p = s.evaluate_step_point(&k, Point2::new(90.0, 1.0)).unwrap();
            assert!((p - Vec3::new(0.0, 2.0, 1.0)).length() <= 1e-12, "{p:?}");
        }
    }

    #[test]
    fn line_on_axis_has_no_frame() {
        let mut l = Line::from_points(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0), 3);
        l.make_nurb().unwrap();
        let r =
            SurfOfRevolution::create_canonical(&k(), Curve::from(l), Vec3::ZERO, Vec3::Z, false);
        assert!(matches!(&r, Err(e) if e.upstream_status() == Some(crate::error::SM_ERR)));
    }

    /// 2^-18, a start radius whose direction is lost 4 from the axis at 128 from the origin.
    const NARROW: f64 = 1.0 / 262_144.0;

    /// The whole turn of the line from `(near, 0, 0)` to `to` about the z axis through
    /// `(128, 0, 0)`, its points given from there (#33133).
    fn narrow_start(k: &Kernel, near: f64, to: Vec3) -> SurfOfRevolution {
        narrow_start_over(k, near, to, (0.0, 360.0))
    }

    /// [`narrow_start`] over the sweep `sweep` (start and end angle, in degrees).
    fn narrow_start_over(k: &Kernel, near: f64, to: Vec3, sweep: (f64, f64)) -> SurfOfRevolution {
        let origin = Vec3::new(128.0, 0.0, 0.0);
        let near = Vec3::new(near, 0.0, 0.0);
        let mut l = Line::from_points(origin + near, origin + to, 3);
        l.make_nurb().unwrap();
        let domain = Extent2d::from_bounds(sweep.0, 0.0, sweep.1, 1.0);
        let mut s =
            SurfOfRevolution::new(k, Curve::from(l), origin, Vec3::X, Vec3::Y, domain, false)
                .unwrap();
        s.make_nurb(k).unwrap();
        s
    }

    fn polar_radius(s: &SurfOfRevolution) -> f64 {
        let Some(CurveKind::Ellipse(e)) = s.polar_curve.as_ref().map(Curve::kind) else {
            panic!("the polar curve is a circle");
        };
        e.radius().abs()
    }

    /// The far end's circle is chosen by where the generator's ends are, not by how the line
    /// is parameterised: its NURB interval stretched from `[0, 1]` to `[0, 1e9]` is the same
    /// segment, and the polar circle is the far one before and after (#33133). Its ends read
    /// at STEP parameters as if they were NURB ones, the far radius came out as the near one.
    #[test]
    fn the_far_polar_circle_is_chosen_whatever_the_line_s_parameterisation() {
        let k = k();
        let mut s = narrow_start(&k, NARROW, Vec3::new(4.0, 0.0, 2.0));
        assert!((polar_radius(&s) - 4.0).abs() < 1e-9);
        let Some(CurveKind::Line(l)) = s.gen_curve.as_mut().map(Curve::kind_mut) else {
            panic!("a line generator");
        };
        l.edit_parameterization(&Extent1d::from_min_max(0.0, 1.0e9))
            .unwrap();
        s.rebuild_polar_converter(&k, &SurfOfRevolution::own_sweep_iso)
            .unwrap();
        assert!((polar_radius(&s) - 4.0).abs() < 1e-9);
    }

    /// The largest distance of `s`'s NURB at the converted parameters from its formula over a
    /// few points, as a fraction of test 8's tolerance, `10 * EFF_ZERO * (1 + size)`.
    fn off_the_formula(k: &Kernel, s: &SurfOfRevolution) -> f64 {
        let mut worst = 0.0_f64;
        for a in [0.125, 0.25, 0.5, 0.6, 0.85] {
            for b in [0.25, 0.5, 0.9, 1.0] {
                let uv = s.step_uv_domain().evaluate(a, b);
                let want = s.evaluate_step_point(k, uv).unwrap();
                let nurb = s.convert_uv_from_step_to_nurbs(k, uv).unwrap();
                let got = s.base.evaluate_point(nurb).unwrap();
                worst = worst
                    .max(want.distance(got) / (10.0 * EFF_ZERO * (1.0 + want.max_dimension())));
            }
        }
        worst
    }

    /// A line whose ends lie in different half planes through the axis: one through the axis
    /// (a double cone's, its far end half a turn round) and one skew to it (a hyperboloid's,
    /// its far end `atan(3 / 2)` round). Each circle's angles are measured from the line's own
    /// point on it, so the far circle's are the sweep's there as on one nappe, and the far
    /// circle is taken (#33133). A STEP parameter converts to the NURB parameter of the same
    /// point, to the tolerance of the surface check's test 8: `(90, 1)` on the first is
    /// `(128, -4, 2)`. Measured from the frame's x-axis, the far circle of the first gave
    /// the sweep's start there, `(124, 0, 2)`. Over `[-30, 200]` the third line's start circle
    /// is 8.5 times that tolerance off at the far end, its far circle 4e-5 of it.
    #[test]
    fn the_far_polar_circle_measures_the_sweep_in_any_half_plane() {
        let k = k();
        for (near, to) in [
            (NARROW, Vec3::new(-4.0, 0.0, 2.0)),
            (NARROW, Vec3::new(2.0, 3.0, 2.0)),
            (-NARROW, Vec3::new(4.0, 0.0, 2.0)),
        ] {
            for sweep in [(0.0, 360.0), (-30.0, 200.0)] {
                let s = narrow_start_over(&k, near, to, sweep);
                assert!(polar_radius(&s) > 1.0, "{near:e} {to:?} {sweep:?}");
                let off = off_the_formula(&k, &s);
                assert!(off < 1.0, "{near:e} {to:?} {sweep:?}: {off:e}");
            }
        }
        let double_cone = narrow_start(&k, NARROW, Vec3::new(-4.0, 0.0, 2.0));
        let p = double_cone
            .evaluate_step_point(&k, Point2::new(90.0, 1.0))
            .unwrap();
        assert!(p.distance(Vec3::new(128.0, -4.0, 2.0)) < 1e-9, "{p:?}");
    }

    /// The far circle is not taken where its angles are a turn off the sweep's: the far end in
    /// the direction of the frame's x-axis and the sweep `[-245, -195]`, which the iso curve
    /// there counts as `[115, 165]`; the NURB at its angles is up to 3.3 off the formula. The
    /// start circle, across the axis, is counted in the sweep's own turn and is kept.
    #[test]
    fn a_far_polar_circle_a_turn_off_the_sweep_is_not_taken() {
        let k = k();
        let s = narrow_start_over(&k, -NARROW, Vec3::new(4.0, 0.0, 2.0), (-245.0, -195.0));
        assert!(polar_radius(&s) < 1.0);
        let off = off_the_formula(&k, &s);
        assert!(off < 1.0, "{off:e}");
    }

    /// An arc that starts a hair off the axis, as a round's section does where it runs round one
    /// a hair wider (#32353): a quarter circle of radius `r` from `gap` off the axis at `r` along
    /// it, out to `r + gap`. On its start circle a coordinate's rounding turned the angles by
    /// `1e-13 / gap`, which put the NURB off the formula at the far end by up to 3 times the
    /// check's tolerance; its far circle keeps every point within it.
    #[test]
    fn an_arc_starting_near_the_axis_measures_its_angles_on_its_far_circle() {
        let k = k();
        for (r, gap, h) in [(12.865_881, 1.19e-4, 98.68), (26.860_535, 4.65e-4, 238.28)] {
            for i in 0..40 {
                let f = f64::from(i);
                let at = Vec3::new(1234.5 + 7.31 * f, -777.7 - 5.17 * f, h - r);
                // in the direction (cos, sin) of a turn of 9 degrees each
                let (s, c) = det::sin_cos(f * PI / 20.0);
                let out = Vec3::new(c, s, 0.0);
                let centre = at + out * gap;
                let arc = BSplineCurve::create_arc_from_points(
                    centre,
                    centre + Vec3::Z * r,
                    centre + out * r,
                    NurbCircleParam::Quadratic,
                )
                .unwrap();
                let s =
                    SurfOfRevolution::create_canonical(&k, arc.into(), at, Vec3::Z, false).unwrap();
                let off = off_the_formula(&k, &s);
                assert!(off < 0.1, "{r} {i}: {off:e}");
                assert!((polar_radius(&s) - r - gap).abs() < 1e-9, "{r} {i}");
            }
        }
    }

    /// The polar circle is the surface's whole sweep iso, so its angles are the surface's
    /// sweep interval, wherever the surface sits (#18461). The line `(rho, 0, 0)`-`(1.3, 0,
    /// 1.29)` swept about Z from 0 to `span` degrees starts on a circle of radius `rho`.
    /// Measured from its NURB's end points away from the world origin, that circle's angles
    /// were off by the rounding of a coordinate over `rho`: 2e-10 degrees at `rho` 0.003 and
    /// 130 mm, past `SmSurfOfRevolution` Test #7's 1.2e-10 degrees for a sweep of 123.4, and
    /// 3e-7 degrees at `rho` 0.001 and 1e5 mm. 55 of these 100 surfaces were off before.
    #[test]
    fn the_polar_circle_spans_the_sweep_interval_far_from_the_origin() {
        let k = k();
        let mut checked = 0;
        let mut off = Vec::new();
        for origin in [
            Vec3::ZERO,
            Vec3::new(128.88, 6.05, 43.89),
            Vec3::new(-1290.5, 730.25, 4400.125),
            Vec3::new(1.0e5, 0.0, 0.0),
        ] {
            for rho in [1.0, 0.1, 0.01, 0.003, 0.001] {
                for span in [90.0, 89.999_999_999_913_81, 37.5, 123.4, 270.0] {
                    let mut l = Line::from_points(
                        origin + Vec3::new(rho, 0.0, 0.0),
                        origin + Vec3::new(1.3, 0.0, 1.29),
                        3,
                    );
                    l.make_nurb().unwrap();
                    let mut s = SurfOfRevolution::new(
                        &k,
                        Curve::from(l),
                        origin,
                        Vec3::X,
                        Vec3::Y,
                        Extent2d::from_bounds(0.0, 0.0, span, 1.0),
                        false,
                    )
                    .unwrap();
                    s.make_nurb(&k).unwrap();
                    assert!(s.have_polar_conversion());
                    let sweep = s.step_uv_domain().u_interval();
                    let polar = s.polar_curve().unwrap().step_interval();
                    if (polar.min(), polar.max()) != (sweep.min(), sweep.max()) {
                        off.push(format!(
                            "at {origin:?}, rho {rho}, span {span}: sweep [{}, {}], polar [{}, {}]",
                            sweep.min(),
                            sweep.max(),
                            polar.min(),
                            polar.max()
                        ));
                    }
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 100);
        assert!(
            off.is_empty(),
            "{} of {checked}:\n{}",
            off.len(),
            off.join("\n")
        );
    }

    /// The full revolution about Z through the origin of the unbounded line
    /// `point + s * vector` (`Line::create_canonical`, as the STEP reader builds a
    /// `LINE` profile).
    fn unbounded_line_revolution(point: Point3, vector: Vec3) -> (Kernel, SurfOfRevolution) {
        let k = k();
        let line = Line::create_canonical(point, vector);
        let s =
            SurfOfRevolution::create_canonical(&k, Curve::from(line), Vec3::ZERO, Vec3::Z, false)
                .unwrap();
        (k, s)
    }

    /// Asserts that `point` inverts to the STEP parameters `uv` (exact to rounding),
    /// both in the surface's domain and without it (the STEP window's
    /// `step_inversion_unbounded`), and that the surface evaluates there back to
    /// `point`.
    fn assert_inverts(k: &Kernel, s: &SurfOfRevolution, point: Point3, uv: Point2) {
        let bounded = s.step_inversion(k, &s.step_uv_domain(), point, 1e-9, None);
        let unbounded = s.step_inversion_unbounded(k, point, 1e-9);
        for (mode, r) in [("bounded", bounded), ("unbounded", unbounded)] {
            let (got, _) =
                r.unwrap_or_else(|e| panic!("{point:?} does not invert ({mode}): {e:?}"));
            assert!(
                (got.x - uv.x).abs() <= 1e-9 && (got.y - uv.y).abs() <= 1e-9,
                "{point:?} inverts ({mode}) to {got:?}, expected {uv:?}"
            );
        }
        let back = s.evaluate_step_point(k, uv).unwrap();
        assert!(
            (back - point).length() <= 1e-9,
            "({uv:?}) evaluates to {back:?}"
        );
    }

    /// tangency-labs/solidcore#2628 item 4: the profile `(1, 0, 0) + s (1, 0, 1)`
    /// crosses the axis at `s = -1`. The surface is `S(u, v) = Rz(u) λ(v)` (ISO
    /// 10303-42 `surface_of_revolution`: `u = 0` is the profile itself), so
    /// `λ(1) = (2, 0, 1)` is `(u, v) = (0, 1)`; turned by 90° about Z it is
    /// `(0, 2, 1) = (90, 1)`; `λ(-1/2) = (1/2, 0, -1/2)`, between the crossing and the
    /// profile's origin, is `(0, -1/2)`. The frame faces the profile's origin,
    /// X = (1, 0, 0) (WR-738). Upstream's frame faces the line's start at
    /// `s = -SM_INFINITE_PARAMETER`, past the axis: X = (-1, 0, 0), and its inversion
    /// refuses these points, on the nappe of the profile's origin (`SM_ERR`).
    #[test]
    fn unbounded_line_crossing_the_axis_inverts_on_its_origin_side() {
        let (point, vector) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0));
        let (k, s) = unbounded_line_revolution(point, vector);
        assert_eq!(s.position().x_axis(), Vec3::new(1.0, 0.0, 0.0));
        assert_inverts(&k, &s, Vec3::new(2.0, 0.0, 1.0), Point2::new(0.0, 1.0));
        assert_inverts(&k, &s, Vec3::new(0.0, 2.0, 1.0), Point2::new(90.0, 1.0));
        assert_inverts(&k, &s, Vec3::new(0.5, 0.0, -0.5), Point2::new(0.0, -0.5));
    }

    /// The mirror image: `(-1, 0, 0) + s (-1, 0, 1)` lies on the -X side of the axis
    /// near its origin, and its start at `s = -SM_INFINITE_PARAMETER` on the +X side.
    /// The frame faces the origin, X = (-1, 0, 0) and Y = Z x X = (0, -1, 0):
    /// `λ(1) = (-2, 0, 1)` is `(0, 1)`, and `(0, -2, 1)`, along Y, is `(90, 1)`.
    #[test]
    fn unbounded_line_on_the_other_side_inverts() {
        let (point, vector) = (Vec3::new(-1.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 1.0));
        let (k, s) = unbounded_line_revolution(point, vector);
        assert_eq!(s.position().x_axis(), Vec3::new(-1.0, 0.0, 0.0));
        assert_inverts(&k, &s, Vec3::new(-2.0, 0.0, 1.0), Point2::new(0.0, 1.0));
        assert_inverts(&k, &s, Vec3::new(0.0, -2.0, 1.0), Point2::new(90.0, 1.0));
    }

    /// The generator line `(1, 0, 0) + s (1, 0, 1)` on `[from, to]`.
    fn slanted_line(from: f64, to: f64) -> Curve {
        Curve::from(Line::bounded(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 1.0),
            &Extent1d::from_min_max(from, to),
            &BoundedLineOptions {
                scale: 2.0_f64.sqrt(),
                ..BoundedLineOptions::default()
            },
        ))
    }

    /// The cubic Bezier generator of `points` on the knots `[from, to]`.
    fn cubic(points: &[[f64; 3]], from: f64, to: f64) -> Curve {
        let net = points
            .iter()
            .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
            .collect();
        let knots = vec![from, from, from, from, to, to, to, to];
        let curve = NurbCurve::new(net, 3, knots).unwrap();
        Curve::from(BSplineCurve::from_nurb(curve, 3, false))
    }

    /// Asserts that the NURB of `s` at the converted parameters is the surface's own point
    /// `S(u, v) = Rz(u) λ(v)`, that the parameters convert back, and that the surface passes
    /// its check.
    fn assert_converts(name: &str, s: SurfOfRevolution) {
        let k = k();
        let domain = s.step_uv_domain();
        for (fu, fv) in [(0.1, 0.2), (0.3, 0.9), (0.4567, 0.7654), (0.8, 0.1)] {
            let uv = domain.evaluate(fu, fv);
            let nurbs_uv = s.convert_uv_from_step_to_nurbs(&k, uv).unwrap();
            let on_nurb = s.base().evaluate_point(nurbs_uv).unwrap();
            let point = s.evaluate_step_point(&k, uv).unwrap();
            assert!(
                on_nurb.distance(point) <= 1e-13,
                "{name} at {uv:?}: {on_nurb:?} and {point:?}"
            );
            let back = s.convert_uv_from_nurbs_to_step(&k, nurbs_uv).unwrap();
            assert!(
                (back.x - uv.x).abs() <= 1e-11 && (back.y - uv.y).abs() <= 1e-13,
                "{name} at {uv:?}: back at {back:?}"
            );
        }
        let surface = crate::surface::surface::Surface::from(s);
        let mut reports = crate::geom::assert_array::AssertArray::new();
        let key = crate::geom::assert_array::ObjectKey(1);
        let valid = surface.assert_valid(&k, Some(&mut reports), 2, key);
        assert!(valid.unwrap(), "{name}: {:?}", reports.reports());
    }

    /// The angle of a surface of revolution is measured from its profile (`S(u, v) =
    /// Rz(u) λ(v)`, ISO 10303-42), whichever way its placement's X axis faces, so the NURB
    /// at the converted parameters is the surface's own point. The profile's start, where
    /// the polar converter's circle is taken, is out of the X axis's direction for
    ///
    /// - a line that crosses the axis, its placement facing the side of parameter 0;
    /// - a spline whose plane misses the axis, and one in space, with parameter 0 inside
    ///   their knots (the same splines on `[0, 1]` start at parameter 0);
    /// - a placement given with its X axis across the axis from the profile, or square to it.
    ///
    /// The converter measured from the X axis: up to the diameter of the profile's circle off.
    #[test]
    fn conversions_measure_the_angle_from_the_profile() {
        let k = k();
        let canonical =
            |c| SurfOfRevolution::create_canonical(&k, c, Vec3::ZERO, Vec3::Z, false).unwrap();
        let crossing = canonical(slanted_line(-3.0, 1.0));
        assert_eq!(crossing.position().x_axis(), Vec3::X);
        assert_converts("a line across the axis", crossing);
        let swapped = SurfOfRevolution::create_canonical(
            &k,
            slanted_line(-3.0, 1.0),
            Vec3::ZERO,
            Vec3::Z,
            true,
        )
        .unwrap();
        assert_converts("a line across the axis, u and v swapped", swapped);

        let beside = [
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 1.0],
            [2.0, 2.0, 2.0],
            [2.0, 3.0, 3.0],
        ];
        let in_space = [
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 1.0],
            [0.0, 3.0, 2.0],
            [-2.0, 2.0, 3.0],
        ];
        for from in [0.0, -1.0] {
            let name = format!("a plane beside the axis, knots from {from}");
            assert_converts(&name, canonical(cubic(&beside, from, 1.0)));
            let name = format!("a space curve, knots from {from}");
            assert_converts(&name, canonical(cubic(&in_space, from, 1.0)));
        }

        for x in [Vec3::X, -Vec3::X, Vec3::Y] {
            for (start, end) in [(0.0, 360.0), (30.0, 250.0), (-90.0, 45.0)] {
                let domain = Extent2d::from_bounds(start, 0.0, end, 1.0);
                let line = slanted_line(0.0, 1.0);
                let y = Vec3::Z.cross(x);
                let mut s =
                    SurfOfRevolution::new(&k, line, Vec3::ZERO, x, y, domain, false).unwrap();
                s.make_nurb(&k).unwrap();
                assert_eq!(s.step_uv_domain(), domain);
                assert_converts(&format!("X axis {x:?}, [{start}, {end}]"), s);
            }
        }
    }

    /// A profile a hair off the X axis's half plane is measured from itself too: the line from
    /// `(1, 1e-6, 0)` to `(1, 1e-6, 1)` about z, the placement's X axis `(1, 0, 0)`, a whole
    /// turn. Its circle's point is 1e-6 rad round from X, an angle below `EFF_ZERO_DEG` but a
    /// chord of 1e-6 at radius 1, a million times the rounding of its coordinates. Kept for its
    /// small angle, the circle left the NURB 1e-6 off the formula and the check refused it.
    #[test]
    fn a_profile_a_hair_off_the_x_axis_is_measured_from_itself() {
        let k = k();
        let mut l = Line::from_points(Vec3::new(1.0, 1e-6, 0.0), Vec3::new(1.0, 1e-6, 1.0), 3);
        l.make_nurb().unwrap();
        let domain = Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0);
        let mut s = SurfOfRevolution::new(
            &k,
            Curve::from(l),
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            domain,
            false,
        )
        .unwrap();
        s.make_nurb(&k).unwrap();
        assert_converts("a line 1e-6 off the X axis's half plane", s);
    }

    /// A circle kept is judged at the widest circle of the surface, not at its own: a cubic
    /// in the xz plane from `(1e-4, 0, 0)` out to `(3, 0, 2)` on the knots `[0, 1]`, about z,
    /// its placement's X axis 1e-8 rad round from the profile. The converter's circle is
    /// the start's, 1e-4 in radius, where the angle makes a chord of 1e-12, within the
    /// rounding there; kept, it left the far end 3e-8 off the formula and the check refused it.
    #[test]
    fn a_kept_circle_is_judged_at_the_widest_radius() {
        let k = k();
        let pts = [
            [1e-4, 0.0, 0.0],
            [1.0, 0.0, 0.5],
            [2.5, 0.0, 1.2],
            [3.0, 0.0, 2.0],
        ];
        let x = Vec3::new(det::cos(1e-8), det::sin(1e-8), 0.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0);
        let mut s = SurfOfRevolution::new(
            &k,
            cubic(&pts, 0.0, 1.0),
            Vec3::ZERO,
            x,
            Vec3::Z.cross(x),
            domain,
            false,
        )
        .unwrap();
        s.make_nurb(&k).unwrap();
        assert!((polar_radius(&s) - 1e-4).abs() <= 1e-12);
        assert_converts("a start 1e-4 off the axis, X 1e-8 off the profile", s);
    }

    /// A circle whose point is off the X axis by no more than the rounding of its coordinates
    /// is kept bit for bit: a cubic in a plane through the axis, `(1e-13, 0)` to `(3, 2)` in
    /// radius and height, about the z axis through `(1000, -1000, 1000)`. The direction from
    /// the axis to the converter's circle point there is that rounding, so turning the circle
    /// by it moves the converter by noise (the NURB 7.3e-13 off its formula against 5.3e-13).
    #[test]
    fn a_circle_off_its_x_axis_by_its_rounding_is_kept() {
        let k = k();
        let o = Vec3::new(1000.0, -1000.0, 1000.0);
        let pts: Vec<[f64; 3]> = [(1e-13, 0.0), (1.0, 0.5), (2.5, 1.2), (3.0, 2.0)]
            .iter()
            .map(|&(r, h)| [o.x + r, o.y, o.z + h])
            .collect();
        let domain = Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0);
        let mut s = SurfOfRevolution::new(
            &k,
            cubic(&pts, 0.0, 1.0),
            o,
            Vec3::X,
            Vec3::Y,
            domain,
            false,
        )
        .unwrap();
        s.make_nurb(&k).unwrap();
        let Some(CurveKind::Ellipse(e)) = s.polar_curve.as_ref().map(Curve::kind) else {
            panic!("the polar curve is a circle");
        };
        assert_eq!(e.position().x_axis(), Vec3::X);
        assert!(off_the_formula(&k, &s) <= 1.0);
    }

    /// A trim that leaves the far side of a profile across the axis moves the NURB's start to
    /// the other side: the sweep interval stays the whole turn it was, `[0, 360]`, and the
    /// angles stay measured from the profile. (It became `[180, 540]`, the angles of the old
    /// start.)
    #[test]
    fn a_trim_past_the_axis_keeps_the_sweep() {
        let k = k();
        let mut s = SurfOfRevolution::create_canonical(
            &k,
            slanted_line(-3.0, 1.0),
            Vec3::ZERO,
            Vec3::Z,
            false,
        )
        .unwrap();
        let whole = s.base().natural_uv_domain();
        // the profile from parameter 0: the side the placement faces
        let cut = whole.evaluate(0.0, 0.75);
        s.trim_with_domain(
            &k,
            &Extent2d::from_bounds(whole.min().x, cut.y, whole.max().x, whole.max().y),
        )
        .unwrap();
        let sweep = s.step_uv_domain().u_interval();
        assert!(
            sweep.min().abs() <= 1e-11 && (sweep.max() - 360.0).abs() <= 1e-11,
            "{sweep:?}"
        );
        assert_converts("the near side", s);
    }

    /// A line parallel to the axis, `(2, 0, 0) + s (0, 0, 1)` (a cylinder of radius 2),
    /// never crosses it: the frame from its origin (WR-738) and upstream's (from the
    /// line's point at 45% of its interval, its start being within 1° of the axis
    /// direction) agree, X = (1, 0, 0), and `(2, 0, 1)` is `(0, 1)`, `(0, -2, 5)` is
    /// `(270, 5)`.
    #[test]
    fn unbounded_line_parallel_to_the_axis_inverts_either_way() {
        let (k, s) = unbounded_line_revolution(Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        assert_eq!(s.position().x_axis(), Vec3::new(1.0, 0.0, 0.0));
        assert_inverts(&k, &s, Vec3::new(2.0, 0.0, 1.0), Point2::new(0.0, 1.0));
        assert_inverts(&k, &s, Vec3::new(0.0, -2.0, 5.0), Point2::new(270.0, 5.0));
    }

    /// tangency-labs/solidcore#2628 item 7: a profile that crosses the axis lies on
    /// both sides of it, so a point's circle about the axis meets the generator's
    /// plane in two points, one on each half plane, and `STEPInversion` must solve
    /// both. The profile `λ(s) = (1, 0, 0) + s (1, 0, 1)` crosses at `s = -1`;
    /// `λ(-3) = (-2, 0, -3)` lies on the profile itself, `(u, v) = (0, -3)` (`u = 0` is
    /// the profile, ISO 10303-42), turned by 90° about Z it is `(0, -2, -3) = (90, -3)`,
    /// and `λ(1) = (2, 0, 1) = (0, 1)` lies on the other side of the axis. All of them
    /// invert (WR-738), whichever way the frame faces: the frame from the profile's
    /// origin (X = (1, 0, 0)) and upstream's from its start (X = (-1, 0, 0)). Upstream
    /// turns a point onto its frame's +X half plane only, so its frame inverts the side
    /// it faces, `(-2, 0, -3)` and `(0, -2, -3)`, and refuses `(2, 0, 1)` (`SM_ERR`).
    #[test]
    fn profile_crossing_the_axis_inverts_on_both_sides() {
        let (point, vector) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 1.0));
        let points = [
            (Vec3::new(-2.0, 0.0, -3.0), Point2::new(0.0, -3.0)),
            (Vec3::new(0.0, -2.0, -3.0), Point2::new(90.0, -3.0)),
            (Vec3::new(2.0, 0.0, 1.0), Point2::new(0.0, 1.0)),
            (Vec3::new(0.0, 2.0, 1.0), Point2::new(90.0, 1.0)),
        ];

        let (k, origin_frame) = unbounded_line_revolution(point, vector);
        assert_eq!(origin_frame.position().x_axis(), Vec3::X);
        let line = Curve::from(Line::create_canonical(point, vector));
        let domain = Extent2d::from_bounds(0.0, -INFINITE_PARAMETER, 360.0, INFINITE_PARAMETER);
        let mut start_frame =
            SurfOfRevolution::new(&k, line, Vec3::ZERO, -Vec3::X, -Vec3::Y, domain, false).unwrap();
        start_frame.make_nurb(&k).unwrap();
        for s in [&origin_frame, &start_frame] {
            for (p, uv) in points {
                assert_inverts(&k, s, p, uv);
            }
        }
    }

    /// tangency-labs/solidcore#2628 item 8: the segment `λ(s) = s (1, 0, 1)` on
    /// `[-9, 11]` has its point at parameter 0 and the one at 45 % of its interval
    /// (`-9 + 0.45 * 20 = 0`) both at the origin, on the axis. The frame is taken from
    /// the interval's start before the 45 % point: `λ(-9) = (-9, 0, -9)`,
    /// X = (-1, 0, 0), as upstream's, and `λ(-5) = (-5, 0, -5)` is `(0, -5)`; with the
    /// two-sided inversion `λ(5) = (5, 0, 5)`, across the axis, is `(0, 5)`.
    #[test]
    fn frame_from_the_interval_start_when_the_origin_is_on_the_axis() {
        let k = k();
        let line = Line::bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 1.0),
            &Extent1d::from_min_max(-9.0, 11.0),
            &BoundedLineOptions {
                scale: 2.0_f64.sqrt(),
                ..BoundedLineOptions::default()
            },
        );
        let s =
            SurfOfRevolution::create_canonical(&k, Curve::from(line), Vec3::ZERO, Vec3::Z, false)
                .unwrap();
        assert_eq!(s.position().x_axis(), -Vec3::X);
        assert_inverts(&k, &s, Vec3::new(-5.0, 0.0, -5.0), Point2::new(0.0, -5.0));
        // the other side of the axis (item 7)
        assert_inverts(&k, &s, Vec3::new(5.0, 0.0, 5.0), Point2::new(0.0, 5.0));
    }

    /// tangency-labs/solidcore#2628 item 9: whether the frame's reference point is on
    /// the axis is decided by its distance from the axis. The profile's origin
    /// `λ(0) = (1, 0, 1000)` of `(1, 0, 1000) + s (1, 0, 1)` is one unit from the axis,
    /// but its direction from the axis point is within 1° of the axis (0.057°), the
    /// test upstream applies. It is not on the axis, and the frame faces it:
    /// X = (1, 0, 0), and `λ(1) = (2, 0, 1001)` is `(0, 1)`. Upstream's test takes the
    /// 45 % point instead, past the crossing: X = (-1, 0, 0).
    #[test]
    fn frame_point_on_the_axis_by_its_distance() {
        let (point, vector) = (Vec3::new(1.0, 0.0, 1000.0), Vec3::new(1.0, 0.0, 1.0));
        let (k, s) = unbounded_line_revolution(point, vector);
        assert_eq!(s.position().x_axis(), Vec3::X);
        assert_inverts(&k, &s, Vec3::new(2.0, 0.0, 1001.0), Point2::new(0.0, 1.0));
    }

    /// A bounded profile whose interval starts at its parameter origin keeps
    /// upstream's frame, from its start `(2, 0, 0)`: the cubic of `TestSmGeneral.cpp`
    /// (interval [0, 1]) and the cone's segment.
    #[test]
    fn bounded_profile_frame_is_upstreams() {
        let a =
            SurfOfRevolution::create_canonical(&k(), bezier(), Vec3::ZERO, Vec3::Z, false).unwrap();
        for s in [&a, &cone()] {
            assert_eq!(s.position().origin(), Vec3::ZERO);
            assert_eq!(s.position().x_axis(), Vec3::X);
            assert_eq!(s.position().y_axis(), Vec3::Y);
            assert_eq!(s.position().z_axis(), Vec3::Z);
        }
    }

    #[test]
    fn start_plane_of_an_axis_point_has_two_angles() {
        let s = cone();
        let r = s
            .transform_point_to_start_plane(Vec3::new(0.0, 0.0, 1.0), 1e-6, false)
            .unwrap();
        assert_eq!(r.angles_deg.len(), 2);
    }

    #[test]
    fn iso_circles_of_a_revolved_surface() {
        let k = k();
        let s =
            SurfOfRevolution::create_canonical(&k, bezier(), Vec3::ZERO, Vec3::Z, false).unwrap();
        let r = test_for_iso_circles(&k, s.base(), SurfParamType::V, 1e-6, 1e-6).unwrap();
        assert!(r.found_circles && r.parallel_planes && r.coaxial_centers);
        assert!(!r.same_plane);
        assert!(r.radius.is_some() && r.reference_frame.is_some());
        // the generator direction is not circular
        let g = test_for_iso_circles(&k, s.base(), SurfParamType::U, 1e-6, 1e-6).unwrap();
        assert!(!g.found_circles);
    }

    /// WR-743 with a small `tolerance_scale`: a cylinder 2e-12 high at z = 4 has parallel circle planes
    /// further apart than `tol_3d` (1e-13) but within the coordinate-scaled tolerance
    /// `intersect_two_planes` judges coincidence by. They are two planes with no common line, so
    /// there is no common axis (it stayed true, with no line written).
    #[test]
    fn near_parallel_planes_beyond_tol_3d_are_not_coincident_by_the_helper_tolerance() {
        let k = k();
        let mut l = Line::from_points(
            Vec3::new(1.0, 0.0, 4.0),
            Vec3::new(1.0, 0.0, 4.0 + 2e-12),
            3,
        );
        l.make_nurb().unwrap();
        let s = SurfOfRevolution::create_canonical(&k, Curve::from(l), Vec3::ZERO, Vec3::Z, false)
            .unwrap();
        let r = test_for_iso_circles(&k, s.base(), SurfParamType::V, 1e-13, 1e-9).unwrap();
        assert!(r.found_circles && r.parallel_planes);
        assert!(!r.common_axis);
        assert!(r.common_line_point.is_none());
    }

    /// WR-743: iso circles in `z = 0` (first), in `y = 0` (its plane meets the first
    /// along the X axis, which is saved as the common line), and then, last, in `z = 5`,
    /// parallel to the first plane and not coincident with it. That plane has no common
    /// line with the others, so there is no common axis (it stayed true: the comparison
    /// used the stale line of the last `Line` answer, the saved one). The surface is
    /// degree 1 in `v` with doubled interior knots, three constant pieces.
    #[test]
    fn a_later_parallel_non_coincident_plane_has_no_common_axis() {
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let k = k();
        let w = std::f64::consts::FRAC_1_SQRT_2;
        // quarter circle of radius 1 about (0, 0, z) in the plane `z = z0`, or in `y = 0`
        let arc = |plane_y0: bool, z0: f64| {
            let q = |x: f64, y: f64| {
                let (y, z) = if plane_y0 { (0.0, y) } else { (y, z0) };
                CPoint::new(x, y, z, 1.0)
            };
            [
                q(1.0, 0.0),
                CPoint::new(
                    w,
                    if plane_y0 { 0.0 } else { w },
                    if plane_y0 { w } else { z0 * w },
                    w,
                ),
                q(0.0, 1.0),
            ]
        };
        let pieces = [arc(false, 0.0), arc(true, 0.0), arc(false, 5.0)];
        let net: Vec<Vec<CPoint>> = (0..3)
            .map(|i| pieces.iter().flat_map(|a| [a[i], a[i]]).collect())
            .collect();
        let nurb = NurbSurface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0],
        )
        .unwrap();
        let s = BSplineSurface::from_nurb(nurb, false);
        let r = test_for_iso_circles(&k, &s, SurfParamType::V, 1e-9, 1e-9).unwrap();
        assert!(r.found_circles);
        assert!(!r.common_axis);
    }

    /// solidcraft#32292: a small cylinder far from the origin whose STEP sweep domain is
    /// adjusted to an interval differing from 360 degrees only by coordinate rounding
    /// (so its rebuilt NURB is a closed whole turn) keeps the closed whole turn on both
    /// `anal_uv_domain` and `polar_curve`, passing `surface_assert_valid`, while a genuinely
    /// partial sweep stays open.
    #[test]
    fn issue_32292_far_cylinder_adjust_step_uv_domain_short_by_rounding_stays_valid() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        use crate::surface::cone::Cone;
        use crate::surface::surface::Surface;

        let k = k();
        let origin = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let mut placement = Axis2Placement::default();
        placement.set_canonical(origin, Vec3::X, Vec3::Y).unwrap();

        for radius in [0.15_f64, 0.01] {
            for u_max in [359.999_999_987_709_54, 360.0, 360.0 + 1.0e-10] {
                let mut cone = Cone::create_canonical_cylinder(&k, &placement, radius).unwrap();
                let domain = Extent2d::from_bounds(0.0, 0.05, u_max, 0.30);
                cone.adjust_step_uv_domain(&k, &domain).unwrap();

                let step_u = cone.rev().step_uv_domain().u_interval();
                let polar_u = cone.rev().polar_curve().unwrap().step_interval();
                assert!(
                    step_u.min().abs() < 1e-12 && (step_u.max() - 360.0).abs() < 1e-12,
                    "radius {radius}, u_max {u_max}: step_u=[{}, {}]",
                    step_u.min(),
                    step_u.max()
                );
                assert!(
                    polar_u.min().abs() < 1e-12 && (polar_u.max() - 360.0).abs() < 1e-12,
                    "radius {radius}, u_max {u_max}: polar_u=[{}, {}]",
                    polar_u.min(),
                    polar_u.max()
                );

                let surf = Surface::from(cone);
                let mut report = AssertArray::new();
                let valid = surf
                    .assert_valid(&k, Some(&mut report), 3, ObjectKey(1))
                    .unwrap();
                assert!(valid, "radius {radius}, u_max {u_max}: {report:?}");
            }

            // Negative control: a genuinely partial sweep stays open and valid.
            let mut partial = Cone::create_canonical_cylinder(&k, &placement, radius).unwrap();
            let domain = Extent2d::from_bounds(0.0, 0.05, 359.0, 0.30);
            partial.adjust_step_uv_domain(&k, &domain).unwrap();
            let step_u = partial.rev().step_uv_domain().u_interval();
            assert!(
                step_u.min().abs() < 1e-9 && (step_u.max() - 359.0).abs() < 1e-9,
                "radius {radius}: partial step_u=[{}, {}]",
                step_u.min(),
                step_u.max()
            );
            let surf = Surface::from(partial);
            let mut report = AssertArray::new();
            let valid = surf
                .assert_valid(&k, Some(&mut report), 3, ObjectKey(1))
                .unwrap();
            assert!(valid, "radius {radius} partial: {report:?}");
        }

        // Fallback control: when the measured sweep iso is a whole turn and the
        // sweep endpoints match within coordinate rounding, but the closed 360°
        // interval fails its endpoint check, fall back to main's
        // `circle.set_step_interval(sweep)` instead of keeping the measured interval.
        let fallback = Cone::create_canonical_cylinder(&k, &placement, 0.01).unwrap();
        let mut rev = fallback.rev().clone_exact();
        let mut iso_curve = rev.polar_curve.take().unwrap();
        if let CurveKind::Ellipse(c) = iso_curve.kind_mut() {
            c.set_step_interval(Extent1d::from_min_max(0.0, 360.000_05));
        }
        rev.anal_uv_domain = Extent2d::from_bounds(-0.000_08, 0.05, 360.000_08, 0.30);
        let iso = std::cell::RefCell::new(Some(iso_curve));
        rev.rebuild_polar_converter(&k, &|_, _, _, _| Ok(iso.borrow_mut().take().unwrap()))
            .unwrap();
        let polar_u = rev.polar_curve().unwrap().step_interval();
        assert!(
            (polar_u.min() - (-0.000_08)).abs() < 1e-12
                && (polar_u.max() - 360.000_08).abs() < 1e-12,
            "fallback polar_u=[{}, {}]",
            polar_u.min(),
            polar_u.max()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
