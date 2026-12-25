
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

    /// #31382: a patch of a degree or two of a sphere, its form read with the sphere's own
    /// numbers in a frame that starts elsewhere, is that sphere exactly and evaluates as the
    /// form, whichever way the form runs; a label off the form gives none.
    #[test]
    fn a_short_patch_takes_its_label() {
        let k = Kernel::default();
        let frame = Axis2Placement::new(Vec3::new(0.0, 0.0, 12.5), Vec3::X, Vec3::Y);
        let label = |radius| crate::surface::implicit::AnalyticSupport::Sphere {
            placement: frame,
            radius,
        };
        let patch = Extent2d::from_bounds(36.5, -18.2, 37.6, -16.6);
        for (swap_uv, inside_out) in [(false, false), (false, true), (true, false), (true, true)] {
            let at = format!("swap {swap_uv}, inside out {inside_out}");
            let options = SphereOptions {
                swap_uv,
                inside_out,
                circle_nurb: None,
            };
            let (o, x, y) = (frame.origin(), frame.x_axis(), frame.y_axis());
            let mut made = Sphere::new(&k, o, x, y, patch, 35.6, options).unwrap();
            made.make_nurb(&k).unwrap();
            let form = made.base.base.copy();
            let read = label(35.6)
                .build_unless_found_stands(&k, &form, None)
                .unwrap()
                .unwrap_or_else(|| panic!("{at}: no sphere"));
            let SurfaceKind::Sphere(sphere) = read.kind() else {
                panic!("{at}: another kind");
            };
            assert_eq!(
                (sphere.radius(), sphere.base().position().origin()),
                (35.6, o)
            );
            assert_eq!(
                (sphere.base().swap_uv(), sphere.inside_out()),
                (swap_uv, inside_out)
            );
            let d = form.natural_uv_domain();
            for (a, b) in [(0.0, 0.4567), (0.4567, 0.7654), (0.9, 0.1)] {
                let uv = d.evaluate(a, b);
                let step = sphere.convert_uv_from_nurbs_to_step(&k, uv).unwrap();
                let off =
                    sphere.evaluate_step_point(step).unwrap() - form.evaluate_point(uv).unwrap();
                assert!(
                    off.length() < 64.0 * f64::EPSILON * 35.6,
                    "{at}: {:e} off",
                    off.length()
                );
            }
            assert!(
                label(35.601)
                    .build_unless_found_stands(&k, &form, None)
                    .unwrap()
                    .is_none(),
                "{at}: a sphere off the form"
            );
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

    /// solidcraft#32271: a point a hair from a pole of a large sphere inverts to its own place,
    /// not the pole. Within sqrt(r ulp(r)) of a pole (1.35e-4 at r = 1e4) its height rounds to
    /// the radius, and the latitude `asin(height / r)` was 90 degrees: the point was put on the
    /// pole, its inversion `LocationType::Pole`, its parameters evaluating 6e-13 from the pole.
    /// The points are 0.6 g and 0.8 g off the axis, so their longitude is no seam's.
    #[test]
    fn a_point_a_hair_from_a_pole_of_a_large_sphere_inverts_off_the_pole() {
        let k = Kernel::default();
        let r = 1e4;
        let s = canonical(&k, r);
        let o = frame().origin();
        for g in [2e-5, 1e-4, 2e-4, 1e-3] {
            for side in [1.0, -1.0] {
                let p = o + Vec3::new(0.6 * g, 0.8 * g, side * sqrt(r * r - g * g));
                let inv = s.step_inversion(&s.base.anal_uv_domain, p, 1e-5, None);
                assert_eq!(
                    inv.location,
                    LocationType::Interior,
                    "g {g}, side {side}: {inv:?}"
                );
                let back = s.evaluate_step_point(inv.uv).expect("eval");
                assert!(
                    back.distance(p) < 1e-9,
                    "g {g}, side {side}: {back:?} for {p:?}"
                );
            }
        }
    }

    /// solidcraft#37283: a pole point with rounding, or a 1e-10 error, off the axis inverts to
    /// the pole's own latitude, exactly 90 degrees. A point 1e-10 off the axis of a ball of
    /// radius 6 stands atan(1e-10 / 6) = 9.5e-10 degrees short of the pole, which the pole
    /// tests at `SM_EFF_ZERO` = 1e-12 do not take for it. 1e-7 off the axis is past the reach
    /// (1e-9) and keeps its own latitude, 90 - (1e-7 / 6) * 180 / pi degrees.
    #[test]
    fn a_pole_point_off_the_axis_by_rounding_inverts_to_the_pole_latitude() {
        let k = Kernel::default();
        let r = 6.0;
        let s = canonical(&k, r);
        let o = frame().origin();
        for side in [1.0, -1.0] {
            for g in [0.0, 6e-15, 1e-10] {
                let p = o + Vec3::new(0.6 * g, 0.8 * g, side * r);
                let inv = s.step_inversion(&s.base.anal_uv_domain, p, 1e-5, None);
                assert_eq!(inv.location, LocationType::Pole, "g {g}: {inv:?}");
                assert_eq!(inv.uv.y, side * 90.0, "g {g}: {inv:?}");
            }
            // never by more than the caller's tolerance: at 1e-12 the point keeps its latitude
            let p = o + Vec3::new(6e-11, 8e-11, side * r);
            let inv = s.step_inversion(&s.base.anal_uv_domain, p, 1e-12, None);
            let want = side * (90.0 - 1e-10 / r * 180.0 / PI);
            assert!(inv.uv.y != side * 90.0, "{inv:?}");
            assert!((inv.uv.y - want).abs() < 1e-10, "{inv:?}, want {want}");
            let p = o + Vec3::new(6e-8, 8e-8, side * r);
            let inv = s.step_inversion(&s.base.anal_uv_domain, p, 1e-12, None);
            let want = side * (90.0 - 1e-7 / r * 180.0 / PI);
            assert!((inv.uv.y - want).abs() < 1e-10, "{inv:?}, want {want}");
        }
    }

    /// Further than [`NEAR_POLE`] from the axis the latitude is `asin`'s to the bit, and across
    /// that distance the two forms meet: points a millionth part apart on either side of it have
    /// latitudes as far apart as the points are, within 1e-12 of a radian.
    #[test]
    fn the_two_forms_of_the_latitude_meet_near_a_pole() {
        use crate::geom::vector3d::asin;
        let k = Kernel::default();
        let o = frame().origin();
        for r in [2.0, 6.0, 1e4] {
            let s = canonical(&k, r);
            for side in [1.0, -1.0] {
                let latitude = |share: f64| {
                    let p = o + Vec3::new(share * r, 0.0, side * r * sqrt(1.0 - share * share));
                    let inv = s.step_inversion(&s.base.anal_uv_domain, p, 1e-9, None);
                    let mut vec = p - o;
                    vec *= r / vec.length();
                    (inv.uv.y, asin(vec.z / r) * 180.0 / PI)
                };
                for share in [1.1 * NEAR_POLE, 0.01, 0.1, 0.5, 0.9] {
                    let (got, was) = latitude(share);
                    assert_eq!(
                        got.to_bits(),
                        was.to_bits(),
                        "r {r} side {side} share {share}"
                    );
                }
                let (inner, outer) = (NEAR_POLE * (1.0 - 1e-6), NEAR_POLE * (1.0 + 1e-6));
                let step = (latitude(inner).0 - latitude(outer).0).abs() * PI / 180.0;
                // the colatitude's own step, asin(outer) - asin(inner): the slope of asin at
                // `NEAR_POLE` is 1 + NEAR_POLE^2 / 2, which adds 1e-15 here
                assert!(
                    (step - (outer - inner)).abs() < 1e-12,
                    "r {r} side {side}: a step of {step:e} for {:e}",
                    outer - inner
                );
            }
        }
    }

    /// solidcraft#32271: off the poles the latitude by `atan2` is the one `asin` gave, within
    /// four of its epsilons (4 to 8 ulps). Measured with python's libm over 20000 points a band
    /// at radius 2, 10 and 1e4: at most 4 ulps up to 60 degrees of latitude, and 8 to 11 from 75
    /// to 85, where `asin` is the less exact of the two. The longitude is taken as before.
    #[test]
    fn the_latitude_off_the_poles_is_the_one_asin_gave() {
        use crate::geom::vector3d::asin;
        let k = Kernel::default();
        let o = frame().origin();
        for r in [2.0, 1e4] {
            let s = canonical(&k, r);
            for lat in [0.0, 1e-9, 0.5, 10.0, 30.0, 45.0, 60.0, -1e-9, -30.0, -60.0] {
                for lon in [10.0, 90.0, 190.0, 300.0] {
                    let p = s.evaluate_step_point(Point2::new(lon, lat)).expect("eval");
                    let inv = s.step_inversion(&s.base.anal_uv_domain, p, 1e-9, None);
                    // the latitude as it was taken before: the same vector scaled to the
                    // radius (the frame's z axis is the world's), through `asin`
                    let mut vec = p - o;
                    vec *= r / vec.length();
                    let was = asin(vec.z / r) * 180.0 / PI;
                    let bound = 4.0 * f64::EPSILON * was.abs().max(f64::MIN_POSITIVE);
                    assert!(
                        (inv.uv.y - was).abs() <= bound,
                        "r {r} ({lon}, {lat}): {} where asin gave {was}",
                        inv.uv.y
                    );
                }
            }
        }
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

    /// A sphere patch that starts a hair off a pole is recognised from its own NURB wherever it
    /// sits, and its formula agrees at the converted parameters with its own NURB (test 8 of the
    /// surface check) and with the input net, within that test's tolerance. Its first parallel
    /// is 2e-6 to 2e-2 in radius on a sphere of radius 2; a frame and sweep angles read off that
    /// one put the formula 668 times that tolerance off at the origin, and left some patches
    /// unrecognised there and away from it.
    #[test]
    fn a_patch_starting_near_a_pole_is_recognised_wherever_it_sits() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        let k = Kernel::default();
        let radius = 2.0;
        let orientations = [false, true]
            .into_iter()
            .flat_map(|swap_uv| [false, true].map(|i| (swap_uv, i)));
        let cases = [0.0, 100.0, 1000.0]
            .into_iter()
            .flat_map(|at| [1e-6_f64, 1e-5, 1e-4, 1e-3, 1e-2].map(|from_pole| (at, from_pole)));
        for ((at, from_pole), (swap_uv, inside_out)) in
            cases.flat_map(|c| orientations.clone().map(move |o| (c, o)))
        {
            let case = format!("{at} mm, {from_pole:e} rad, swap {swap_uv}, inside {inside_out}");
            // the generator runs from the north pole where it is inside out
            let near = 90.0 - from_pole.to_degrees();
            let (lo, hi) = if inside_out {
                (-60.0, near)
            } else {
                (-near, 60.0)
            };
            let mut s = Sphere::new(
                &k,
                Point3::new(-at, -1.05 * at, 0.76 * at),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(1.0, 0.0, 0.0),
                Extent2d::from_bounds(0.0, lo, 180.0, hi),
                radius,
                SphereOptions {
                    swap_uv,
                    inside_out,
                    circle_nurb: None,
                },
            )
            .unwrap();
            s.make_nurb(&k).unwrap();
            let net = BSplineSurface::from_gw_nurb(s.base().base().gw_nurb().unwrap());
            let Some(found) = Sphere::is_nurb_surface_sphere(&k, &net, 1.0).unwrap() else {
                panic!("{case}: not recognised");
            };
            let domain = found.step_uv_domain();
            let surface = Surface::from(found);
            for (fu, fv) in [(0.4567, 0.7654), (0.1, 0.05), (0.9, 0.95), (0.5, 0.5)] {
                let uv = domain.evaluate(fu, fv);
                let nurb_uv = surface.convert_uv_from_step_to_nurbs(&k, uv).unwrap();
                let p = surface.evaluate_step_point(&k, uv).unwrap();
                let gate = EFF_ZERO * 10.0 * (1.0 + p.max_dimension());
                let own = p.distance(surface.evaluate_point(&k, nurb_uv).unwrap());
                let form = p.distance(net.evaluate_point(nurb_uv).unwrap());
                assert!(
                    own <= gate && form <= gate,
                    "{case} at ({fu}, {fv}): {own:e} from its NURB, {form:e} from the input, \
                     gate {gate:e}"
                );
            }
            let mut reports = AssertArray::new();
            let valid = surface.assert_valid(&k, Some(&mut reports), 2, ObjectKey(1));
            assert!(valid.unwrap(), "{case}: {:?}", reports.reports());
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

    /// #33610: a unit sphere at the origin against the plane z = 0 bounded to x in [1, 5],
    /// y in [-5, 5]. The sphere's section is the unit circle in z = 0, which meets the
    /// bounded plane only where it touches the side x = 1, at (1, 0, 0): one touch point,
    /// in either order and for the sphere's analytic and NURB forms.
    #[test]
    fn sphere_grazing_a_bounded_plane_side_keeps_the_touch_point() {
        let k = Kernel::default();
        let sphere = Sphere::new(
            &k,
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
            1.0,
            SphereOptions::default(),
        )
        .expect("sphere");
        let analytic = Surface::from(sphere.copy());
        let nurb = match analytic.kind_with_nurb(&k).expect("made nurb") {
            SurfaceKind::Sphere(s) => {
                BSplineSurface::from_gw_nurb(s.base().base().gw_nurb().expect("nurb"))
            }
            _ => panic!("not a sphere"),
        };
        let plane_domain = Extent2d::from_bounds(1.0, -5.0, 5.0, 5.0);
        let plane = Surface::from(Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &plane_domain,
        ));
        let want = Point3::new(1.0, 0.0, 0.0);
        let tol = 1e-6;
        let mut wrong = Vec::new();
        for (form, sphere) in [("analytic", analytic), ("nurb", Surface::from(nurb))] {
            let sphere_domain = sphere.natural_uv_domain_with_nurb(&k).expect("domain");
            for swapped in [false, true] {
                let (a, da, b, db) = if swapped {
                    (&plane, &plane_domain, &sphere, &sphere_domain)
                } else {
                    (&sphere, &sphere_domain, &plane, &plane_domain)
                };
                let (x, status) = a.global_surface_intersect_with_partial(
                    &k,
                    da,
                    b,
                    db,
                    [true, true],
                    Some(crate::geom::tol::approx_tol3d(&k, tol)),
                    None,
                );
                let what = format!("{form} swapped {swapped}");
                if let Err(e) = status {
                    wrong.push(format!("{what}: {e:?}"));
                    continue;
                }
                if x.curves_3d.len() != 1 {
                    wrong.push(format!("{what}: {} curves", x.curves_3d.len()));
                }
                for curve in &x.curves_3d {
                    let ivl = curve.natural_interval();
                    for t in [ivl.min(), ivl.mid(), ivl.max()] {
                        let p = curve.evaluate_point(&k, t).expect("point");
                        if p.distance(want) >= 10.0 * tol {
                            wrong.push(format!("{what}: a curve through {p:?}"));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A sphere far from the origin, offset there and then moved, keeps its STEP V interval
    /// and its generator circle's the same, and passes `SmSurfOfRevolution::Test #2` and
    /// `SmSphere::Test #1` (#32859). The move recomputes the generator's interval from its
    /// NURB, whose points are rounded at the size of their distance from the origin; the
    /// sphere's own interval was left as it was, so the two parted by up to 6e-8 degrees
    /// against the tests' 9e-11.
    #[test]
    fn a_far_sphere_offset_and_moved_keeps_its_generator_interval() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};

        let k = Kernel::default();
        let center = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let placement =
            Axis2Placement::new(center, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        // the lower half of a ball's skin, recognized from its NURB as a revolve's is
        let mut half = Sphere::create_canonical(&k, &placement, 0.2).expect("sphere");
        let pole = half
            .convert_uv_from_step_to_nurbs(&k, Point2::new(0.0, -90.0))
            .unwrap();
        let rim = half
            .convert_uv_from_step_to_nurbs(&k, Point2::new(360.0, 0.0))
            .unwrap();
        let lower = Extent2d::from_bounds(
            pole.x.min(rim.x),
            pole.y.min(rim.y),
            pole.x.max(rim.x),
            pole.y.max(rim.y),
        );
        half.trim_with_domain(&k, &lower).expect("trim");
        let nurbs = BSplineSurface::from_gw_nurb(half.base().base().gw_nurb().unwrap());
        let ball = Sphere::is_nurb_surface_sphere(&k, &nurbs, 1.0)
            .unwrap()
            .expect("a sphere");
        let offset = ball
            .create_offset_surface(&k, 0.03, 1e-6)
            .expect("offset")
            .expect("an offset sphere");
        let mut moves = Vec::new();
        let mut back = Axis2Placement::IDENTITY;
        back.translate(Vec3::new(-100_000.0, 200_000.0, -50_000.0));
        moves.push(back);
        let mut turn = Axis2Placement::IDENTITY;
        turn.rotate_about_axis_at_point(0.5, center, Vec3::new(0.0, 0.0, 1.0));
        moves.push(turn);
        let mut along = Axis2Placement::IDENTITY;
        along.translate(Vec3::new(0.125, -0.25, 0.375));
        moves.push(along);
        for (i, mv) in moves.iter().enumerate() {
            let mut surface = Surface::from(offset.clone());
            surface.transform(&k, mv, None).expect("move");
            let SurfaceKind::Sphere(moved) = surface.kind() else {
                panic!("move {i}: still a sphere");
            };
            let Some(CurveKind::Ellipse(gen_circle)) = moved.base().gen_curve().map(Curve::kind)
            else {
                panic!("move {i}: generator circle");
            };
            assert_eq!(
                moved.step_uv_domain().v_interval(),
                gen_circle.step_interval(),
                "move {i}"
            );
            // (the control net's own tests are not this case's: only the parameterization)
            let mut reports = AssertArray::new();
            let _ = surface
                .assert_valid(&k, Some(&mut reports), 2, ObjectKey(1))
                .unwrap();
            let failed: Vec<_> = reports
                .reports()
                .iter()
                .filter(|r| !r.ok && r.name == "Parameterization")
                .collect();
            assert!(failed.is_empty(), "move {i}: {failed:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
