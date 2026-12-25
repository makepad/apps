
    #![allow(clippy::unwrap_used)] // test helpers
    use super::*;
    use crate::math::det;

    /// The quarter circle r 2 about (5, 0, 1) in the plane z = 1, one rational quadratic
    /// arc, its middle control point moved out by `bulge` of its distance from the centre.
    fn quarter(bulge: f64) -> NurbCurve {
        let h = core::f64::consts::FRAC_1_SQRT_2;
        let m = 2.0 * (1.0 + bulge);
        let pts = [
            [7.0, 0.0, 1.0, 1.0],
            [5.0 + m, m, 1.0, h],
            [5.0, 2.0, 1.0, 1.0],
        ];
        let pw = pts
            .iter()
            .map(|&[x, y, z, w]| CPoint::new(x * w, y * w, z * w, w))
            .collect();
        NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
    }

    const C: Point3 = Point3::new(5.0, 0.0, 1.0);
    const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    fn kernel() -> Kernel {
        Kernel::default()
    }

    /// An exact arc is proved on its circle at once; at a tolerance of zero (its rounding
    /// is never below it, and no point is off by more) it is neither proved nor refuted.
    #[test]
    fn an_exact_arc_is_proved_on_its_circle() {
        let c = quarter(0.0);
        assert_eq!(
            on_circle(&kernel(), &c, C, Z, 2.0, 1e-9).unwrap(),
            OnCircle::Within
        );
        assert_eq!(
            on_circle(&kernel(), &c, C, Z * 3.0, 2.0, 1e-12).unwrap(),
            OnCircle::Within
        );
        assert_eq!(
            on_circle(&kernel(), &c, C, Z, 2.0, 0.0).unwrap(),
            OnCircle::Unproved
        );
    }

    /// A bulge of 1e-4 of the radius is found past a tolerance of 1e-7 with its point as a
    /// witness, and proved within a tolerance above the bulge's height; another radius,
    /// centre or plane is refuted.
    #[test]
    fn a_bulge_or_another_circle_is_refuted() {
        let c = quarter(1e-4);
        let OnCircle::Outside(t) = on_circle(&kernel(), &c, C, Z, 2.0, 1e-7).unwrap() else {
            panic!("the bulge is a witness");
        };
        assert!((0.0..=1.0).contains(&t), "{t}");
        assert_eq!(
            on_circle(&kernel(), &c, C, Z, 2.0, 1e-3).unwrap(),
            OnCircle::Within
        );
        let exact = quarter(0.0);
        for (center, normal, radius) in [
            (C, Z, 2.001),
            (Point3::new(5.0, 0.0, 1.01), Z, 2.0),
            (C, Vec3::new(0.0, 0.1, 1.0), 2.0),
        ] {
            assert!(
                matches!(
                    on_circle(&kernel(), &exact, center, normal, radius, 1e-7).unwrap(),
                    OnCircle::Outside(_)
                ),
                "{center:?} {normal:?} {radius}"
            );
        }
    }

    /// An exact arc far from the origin is still proved at a tolerance of 1e-9: the
    /// translation about the centre rounds as a length (`far` times a weight), not as an
    /// area (`far` times a coordinate: a radial bound of about 2e-8 here, which left the
    /// arc unproved).
    #[test]
    fn an_exact_arc_far_from_the_origin_is_proved() {
        let far = Vec3::new(1e4, 1e4, 0.0);
        let c = quarter(0.0);
        let moved = c
            .cpts()
            .iter()
            .map(|p| CPoint::new(p.x + far.x * p.w, p.y + far.y * p.w, p.z + far.z * p.w, p.w))
            .collect();
        let moved = NurbCurve::new(moved, 2, c.knots().to_vec()).unwrap();
        assert_eq!(
            on_circle(&kernel(), &moved, C + far, Z, 2.0, 1e-9).unwrap(),
            OnCircle::Within
        );
    }

    /// solidcraft#32354: a large-radius arc (`r = 12000`) far from the origin
    /// `(100000, -200000, 50000)`, both as a single rational Bézier span and with an
    /// interior knot requiring Bézier extraction, is proved on its circle at `tol = 1e-6`,
    /// while a real radial bulge (`1e-4`) is still refuted as `OnCircle::Outside`.
    #[test]
    fn issue_32354_large_arc_far_from_origin_is_proved_and_bulge_refuted() {
        let far = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let r = 12_000.0_f64;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let make_arc = |bulge: f64| -> NurbCurve {
            let pts = vec![
                CPoint::new(far.x + r, far.y, far.z, 1.0),
                CPoint::new(
                    (far.x + r + bulge) * w,
                    (far.y + r + bulge) * w,
                    far.z * w,
                    w,
                ),
                CPoint::new(far.x, far.y + r, far.z, 1.0),
            ];
            NurbCurve::new(pts, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
        };

        // Single-span large arc far from origin: proved within 1e-6.
        let single = make_arc(0.0);
        assert_eq!(
            on_circle(&kernel(), &single, far, Z, r, 1e-6).unwrap(),
            OnCircle::Within
        );

        // Multi-span (interior knot of multiplicity 1 < degree 2) large arc far from origin:
        // knot insertion on the translated curve keeps the bound tight instead of O(gamma*far^2).
        let refined = single.insert_knot(0.5, 1).unwrap();
        assert_eq!(
            on_circle(&kernel(), &refined, far, Z, r, 1e-6).unwrap(),
            OnCircle::Within
        );

        // Negative controls: real radial bulges (both single-span and refined) are refuted.
        let bulged = make_arc(1e-3);
        assert!(matches!(
            on_circle(&kernel(), &bulged, far, Z, r, 1e-5).unwrap(),
            OnCircle::Outside(_)
        ));
        let bulged_refined = bulged.insert_knot(0.5, 1).unwrap();
        assert!(matches!(
            on_circle(&kernel(), &bulged_refined, far, Z, r, 1e-5).unwrap(),
            OnCircle::Outside(_)
        ));
    }

    /// Non-finite or degenerate circles and tolerances are refused, not answered.
    #[test]
    fn a_circle_that_is_not_finite_is_refused() {
        let c = quarter(0.0);
        assert!(on_circle(&kernel(), &c, C, Z, f64::NAN, 1e-7).is_err());
        assert!(on_circle(&kernel(), &c, C, Z, 0.0, 1e-7).is_err());
        assert!(on_circle(&kernel(), &c, C, Vec3::new(0.0, 0.0, 0.0), 2.0, 1e-7).is_err());
        assert!(on_circle(&kernel(), &c, C, Z, 2.0, f64::NAN).is_err());
        assert!(on_circle(&kernel(), &c, C, Z, 2.0, -1.0).is_err());
    }

    /// solidcraft#17907's review: a finite normal whose length overflows, `(0, 0, 1e200)`,
    /// is refused. Divided by its infinite length every plane bound was zero, and an arc a
    /// unit off the plane through `(5, 0, 0)` (at the radius `sqrt 5` from it) was `Within`.
    #[test]
    fn a_normal_whose_length_overflows_is_refused() {
        let c = quarter(0.0);
        let r = on_circle(
            &kernel(),
            &c,
            Point3::new(5.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1e200),
            5.0_f64.sqrt(),
            1e-7,
        );
        assert!(matches!(r, Err(SolidError::Unsupported { .. })), "{r:?}");
        // the same normal at a length that does not overflow finds the unit gap
        assert!(matches!(
            on_circle(
                &kernel(),
                &c,
                Point3::new(5.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1e100),
                5.0_f64.sqrt(),
                1e-7
            )
            .unwrap(),
            OnCircle::Outside(_)
        ));
    }

    /// solidcraft#17907's review: a NaN control point or weight is refused before any bound
    /// is taken (`f64::max` passes a NaN over, so the bounds alone missed it).
    #[test]
    fn a_curve_that_is_not_finite_is_refused() {
        let good = quarter(0.0);
        for (i, field) in [(1, 0), (1, 3), (2, 2)] {
            let mut pw = good.cpts().to_vec();
            let p = pw.get_mut(i).unwrap();
            match field {
                0 => p.x = f64::NAN,
                2 => p.z = f64::NAN,
                _ => p.w = f64::NAN,
            }
            let c = NurbCurve::new(pw, 2, good.knots().to_vec()).unwrap();
            let r = on_circle(&kernel(), &c, C, Z, 2.0, 1e-7);
            assert!(
                matches!(r, Err(SolidError::Unsupported { .. })),
                "{i} {field}: {r:?}"
            );
            let r = meridian_collapse(&kernel(), &c, P, X, C, 4.0, 1e-7);
            assert!(
                matches!(r, Err(SolidError::Unsupported { .. })),
                "{i} {field}: {r:?}"
            );
        }
    }

    /// solidcraft#17907's review: both certificates poll the kernel's cancel token.
    #[test]
    fn the_circle_certificates_poll_the_cancel_token() {
        let mut k = kernel();
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let c = quarter(0.0);
        assert!(matches!(
            on_circle(&k, &c, C, Z, 2.0, 1e-7),
            Err(SolidError::Cancelled { .. })
        ));
        assert!(matches!(
            meridian_collapse(&k, &c, P, X, C, 4.0, 1e-7),
            Err(SolidError::Cancelled { .. })
        ));
    }

    /// A point of the axis in the arc's plane `z = 1`, and the axis along X in it: the arc
    /// turned about it is a torus' quarter, the arc in a plane through the axis.
    const P: Point3 = Point3::new(0.0, 0.0, 1.0);
    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);

    /// An exact arc r 2 in a plane through the axis: its offset collapses past its radius,
    /// not short of it nor away from its centre, and at the radius less the tolerance (its
    /// radius of curvature exactly the offset plus the tolerance) it is not proved either
    /// way. Just past that edge, at the radius, it collapses.
    #[test]
    fn an_exact_arc_through_the_axis_collapses_past_its_radius() {
        let k = kernel();
        let c = quarter(0.0);
        let at = |along: f64| meridian_collapse(&k, &c, P, X, C, along, 1e-7).unwrap();
        assert_eq!(at(4.0), Collapse::Everywhere);
        assert_eq!(at(2.0), Collapse::Everywhere);
        assert_eq!(at(2.0 - 1e-6), Collapse::Nowhere);
        assert_eq!(at(1.0), Collapse::Nowhere);
        assert_eq!(at(-4.0), Collapse::Nowhere);
        assert_eq!(at(2.0 - 1e-7), Collapse::Unproved);
    }

    /// `c` (one rational span) at `t`.
    fn point(c: &NurbCurve, t: f64) -> Point3 {
        let b = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
        let mut h = [0.0_f64; 4];
        for (p, bi) in c.cpts().iter().zip(b) {
            h[0] += bi * p.x;
            h[1] += bi * p.y;
            h[2] += bi * p.z;
            h[3] += bi * p.w;
        }
        Point3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3])
    }

    /// The smallest and largest radius of curvature of `c`'s profile about the axis
    /// through `p` along `axis`, by central differences at 400 inner steps (a measurement
    /// for the tests' margins, independent of the certificate).
    fn profile_radius_range(c: &NurbCurve, p: Point3, axis: Vec3) -> (f64, f64) {
        let a = axis / axis.length();
        let profile = |t: f64| {
            let y = point(c, t) - p;
            let z = a.dot(y);
            ((y - a * z).length(), z)
        };
        let n = 400;
        let h = 1e-4;
        let (mut lo, mut hi) = (f64::INFINITY, 0.0_f64);
        for i in 1..n {
            let t = f64::from(i) / f64::from(n);
            let (u, m, w) = (profile(t - h), profile(t), profile(t + h));
            let (r1, z1) = ((w.0 - u.0) / (2.0 * h), (w.1 - u.1) / (2.0 * h));
            let (r2, z2) = (
                (w.0 - 2.0 * m.0 + u.0) / (h * h),
                (w.1 - 2.0 * m.1 + u.1) / (h * h),
            );
            let rho = det::powf(r1 * r1 + z1 * z1, 1.5) / (r1 * z2 - z1 * r2).abs();
            lo = lo.min(rho);
            hi = hi.max(rho);
        }
        (lo, hi)
    }

    /// solidcraft#18018's review (B3): an arc out of every plane through the axis is
    /// decided on its profile, whose radius of curvature is not the arc's. About the axis
    /// along `(1, 1, 1)` through `P` and along `(1, 0, 2^-10)` through the origin (no point
    /// of the arc on the axis), the offset below the profile's smallest radius (MEASURED)
    /// is `Nowhere` and past its largest `Everywhere`, and one inside the range is not
    /// proved. A straight profile (the plane square to the axis Z) is not proved, nor is
    /// one whose generatrix starts with its tangent square to both the axis and the radial
    /// direction (the arc's start, about the axes nearly along X: through `(0, 0, 1.001)`
    /// along X, through `P` along `(1, 0, 1e-6)`, through the origin along
    /// `(1, 0, 2^-10)`): the profile's parametrisation stops there, so the curvature's
    /// numerator and denominator both come to zero at the end and no strict sign is shown.
    /// Never answered the wrong way.
    #[test]
    fn an_arc_out_of_the_axis_plane_is_decided_on_its_profile() {
        let k = kernel();
        let c = quarter(0.0);
        for (p, axis) in [
            (P, Vec3::new(1.0, 1.0, 1.0)),
            (Point3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 1.0)),
        ] {
            let (lo, hi) = profile_radius_range(&c, p, axis);
            assert!(lo > 0.1 && hi < 100.0 && hi > lo, "{axis:?}: {lo} {hi}");
            let at = |along: f64| meridian_collapse(&k, &c, p, axis, C, along, 1e-7).unwrap();
            assert_eq!(at(0.5 * lo), Collapse::Nowhere, "{axis:?}: {lo} {hi}");
            assert_eq!(at(-2.0 * hi), Collapse::Nowhere, "{axis:?}: {lo} {hi}");
            assert_eq!(at(2.0 * hi), Collapse::Everywhere, "{axis:?}: {lo} {hi}");
            if hi > 1.01 * lo {
                assert_eq!(
                    at(0.5 * (lo + hi)),
                    Collapse::Unproved,
                    "{axis:?}: {lo} {hi}"
                );
            }
        }
        for along in [1.0, 4.0] {
            assert_eq!(
                meridian_collapse(&k, &c, P, Z, C, along, 1e-7).unwrap(),
                Collapse::Unproved
            );
        }
        for (p, axis) in [
            (Point3::new(0.0, 0.0, 1.001), X),
            (P, Vec3::new(1.0, 0.0, 1e-6)),
            (
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 1.0 / 1024.0),
            ),
        ] {
            assert_ne!(
                meridian_collapse(&k, &c, p, axis, C, 4.0, 1e-7).unwrap(),
                Collapse::Nowhere,
                "{axis:?}"
            );
            assert_ne!(
                meridian_collapse(&k, &c, p, axis, C, 1.0, 1e-7).unwrap(),
                Collapse::Everywhere,
                "{axis:?}"
            );
        }
    }

    /// solidcraft#18018's review (B2): the bounds are taken about a point of the axis near
    /// the arc, not about the axis's given point. Far along the axis (`1e12`, `1e14`,
    /// `1e16`, held exactly) the answers are those of the near point: the planarity bound no
    /// longer grows with the square of the distance, so a tilted axis is never taken for a
    /// plane through it, and a meridian axis is still proved.
    #[test]
    fn a_far_axis_point_gives_the_near_answers() {
        let k = kernel();
        let c = quarter(0.0);
        let alongs = [4.0, 3.0, 2.1, 2.0, 2.0 - 1e-6, 1.9, 1.0, 0.5, -4.0];
        let answers_at = |p: Point3, axis: Vec3, alongs: &[f64]| -> Vec<Collapse> {
            alongs
                .iter()
                .map(|&along| meridian_collapse(&k, &c, p, axis, C, along, 1e-7).unwrap())
                .collect()
        };
        let answers = |p: Point3, axis: Vec3| answers_at(p, axis, &alongs);
        // the meridian axis X through (L, 0, 1)
        let near = answers(P, X);
        assert_eq!(
            near,
            [
                Collapse::Everywhere,
                Collapse::Everywhere,
                Collapse::Everywhere,
                Collapse::Everywhere,
                Collapse::Nowhere,
                Collapse::Nowhere,
                Collapse::Nowhere,
                Collapse::Nowhere,
                Collapse::Nowhere
            ]
        );
        for l in [1e12, 1e14, 1e16] {
            assert_eq!(answers(Point3::new(l, 0.0, 1.0), X), near, "{l}");
        }
        // tilted axes through the origin, and through `L` times their direction (exact)
        let origin = Point3::new(0.0, 0.0, 0.0);
        // (about the first the arc's start stops the profile's parametrisation, see
        // `an_arc_out_of_the_axis_plane_is_decided_on_its_profile`: not proved near or far;
        // before the foot, its planarity allowance proved it in a plane from `1e14` out)
        for (axis, decided) in [
            (Vec3::new(1.0, 0.0, 1.0 / 1024.0), false),
            (Vec3::new(1.0, 1.0, 1.0), true),
        ] {
            let (lo, hi) = profile_radius_range(&c, origin, axis);
            // far from the profile's radii (MEASURED): decided, and the same far out
            let clear = [2.0 * hi, 0.5 * lo, -2.0 * hi];
            let near_clear = answers_at(origin, axis, &clear);
            let expected = if decided {
                [Collapse::Everywhere, Collapse::Nowhere, Collapse::Nowhere]
            } else {
                [Collapse::Unproved; 3]
            };
            assert_eq!(near_clear, expected, "{axis:?}: {lo} {hi}");
            let near = answers(origin, axis);
            for l in [1e12, 1e14, 1e16] {
                let far_point = Point3::new(l * axis.x, l * axis.y, l * axis.z);
                assert_eq!(
                    answers_at(far_point, axis, &clear),
                    near_clear,
                    "{axis:?} {l}"
                );
                let far = answers(far_point, axis);
                for ((along, n), f) in alongs.iter().zip(&near).zip(&far) {
                    assert!(
                        f == n || *f == Collapse::Unproved,
                        "{axis:?} {l} {along}: near {n:?}, far {f:?}"
                    );
                }
            }
        }
    }

    /// An arc bulged by 1e-4 of its radius: its radius of curvature varies by more than the
    /// offset's distance from the radius, so an offset at the radius is on both sides of it
    /// and not proved; far from the radius it is decided on both sides (a real collapse is
    /// still found, and a real non-collapse still built).
    #[test]
    fn a_bulged_arc_is_decided_only_away_from_its_radius() {
        let k = kernel();
        let c = quarter(1e-4);
        let at = |along: f64| meridian_collapse(&k, &c, P, X, C, along, 1e-7).unwrap();
        assert_eq!(at(2.0), Collapse::Unproved);
        assert_eq!(at(4.0), Collapse::Everywhere);
        assert_eq!(at(1.0), Collapse::Nowhere);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
