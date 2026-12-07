
    use super::*;
    use crate::error::surface::SurfaceFailure;
    use crate::nurbs::math::{CPoint, NOW};

    fn frame() -> Axis2Placement {
        Axis2Placement::new(
            Vec3::new(1.0, 2.0, 0.5),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
    }

    fn canonical(k: &Kernel, radius: f64) -> Sphere {
        Sphere::create_canonical(k, &frame(), radius).expect("sphere")
    }

    /// `meridian_rounding` for radius 2.5 against its count written out (so a change to the
    /// count fails here): `S = 6` for a uniform half turn's fit, corners at 12.5 (the
    /// origin) and at 100012.5 (1e5 out).
    #[test]
    fn the_meridian_allowance_is_its_count() {
        let r = 2.5;
        for corners in [12.5, 100_012.5] {
            let size = 1.0 + corners + 2.0 * r;
            let position = 6.0 * 1.75 * (gamma(96) + gamma(33)) * size + 3.5 * gamma(4) * size;
            let want = ((position / r + gamma(31) * PI) * 1.001).to_degrees();
            let got = meridian_rounding(2, 2, corners, Some(r), Some(6.0));
            assert!(
                (got / want - 1.0).abs() < 1e-12,
                "{corners}: {got:e} {want:e}"
            );
        }
        assert_eq!(meridian_rounding(2, 2, 1.0, None, Some(6.0)), 0.0);
        assert_eq!(meridian_rounding(2, 2, 1.0, Some(1.0), None), 0.0);
        // past the first-order count: upstream's fixed tolerance alone
        assert_eq!(meridian_rounding(2, 2, 1e15, Some(1e-3), Some(6.0)), 0.0);
    }

    /// The fitted centre's error is not a point's (#15039). `IsArc` reads a half turn's end
    /// angle from the circle through its samples at 0, 0.45 and 0.9: moving the four points
    /// `δ` each, along the end angle's gradient, moves it `6.02 δ / r` for a turn sampled
    /// uniformly and `5.98 δ / r` for one of two rational quarter turns, past the `4 δ / r`
    /// that taking the centre's error equal to a point's allowed. `end_angle_conditioning`
    /// reads that sensitivity off the fit. The curve is the polyline through the four points
    /// (its vertices at those parameters), so `IsArc` reads exactly them; far out (1e5), at
    /// radius 2.5.
    #[test]
    fn the_meridian_allowance_bounds_its_fit() {
        fn quarter(u: f64) -> f64 {
            let w = 0.5_f64.sqrt();
            let b = [(1.0 - u) * (1.0 - u), 2.0 * u * (1.0 - u) * w, u * u];
            det::atan2(b[1] + b[2], b[0] + b[1])
        }
        fn rational(t: f64) -> f64 {
            if t <= 0.5 {
                quarter(2.0 * t)
            } else {
                PI / 2.0 + quarter(2.0 * t - 1.0)
            }
        }
        fn uniform(t: f64) -> f64 {
            PI * t
        }
        let k = Kernel::default();
        let (r, c) = (2.5, Vec3::new(1e5, 1e5, 1e5 + 10.0));
        let params = [0.0, 0.45, 0.9, 1.0];
        let polyline = |pts: &[Vec3; 4]| {
            let cpts = pts
                .iter()
                .map(|&p| CPoint::new(p.x, p.y, p.z, NOW))
                .collect();
            let knots = vec![0.0, 0.0, 0.45, 0.9, 1.0, 1.0];
            BSplineCurve::from_gw_nurb(
                3,
                &crate::nurbs::crv_basic::Curve::new(cpts, 1, knots).unwrap(),
            )
        };
        let end = |pts: &[Vec3; 4]| {
            let (frame, _, _, end) = Curve::from(polyline(pts))
                .is_arc(&k, 2, 1.0)
                .unwrap()
                .unwrap();
            (frame, end.to_radians())
        };
        for (name, angle, want) in [
            ("uniform", uniform as fn(f64) -> f64, 6.02),
            ("rational", rational, 5.98),
        ] {
            let at = |a: f64| c + Vec3::new(r * det::cos(a), r * det::sin(a), 0.0);
            let pts = params.map(|t| at(angle(t)));
            let (frame, base) = end(&pts);
            // the gradient of the end angle in each point, by central differences
            let h = 1e-6 * r;
            let mut moved = pts;
            let mut shift_per_delta = 0.0;
            for i in 0..4 {
                let mut g = [0.0; 3];
                for (j, gj) in g.iter_mut().enumerate() {
                    let mut e = [0.0; 3];
                    e[j] = h;
                    let mut plus = pts;
                    plus[i] += Vec3::new(e[0], e[1], e[2]);
                    let mut minus = pts;
                    minus[i] -= Vec3::new(e[0], e[1], e[2]);
                    *gj = (end(&plus).1 - end(&minus).1) / (2.0 * h);
                }
                let g = Vec3::new(g[0], g[1], g[2]);
                shift_per_delta += g.length() * r;
                moved[i] += g * (1e-7 * r / g.length());
            }
            let shift = (end(&moved).1 - base).abs() / 1e-7;
            assert!((shift / want - 1.0).abs() < 0.01, "{name}: {shift}");
            assert!(
                (shift_per_delta / want - 1.0).abs() < 0.01,
                "{name}: {shift_per_delta}"
            );
            assert!(shift > 4.0, "{name}: {shift} is inside the old allowance");
            let iso = polyline(&pts);
            let s = crate::surface::surf_of_revolution::p1::end_angle_conditioning(
                &iso,
                &frame,
                base.to_degrees(),
            )
            .unwrap();
            assert!((s / shift_per_delta - 1.0).abs() < 1e-3, "{name}: S {s}");
        }
    }

    #[test]
    fn trim_with_domain_keeps_the_shape() {
        let k = Kernel::default();
        let mut sphere = canonical(&k, 2.0);
        let d = sphere.base.base.natural_uv_domain();
        let (lo, hi) = (d.min(), d.max());
        let trim = Extent2d::from_bounds(
            lo.x + 0.25 * (hi.x - lo.x),
            lo.y + 0.125 * (hi.y - lo.y),
            lo.x + 0.75 * (hi.x - lo.x),
            lo.y + 0.5 * (hi.y - lo.y),
        );
        sphere.trim_with_domain(&k, &trim).expect("trim");
        let nd = sphere.base.base.natural_uv_domain();
        assert!(nd.is_contained_by(&trim, 1e-12) && trim.is_contained_by(&nd, 1e-12));
        let p = sphere.base.base.evaluate_point(trim.max()).expect("eval");
        assert!(((p - frame().origin()).length() - 2.0).abs() < 1e-9);
        let back = sphere
            .convert_uv_from_nurbs_to_step(&k, trim.max())
            .expect("to step");
        let q = sphere.evaluate_step_point(back).expect("eval step");
        assert!((p - q).length() < 1e-9);
    }

    #[test]
    fn offset_surface_intersection_reaches_the_general_intersection() {
        let k = Kernel::default();
        let sphere = canonical(&k, 2.0);
        let domain = sphere.base.base.natural_uv_domain();
        let offset = crate::surface::offset_surface::OffsetSurface::new(
            &k,
            0.25,
            Surface::from(sphere.base.clone()),
            false,
            0,
        )
        .unwrap();
        let other = Surface::from(offset);
        // the sphere is a SurfaceKind: no special case, so the general intersection
        // runs with the sphere as `this` (no dispatch gap)
        let r = sphere.global_surface_intersect(
            &k,
            &domain,
            &other,
            &other.natural_uv_domain_if_built(),
            [true, true],
            None,
            None,
        );
        assert!(!matches!(
            r,
            Err(SolidError::Unported {
                unit: "surface.sphere",
                ..
            })
        ));
    }

    #[test]
    fn step_and_nurb_points_agree() {
        let k = Kernel::default();
        for radius in [2.0, -2.0] {
            let s = canonical(&k, radius);
            assert!(s.base.have_polar_conversion());
            assert_eq!(s.inside_out(), radius < 0.0);
            for (u, v) in [(10.0, 20.0), (100.0, -50.0), (359.0, 80.0), (0.0, 0.0)] {
                let step = Point2::new(u, v);
                let p = s.evaluate_step_point(step).expect("eval");
                assert!(((p - frame().origin()).length() - 2.0).abs() < 1e-12);
                let nurb = s.convert_uv_from_step_to_nurbs(&k, step).expect("to nurbs");
                let q = s.base.base.evaluate_point(nurb).expect("nurb eval");
                assert!((p - q).length() < 1e-9, "{radius} {u} {v}");
                let back = s.convert_uv_from_nurbs_to_step(&k, nurb).expect("to step");
                let r = s.evaluate_step_point(back).expect("eval back");
                assert!((p - r).length() < 1e-9);
            }
        }
    }

    #[test]
    fn rejects_degenerate_radii() {
        let k = Kernel::default();
        for r in [0.0, 1e-13, f64::NAN, -1e-13] {
            let e = Sphere::create_canonical(&k, &frame(), r).unwrap_err();
            assert_eq!(e.upstream_status(), Some(SM_ERR));
            assert_eq!(e.operation(), OP_CANONICAL);
            assert_eq!(
                e.surface_failure(),
                Some(&SurfaceFailure::RadiusNotPositive)
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        }
    }

    /// The sphere's failures carry a typed reason and keep the status, kind and operation
    /// of the bare status each replaced.
    #[test]
    fn sphere_failures_keep_their_upstream_answers() {
        let k = Kernel::default();
        let mut s = canonical(&k, 2.0);
        let e = s.evaluate_step(Point2::new(0.0, 0.0), 4, 4).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.operation(), OP_EVAL_STEP);
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::DerivativeOrderTooHigh { max: 3 })
        );
        let e = s
            .transform(
                &k,
                &Axis2Placement::IDENTITY,
                Some(Vec3::new(1.0, 2.0, 1.0)),
            )
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.operation(), OP_TRANSFORM);
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::ScaleNotUniform));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        let e = gen_circle(None, OP_NEW).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.operation(), OP_NEW);
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::SurfaceWithoutGenerator)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            e.to_string(),
            format!("{OP_NEW}: the surface has no generator curve")
        );
    }

    #[test]
    fn offset_moves_the_surface() {
        let k = Kernel::default();
        let s = canonical(&k, 2.0);
        let off = s
            .create_offset_surface(&k, 0.5, 1e-6)
            .expect("offset")
            .expect("surface");
        assert!((off.radius() - 2.5).abs() < 1e-15);
        let nurb = off
            .convert_uv_from_step_to_nurbs(&k, Point2::new(30.0, 40.0))
            .expect("uv");
        let p = off.base.base.evaluate_point(nurb).expect("eval");
        assert!(((p - frame().origin()).length() - 2.5).abs() < 1e-9);
        assert!(s
            .create_offset_surface(&k, -3.0, 1e-6)
            .expect("offset")
            .is_none());
    }

    #[test]
    fn rebuild_recovers_the_sphere() {
        let k = Kernel::default();
        let s = canonical(&k, 2.0);
        let mut r = s.clone();
        r.rebuild_step_from_nurb_parameters(&k).expect("rebuild");
        assert!((r.radius() - 2.0).abs() < 1e-9);
        assert!(s.approx_eq(&r));
    }

    #[test]
    fn closed_directions() {
        let k = Kernel::default();
        let s = canonical(&k, 2.0);
        assert!(s.is_closed_u());
        assert!(s.is_closed_v());
        let nurb = s.base.base.natural_uv_domain();
        assert!(s.is_closed(&nurb, SurfParamType::U).0);
        assert!(!s.is_closed(&nurb, SurfParamType::V).0);
        assert!(!s.is_closed(&nurb, SurfParamType::Both).0);
    }

    #[test]
    fn step_inversion_finds_the_point() {
        let k = Kernel::default();
        let s = canonical(&k, 2.0);
        let step = Point2::new(100.0, 30.0);
        let p = s.evaluate_step_point(step).expect("eval");
        let inv = s.step_inversion(&s.base.anal_uv_domain, p, 1e-9, None);
        assert!(inv.on_surface);
        assert_eq!(inv.location, LocationType::Interior);
        assert!((inv.uv.x - 100.0).abs() < 1e-9 && (inv.uv.y - 30.0).abs() < 1e-9);
        let pole = s.step_inversion(
            &s.base.anal_uv_domain,
            frame().origin() + Vec3::new(0.0, 0.0, 2.0),
            1e-9,
            None,
        );
        assert_eq!(pole.location, LocationType::Pole);
    }

    /// fork dfc7cb6 (`SmSphere::CreateTrimmedCircleSegments` and the other intersection
    /// callers, `if(!SmSurface::STEPInversionAnswered(eInv)) { SER(eInv) ; }`): the
    /// centre of a sphere no larger than the tolerance does not answer, and the failure
    /// is returned (upstream read its exterior location).
    #[test]
    fn inversion_location_passes_on_a_failed_inversion() {
        let k = Kernel::default();
        let s = canonical(&k, 1e-6);
        let d = s.base.anal_uv_domain;
        let e = s
            .inversion_location(&d, frame().origin(), 1e-3)
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.operation(), OP_SPHERE_STEP_INV);
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::CentreHasNoParameters),
            "{e:?}"
        );
        // an off-sphere answer reads its location
        let big = canonical(&k, 2.0);
        let off = frame().origin() + 3.0 * frame().z_axis();
        assert_eq!(
            big.inversion_location(&big.base.anal_uv_domain, off, 1e-9)
                .unwrap(),
            big.step_inversion(&big.base.anal_uv_domain, off, 1e-9, None)
                .location
        );
    }

    #[test]
    fn spheres_meet_in_a_circle() {
        let k = Kernel::default();
        let a = canonical(&k, 2.0);
        let other = Sphere::create_canonical(
            &k,
            &Axis2Placement::new(
                Vec3::new(2.0, 2.0, 0.5),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            2.0,
        )
        .expect("sphere");
        let (more, out) = a
            .intersect_with_sphere(
                &k,
                &a.base.base.natural_uv_domain(),
                &other,
                &other.base.base.natural_uv_domain(),
                None,
            )
            .expect("intersect");
        assert!(!more);
        assert_eq!(out.curves_3d.len(), 1);
        assert_eq!(out.curve_types, vec![TsectCurveType::Crossing]);
    }

    #[test]
    fn read_reaches_the_base_record() {
        let mut db = DatabaseReader::new();
        let r = Sphere::read_from_db(&Kernel::default(), &mut db, 0);
        assert!(r.is_err());
    }

    /// The control points and knots of two NURBs agree bit for bit.
    fn same_nurb(a: &BSplineSurface, b: &BSplineSurface) -> bool {
        match (a.gw_nurb(), b.gw_nurb()) {
            (Some(a), Some(b)) => {
                let rows = |s: &crate::nurbs::srf_basic::Surface| {
                    s.rows()
                        .flat_map(|r| r.iter().map(|p| [p.x, p.y, p.z, p.w]))
                        .collect::<Vec<_>>()
                };
                rows(a) == rows(b) && a.u_knots() == b.u_knots() && a.v_knots() == b.v_knots()
            }
            _ => false,
        }
    }

    /// tangency-labs/smlib@7ea6a96 (WR-493): the sphere found in a NURB keeps exactly
    /// that NURB (upstream keeps the one made from the fitted circles, ~1e-11 off).
    #[test]
    fn wr493_sphere_found_in_its_nurb_keeps_it() {
        let k = Kernel::default();
        for radius in [2.0, -2.0, 1e-3, 500.0] {
            let s = canonical(&k, radius);
            let nurbs = BSplineSurface::from_gw_nurb(s.base().base().gw_nurb().unwrap());
            let found = Sphere::is_nurb_surface_sphere(&k, &nurbs, 1.0)
                .unwrap()
                .expect("a sphere");
            assert!(same_nurb(found.base().base(), &nurbs));
            assert!((found.radius() - radius.abs()).abs() < 1e-9 * radius.abs());
        }
    }

    /// A small or far sphere recognized from its retained NURB keeps its STEP U and V
    /// intervals aligned with its polar converter and generator circle, passing
    /// `Surface::assert_valid` (including `SmSurfOfRevolution::Test #2/#7` and
    /// `SmSphere::Test #1`).
    #[test]
    fn far_small_sphere_keeps_matching_generator_and_polar_domains() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};

        let k = Kernel::default();
        for (center, radius) in [
            (Point3::new(0.0, 0.0, 6000.0), 0.1),
            (Point3::new(0.0, 0.0, 6000.0), 10.0),
            (Point3::new(0.0, 0.0, 6000.0), 2500.0),
            (Point3::new(1.0e5, 1.0e5, 1.0e5 + 10.0), 2.5),
        ] {
            let placement =
                Axis2Placement::new(center, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
            let s = Sphere::create_canonical(&k, &placement, radius).expect("sphere");
            let nurbs = BSplineSurface::from_gw_nurb(s.base().base().gw_nurb().unwrap());
            let found = Sphere::is_nurb_surface_sphere(&k, &nurbs, 1.0)
                .unwrap()
                .expect("a sphere");
            let step = found.step_uv_domain();
            let polar_ivl = found
                .base()
                .polar_curve()
                .expect("polar curve")
                .step_interval();
            let Some(CurveKind::Ellipse(gen_circle)) = found.base().gen_curve().map(Curve::kind)
            else {
                panic!("generator circle");
            };
            let gen_ivl = gen_circle.step_interval();
            assert_eq!(step.u_interval(), polar_ivl, "{center:?} r={radius}");
            assert_eq!(step.v_interval(), gen_ivl, "{center:?} r={radius}");

            let surface = Surface::from(found);
            let mut reports = AssertArray::new();
            let valid = surface
                .assert_valid(&k, Some(&mut reports), 2, ObjectKey(1))
                .unwrap();
            let failed: Vec<_> = reports.reports().iter().filter(|r| !r.ok).collect();
            assert!(
                valid && failed.is_empty(),
                "{center:?} r={radius}: {failed:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
