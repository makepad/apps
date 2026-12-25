
    use super::*;
    use crate::curve::curve::p2::ELLIPSE_TYPE;
    use crate::error::SM_ERR;

    fn k() -> Kernel {
        Kernel::default()
    }

    fn std_placement() -> Axis2Placement {
        Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y)
    }

    /// `SmCone::CreateCanonical(1, 2, 3)` (`TestSmGeneral.cpp`).
    fn cone123() -> Cone {
        Cone::create_canonical(&k(), &std_placement(), 1.0, 2.0, 3.0, false, false).unwrap()
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-12
    }

    /// Cylinders of radius 3 about the z axis, their form 10 or 1000 high, against written ones
    /// off by hand-picked amounts either side of 1e-12: an axis tilted by 5e-14 is 5e-13 away at
    /// a height of 10 and 5e-11 at 1000. The same amounts count 100 m from the origin, where a
    /// coordinate's last digit is 1.5e-11.
    #[test]
    fn a_cylinder_is_the_written_one_to_the_kernels_zero_over_its_form() {
        let along = |origin: Vec3, z: Vec3| Axis2Placement::new(origin, Vec3::X, z.cross(Vec3::X));
        let tilted_at = |origin: Vec3, by: f64| {
            let x = Vec3::new(1.0, 0.0, -by);
            Axis2Placement::new(origin, x, Vec3::Y)
        };
        let tilted = |by: f64| tilted_at(Vec3::ZERO, by);
        let up = along(Vec3::ZERO, Vec3::Z);
        let raised = along(Vec3::new(0.0, 0.0, 7.0), Vec3::Z);
        let moved = along(Vec3::new(2e-12, 0.0, 0.0), Vec3::Z);
        let far = Vec3::new(100_000.0, -200_000.0, 50_000.0);
        let up_far = along(far, Vec3::Z);
        for (height, own, written, radius, same) in [
            (10.0, up, up, 3.0, true),
            (10.0, up, along(Vec3::ZERO, -Vec3::Z), 3.0, true),
            (10.0, up, raised, 3.0, true),
            (10.0, up, up, 3.0 + 5e-13, true),
            (10.0, up, up, 3.0 + 2e-12, false),
            (10.0, up, moved, 3.0, false),
            (10.0, up, tilted(5e-14), 3.0, true),
            (1000.0, up, tilted(5e-14), 3.0, false),
            (10.0, up_far, up_far, 3.0, true),
            (10.0, up_far, tilted_at(far, 5e-14), 3.0, true),
            (10.0, up_far, tilted_at(far, 2e-13), 3.0, false),
        ] {
            let made = Cone::create_canonical_bounded_cylinder(&k(), &own, 3.0, 0.0, 360.0, height)
                .unwrap();
            let form = made.rev().base();
            let got = made.is_cylinder_over(&written, radius, form);
            assert_eq!(
                got, same,
                "height {height}, radius {radius}, {own:?}, {written:?}"
            );
        }
        assert!(!cone123().is_cylinder_over(&up, 1.0, cone123().rev().base()));
    }

    #[test]
    fn canonical_cone_shape() {
        let c = cone123();
        assert!(!c.is_cylinder());
        assert!((c.semi_angle_deg() - det::atan2(1.0f64, 3.0).to_degrees()).abs() < 1e-12);
        assert!((c.bot_radius() - 1.0).abs() < 1e-12);
        assert!((c.top_radius() - 2.0).abs() < 1e-12);
        assert_eq!(c.type_code(), CONE_TYPE);
        assert_eq!(c.type_string(), "SmCone_TYPE");
        assert_eq!(c.class_string(), "SmCone");
        assert!(c.is_kind_of(CONE_TYPE).unwrap());
        assert!(!c.is_kind_of(CYLINDER_TYPE).unwrap());
        assert!(c.rev().have_polar_conversion());
        let p = c.evaluate_step_point(Point2::new(0.0, 1.5)).unwrap();
        assert!(close(p, Vec3::new(1.5, 0.0, 1.5)));
        let p = c.evaluate_step_point(Point2::new(90.0, 3.0)).unwrap();
        assert!(close(p, Vec3::new(0.0, 2.0, 3.0)));
        assert!((c.height(&k()).unwrap() - 3.0).abs() < 1e-12);
        let apex = c.apex(&k()).unwrap();
        assert!(!apex.is_cylinder);
        assert!((apex.param + 3.0).abs() < 1e-12);
    }

    /// The distance lower bound is at most the distance to every point of the cone carried on
    /// past its domain (sampled densely, both nappes), zero up to rounding on the cone, and the
    /// closed form on the axis: for cones, a cylinder and a tilted, moved frame.
    #[test]
    fn the_distance_lower_bound_is_below_every_point_of_the_unbounded_cone() {
        let tilted = Axis2Placement::new(
            Vec3::new(10.0, -4.0, 7.5),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(-0.8, 0.6, 0.0),
        );
        let cones = [
            cone123(),
            Cone::create_canonical(&k(), &tilted, 2.0, 0.5, 4.0, false, true).unwrap(),
            Cone::create_canonical_cylinder(&k(), &tilted, 3.0).unwrap(),
        ];
        for mut c in cones {
            c.set_out_of_bounds_enabled(true);
            let on = |u: f64, v: f64| c.evaluate_step_point(Point2::new(u, v)).unwrap();
            for (i, p) in [
                Vec3::new(0.3, 0.2, 0.1),
                Vec3::new(5.0, -3.0, 2.0),
                Vec3::new(-1.0, 4.0, -6.0),
                Vec3::new(12.0, -2.0, 9.0),
                Vec3::new(10.0, -4.0, 7.5),
            ]
            .into_iter()
            .enumerate()
            {
                let bound = c.distance_lower_bound(p).unwrap();
                let mut least = f64::INFINITY;
                for a in 0..720 {
                    for b in 0..=800 {
                        let q = on(f64::from(a) * 0.5, -20.0 + f64::from(b) * 0.05);
                        least = least.min(p.distance(q));
                    }
                }
                assert!(bound <= least + 1e-12, "{i}: bound {bound} past {least}");
                assert!(bound >= 0.0);
            }
            for (u, v) in [(0.0, 0.0), (33.0, 1.7), (271.0, -8.0)] {
                let q = on(u, v);
                assert!(c.distance_lower_bound(q).unwrap() < 1e-12);
                assert!(!c.misses_by(q, 1e-7));
            }
        }
        // on the axis at the frame's origin: |R(0)| cos α from the cone through (1, 0, 0)
        // and (2, 0, 3)
        let c = cone123();
        let cos = 3.0 / 10.0_f64.sqrt();
        assert!((c.distance_lower_bound(Point3::ZERO).unwrap() - cos).abs() < 1e-12);
        assert!(c.misses_by(Point3::ZERO, 0.9 * cos));
        assert!(!c.misses_by(Point3::ZERO, cos));
    }

    #[test]
    fn step_nurbs_round_trip_and_points() {
        for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
            let c = Cone::create_canonical(&k(), &std_placement(), 1.0, 2.0, 3.0, swap, inside)
                .unwrap();
            for step in [Point2::new(37.0, 0.5), Point2::new(250.0, 2.5)] {
                let nurb = c.convert_uv_from_step_to_nurbs(&k(), step).unwrap();
                let back = c.convert_uv_from_nurbs_to_step(&k(), nurb).unwrap();
                assert!((back - step).length() < 1e-9, "{swap} {inside}");
                let p = c.evaluate_point(&k(), nurb).unwrap();
                let q = c.evaluate_step_point(step).unwrap();
                assert!(p.distance(q) < 1e-9);
            }
        }
    }

    #[test]
    fn iso_curves_are_circles_and_lines() {
        let c = cone123();
        let dom = c.rev().base().natural_uv_domain();
        let circle = c
            .create_iso_parametric_curve(
                &k(),
                SurfParamType::V,
                dom.v_interval().mid(),
                None,
                false,
            )
            .unwrap();
        assert!(circle.curve.is_kind_of(CIRCLE_TYPE));
        let line = c
            .create_iso_parametric_curve(&k(), SurfParamType::U, dom.u_interval().mid(), None, true)
            .unwrap();
        assert!(line.curve.is_kind_of(LINE_TYPE));
        assert!(line.uv_iso_curve.is_some());
        assert!(!line.curve.is_kind_of(ELLIPSE_TYPE));
    }

    /// A reference point beyond a cone's end but within the tolerance (#1067, UB-87): the
    /// inversion of the point finds no solution, and upstream builds the circle at a height it
    /// never set. The circle is at the end instead. Inside the end, or beyond the tolerance, it
    /// is as upstream.
    #[test]
    fn iso_circle_beyond_the_end_within_tolerance_is_at_the_end() {
        for (swap_uv, inside_out) in [(false, false), (true, false), (false, true), (true, true)] {
            let c = Cone::create_canonical_with_semi_angle(
                &k(),
                &std_placement(),
                0.5,
                70.0,
                Some(1.0),
                swap_uv,
                inside_out,
            )
            .unwrap();
            let tol = 1e-3;
            let height_of = |z: f64| {
                let circle = c
                    .create_iso_circle_from_point(&k(), Vec3::new(c.radius(z), 0.0, z), tol)
                    .unwrap_or_else(|e| panic!("z = {z}: {e:?}"))?;
                let start = circle
                    .evaluate_point(&k(), circle.natural_interval().min())
                    .unwrap();
                // the circle lies on the cone: its radius is the cone's at its height
                let radius = (start.x * start.x + start.y * start.y).sqrt();
                assert!(
                    (radius - c.radius(start.z)).abs() < 1e-9,
                    "z = {z}: circle at {start:?}"
                );
                Some(start.z)
            };
            for (z, want) in [
                (0.9995, 0.9995),
                (1.0, 1.0),
                (1.0005, 1.0),
                (1.000684, 1.0),
                (1.0009, 1.0),
            ] {
                let got = height_of(z).unwrap_or_else(|| panic!("z = {z}: no circle"));
                assert!((got - want).abs() < 1e-9, "z = {z}: circle at height {got}");
            }
            assert!(height_of(1.002).is_none());
        }
    }

    #[test]
    fn iso_circle_from_point() {
        let c = cone123();
        let circle = c
            .create_iso_circle_from_point(&k(), Vec3::new(5.0, 0.0, 1.5), 1e-9)
            .unwrap()
            .unwrap();
        assert!(circle.is_kind_of(CIRCLE_TYPE));
        // above the cone: no circle
        assert!(c
            .create_iso_circle_from_point(&k(), Vec3::new(5.0, 0.0, 4.0), 1e-9)
            .unwrap()
            .is_none());
    }

    #[test]
    fn step_inversion_and_positive_point() {
        let c = cone123();
        let p = c.evaluate_step_point(Point2::new(120.0, 1.25)).unwrap();
        let inv = c.step_inversion(&k(), p, 1e-9, None).unwrap();
        assert!(inv.inside);
        assert_eq!(inv.location, LocationType::Interior);
        assert!((inv.uv - Point2::new(120.0, 1.25)).length() < 1e-9);

        // the far side of the apex of an infinite 45 degree cone
        let c45 = Cone::create_canonical_with_semi_angle(
            &k(),
            &std_placement(),
            0.0,
            45.0,
            None,
            false,
            false,
        )
        .unwrap();
        let pp = c45.positive_point(&k(), Vec3::new(1.0, 0.0, -1.0)).unwrap();
        assert!(pp.negated);
        assert!(close(pp.point, Vec3::new(-1.0, 0.0, 1.0)));
        let inv = c45
            .step_inversion(&k(), Vec3::new(1.0, 0.0, -1.0), 1e-9, None)
            .unwrap();
        assert!((inv.uv.y + 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_written_cylinder_uses_one_scale_for_both_radial_axes() {
        let center = Vec3::new(0.0, 0.0, 40.0);
        let x = Vec3::new(0.8178681931579773, 0.5754056122601737, 0.0);
        let y = Vec3::new(-0.5754056122601736, 0.8178681931579772, 0.0);
        let placement = Axis2Placement::from_stored(center, x, y);
        let ordinary = Cone::create_canonical_cylinder(&k(), &placement, 5.0).unwrap();
        assert_ne!(ordinary.canonical().origin.y_axis(), Vec3::Z.cross(x));

        let cylinder =
            Cone::create_canonical_cylinder_from_written_frame(&k(), &placement, 5.0).unwrap();
        let frame = cylinder.canonical().origin;
        assert_eq!(frame.origin(), center);
        assert_eq!(frame.x_axis(), x);
        assert_eq!(frame.y_axis(), Vec3::Z.cross(x));
        assert_eq!(cylinder.canonical().radius, 5.0);

        let tilted = Axis2Placement::new(center, Vec3::Y, Vec3::new(1.0, 0.0, 1.0));
        let ordinary = Cone::create_canonical_cylinder(&k(), &tilted, 5.0).unwrap();
        let written =
            Cone::create_canonical_cylinder_from_written_frame(&k(), &tilted, 5.0).unwrap();
        assert_eq!(written.canonical(), ordinary.canonical());
    }

    #[test]
    fn cylinders() {
        let e = Cone::create_canonical_cylinder(&k(), &std_placement(), 0.0).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::RadiusNotPositive)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        let c = Cone::create_canonical_cylinder(&k(), &std_placement(), 2.0).unwrap();
        assert!(c.is_cylinder() && c.is_cylinder_class());
        assert_eq!(c.type_code(), CYLINDER_TYPE);
        assert_eq!(c.type_string(), "SmCylinder_TYPE");
        assert_eq!(c.class_string(), "SmCylinder");
        assert!(c.is_kind_of(CONE_TYPE).unwrap());
        assert!(c.apex(&k()).unwrap().is_cylinder);
        let d = c.max_analytic_domain(&k()).unwrap();
        // the generator line's maximum domain, not limited at an apex
        assert_eq!(d.min().y, -d.max().y);
        assert!(d.max().y > 0.0);
        // a cone of the same shape is not equal to the cylinder (types differ)
        let cone = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            2.0,
            2.0,
            0.0,
            360.0,
            3.0,
            false,
            false,
            false,
        );
        let cyl = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            2.0,
            0.0,
            360.0,
            3.0,
            false,
            false,
            false,
        );
        assert!(!cone.approx_eq(&cyl));
        assert!(cone.approx_eq(&cone.clone()));
    }

    #[test]
    fn negative_radius_cylinder_has_no_polar_curve() {
        // MakeNurb ignores the polar converter rebuild's failure (a negative radius)
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            -1.8,
            0.0,
            360.0,
            4.3,
            false,
            false,
            false,
        );
        c.make_nurb(&k()).unwrap();
        assert!(c.rev().polar_curve().is_none());
        assert_eq!(c.height(&k()).unwrap(), 0.0);
        assert!(c
            .convert_uv_from_step_to_nurbs(&k(), Point2::new(10.0, 1.0))
            .is_err());
        let e = c
            .convert_uv_from_nurbs_to_step(&k(), Point2::new(0.5, 0.5))
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.operation(), OP_TO_STEP);
        // the degenerate sweep iso curve left no polar converter after a successful make
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NoPolarConverter));
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported);
    }

    #[test]
    fn unbounded_cone_domain_starts_at_apex() {
        let c = Cone::create_canonical_with_semi_angle(
            &k(),
            &std_placement(),
            1.0,
            45.0,
            None,
            false,
            false,
        )
        .unwrap();
        let d = c.rev().step_uv_domain();
        assert!((d.min().y + 1.0).abs() < 1e-12);
        assert_eq!(d.max().y, INFINITE_PARAMETER);
        assert!(c.rev().base().gw_nurb().is_some());
    }

    /// A bounded cylinder's analytic points lie on its radius within its height, its NURB is made,
    /// and a zero height is refused.
    #[test]
    fn bounded_cylinder_shape_and_refusal() {
        let kern = k();
        let c =
            Cone::create_canonical_bounded_cylinder(&kern, &std_placement(), 2.0, 0.0, 90.0, 5.0)
                .unwrap();
        assert!(c.rev().base().gw_nurb().is_some());
        let d = c.rev().step_uv_domain();
        for i in 0..=4 {
            for j in 0..=4 {
                let uv = Point2::new(
                    d.min().x + (d.max().x - d.min().x) * f64::from(i) / 4.0,
                    d.min().y + (d.max().y - d.min().y) * f64::from(j) / 4.0,
                );
                let p = c.evaluate_step_point(uv).unwrap();
                assert!(((p.x * p.x + p.y * p.y).sqrt() - 2.0).abs() < 1e-9);
                assert!(p.z > -1e-9 && p.z < 5.0 + 1e-9);
            }
        }
        assert!(Cone::create_canonical_bounded_cylinder(
            &kern,
            &std_placement(),
            2.0,
            0.0,
            90.0,
            0.0
        )
        .is_err());
    }

    #[test]
    fn statuses_and_unported() {
        let mut c = cone123();
        let e = c
            .adjust_step_uv_domain(&k(), &Extent2d::from_bounds(0.0, -4.0, 360.0, 3.0))
            .unwrap_err();
        assert_eq!(
            e.upstream_status(),
            Some(crate::error::SM_ERR_INVALID_INPUT)
        );
        assert_eq!(e.operation(), OP_ADJUST);
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::DomainPastApex));
        // the parent's AdjustSTEPUVDomain is ported (surf_of_revolution_p2)
        assert!(c
            .adjust_step_uv_domain(&k(), &Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0))
            .is_ok());
        assert!(c.transform(&k(), &Axis2Placement::IDENTITY, None).is_ok());
        let e = c
            .transform(
                &k(),
                &Axis2Placement::IDENTITY,
                Some(Vec3::new(1.0, 2.0, 1.0)),
            )
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.operation(), OP_TRANSFORM);
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::ScaleNotUniform));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(c
            .transform(
                &k(),
                &Axis2Placement::IDENTITY,
                Some(Vec3::new(2.0, 2.0, 2.0))
            )
            .is_ok());
        // huge orders fail cleanly
        assert!(c
            .evaluate_step(Point2::new(0.0, 1.0), usize::MAX, 1)
            .is_err());
        assert!(c
            .evaluate(
                &k(),
                Point2::new(0.5, 0.5),
                usize::MAX,
                usize::MAX,
                EvaluateFlags::default()
            )
            .is_err());
    }

    #[test]
    fn read_from_db() {
        let mut db = DatabaseReader::new();
        db.open_for_read(vec![0u8; 5], FileType::Binary);
        let e = Cone::read_from_db(&k(), &mut db, 30, false).unwrap_err();
        assert!(!e.is_unported());
        let mut db = DatabaseReader::new();
        db.open_for_read(b"1.5\n30\n1\n".to_vec(), FileType::Ascii);
        // the surface of revolution record is missing
        assert!(!Cone::read_from_db(&k(), &mut db, 30, true)
            .unwrap_err()
            .is_unported());
    }

    #[test]
    fn coincidence() {
        let k = k();
        let line = |a: Vec3, b: Vec3| {
            let mut l = Line::from_points(a, b, 3);
            l.make_nurb().unwrap();
            Curve::from(l)
        };
        let a = line(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0));
        let unit = Extent1d::from_min_max(0.0, 1.0);
        let same = total_coincidence_checker(&k, &a, &unit, &a.clone(), &unit, 1e-6).unwrap();
        assert_eq!(
            same,
            Coincidence {
                coincident: true,
                reversed: Some(false)
            }
        );
        let rev = line(Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO);
        assert_eq!(
            total_coincidence_checker(&k, &a, &unit, &rev, &unit, 1e-6).unwrap(),
            Coincidence {
                coincident: true,
                reversed: Some(true)
            }
        );
        let apart = line(Vec3::new(5.0, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0));
        assert_eq!(
            total_coincidence_checker(&k, &a, &unit, &apart, &unit, 1e-6).unwrap(),
            Coincidence {
                coincident: false,
                reversed: None
            }
        );
        let circle = |y: Vec3| {
            Curve::from(
                Ellipse::new_circle(
                    &k,
                    Vec3::ZERO,
                    Vec3::X,
                    y,
                    Extent1d::from_min_max(0.0, 360.0),
                    1.0,
                    &EllipseOptions::default(),
                )
                .unwrap(),
            )
        };
        let full = Extent1d::from_min_max(0.0, 360.0);
        let r =
            total_coincidence_checker(&k, &circle(Vec3::Y), &full, &circle(-Vec3::Y), &full, 1e-6)
                .unwrap();
        assert!(r.coincident);
        assert_eq!(r.reversed, Some(true));
    }

    /// A cone record read with its generator flagged non-planar takes the inherited
    /// general-solver branch of `STEPInversion`, converting through the cone's own
    /// parameter conversions: it finds the parameters the analytic branch finds.
    #[test]
    fn non_planar_flag_step_inversion_converts_through_the_cone() {
        let k = k();
        for swap in [false, true] {
            for inside in [false, true] {
                let planar =
                    Cone::create_canonical(&k, &std_placement(), 1.0, 2.0, 3.0, swap, inside)
                        .unwrap();
                let mut non_planar = planar.clone();
                non_planar.rev.planar_generator = false;
                let dom = planar.rev.anal_uv_domain;
                let (u, v) = (dom.u_interval(), dom.v_interval());
                for (fu, fv) in [(0.3, 0.4), (0.7, 0.15), (0.55, 0.8)] {
                    let step = Point2::new(
                        u.min() + fu * (u.max() - u.min()),
                        v.min() + fv * (v.max() - v.min()),
                    );
                    let p = planar.evaluate_step_point(step).unwrap();
                    let a = planar.step_inversion(&k, p, 1e-7, None).unwrap();
                    let b = non_planar.step_inversion(&k, p, 1e-7, None).unwrap();
                    assert!((a.uv - step).length() < 1e-6, "{:?} {step:?}", a.uv);
                    assert!((a.uv - b.uv).length() < 1e-6, "{:?} {:?}", a.uv, b.uv);
                    assert_eq!(a.location, b.location);
                    assert!(b.inside);
                }
            }
        }
    }

    /// tangency-labs/solidcore#2628 item 5: the unbounded inversion of a cone read with
    /// its generator flagged non-planar searches the cone's own maximum analytic
    /// domain ([`Cone::max_analytic_domain`]: the nappe of the current domain, from the
    /// apex), not the base surface of revolution's, which runs on past the apex over
    /// the far nappe that `positive_point` has already mirrored the point away from.
    /// `cone123` (radius 1 at height 0, 2 at height 3) has its apex at height
    /// `-1 * 3 / (2 - 1) = -3`: the domain is `[0, 360]` by `[-3, 1000]` (1000 the
    /// line's maximum analytic extent), not `[-1000, 1000]`. The parameters found are
    /// those of the planar branch, here at heights 1.5, 10 (past the current domain)
    /// and -6 (the far nappe, mirrored).
    #[test]
    fn non_planar_unbounded_inversion_searches_the_cones_own_domain() {
        let k = k();
        let planar = cone123();
        let mut non_planar = planar.clone();
        non_planar.rev.planar_generator = false;
        let d = non_planar.step_inversion_unbounded_domain(&k).unwrap();
        assert_eq!(d, non_planar.max_analytic_domain(&k).unwrap());
        assert!((d.v_min() + 3.0).abs() <= 1e-12, "{d:?}");
        assert_eq!((d.u_min(), d.u_max(), d.v_max()), (0.0, 360.0, 1000.0));
        for (u, v) in [(30.0_f64, 1.5), (200.0, 10.0), (120.0, -6.0)] {
            // radius 1 + v / 3, negative past the apex (the point turned by 180 degrees)
            let r = 1.0 + v / 3.0;
            let p = Vec3::new(
                r * det::cos(u.to_radians()),
                r * det::sin(u.to_radians()),
                v,
            );
            let (uv, _) = non_planar.step_inversion_unbounded(&k, p, 1e-9).unwrap();
            assert!(
                (uv - Point2::new(u, v)).length() < 1e-9,
                "({u}, {v}) -> {uv:?}"
            );
        }
    }

    /// `WR-63`, the record's trigger: `SmCone::CreateCanonical(O, 1, 30, &h, cone, FALSE,
    /// TRUE)` keeps `inside_out`, where upstream passes `FALSE` as `bInsideOut` and the
    /// caller's `bInsideOut` as `bMakeNurbGenCurve` (`SmCone.cpp:341-348`).
    ///
    /// The proof is by construction: the canonical data (placement and axis, base radius,
    /// signed semi-angle, `swap_uv`, `inside_out`) and the STEP heights are asserted
    /// exactly equal to the two-radius overload's inside-out frustum, and exactly equal
    /// to the outward cone's except for `inside_out`, which reverses the NURB's linear
    /// direction and so the normal. Nothing is sampled; the domain-start and midpoint
    /// evaluations below are spot checks of what `inside_out` means.
    #[test]
    fn wr63_semi_angle_with_height_keeps_inside_out() {
        let k = k();

        let bot = 1.0;
        let semi_deg = 30.0;
        let h = 2.0;
        let expected_top = bot + det::tan(deg2rad(semi_deg)) * h;

        for swap_uv in [false, true] {
            let def_cone = Cone::create_canonical_with_semi_angle(
                &k,
                &std_placement(),
                bot,
                semi_deg,
                Some(h),
                swap_uv,
                false,
            )
            .unwrap();
            let opt_cone = Cone::create_canonical_with_semi_angle(
                &k,
                &std_placement(),
                bot,
                semi_deg,
                Some(h),
                swap_uv,
                true,
            )
            .unwrap();
            let two_radii =
                Cone::create_canonical(&k, &std_placement(), bot, expected_top, h, swap_uv, true)
                    .unwrap();

            // Certificate: exact canonical data. The axis is the placement's +Z, the base
            // radius is `bot`, and the semi-angle is the two-radius constructor's
            // `atan2(top - bot, h)`, positive (the cone opens toward +Z).
            let want = ConeCanonical {
                origin: std_placement(),
                radius: bot,
                semi_angle_deg: det::atan2(expected_top - bot, h) * 180.0 / PI,
                swap_uv,
                inside_out: true,
            };
            assert_eq!(want.origin.z_axis(), Vec3::Z);
            assert!(want.semi_angle_deg > 0.0 && want.radius > 0.0);
            assert_eq!(opt_cone.canonical(), want, "swap_uv = {swap_uv}");
            assert_eq!(two_radii.canonical(), want, "swap_uv = {swap_uv}");
            assert_eq!(
                def_cone.canonical(),
                ConeCanonical {
                    inside_out: false,
                    ..want
                },
                "swap_uv = {swap_uv}"
            );
            for cone in [&opt_cone, &two_radii, &def_cone] {
                assert_eq!((cone.bot_height(), cone.top_height()), (0.0, h));
                assert!(!cone.rev().make_nurb_gen_curve(), "swap_uv = {swap_uv}");
            }

            // The outward cone (`inside_out == false`) has a line generator too.
            assert!(!def_cone.inside_out(), "swap_uv = {swap_uv}");
            assert!(!def_cone.canonical().inside_out, "swap_uv = {swap_uv}");
            assert!(!def_cone.rev().make_nurb_gen_curve(), "swap_uv = {swap_uv}");
            let CurveKind::Line(def_gen) = def_cone.gen().unwrap().kind() else {
                panic!("expected line generator");
            };
            assert!(!def_gen.inside_out(), "swap_uv = {swap_uv}");
            assert!(!def_cone.approx_eq(&two_radii), "swap_uv = {swap_uv}");

            // The inside-out request is kept and matches the bounded two-radius frustum.
            assert!(opt_cone.inside_out(), "swap_uv = {swap_uv}");
            assert!(opt_cone.canonical().inside_out, "swap_uv = {swap_uv}");
            assert!(!opt_cone.rev().make_nurb_gen_curve(), "swap_uv = {swap_uv}");
            let CurveKind::Line(opt_gen) = opt_cone.gen().unwrap().kind() else {
                panic!("expected line generator");
            };
            assert!(opt_gen.inside_out(), "swap_uv = {swap_uv}");
            assert!(opt_cone.approx_eq(&two_radii), "swap_uv = {swap_uv}");

            // NURBS domain start lies on the bottom circle for the outward cone and on the
            // top circle for the inside-out one.
            let def_dom = def_cone.rev().base().natural_uv_domain();
            let opt_dom = opt_cone.rev().base().natural_uv_domain();
            let def_start = def_cone.evaluate_point(&k, def_dom.min()).unwrap();
            let opt_start = opt_cone.evaluate_point(&k, opt_dom.min()).unwrap();
            assert!(
                close(def_start, Vec3::new(bot, 0.0, 0.0)),
                "swap_uv = {swap_uv}: {def_start:?}"
            );
            assert!(
                close(opt_start, Vec3::new(expected_top, 0.0, h)),
                "swap_uv = {swap_uv}: {opt_start:?}"
            );

            // Spot check (the certificate is the canonical data above): at the midpoint of
            // the NURBS domain, both cones evaluate to the same 3D point with opposite
            // unit surface normals.
            let def_mid = Point2::new(def_dom.u_interval().mid(), def_dom.v_interval().mid());
            let opt_mid = Point2::new(opt_dom.u_interval().mid(), opt_dom.v_interval().mid());
            let def_rows = def_cone
                .evaluate_rows(&k, def_mid, 1, 1, EvaluateFlags::default())
                .unwrap();
            let opt_rows = opt_cone
                .evaluate_rows(&k, opt_mid, 1, 1, EvaluateFlags::default())
                .unwrap();
            assert!(
                close(def_rows[0][0], opt_rows[0][0]),
                "swap_uv = {swap_uv}: {:?} vs {:?}",
                def_rows[0][0],
                opt_rows[0][0]
            );
            let def_n = def_rows[1][0].cross(def_rows[0][1]).unitize().unwrap();
            let opt_n = opt_rows[1][0].cross(opt_rows[0][1]).unitize().unwrap();
            assert!(
                (def_n + opt_n).length() < 1e-12,
                "swap_uv = {swap_uv}: {def_n:?} vs {opt_n:?}"
            );

            // STEP <-> NURBS parameter conversions and evaluations remain consistent.
            for step in [Point2::new(42.0, 0.4), Point2::new(215.0, 1.6)] {
                let nurb = opt_cone.convert_uv_from_step_to_nurbs(&k, step).unwrap();
                let back = opt_cone.convert_uv_from_nurbs_to_step(&k, nurb).unwrap();
                assert!((back - step).length() < 1e-9, "swap_uv = {swap_uv}");
                let p_nurb = opt_cone.evaluate_point(&k, nurb).unwrap();
                let p_step = opt_cone.evaluate_step_point(step).unwrap();
                assert!(p_nurb.distance(p_step) < 1e-9, "swap_uv = {swap_uv}");
            }
        }
    }

    /// `WR-63`: `SmCone::CreateCanonical` with two radii and a height not above 0 builds
    /// the infinite cone (the header's "0 = make infinite cone"), `top_radius` being its
    /// semi-angle in degrees as upstream's call documents (`SmCone.cpp:392-400`); it is
    /// never refused. By construction it is the semi-angle overload's infinite cone: the
    /// canonical data (placement, base radius `1`, semi-angle exactly `top_radius`,
    /// `swap_uv`, `inside_out`) are asserted exactly equal. For a positive semi-angle `a`,
    /// three points are spot-checked against the closed form `(r cos u, r sin u, v)` at
    /// STEP `(u, v)` with `r = 1 + v tan(a)`.
    #[test]
    fn wr63_two_radii_non_positive_height_builds_the_infinite_cone() {
        let k_def = k();

        for (height, top_radius) in [(0.0, 30.0), (-0.0, 30.0), (-5.0, 30.0), (-1.0, -20.0)] {
            for swap_uv in [false, true] {
                for inside_out in [false, true] {
                    // As pinned C++ (`canonical_height_zero_top_is_semi` and
                    // `canonical_height_negative_top_is_semi`).
                    let def_cone = Cone::create_canonical(
                        &k_def,
                        &std_placement(),
                        1.0,
                        top_radius,
                        height,
                        swap_uv,
                        inside_out,
                    )
                    .unwrap();
                    // The unbounded nappe through radius 1 at height 0 has its apex
                    // at -1/tan(semi); WR-713: a positive semi-angle runs from the apex
                    // up to +infinity, a negative one from -infinity up to the apex.
                    let apex = -1.0 / det::tan(top_radius.to_radians());
                    if top_radius > 0.0 {
                        assert!((def_cone.bot_height() - apex).abs() < 1e-12);
                        assert_eq!(def_cone.top_height(), INFINITE_PARAMETER);
                    } else {
                        assert_eq!(def_cone.bot_height(), -INFINITE_PARAMETER);
                        assert!((def_cone.top_height() - apex).abs() < 1e-12);
                    }
                    assert!((def_cone.semi_angle_deg() - top_radius).abs() < 1e-12);
                    assert_eq!(def_cone.inside_out(), inside_out);

                    let semi = Cone::create_canonical_with_semi_angle(
                        &k_def,
                        &std_placement(),
                        1.0,
                        top_radius,
                        None,
                        swap_uv,
                        inside_out,
                    )
                    .unwrap();
                    assert!(def_cone.approx_eq(&semi), "height = {height}");
                    let want = ConeCanonical {
                        origin: std_placement(),
                        radius: 1.0,
                        semi_angle_deg: top_radius,
                        swap_uv,
                        inside_out,
                    };
                    assert_eq!(def_cone.canonical(), want, "height = {height}");
                    assert_eq!(semi.canonical(), want, "height = {height}");

                    if top_radius > 0.0 {
                        let t = det::tan(deg2rad(top_radius));
                        for (u, v) in [(0.0_f64, 0.0), (75.0, 2.5), (290.0, 40.0)] {
                            let p = def_cone.evaluate_step_point(Point2::new(u, v)).unwrap();
                            let r = 1.0 + v * t;
                            let want =
                                Vec3::new(r * det::cos(deg2rad(u)), r * det::sin(deg2rad(u)), v);
                            assert!(
                                p.distance(want) <= 1e-12 * (1.0 + want.length()),
                                "height = {height}, ({u}, {v}): {p:?} vs {want:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// `WR-63`: with a height, the semi-angle overload builds the two-radius overload's
    /// frustum for either `inside_out` (a line generator); without one it keeps
    /// `inside_out`; two-radius cones of any positive height (a tiny `1e-9` included)
    /// keep it too.
    #[test]
    fn wr63_semi_angle_and_two_radii_overloads_agree() {
        let k_def = k();

        for swap_uv in [false, true] {
            for inside_out in [false, true] {
                let bounded = Cone::create_canonical_with_semi_angle(
                    &k_def,
                    &std_placement(),
                    1.5,
                    25.0,
                    Some(3.0),
                    swap_uv,
                    inside_out,
                )
                .unwrap();
                let frustum = Cone::create_canonical(
                    &k_def,
                    &std_placement(),
                    1.5,
                    1.5 + det::tan(deg2rad(25.0)) * 3.0,
                    3.0,
                    swap_uv,
                    inside_out,
                )
                .unwrap();
                assert!(bounded.approx_eq(&frustum), "inside_out = {inside_out}");
                assert_eq!(bounded.inside_out(), inside_out);
                assert!(!bounded.rev().make_nurb_gen_curve());

                let unbounded = Cone::create_canonical_with_semi_angle(
                    &k_def,
                    &std_placement(),
                    1.5,
                    25.0,
                    None,
                    swap_uv,
                    inside_out,
                )
                .unwrap();
                assert_eq!(unbounded.inside_out(), inside_out);

                for height in [3.0, 1e-9] {
                    let frustum = Cone::create_canonical(
                        &k_def,
                        &std_placement(),
                        1.0,
                        2.0,
                        height,
                        swap_uv,
                        inside_out,
                    )
                    .unwrap();
                    assert_eq!(frustum.inside_out(), inside_out);
                }
            }
        }
    }

    /// A cone without generator (an empty one, whose data was never read) is the caller's,
    /// with upstream's `SM_ERR_NULL_POINTER`.
    #[test]
    fn a_cone_without_generator_is_the_callers() {
        let e = Cone::empty(true).max_analytic_domain(&k()).unwrap_err();
        assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::SurfaceWithoutGenerator)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    /// A STEP evaluation past order 3 is the caller's argument, refused by name with
    /// upstream's `SM_ERR`.
    #[test]
    fn a_derivative_past_order_3_is_the_callers() {
        let e = cone123()
            .evaluate_step(Point2::new(10.0, 1.0), 4, 0)
            .unwrap_err();
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::DerivativeOrderTooHigh { max: 3 })
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    /// The cone's failures keep the operation, status and entity of the bare `Upstream`
    /// statuses they replace (a sample); their class is the cause's.
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::SurfaceFailure;
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 3] = [
            (
                OP_GEN,
                SurfaceFailure::SurfaceWithoutGenerator,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                OP_ISO,
                SurfaceFailure::DegenerateIsoCurve,
                crate::error::SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (
                OP_EVAL_STEP,
                SurfaceFailure::DerivativeOrderTooHigh { max: 3 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
        ];
        for (operation, failure, code, kind) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), kind, "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

    /// tangency-labs/solidcore#3689: `new_bounded` keeps its semi-angle in degrees, and a top
    /// radius of 0 on a nearly flat cone came out below zero (a radius of 100 falling over
    /// 0.1: about -7e-12, past the cone check's -1e-12). The top is not below zero now, and
    /// within the module's end-radius tolerance of 0. Where no double angle gives the
    /// requested top (a radius of 1e6 falling to 1e-6 over 1e-6, one step of the angle
    /// moving the top by hundreds), the angle stays as `atan2` gives it, whether the
    /// stepped top lands above or below the requested one.
    #[test]
    fn issue_3689_a_top_on_the_axis_is_not_below_zero_and_an_unreachable_top_keeps_its_angle() {
        let o = Point3::new(0.0, 0.0, 0.0);
        let (x, y) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let cone = |bot: f64, top: f64, h: f64| {
            Cone::new_bounded(o, x, y, bot, top, 0.0, 360.0, h, false, false, false)
        };
        for h in [0.1, 1.0] {
            let top = cone(100.0, 0.0, h).top_radius();
            assert!(
                (0.0..=EFF_ZERO_SQRT * 101.0).contains(&top),
                "height {h}: top radius {top}"
            );
        }
        // The stepped top is refused on either side of the requested one: above it for
        // 1e6 falling to 1e-6 over 1e-6, below it for 1e6 falling to 57569.84... over
        // 2.0e-9 (one step from a top below zero lands near 20011).
        for (bot, top, h) in [
            (1e6, 1e-6, 1e-6),
            (1e6, 57_569.841_370_447_29, 2.018_417_581_734_393e-9),
        ] {
            let atan2 = det::atan2(top - bot, h) * 180.0 / PI;
            let kept = cone(bot, top, h).semi_angle_deg();
            assert_eq!(kept.to_bits(), atan2.to_bits(), "{bot} to {top} over {h}");
        }
    }

    #[test]
    fn evaluate_upper_into_and_step_point_match_evaluate_rows_bit_for_bit() {
        use crate::geom::geom_utility::p1::directional_derivs;
        use crate::geom::vector2d::Vec2;
        use crate::nurbs::knots::Side;
        use crate::surface::surface::p1::{
            evaluate_1st_derivatives, evaluate_2nd_derivatives, evaluate_directional_derivs,
        };
        use crate::surface::surface::Surface;

        let k = k();
        let bits3 = |v: Vec3| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()];
        for (bot, top) in [(2.0, 2.0), (2.0, 0.0), (0.5, 3.0)] {
            for (a0, a1) in [(0.0, 360.0), (30.0, 210.0)] {
                for swap in [false, true] {
                    for inside_out in [false, true] {
                        let mut c = Cone::new_bounded(
                            Point3::new(12.5, -7.25, 3.0),
                            Vec3::X,
                            Vec3::Y,
                            bot,
                            top,
                            a0,
                            a1,
                            4.0,
                            swap,
                            inside_out,
                            true,
                        );
                        c.make_nurb(&k).unwrap();
                        let s = Surface::from(c.clone());
                        let dom = c.rev.base.natural_uv_domain();
                        let samples = [
                            Point2::new(dom.min().x, dom.min().y),
                            Point2::new(dom.max().x, dom.max().y),
                            dom.evaluate(0.25, 0.5),
                            dom.evaluate(0.73, 0.19),
                            // Also out-of-bounds clamping and near-seam points.
                            Point2::new(dom.min().x - 0.1, dom.max().y + 0.2),
                            Point2::new(dom.max().x - 1.0e-13, dom.evaluate(0.5, 0.5).y),
                        ];
                        for uv in samples {
                            let step_pt = c.evaluate_step_point(uv).unwrap();
                            let step_ref = c.evaluate_step(uv, 0, 0).unwrap()[0];
                            assert_eq!(bits3(step_pt), bits3(step_ref));
                            for order in 0..=3 {
                                for nzt in [false, true] {
                                    let flags = EvaluateFlags {
                                        u_side: Side::Left,
                                        v_side: Side::Left,
                                        only_upper_half: true,
                                        non_zero_tangents: nzt,
                                    };
                                    let rows = c.evaluate_rows(&k, uv, order, order, flags);
                                    let mut out = [[Vec3::ZERO; 4]; 4];
                                    let fast =
                                        c.evaluate_upper_into(&k, uv, order, flags, &mut out);
                                    assert_eq!(rows.is_ok(), fast.is_ok());
                                    if let Ok(rows) = rows {
                                        for i in 0..=order {
                                            for j in 0..=(order - i) {
                                                assert_eq!(bits3(out[i][j]), bits3(rows[i][j]));
                                            }
                                        }
                                    }
                                }
                            }
                            if let Ok((p, du, dv)) =
                                evaluate_1st_derivatives(&k, &s, uv, Side::Left, Side::Left)
                            {
                                let rows = s
                                    .evaluate(
                                        &k,
                                        uv,
                                        1,
                                        1,
                                        EvaluateFlags {
                                            u_side: Side::Left,
                                            v_side: Side::Left,
                                            only_upper_half: true,
                                            non_zero_tangents: true,
                                        },
                                    )
                                    .unwrap();
                                assert_eq!(bits3(p), bits3(rows[0][0]));
                                assert_eq!(bits3(du), bits3(rows[1][0]));
                                assert_eq!(bits3(dv), bits3(rows[0][1]));
                            }
                            if let Ok(d2) =
                                evaluate_2nd_derivatives(&k, &s, uv, Side::Left, Side::Left)
                            {
                                let rows = s
                                    .evaluate(
                                        &k,
                                        uv,
                                        2,
                                        2,
                                        EvaluateFlags {
                                            u_side: Side::Left,
                                            v_side: Side::Left,
                                            only_upper_half: true,
                                            non_zero_tangents: true,
                                        },
                                    )
                                    .unwrap();
                                assert_eq!(bits3(d2.point), bits3(rows[0][0]));
                                assert_eq!(bits3(d2.du), bits3(rows[1][0]));
                                assert_eq!(bits3(d2.dv), bits3(rows[0][1]));
                                assert_eq!(bits3(d2.duv), bits3(rows[1][1]));
                                assert_eq!(bits3(d2.duu), bits3(rows[2][0]));
                                assert_eq!(bits3(d2.dvv), bits3(rows[0][2]));
                            }
                            let dir = Vec2::new(0.6, -0.8);
                            for order in 0..=3 {
                                let got = evaluate_directional_derivs(
                                    &k,
                                    &s,
                                    uv,
                                    dir,
                                    order,
                                    Side::Left,
                                    Side::Left,
                                )
                                .unwrap();
                                let rows = s
                                    .evaluate(
                                        &k,
                                        uv,
                                        order,
                                        order,
                                        EvaluateFlags {
                                            u_side: Side::Left,
                                            v_side: Side::Left,
                                            only_upper_half: true,
                                            non_zero_tangents: false,
                                        },
                                    )
                                    .unwrap();
                                let flat: Vec<Vec3> = rows.into_iter().flatten().collect();
                                let expected =
                                    directional_derivs(dir, order, order, &flat).unwrap();
                                assert_eq!(got.len(), expected.len());
                                for (a, b) in got.iter().zip(&expected) {
                                    assert_eq!(bits3(*a), bits3(*b));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn radius_preserves_signed_zero_semi_angle() {
        let k = Kernel::default();
        let neg_zero =
            Cone::new_unbounded(&k, Point3::ZERO, Vec3::X, Vec3::Y, -0.0, -0.0, false, false)
                .unwrap();
        assert_eq!(neg_zero.radius(1.0).to_bits(), (-0.0_f64).to_bits());
        let pos_zero =
            Cone::new_unbounded(&k, Point3::ZERO, Vec3::X, Vec3::Y, 0.0, 0.0, false, false)
                .unwrap();
        assert_eq!(pos_zero.radius(1.0).to_bits(), 0.0_f64.to_bits());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
