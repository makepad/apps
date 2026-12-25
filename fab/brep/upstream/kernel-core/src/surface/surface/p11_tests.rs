
    use super::*;
    use crate::kernel::UpstreamFixes;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::CPoint;

    fn plane(origin: Point3, normal: Vec3) -> Surface {
        Surface::from(Plane::from_normal(origin, normal))
    }

    fn clamped_knots(deg: usize) -> Vec<f64> {
        let mut knots = vec![0.0; deg + 1];
        knots.resize(2 * (deg + 1), 1.0);
        knots
    }

    fn bspline_surface(p: usize, q: usize, rows: &[&[Vec3]]) -> Surface {
        let n = rows.len() - 1;
        let m = rows[0].len() - 1;
        let u_knots = clamped_knots(p);
        let v_knots = clamped_knots(q);
        let pw: Vec<Vec<CPoint>> = rows
            .iter()
            .map(|row| row.iter().copied().map(CPoint::from_point).collect())
            .collect();
        Surface::from(
            BSplineSurface::from_data(
                n,
                m,
                p,
                q,
                u_knots.len() - 1,
                v_knots.len() - 1,
                &pw,
                &u_knots,
                &v_knots,
            )
            .unwrap(),
        )
    }

    /// A lazy UV line (`Line::from_points`, no NURB yet, as upstream's two-point `SmLine`)
    /// on the bilinear patch `S(u, v)` with corners `(0, 0, 0)`, `(0, 4, 0)`, `(4, 0, 0)`,
    /// `(4, 4, 0)` lifts as an iso curve: `u = 1/4` for `v` in `[0, 1]`. Its middle is
    /// `S(1/4, 1/2)`, which is `(1, 2, 0)` or `(2, 1, 0)` by the patch's orientation.
    #[test]
    fn a_lazy_uv_line_lifts_as_an_iso_curve() {
        for fixes in [UpstreamFixes::default(), UpstreamFixes::all()] {
            let k = &Kernel {
                fixes,
                ..Kernel::default()
            };
            let s = bspline_surface(
                1,
                1,
                &[
                    &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 4.0, 0.0)],
                    &[Vec3::new(4.0, 0.0, 0.0), Vec3::new(4.0, 4.0, 0.0)],
                ],
            );
            let uv_line = crate::curve::line::Line::from_points(
                Point3::new(0.25, 0.0, 0.0),
                Point3::new(0.25, 1.0, 0.0),
                2,
            );
            assert!(uv_line.base().gw_nurb().is_none());
            let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
            let lifted = s
                .lift_curve(
                    k,
                    &dom,
                    &Curve::from(uv_line),
                    &Extent1d::from_min_max(0.0, 1.0),
                    1e-6,
                    false,
                )
                .unwrap();
            let mid = lifted.curve.evaluate_point(k, 0.5).unwrap();
            let want = s.evaluate_point(k, Point2::new(0.25, 0.5)).unwrap();
            assert!(mid.distance(want) <= 1e-12, "{mid:?} vs {want:?}");
            assert!(
                mid.distance(Point3::new(1.0, 2.0, 0.0)) <= 1e-12
                    || mid.distance(Point3::new(2.0, 1.0, 0.0)) <= 1e-12,
                "{mid:?}"
            );
        }
    }

    /// #33282: a break that is not a number is refused, before the iso-line shortcut that
    /// would never look at it; finite breaks and none lift the line as before.
    #[test]
    fn a_lift_broken_at_a_non_finite_parameter_is_refused() {
        let k = &Kernel::default();
        let s = bspline_surface(
            1,
            1,
            &[
                &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 4.0, 0.0)],
                &[Vec3::new(4.0, 0.0, 0.0), Vec3::new(4.0, 4.0, 0.0)],
            ],
        );
        let uv_line = Curve::from(crate::curve::line::Line::from_points(
            Point3::new(0.25, 0.0, 0.0),
            Point3::new(0.25, 1.0, 0.0),
            2,
        ));
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let lift = |breaks: &[f64]| {
            s.lift_curve_matching_parameterization_breaking_at(
                k, &dom, &uv_line, &ivl, 1e-6, false, breaks,
            )
        };
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                matches!(lift(&[0.5, bad]), Err(SolidError::InvalidInput { .. })),
                "{bad}"
            );
        }
        for good in [&[][..], &[0.5][..]] {
            let mid = lift(good).unwrap().curve.evaluate_point(k, 0.5).unwrap();
            let want = s.evaluate_point(k, Point2::new(0.25, 0.5)).unwrap();
            assert!(mid.distance(want) <= 1e-12, "{mid:?} vs {want:?}");
        }
    }

    #[test]
    fn two_perpendicular_planes_meet_on_their_line() {
        let k = &Kernel::default();
        let a = plane(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let b = plane(Point3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        let dom = Extent2d::from_points(Point2::new(-5.0, -5.0), Point2::new(5.0, 5.0));
        let r = a
            .local_surface_intersect(
                k,
                &dom,
                &b,
                &dom,
                1e-6,
                Point2::new(0.3, 0.2),
                Point2::new(0.1, 0.4),
                &LocalSurfaceIntersectOptions::default(),
            )
            .unwrap()
            .unwrap();
        let p = a.evaluate_point(k, r.uv).unwrap();
        let q = b.evaluate_point(k, r.other_uv).unwrap();
        assert!(p.distance(q) < 1e-6);
        assert!(p.x.abs() < 1e-9 && p.z.abs() < 1e-9);
    }

    #[test]
    fn parallel_guess_normals_give_no_answer() {
        let k = &Kernel::default();
        let a = plane(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let b = plane(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0));
        let dom = Extent2d::from_points(Point2::new(-5.0, -5.0), Point2::new(5.0, 5.0));
        let r = a
            .local_surface_intersect(
                k,
                &dom,
                &b,
                &dom,
                1e-6,
                Point2::new(0.3, 0.2),
                Point2::new(0.1, 0.4),
                &LocalSurfaceIntersectOptions::default(),
            )
            .unwrap();
        assert!(r.is_none());
    }

    #[test]
    fn wr99_surface1_u_solution_not_lost_on_v_max_retry() {
        // S1(u, v) = (u, 0, v - 1) on [0, 1]^2; S2(u, v) = (u - 0.5, v^2 - 0.25, 0) on
        // [0, 1]^2. From interior guesses with plane normal (1, 0, 0), the 4D Newton
        // solve repeatedly clamps u1 to 0 while v2 converges quadratically toward 0.5,
        // exiting OutOfBounds at sv ~= [0, 1, 0.35, 0.5]. Step 4's Surface 1 U-min
        // boundary solve finds the exact intersection S1(0, 1) == S2(0.5, 0.5) == (0,0,0),
        // setting sv[1] = 1.0 (v1_max). Upstream's unguarded `|| sv[1] == v_max` then
        // runs Surface 1's v = 1 iso-curve (which lies in S2's plane z = 0) and overwrites
        // `found_solution` with `false`; the guarded retry keeps the solution.
        let s1 = bspline_surface(
            1,
            1,
            &[
                &[Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 0.0)],
                &[Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 0.0)],
            ],
        );
        let s2 = bspline_surface(
            1,
            2,
            &[
                &[
                    Vec3::new(-0.5, -0.25, 0.0),
                    Vec3::new(-0.5, -0.25, 0.0),
                    Vec3::new(-0.5, 0.75, 0.0),
                ],
                &[
                    Vec3::new(0.5, -0.25, 0.0),
                    Vec3::new(0.5, -0.25, 0.0),
                    Vec3::new(0.5, 0.75, 0.0),
                ],
            ],
        );
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let opts = LocalSurfaceIntersectOptions {
            plane_normal: Some(Vec3::new(1.0, 0.0, 0.0)),
            previous_uv: None,
            do_boundary_testing: true,
        };
        let uv_guess = Point2::new(0.1, 0.5);
        let other_uv_guess = Point2::new(0.1, 0.9);

        let k = Kernel::default();
        let hit = s1
            .local_surface_intersect(&k, &dom, &s2, &dom, 1e-6, uv_guess, other_uv_guess, &opts)
            .unwrap()
            .unwrap();
        assert!((hit.uv.x - 0.0).abs() < 1e-9 && (hit.uv.y - 1.0).abs() < 1e-9);
        assert!((hit.other_uv.x - 0.5).abs() < 1e-9 && (hit.other_uv.y - 0.5).abs() < 1e-9);
        assert!(hit.deviation < 1e-9);
        let p1 = s1.evaluate_point(&k, hit.uv).unwrap();
        let p2 = s2.evaluate_point(&k, hit.other_uv).unwrap();
        assert!(p1.distance(p2) < 1e-9);
        assert!(p1.distance(Point3::new(0.0, 0.0, 0.0)) < 1e-9);
    }

    #[test]
    fn wr99_other_surface_max_retries_do_not_clobber_earlier_boundary_hits() {
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let opts = LocalSurfaceIntersectOptions {
            plane_normal: Some(Vec3::new(1.0, 0.0, 0.0)),
            previous_uv: None,
            do_boundary_testing: true,
        };
        let k = Kernel::default();

        // Branch 3 (`SmSurface.cpp:27804`, Surface 2 U-max):
        // S1(u, v) = (v, u^2 - 0.25, 0), S2(u, v) = (v - 0.5, 0, u - 1).
        // Surface 1's v = 0 boundary solve succeeds at uv = (0.5, 0), other_uv = (1, 0.5),
        // placing sv[2] = 1.0 (u2_max) where S2's u = 1 iso-curve lies in S1's plane z = 0.
        let s1_b = bspline_surface(
            2,
            1,
            &[
                &[Vec3::new(0.0, -0.25, 0.0), Vec3::new(1.0, -0.25, 0.0)],
                &[Vec3::new(0.0, -0.25, 0.0), Vec3::new(1.0, -0.25, 0.0)],
                &[Vec3::new(0.0, 0.75, 0.0), Vec3::new(1.0, 0.75, 0.0)],
            ],
        );
        let s2_b = bspline_surface(
            1,
            1,
            &[
                &[Vec3::new(-0.5, 0.0, -1.0), Vec3::new(0.5, 0.0, -1.0)],
                &[Vec3::new(-0.5, 0.0, 0.0), Vec3::new(0.5, 0.0, 0.0)],
            ],
        );
        let hit_b = s1_b
            .local_surface_intersect(
                &k,
                &dom,
                &s2_b,
                &dom,
                1e-6,
                Point2::new(0.9, 0.1),
                Point2::new(0.5, 0.1),
                &opts,
            )
            .unwrap()
            .unwrap();
        assert!((hit_b.uv.x - 0.5).abs() < 1e-9 && (hit_b.uv.y - 0.0).abs() < 1e-9);
        assert!((hit_b.other_uv.x - 1.0).abs() < 1e-9 && (hit_b.other_uv.y - 0.5).abs() < 1e-9);
        assert!(hit_b.deviation < 1e-9);

        // Branch 4 (`SmSurface.cpp:27826`, Surface 2 V-max):
        // Swap the two surfaces from `wr99_surface1_u_solution_not_lost_on_v_max_retry` so
        // Surface 2's u = 0 solve succeeds with other_uv = (0, 1) (`sv[3] == v2_max`), and
        // Surface 2's v = 1 retry overwrites `found_solution` unless guarded.
        let s1_c = bspline_surface(
            1,
            2,
            &[
                &[
                    Vec3::new(-0.5, -0.25, 0.0),
                    Vec3::new(-0.5, -0.25, 0.0),
                    Vec3::new(-0.5, 0.75, 0.0),
                ],
                &[
                    Vec3::new(0.5, -0.25, 0.0),
                    Vec3::new(0.5, -0.25, 0.0),
                    Vec3::new(0.5, 0.75, 0.0),
                ],
            ],
        );
        let s2_c = bspline_surface(
            1,
            1,
            &[
                &[Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 0.0)],
                &[Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 0.0)],
            ],
        );
        let hit_c = s1_c
            .local_surface_intersect(
                &k,
                &dom,
                &s2_c,
                &dom,
                1e-6,
                Point2::new(0.1, 0.9),
                Point2::new(0.1, 0.5),
                &opts,
            )
            .unwrap()
            .unwrap();
        assert!((hit_c.uv.x - 0.5).abs() < 1e-9 && (hit_c.uv.y - 0.5).abs() < 1e-9);
        assert!((hit_c.other_uv.x - 0.0).abs() < 1e-9 && (hit_c.other_uv.y - 1.0).abs() < 1e-9);
        assert!(hit_c.deviation < 1e-9);
    }

    #[test]
    fn wr99_true_max_boundary_solution_still_found_when_prior_checks_miss() {
        // S1(u, v) = (u, 0, v - 1) and S2(u, v) = (u - 0.5, v^2 - 0.25, 0.7 - u) on
        // [0, 1]^2. Newton clamps both u1 -> 0 and v1 -> 1 (OutOfBounds at sv[0]=0, sv[1]=1).
        // S1's u = 0 boundary misses S2 (gap >= 0.14), leaving `found_solution == false`, so
        // the guarded S1 v = 1 max-boundary check still runs and finds the
        // transverse intersection S1(0.2, 1.0) == S2(0.7, 0.5) == (0.2, 0.0, 0.0).
        let s1 = bspline_surface(
            1,
            1,
            &[
                &[Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 0.0)],
                &[Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 0.0)],
            ],
        );
        let s2 = bspline_surface(
            1,
            2,
            &[
                &[
                    Vec3::new(-0.5, -0.25, 0.7),
                    Vec3::new(-0.5, -0.25, 0.7),
                    Vec3::new(-0.5, 0.75, 0.7),
                ],
                &[
                    Vec3::new(0.5, -0.25, -0.3),
                    Vec3::new(0.5, -0.25, -0.3),
                    Vec3::new(0.5, 0.75, -0.3),
                ],
            ],
        );
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let opts = LocalSurfaceIntersectOptions {
            plane_normal: Some(Vec3::new(1.0, 0.0, 0.0)),
            previous_uv: None,
            do_boundary_testing: true,
        };
        let uv_guess = Point2::new(0.1, 0.5);
        let other_uv_guess = Point2::new(0.1, 0.9);

        let k = Kernel::default();
        let hit = s1
            .local_surface_intersect(&k, &dom, &s2, &dom, 1e-6, uv_guess, other_uv_guess, &opts)
            .unwrap()
            .unwrap();
        assert!((hit.uv.x - 0.2).abs() < 1e-9 && (hit.uv.y - 1.0).abs() < 1e-9);
        assert!((hit.other_uv.x - 0.7).abs() < 1e-9 && (hit.other_uv.y - 0.5).abs() < 1e-9);
        assert!(hit.deviation < 1e-9);
    }

    /// The intersection and lifting failures keep the operation, status and entity of the
    /// bare `Upstream` statuses they replace (a sample); their class is the cause's.
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::{SolverPart, SurfaceFailure};
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 3] = [
            (
                OP_LSI,
                SurfaceFailure::RecursionPastBound {
                    bound: MAX_RECURSION,
                },
                crate::error::SM_ERR,
                ErrorKind::Failed,
            ),
            (
                OP_SS,
                SurfaceFailure::SolverWithout {
                    part: SolverPart::SurfaceCaches,
                },
                crate::error::SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                OP_LIFT,
                SurfaceFailure::NothingLifted,
                crate::error::SM_ERR,
                ErrorKind::Failed,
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

    /// A given plane normal of no length names no plane: the solve runs as with no
    /// normal (across the surfaces' normals) instead of failing on its `Unitize` or, as
    /// upstream, using the arbitrary plane `z` = const that need not cross the answer.
    /// Here that plane would contain the whole intersection line of the two patches.
    #[test]
    fn zero_given_plane_normal_solves_as_no_normal() {
        // s1 in the plane z = 0, s2 in the plane x = 0.5: they cross along x = 0.5, z = 0
        let s1 = bspline_surface(
            1,
            1,
            &[
                &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
                &[Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0)],
            ],
        );
        let s2 = bspline_surface(
            1,
            1,
            &[
                &[Vec3::new(0.5, 0.0, -1.0), Vec3::new(0.5, 1.0, -1.0)],
                &[Vec3::new(0.5, 0.0, 1.0), Vec3::new(0.5, 1.0, 1.0)],
            ],
        );
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let k = Kernel::default();
        let solve = |plane_normal| {
            s1.local_surface_intersect(
                &k,
                &dom,
                &s2,
                &dom,
                1e-6,
                Point2::new(0.4, 0.3),
                Point2::new(0.45, 0.35),
                &LocalSurfaceIntersectOptions {
                    plane_normal,
                    previous_uv: None,
                    do_boundary_testing: false,
                },
            )
            .unwrap()
        };
        let zero = solve(Some(Vec3::new(0.0, 0.0, 0.0))).unwrap();
        let none = solve(None).unwrap();
        assert_eq!(zero.uv, none.uv);
        assert_eq!(zero.other_uv, none.other_uv);
        // the answer lies on both planes
        let p1 = s1.evaluate_point(&k, zero.uv).unwrap();
        let p2 = s2.evaluate_point(&k, zero.other_uv).unwrap();
        assert!((p1.x - 0.5).abs() <= 1e-9 && p1.z.abs() <= 1e-9, "{p1:?}");
        assert!(p1.distance(p2) <= 1e-9, "{p1:?} {p2:?}");
    }

    /// A roof: two planes meeting at a C0 crease, `S(u, v) = (2u, v, 1 - |2u - 1|)` over
    /// `[0, 1]²`, degree 1 in both directions with the interior u knot 1/2.
    fn roof() -> Surface {
        let row = |x: f64, z: f64| vec![CPoint::new(x, 0.0, z, 1.0), CPoint::new(x, 1.0, z, 1.0)];
        Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                1,
                1,
                4,
                3,
                &[row(0.0, 0.0), row(1.0, 1.0), row(2.0, 0.0)],
                &[0.0, 0.0, 0.5, 1.0, 1.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        )
    }

    /// `LiftCurve` across the crease of [`roof`] during a Boolean operation, when the
    /// surface's cache has no tree and empty continuity arrays (upstream reads those: the
    /// curve is not split at the crease, and the fit refines towards it and reports a
    /// deviation of about 1.7e-4, beyond the tolerance): the lift reads the surface's own
    /// continuities, the UV line is split at u = 1/2 (`intersect_and_split`), the fit is
    /// within the tolerance, the lifted curve lies on the roof (the distance of a point to the
    /// roof is at most `|z - (1 - |x - 1|)| / √2`), passes over the ridge at
    /// `S(1/2, 1/2) = (1, 1/2, 1)`, and is the same curve whatever ran before: lifted
    /// outside a Boolean operation, after a tree build, or after the arrays were asked
    /// for (#20054).
    #[test]
    fn lift_curve_splits_at_a_crease_on_a_cache_without_tree() {
        use crate::surface::surface::p1::get_surface_cache;
        let tol = 1e-6;
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let uv_line = Curve::from(crate::curve::line::Line::from_points(
            Point3::new(0.1, 0.2, 0.0),
            Point3::new(0.9, 0.8, 0.0),
            2,
        ));
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let lift = |k: &Kernel, s: &Surface| {
            s.lift_curve(k, &dom, &uv_line, &interval, tol, false)
                .unwrap()
        };

        // during a Boolean operation the surface's cache has no tree and no arrays
        let mut k = Kernel::default();
        k.context.set_doing_boolean(true);
        let s = roof();
        let cache = get_surface_cache::<()>(&k, &s, None).unwrap();
        assert!(cache.tree().is_none());
        assert!(cache.u_continuities().is_empty());
        let treeless = lift(&k, &s);
        assert!(
            treeless.max_approx_dev <= tol,
            "the fit is {:e} off",
            treeless.max_approx_dev
        );

        // the lifted curve lies on the roof and runs over its ridge
        let curve = &treeless.curve;
        let ivl = curve.natural_interval();
        let mut nearest_ridge = f64::INFINITY;
        for i in 0..=1000 {
            let p = curve
                .evaluate_point(&k, ivl.evaluate(f64::from(i) / 1000.0))
                .unwrap();
            let off = (p.z - (1.0 - (p.x - 1.0).abs())).abs() / 2.0_f64.sqrt();
            assert!(off <= tol, "{p:?} is {off:e} off the roof");
            nearest_ridge = nearest_ridge.min(p.distance(Point3::new(1.0, 0.5, 1.0)));
        }
        assert!(
            nearest_ridge <= 1e-3,
            "the lift cuts the ridge by {nearest_ridge:e}"
        );
        let ends = [ivl.min(), ivl.max()].map(|t| curve.evaluate_point(&k, t).unwrap());
        let want = [(0.1, 0.2), (0.9, 0.8)]
            .map(|(u, v)| roof().evaluate_point(&k, Point2::new(u, v)).unwrap());
        for (got, want) in ends.iter().zip(&want) {
            assert!(got.distance(*want) <= tol, "{got:?} vs {want:?}");
        }

        // the same curve under every other history
        let same = |other: &LiftedCurve| {
            assert_eq!(
                format!("{:?}", other.curve),
                format!("{:?}", treeless.curve)
            );
            assert_eq!(other.max_approx_dev, treeless.max_approx_dev);
        };
        k.context.set_doing_boolean(false);
        same(&lift(&k, &roof()));
        let built = roof();
        get_surface_cache::<()>(&k, &built, None)
            .unwrap()
            .get_tree(&k)
            .unwrap();
        k.context.set_doing_boolean(true);
        same(&lift(&k, &built));
        let asked = roof();
        asked.continuities(&k).unwrap();
        same(&lift(&k, &asked));
    }

    /// `LiftCurve` of one UV line on a biquadratic bump, `S(u, v) = (2u, 2v, 4uv(1 - u)(1 - v))`
    /// over `[0, 1]²`, at three parameter speeds: the line from `(0.1, 0.2)` along
    /// `(0.7, 0.5)·f` over `[0, 1/f]`, `f` in `1e-3`, `1`, `1e3`, is the same segment from
    /// `(0.1, 0.2)` to `(0.8, 0.7)` each time, and the line's natural interval is `[0, 1]`
    /// each time. The lift is within the tolerance at every speed (#21657): the bump is the
    /// graph of `g(x, y) = x(2 - x)y(2 - y)/4`, so a lifted point `p` lies at most
    /// `|p.z - g(p.x, p.y)|` from it. The fit's shortest tested span was 1/1500 of the
    /// curve's natural interval, not of the interval being fitted, so at `f = 1e3` every
    /// span after the first halving was accepted untested.
    #[test]
    fn lift_curve_is_within_the_tolerance_at_any_parameter_speed() {
        let row = |x: f64, z: f64| {
            vec![
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x, 1.0, z),
                Vec3::new(x, 2.0, 0.0),
            ]
        };
        let rows = [row(0.0, 0.0), row(1.0, 1.0), row(2.0, 0.0)];
        let bump = bspline_surface(2, 2, &[&rows[0], &rows[1], &rows[2]]);
        let off = |p: Point3| (p.z - p.x * (2.0 - p.x) * p.y * (2.0 - p.y) / 4.0).abs();
        let k = Kernel::default();
        let tol = 1e-6;
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        for f in [1e-3, 1.0, 1e3] {
            let uv_line = Curve::from(crate::curve::line::Line::from_points(
                Point3::new(0.1, 0.2, 0.0),
                Point3::new(0.1 + 0.7 * f, 0.2 + 0.5 * f, 0.0),
                2,
            ));
            let interval = Extent1d::from_min_max(0.0, 1.0 / f);
            let lifted = bump
                .lift_curve(&k, &dom, &uv_line, &interval, tol, false)
                .unwrap();
            assert!(
                lifted.max_approx_dev <= tol,
                "f = {f:e}: the fit reports {:e}",
                lifted.max_approx_dev
            );
            let curve = &lifted.curve;
            let ivl = curve.natural_interval();
            for i in 0..=1000 {
                let p = curve
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 1000.0))
                    .unwrap();
                assert!(
                    off(p) <= tol,
                    "f = {f:e}: {p:?} is {:e} off the bump",
                    off(p)
                );
            }
            let ends = [ivl.min(), ivl.max()].map(|t| curve.evaluate_point(&k, t).unwrap());
            let want = [(0.1, 0.2), (0.8, 0.7)]
                .map(|(u, v)| bump.evaluate_point(&k, Point2::new(u, v)).unwrap());
            for (got, want) in ends.iter().zip(&want) {
                assert!(got.distance(*want) <= tol, "f = {f:e}: {got:?} vs {want:?}");
            }
        }
    }
    /// A biquadratic dome over `[0, 1]²`: the corners and edge midpoints at height 0,
    /// the middle control point at height 1, not periodic in either direction.
    fn dome() -> Surface {
        let row = |x: f64, z: f64| {
            vec![
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x, 1.0, z),
                Vec3::new(x, 2.0, 0.0),
            ]
        };
        let rows = [row(0.0, 0.0), row(1.0, 1.0), row(2.0, 0.0)];
        bspline_surface(2, 2, &[&rows[0], &rows[1], &rows[2]])
    }

    /// The dome's polynomial at `(u, v)`, which its evaluation continues past `[0, 1]²` when
    /// out-of-bounds evaluation is enabled: `(2u, 2v, 4 c(u) c(v))` with `c(t) = t (1 - t)`
    /// (the middle control point at height 1, every other at height 0).
    fn dome_point(u: f64, v: f64) -> Point3 {
        Point3::new(2.0 * u, 2.0 * v, 4.0 * u * (1.0 - u) * v * (1.0 - v))
    }

    /// `LiftCurve` of a UV segment off its surface's domain is the same whatever the speed
    /// of its parameterisation (#20239): the segment from `(1.2, 0.2)` to `(1.8, 0.9)`,
    /// parameterised with its derivative scaled by `f` in `1e-3` and `1` (and run the
    /// other way), keeps `u > 1`, beside the dome's domain `[0, 1]²`, on the dome
    /// with out-of-bounds evaluation enabled, which continues the dome's polynomial
    /// ([`dome_point`]) there. Every lift is within the tolerance, its ends are the
    /// polynomial's points and its samples lie on the polynomial. Before the fix the
    /// segment's continuity domain collapsed to the edge `u = 1` (`[1, 1] x [0, 1]`, the
    /// end knot compared with the derivative's component); `LiftCurve` still lifted it
    /// there, as its zero-width domain keeps a positive size, so this test is coverage of
    /// the lift through the new span, not the regression test (that is
    /// `domain_with_continuity_off_the_domain_is_the_span_next_to_the_point`, p1). A segment just past the edge (by `2e-6`, rounding of a
    /// trim) and one inside are lifted in the same way. (At `f = 1e3` the continuity
    /// domain is the same too, as `domain_with_continuity_off_the_domain_is_the_span_next_to_the_point`
    /// checks, but `ApproximateCurve` accepts a span of the 1e-3-long interval at
    /// `2.7e-3` from the curve, as it does on main: a separate dependence on the
    /// parameter's scale, tangency-labs/solidcraft#21657.)
    #[test]
    fn lift_curve_off_the_domain_is_the_same_whatever_the_speed() {
        let k = Kernel::default();
        let mut s = dome();
        let SurfaceKind::BSpline(b) = s.kind_mut() else {
            unreachable!()
        };
        *b.out_of_bounds_enabled_mut() = true;
        let tol = 1e-6;
        let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
        // the segment from `a` to `b`, its derivative `(b - a) f`
        let line = |a: (f64, f64), b: (f64, f64), f: f64| {
            let to = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            (
                Curve::from(crate::curve::line::Line::from_points(
                    Point3::new(a.0, a.1, 0.0),
                    Point3::new(to.0, to.1, 0.0),
                    2,
                )),
                Extent1d::from_min_max(0.0, 1.0 / f),
            )
        };
        let lift = |a: (f64, f64), b: (f64, f64), f: f64| {
            let (uv, ivl) = line(a, b, f);
            let lifted = s
                .lift_curve(&k, &dom, &uv, &ivl, tol, false)
                .unwrap_or_else(|e| panic!("{a:?} -> {b:?}, f = {f:e}: {e:?}"));
            assert!(lifted.max_approx_dev <= tol, "{:e}", lifted.max_approx_dev);
            let ivl = lifted.curve.natural_interval();
            let ends = [
                lifted.curve.evaluate_point(&k, ivl.min()).unwrap(),
                lifted.curve.evaluate_point(&k, ivl.max()).unwrap(),
            ];
            for (p, q) in ends
                .iter()
                .zip([dome_point(a.0, a.1), dome_point(b.0, b.1)])
            {
                assert!(p.distance(q) <= tol, "{p:?} {q:?}");
            }
            for i in 0..=16 {
                let p = lifted
                    .curve
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 16.0))
                    .unwrap();
                let on = dome_point(p.x / 2.0, p.y / 2.0);
                assert!((p.z - on.z).abs() <= 4.0 * tol, "{p:?} {on:?}");
            }
        };
        let (a, b) = ((1.2, 0.2), (1.8, 0.9));
        for f in [1e-3, 1.0] {
            lift(a, b, f);
            lift(b, a, f);
        }
        lift((1.0 + 2e-6, 0.2), (1.0 + 3e-6, 0.8), 1.0);
        lift((0.1, 0.2), (0.8, 0.7), 1.0);
    }

    /// A lift off the domain follows the surface's own evaluation there (#20239 review):
    /// on the planar patch `S(u, v) = (u, v, 0)` over `[0, 1]²` the segment from `(3, 0)`
    /// to `(4, 1)` lifts, with the patch's clamped evaluation, onto its edge `u = 1`
    /// (`x = 1`); with out-of-bounds evaluation enabled, onto the plane, `x` from 3 to 4;
    /// and on an analytic plane past its domain's sentinel, onto the plane. None is
    /// refused.
    #[test]
    fn lift_curve_off_the_domain_follows_the_surface_s_evaluation() {
        let k = Kernel::default();
        let row = |x: f64| vec![Vec3::new(x, 0.0, 0.0), Vec3::new(x, 1.0, 0.0)];
        let (r0, r1) = (row(0.0), row(1.0));
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let tol = 1e-6;
        let at = |u0: f64, u1: f64| {
            Curve::from(crate::curve::line::Line::from_points(
                Point3::new(u0, 0.0, 0.0),
                Point3::new(u1, 1.0, 0.0),
                2,
            ))
        };
        let xs = |lifted: &LiftedCurve| {
            let ivl = lifted.curve.natural_interval();
            [ivl.min(), ivl.max()].map(|t| {
                let p = lifted.curve.evaluate_point(&k, t).unwrap();
                assert!(p.z.abs() <= tol, "{p:?}");
                p.x
            })
        };
        let clamped = bspline_surface(1, 1, &[&r0, &r1]);
        let dom = clamped.natural_uv_domain_with_nurb(&k).unwrap();
        let lifted = clamped
            .lift_curve(&k, &dom, &at(3.0, 4.0), &interval, tol, false)
            .unwrap();
        for x in xs(&lifted) {
            assert!((x - 1.0).abs() <= tol, "{x}");
        }
        let mut open = bspline_surface(1, 1, &[&r0, &r1]);
        let SurfaceKind::BSpline(b) = open.kind_mut() else {
            unreachable!()
        };
        *b.out_of_bounds_enabled_mut() = true;
        let lifted = open
            .lift_curve(&k, &dom, &at(3.0, 4.0), &interval, tol, false)
            .unwrap();
        assert!(lifted.max_approx_dev <= tol, "{:e}", lifted.max_approx_dev);
        let [x0, x1] = xs(&lifted);
        assert!(
            (x0 - 3.0).abs() <= tol && (x1 - 4.0).abs() <= tol,
            "{x0} {x1}"
        );
        let flat = plane(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let pdom = flat.natural_uv_domain_with_nurb(&k).unwrap();
        let far = pdom.max().x;
        assert!(flat
            .lift_curve(&k, &pdom, &at(far + 1.0, far + 2.0), &interval, tol, false)
            .is_ok());
    }

    /// `LiftCurve` with the continuity checks skipped, during a Boolean operation, on a
    /// curve-bounded surface over the roof (and one nested in another) is the lift on the
    /// bare roof: the segment's continuity domain is the basis's (#20054). With the
    /// checks on, the lift still fails as before, at the kind's knot query.
    #[test]
    fn lift_curve_skipping_checks_on_a_curve_bounded_surface_is_the_basis_s() {
        use crate::surface::curve_bounded_surface::CurveBoundedSurface;
        let bounded = |b: Surface| {
            Surface::from(CurveBoundedSurface::new(b, Vec::new(), Vec::new(), true).unwrap())
        };
        let tol = 1e-6;
        let dom = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0));
        let uv_line = Curve::from(crate::curve::line::Line::from_points(
            Point3::new(0.1, 0.2, 0.0),
            Point3::new(0.4, 0.8, 0.0),
            2,
        ));
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let mut k = Kernel::default();
        k.context.set_doing_boolean(true);
        let want = roof()
            .lift_curve(&k, &dom, &uv_line, &interval, tol, true)
            .unwrap();
        for s in [bounded(roof()), bounded(bounded(roof()))] {
            let got = s
                .lift_curve(&k, &dom, &uv_line, &interval, tol, true)
                .unwrap();
            assert_eq!(format!("{:?}", got.curve), format!("{:?}", want.curve));
            assert_eq!(got.max_approx_dev, want.max_approx_dev);
            assert_eq!(
                format!(
                    "{:?}",
                    s.lift_curve(&k, &dom, &uv_line, &interval, tol, false)
                ),
                format!(
                    "{:?}",
                    Err::<LiftedCurve, _>(crate::surface::surface::p2::base_knots().unwrap_err())
                )
            );
        }
    }

    /// `lift_curve_matching_parameterization` keeps `||lifted(t) - surface(uv(t))|| <= tol`
    /// at every parameter `t`, even when the UV curve is a non-iso degree-3 spline along a
    /// curved torus meridian where geometric-only fitting drifts tangentially past `tol`
    /// (SolidCraft #32413).
    #[test]
    fn lift_curve_matching_parameterization_keeps_torus_meridian_paired() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::surface::torus::{Torus, TorusOptions};

        let k = Kernel::default();
        let placement = Axis2Placement::new(
            Point3::new(0.0, 0.0, 12.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let torus = Surface::from(
            Torus::create_canonical(&k, &placement, 6.0, 2.0, TorusOptions::default(), None)
                .unwrap(),
        );
        let dom = torus.natural_uv_domain_with_nurb(&k).unwrap();
        let v_ivl = dom.v_interval();

        // Cubic B-spline running along u = dom.min().x across the torus meridian with a
        // slightly non-linear parameterisation, bypassing the degree-1 iso shortcut.
        let v0 = v_ivl.min();
        let v1 = v_ivl.max();
        let dv = v1 - v0;
        let pts = [
            CPoint::from_point(Point3::new(dom.min().x, v0, 0.0)),
            CPoint::from_point(Point3::new(dom.min().x, v0 + 0.28 * dv, 0.0)),
            CPoint::from_point(Point3::new(dom.min().x, v0 + 0.72 * dv, 0.0)),
            CPoint::from_point(Point3::new(dom.min().x, v1, 0.0)),
        ];
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let uv_bs = BSplineCurve::from_data(2, 3, 7, 3, &pts, &knots).unwrap();
        let uv_curve = Curve::from(uv_bs);
        let ivl = uv_curve.natural_interval();
        let tol = 3.3e-6;

        let lifted = torus
            .lift_curve_matching_parameterization(&k, &dom, &uv_curve, &ivl, tol, false)
            .unwrap();
        let mut worst = 0.0_f64;
        for i in 0..=200 {
            let t = ivl.evaluate(f64::from(i) / 200.0);
            let uv = uv_curve.evaluate_point(&k, t).unwrap();
            let on_surf = torus.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
            let on_curve = lifted.curve.evaluate_point(&k, t).unwrap();
            worst = worst.max(on_surf.distance(on_curve));
        }
        assert!(
            worst <= tol,
            "parametric mismatch {worst:e} exceeded tol {tol:e}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
