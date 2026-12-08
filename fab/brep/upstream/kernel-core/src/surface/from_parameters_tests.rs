
    use super::*;
    use crate::geom::vector2d::Point2;
    use crate::surface::implicit::AnalyticSupport;
    use crate::surface::side::BoxSide;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    fn k() -> Kernel {
        Kernel::default()
    }

    fn frame(o: [f64; 3]) -> Frame {
        Frame {
            origin: o,
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    fn a(v: Vec3) -> [f64; 3] {
        [v.x, v.y, v.z]
    }

    /// The points at the corners of the surface's natural box.
    fn corners(s: &Surface) -> Vec<Vec3> {
        let k = k();
        let d = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (d.min(), d.max());
        [lo, Point2::new(hi.x, lo.y), hi, Point2::new(lo.x, hi.y)]
            .into_iter()
            .map(|uv| s.evaluate_point(&k, uv).unwrap())
            .collect()
    }

    /// Every point of `got` is one of `want`, and every one of `want` is met.
    fn same_set(got: &[Vec3], want: &[[f64; 3]]) {
        let want: Vec<Vec3> = want.iter().map(|w| Vec3::new(w[0], w[1], w[2])).collect();
        let near = |a: &Vec3, set: &[Vec3]| set.iter().any(|b| a.distance(*b) < 1e-12);
        assert!(got.iter().all(|g| near(g, &want)), "{got:?} vs {want:?}");
        assert!(want.iter().all(|w| near(w, got)), "{got:?} vs {want:?}");
    }

    fn make(p: &Record, u: [f64; 2], v: [f64; 2]) -> Result<Surface> {
        from_parameters(&k(), p, [u, v]).map(|(s, _)| s)
    }

    #[test]
    fn a_plane_runs_along_its_axes_made_unit() {
        let p = Record::Plane {
            origin: a(Point3::new(1.0, 2.0, 3.0)),
            u_axis: a(Vec3::new(2.0, 0.0, 0.0)),
            v_axis: a(Vec3::new(0.0, 0.0, 3.0)),
        };
        let s = make(&p, [0.0, 1.0], [-1.0, 1.0]).unwrap();
        let d = s.natural_uv_domain_with_nurb(&k()).unwrap();
        assert_eq!(
            (d.min().x, d.max().x, d.min().y, d.max().y),
            (0.0, 2.0, -3.0, 3.0)
        );
        same_set(
            &corners(&s),
            &[
                [1.0, 2.0, 0.0],
                [3.0, 2.0, 0.0],
                [3.0, 2.0, 6.0],
                [1.0, 2.0, 6.0],
            ],
        );
        let through = Record::PlaneThrough {
            origin: a(Point3::new(1.0, 2.0, 3.0)),
            u_point: a(Point3::new(3.0, 2.0, 3.0)),
            v_point: a(Point3::new(1.0, 2.0, 6.0)),
        };
        same_set(
            &corners(&make(&through, [0.0, 1.0], [-1.0, 1.0]).unwrap()),
            &[
                [1.0, 2.0, 0.0],
                [3.0, 2.0, 0.0],
                [3.0, 2.0, 6.0],
                [1.0, 2.0, 6.0],
            ],
        );
        let skew = Record::Plane {
            origin: a(Point3::ZERO),
            u_axis: a(Vec3::X),
            v_axis: a(Vec3::new(1.0, 1.0, 0.0)),
        };
        skew_reads_as_its_bilinear_spline(&skew, Point3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0));
    }

    /// A plane parametrised skew is the spline through its box's corners, the point at (u, v)
    /// being `origin + u du + v dv` exactly as the record states it, at the record's own
    /// parameters (the face's pcurves stay as written).
    fn skew_reads_as_its_bilinear_spline(p: &Record, o: Point3, du: Vec3, dv: Vec3) {
        let (u, v) = ([-0.5, 2.0], [0.25, 1.5]);
        let (s, d) = from_parameters(&k(), p, [u, v]).unwrap();
        assert_eq!(
            (d.min().x, d.max().x, d.min().y, d.max().y),
            (u[0], u[1], v[0], v[1])
        );
        assert!(!matches!(
            s.kind_with_nurb(&k()).unwrap(),
            crate::surface::surface::SurfaceKind::Plane(_)
        ));
        for (a, b) in [
            (u[0], v[0]),
            (u[1], v[0]),
            (u[1], v[1]),
            (u[0], v[1]),
            (0.3, 0.9),
            (1.7, 0.4),
            // a pcurve a hair past the box (#27880): the net covers it, the point on the plane
            (u[0] - 1e-6, v[0] - 1e-6),
            (u[1] + 1e-6, v[1] + 1e-6),
        ] {
            let got = s.evaluate_point(&k(), Point2::new(a, b)).unwrap();
            let want = o + du * a + dv * b;
            assert!(
                (got - want).length() < 1e-9,
                "({a}, {b}): {got:?} vs {want:?}"
            );
        }
    }

    /// A plane saved before its writer squared its axes (solidcore#3377, #21752) is off square
    /// by about 1.36e-14. Up to what the kernel's placement keeps (`SetCanonical`: `EFF_ZERO`)
    /// it reads with its v axis made square to its u, keeping its origin, u axis, normal and
    /// box; further off it is refused.
    #[test]
    fn a_plane_a_hair_off_square_reads_square() {
        use crate::math::EFF_ZERO;
        use crate::surface::surface::SurfaceKind;
        let skewed = |o: Point3, skew: f64, len: f64| Record::Plane {
            origin: a(o),
            u_axis: a(Vec3::X),
            v_axis: a(Vec3::new(skew * len, len, 0.0)),
        };
        let far = Point3::new(10010.0, 9997.58, 10.0);
        for (o, skew, len) in [
            (Point3::ZERO, 1.36e-14, 1.0),
            (Point3::ZERO, 0.5 * EFF_ZERO, 1.0),
            (Point3::ZERO, -0.5 * EFF_ZERO, 3.0),
            (far, 1.36e-14, 1.0),
            (far, -0.5 * EFF_ZERO, 1.0),
            (far, 0.5 * EFF_ZERO, 3.0),
        ] {
            let s = make(&skewed(o, skew, len), [0.0, 2.0], [-1.0, 1.0]).unwrap();
            let SurfaceKind::Plane(p) = s.kind_with_nurb(&k()).unwrap() else {
                panic!("{skew} at {o:?}: not a plane");
            };
            let (origin, x, y) = p.position().canonical();
            assert_eq!((origin, x), (o, Vec3::X), "{skew} at {o:?}");
            assert!(plane_axes_square(x, y), "{skew} at {o:?}: {y:?}");
            // in the plane of the record's axes, on the same side: the normal stays +z
            assert!(y.z == 0.0 && y.y > 0.0, "{skew} at {o:?}: {y:?}");
            // the box keeps the record's scales, to the rounding of the squared axis's length
            let d = s.natural_uv_domain_with_nurb(&k()).unwrap();
            let near = |a: f64, b: f64| (a - b).abs() <= gamma(4) * b.abs();
            assert!(
                (d.min().x, d.max().x) == (0.0, 2.0)
                    && near(d.min().y, -len)
                    && near(d.max().y, len),
                "{skew} at {o:?}: {d:?}"
            );
        }
        // further off, the plane's bilinear spline
        for skew in [2.0 * EFF_ZERO, -1e-9, 1e-6] {
            skew_reads_as_its_bilinear_spline(
                &skewed(far, skew, 1.0),
                far,
                Vec3::X,
                Vec3::new(skew, 1.0, 0.0),
            );
        }
    }

    #[test]
    fn a_cylinder_cone_sphere_and_torus_meet_their_closed_forms() {
        let cyl = Record::Cylinder {
            frame: frame([1.0, 0.0, 0.0]),
            radius: 2.0,
        };
        same_set(
            &corners(&make(&cyl, [0.0, FRAC_PI_2], [1.0, 4.0]).unwrap()),
            &[
                [3.0, 0.0, 1.0],
                [1.0, 2.0, 1.0],
                [1.0, 2.0, 4.0],
                [3.0, 0.0, 4.0],
            ],
        );
        // radius 1 at the origin, 2 at height 3
        let cone = Record::Cone {
            frame: frame([0.0, 0.0, 0.0]),
            radius_at_origin: 1.0,
            half_angle: det::atan(1.0f64 / 3.0),
        };
        same_set(
            &corners(&make(&cone, [0.0, TAU], [0.0, 3.0]).unwrap()),
            &[[1.0, 0.0, 0.0], [2.0, 0.0, 3.0]],
        );
        same_set(
            &corners(&make(&cone, [0.0, FRAC_PI_2], [-1.5, 3.0]).unwrap()),
            &[
                [0.5, 0.0, -1.5],
                [0.0, 0.5, -1.5],
                [0.0, 2.0, 3.0],
                [2.0, 0.0, 3.0],
            ],
        );
        // a box reaching past the apex (at -3) is refused, never clipped: the record's cone
        // runs on into the other nappe, the kernel's is one
        assert!(make(&cone, [0.0, FRAC_PI_2], [-5.0, 0.0]).is_err());
        assert!(make(&cone, [0.0, PI], [-9.0, -4.0]).is_err());
        // from the apex itself: built
        assert!(make(&cone, [0.0, FRAC_PI_2], [-3.0, 0.0]).is_ok());
        let sph = Record::Sphere {
            frame: frame([0.0, 1.0, 0.0]),
            radius: 2.0,
        };
        same_set(
            &corners(&make(&sph, [0.0, FRAC_PI_2], [0.0, FRAC_PI_2]).unwrap()),
            &[[2.0, 1.0, 0.0], [0.0, 3.0, 0.0], [0.0, 1.0, 2.0]],
        );
        let tor = Record::Torus {
            frame: frame([0.0, 0.0, 0.0]),
            major_radius: 5.0,
            minor_radius: 1.0,
            tube_start: 0.0,
        };
        same_set(
            &corners(&make(&tor, [0.0, FRAC_PI_2], [0.0, FRAC_PI_2]).unwrap()),
            &[
                [6.0, 0.0, 0.0],
                [0.0, 6.0, 0.0],
                [0.0, 5.0, 1.0],
                [5.0, 0.0, 1.0],
            ],
        );
    }

    #[test]
    fn a_full_turn_keeps_its_seam_and_more_than_a_turn_is_refused() {
        let cone = Record::Cone {
            frame: frame([0.0, 0.0, 0.0]),
            radius_at_origin: 1.0,
            half_angle: det::atan(1.0f64 / 3.0),
        };
        let cyl = Record::Cylinder {
            frame: frame([0.0, 0.0, 0.0]),
            radius: 2.0,
        };
        for rec in [&cone, &cyl] {
            let s = make(rec, [FRAC_PI_2, FRAC_PI_2 + TAU], [0.0, 3.0]).unwrap();
            let d = s.step_uv_domain_with_nurb(&k()).unwrap();
            assert!(
                (d.min().x - 90.0).abs() < 1e-12 && (d.max().x - 450.0).abs() < 1e-12,
                "{d:?}"
            );
            assert!(make(rec, [0.0, TAU + 1e-9], [0.0, 3.0]).is_err());
        }
        let sph = Record::Sphere {
            frame: frame([0.0, 0.0, 0.0]),
            radius: 2.0,
        };
        assert!(make(&sph, [0.0, TAU + 1e-9], [0.0, 1.0]).is_err());
        assert!(make(&sph, [0.0, 1.0], [0.0, FRAC_PI_2 + 1e-9]).is_err());
    }

    #[test]
    fn interior_points_are_the_records_at_their_parameters() {
        // the cone's middle, off its corners: the record's evaluator against the kernel's
        let cone = Record::Cone {
            frame: frame([1.0, -2.0, 0.5]),
            radius_at_origin: 1.0,
            half_angle: det::atan(1.0f64 / 3.0),
        };
        let (u, v) = ([0.3, 2.0], [-1.0, 2.5]);
        let (s, _) = from_parameters(&k(), &cone, [u, v]).unwrap();
        let e = crate::eval::SurfaceEval::new(&cone).unwrap();
        let (ru, rv) = (1.1, 0.7);
        let want = e.point([ru, rv]).unwrap();
        let uv = s
            .convert_uv_from_step_to_nurbs(&k(), Vec2::new(ru.to_degrees(), rv - v[0]))
            .unwrap();
        let got = s.evaluate_point(&k(), uv).unwrap();
        assert!(got.distance(want) < 1e-12, "{got:?} vs {want:?}");
    }

    #[test]
    fn a_spline_box_outside_its_knots_is_refused() {
        let p = Record::Spline {
            u_knots: vec![0.0, 0.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 2.0, 2.0],
            points: vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[1.0, 0.0, 0.5], [1.0, 1.0, 1.0]],
            ],
        };
        assert!(make(&p, [0.0, 1.5], [0.0, 2.0]).is_err());
        assert!(make(&p, [0.5, 0.5], [0.0, 2.0]).is_err());
        assert!(make(&p, [0.0, f64::NAN], [0.0, 2.0]).is_err());
        assert!(make(&p, [0.25, 0.75], [0.5, 2.0]).is_ok());
    }

    #[test]
    fn splines_polynomial_and_rational() {
        let p = Record::Spline {
            u_knots: vec![0.0, 0.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 2.0, 2.0],
            points: vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[1.0, 0.0, 0.5], [1.0, 1.0, 1.0]],
            ],
        };
        same_set(
            &corners(&make(&p, [0.0, 1.0], [0.0, 2.0]).unwrap()),
            &[
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 0.5],
                [1.0, 1.0, 1.0],
            ],
        );
        // a quarter circle of radius 2 in u, a line in v
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let r = Record::RationalSpline {
            u_knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![
                vec![[2.0, 0.0, 0.0, 1.0], [2.0, 0.0, 1.0, 1.0]],
                vec![[2.0 * h, 2.0 * h, 0.0, h], [2.0 * h, 2.0 * h, h, h]],
                vec![[0.0, 2.0, 0.0, 1.0], [0.0, 2.0, 1.0, 1.0]],
            ],
        };
        let s = make(&r, [0.0, 1.0], [0.0, 1.0]).unwrap();
        let mid = s.evaluate_point(&k(), Point2::new(0.5, 0.5)).unwrap();
        assert!((det::hypot(mid.x, mid.y) - 2.0).abs() < 1e-14 && (mid.z - 0.5).abs() < 1e-14);
        let bad = Record::RationalSpline {
            u_knots: vec![0.0, 0.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![vec![[0.0; 4]; 2]; 2],
        };
        assert!(make(&bad, [0.0, 0.0], [0.0, 0.0]).is_err());
    }

    #[test]
    fn bad_numbers_are_refused() {
        let skewed = Frame {
            origin: a(Point3::ZERO),
            x_axis: a(Vec3::X),
            y_axis: a(Vec3::new(1e-6, 1.0, 0.0)),
        };
        let cyl = Record::Cylinder {
            frame: skewed,
            radius: 1.0,
        };
        assert!(make(&cyl, [0.0, 1.0], [0.0, 1.0]).is_err());
        let cyl = Record::Cylinder {
            frame: frame([0.0; 3]),
            radius: 1.0,
        };
        assert!(make(&cyl, [1.0, 0.0], [0.0, 1.0]).is_err());
        assert!(make(&cyl, [0.0, f64::NAN], [0.0, 1.0]).is_err());
        let flat = Record::Cone {
            frame: frame([0.0; 3]),
            radius_at_origin: 1.0,
            half_angle: 0.0,
        };
        assert!(make(&flat, [0.0, 1.0], [0.0, 1.0]).is_err());
    }

    // TODO(#2554): once AnalyticSupport::build
    // takes a cone made by Cone::create_canonical, also round-trip the label through it.
    #[test]
    fn a_continued_cone_round_trips_through_its_record() {
        // a cone continued past a side, written as the record's numbers and made again:
        // the same surface, proved on the record's implicit surface
        let k = k();
        let pl = Axis2Placement::new(Vec3::new(1.0, -2.0, 0.5), Vec3::X, Vec3::Y);
        let mut c = Cone::create_canonical(&k, &pl, 1.0, 2.0, 3.0, false, false).unwrap();
        c.adjust_step_uv_domain(&k, &Extent2d::from_bounds(0.0, 0.0, 90.0, 3.0))
            .unwrap();
        let dom = Surface::from(c.clone())
            .natural_uv_domain_with_nurb(&k)
            .unwrap();
        let grown = Surface::from(c.continued(&k, &dom, BoxSide::VMax, 1.0).unwrap());
        let Some(AnalyticSupport::Cone {
            placement,
            base_radius,
            semi_angle_deg,
        }) = AnalyticSupport::of(&grown)
        else {
            panic!("not a cone");
        };
        let b = grown.step_uv_domain_with_nurb(&k).unwrap();
        let record = Record::Cone {
            frame: Frame {
                origin: a(placement.origin()),
                x_axis: a(placement.x_axis()),
                y_axis: a(placement.y_axis()),
            },
            radius_at_origin: base_radius,
            half_angle: semi_angle_deg.to_radians(),
        };
        let (back, _) = from_parameters(
            &k,
            &record,
            [
                [b.min().x.to_radians(), b.max().x.to_radians()],
                [b.min().y, b.max().y],
            ],
        )
        .unwrap();
        let want: Vec<[f64; 3]> = corners(&grown).iter().map(|p| [p.x, p.y, p.z]).collect();
        same_set(&corners(&back), &want);
        AnalyticSupport::check(&k, &back).unwrap();
    }

    /// The conversion failures keep the operation, status and entity of the bare
    /// `Upstream` statuses they replace (a sample); the reviewed defect is class
    /// `stage_failed`.
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::SurfaceFailure;
        let samples: [(&'static str, SurfaceFailure, i32); 1] = [(
            OP,
            SurfaceFailure::Defect {
                why: "the B-spline form has no NURB, though `lies_on` read it",
            },
            crate::error::SM_ERR,
        )];
        for (operation, failure, code) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(
                typed.kind(),
                crate::error::ErrorKind::StageFailed,
                "{typed:?}"
            );
            assert!(typed.is_defect(), "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
