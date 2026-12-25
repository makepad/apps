
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::surface::plane::Plane;

    /// A cylinder's and a torus's closure, asked twice with the memo on, is what a kernel
    /// with the memo off answers, in both directions, with and without the continuity; the
    /// second answer comes from the memo; a copy starts with none, an edit empties it, and
    /// other tolerances miss and answer as a fresh test does.
    #[test]
    fn closure_memo_hit_is_the_fresh_test() {
        use crate::primitive::api_primitives as api;
        let on = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let mut off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let surfaces = |k: &mut Kernel| -> Vec<Surface> {
            let mut out = Vec::new();
            for b in [
                api::create_cylinder(k, Point3::ZERO, 2.0, 5.0).unwrap(),
                api::create_torus(k, Point3::ZERO, 3.0, 1.0).unwrap(),
            ] {
                for f in crate::topology::brep::p1::faces(&b, None).unwrap() {
                    if let Some(s) = crate::topology::face::p2::surface(&b, f).unwrap() {
                        if matches!(s.kind(), SurfaceKind::Cone(_) | SurfaceKind::Torus(_)) {
                            out.push(s.clone());
                        }
                    }
                }
            }
            out
        };
        let questions = [
            (SurfParamType::U, false),
            (SurfParamType::V, false),
            (SurfParamType::U, true),
            (SurfParamType::Both, true),
        ];
        let fresh = surfaces(&mut off);
        assert_eq!(fresh.len(), 2);
        let mut kept = surfaces(&mut off);
        for (s, m) in fresh.iter().zip(kept.iter_mut()) {
            let dom = s.natural_uv_domain_with_nurb(&off).unwrap();
            for (param, cont) in questions {
                let want = s.is_closed(&off, &dom, param, None, cont).unwrap();
                assert!(s.continuity_memo().closed().is_empty());
                let first = m.is_closed(&on, &dom, param, None, cont).unwrap();
                let key = super::super::p6::closed_memo_key(&on, m, &dom, param, None, cont)
                    .expect("a cylinder and a torus are kept");
                assert_eq!(m.continuity_memo().closed().get(&key), Some(want));
                let second = m.is_closed(&on, &dom, param, None, cont).unwrap();
                assert_eq!((first, second), (want, want));
            }
            assert!(m.clone().continuity_memo().closed().is_empty());
            let mut loose = Kernel {
                memoize_curve_caches: true,
                ..Kernel::default()
            };
            loose.tolerances.zone_tol_3d *= 10.0;
            let missed = m
                .is_closed(&loose, &dom, SurfParamType::U, Some(1e-3), false)
                .unwrap();
            let want = s
                .is_closed(&off, &dom, SurfParamType::U, Some(1e-3), false)
                .unwrap();
            assert_eq!(missed, want);
            let _ = m.kind_mut();
            assert!(m.continuity_memo().closed().is_empty());
        }
    }

    #[test]
    fn issue_2009_unevaluable_samples_give_no_derivative_lengths() {
        // tangency-labs/smlib 21dcf69 (ApproxDerivativeLengths): the samples that
        // evaluate are averaged, SM_UNDEF_DOUBLE when none does. Upstream averages the
        // unset derivatives.
        let s = Surface::from(BSplineSurface::default());
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let k = Kernel::default();
        let len = approx_derivative_lengths(&k, &s, &dom).unwrap();
        assert_eq!(len, Vec2::new(UNDEF_DOUBLE, UNDEF_DOUBLE));
    }

    #[test]
    fn issue_2009_unevaluable_points_are_not_shown_converged() {
        // tangency-labs/smlib 21dcf69 (sm_PassSSConvergenceTest, sm_PassSCConvergenceTest):
        // a point that cannot be evaluated is not shown converged. Upstream compares the
        // unset values, which agree.
        let s = Surface::from(BSplineSurface::default());
        let uv = Point2::new(0.5, 0.5);
        let k = Kernel::default();
        assert!(!pass_ss_convergence_test(&k, &s, uv, &s, uv).unwrap());
    }

    #[test]
    fn issue_2009_unevaluable_surface_is_not_shown_closed() {
        // tangency-labs/smlib 21dcf69 (SmSurface::IsClosed): a surface that cannot be
        // evaluated is not shown closed.
        let s = Surface::from(BSplineSurface::default());
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let k = Kernel::default();
        assert!(s.evaluate_point(&k, Point2::new(0.0, 0.0)).is_err());
        let closed = s
            .is_closed(&k, &dom, SurfParamType::U, None, false)
            .unwrap()
            .0;
        assert!(!closed);
    }

    /// tangency-labs/solidcore#525 (WR-384): with the corner points wanted, upstream's
    /// `if (lRtn &= bit)` clears the other corners' bits (4 flat corners come back as
    /// none, with only the first point); each bit is tested.
    #[test]
    fn issue_525_flat_corners_keep_their_bits() {
        let k = Kernel::default();
        // a degenerate bilinear patch: every corner's derivatives are parallel
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(3.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        assert_eq!(s.flat_corners(&k, 1.0, false).unwrap().flags, 15);
        let fixed = s.flat_corners(&k, 1.0, true).unwrap();
        assert_eq!(fixed.flags, 15);
        assert!(fixed.points.unwrap().iter().all(|p| *p != Vec3::UNDEF));
    }

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    #[test]
    fn flat_corner_points_preserve_each_mask_bit() {
        use crate::nurbs::math::CPoint;

        let k = Kernel::default();
        // Only the lower/lower corner has nonzero parallel tangents. Reverse
        // either control-net direction to exercise each of the four bits.
        for reverse_u in [false, true] {
            for reverse_v in [false, true] {
                let mut net = vec![
                    vec![
                        CPoint::new(0.0, 0.0, 0.0, NOW),
                        CPoint::new(1.0, 0.0, 0.0, NOW),
                    ],
                    vec![
                        CPoint::new(2.0, 0.0, 0.0, NOW),
                        CPoint::new(1.0, 1.0, 0.0, NOW),
                    ],
                ];
                if reverse_u {
                    net.reverse();
                }
                if reverse_v {
                    for row in &mut net {
                        row.reverse();
                    }
                }
                let knots = [0.0, 0.0, 1.0, 1.0];
                let s = Surface::from(
                    BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &net, &knots, &knots).unwrap(),
                );
                let index = usize::from(reverse_u) * 2 + usize::from(reverse_v);
                let flags = 1 << index;
                assert_eq!(s.flat_corners(&k, 1e-8, false).unwrap().flags, flags);
                let result = s.flat_corners(&k, 1e-8, true).unwrap();
                assert_eq!(result.flags, flags);
                for (i, point) in result.points.unwrap().iter().enumerate() {
                    assert_eq!(*point, if i == index { Vec3::ZERO } else { Vec3::UNDEF });
                }
            }
        }
    }

    #[test]
    fn flat_corner_points_preserve_multiple_bits_and_regular_corners() {
        use crate::nurbs::math::CPoint;
        let k = Kernel::default();
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(2.0, 0.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(3.0, 0.0, 0.0, NOW),
            ],
        ];
        let knots = [0.0, 0.0, 1.0, 1.0];
        let s = Surface::from(
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &net, &knots, &knots).unwrap(),
        );
        assert_eq!(s.flat_corners(&k, 1e-8, false).unwrap().flags, 15);
        let result = s.flat_corners(&k, 1e-8, true).unwrap();
        assert_eq!(result.flags, 15);
        assert_eq!(
            result.points.unwrap(),
            [
                Vec3::ZERO,
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(3.0, 0.0, 0.0)
            ]
        );
        assert_eq!(
            plane().flat_corners(&k, 1e-8, true).unwrap(),
            FlatCorners {
                flags: 0,
                points: Some([Vec3::UNDEF; 4])
            }
        );
    }

    /// WR-56 (#1852; the fork's tangency-labs/smlib@0b4de8c / eaa998a): the flat patch
    /// (10 u, 10 v, 0) and the point (5, 5, 1), whose foot is (0.5, 0.5). A local result
    /// 5e-4 along the patch from the foot (between upstream's 1e-4 foot test and its
    /// 1e-3 interior refusal, so upstream decided it by the swapped distance test) is
    /// not a converged foot, so it is refused whatever its guess.
    #[test]
    fn wr_56_good_drop_result_compares_the_right_distances() {
        use crate::nurbs::math::CPoint;

        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 10.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(10.0, 0.0, 0.0, NOW),
                CPoint::new(10.0, 10.0, 0.0, NOW),
            ],
        ];
        let knots = [0.0, 0.0, 1.0, 1.0];
        let s = Surface::from(
            BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &net, &knots, &knots).unwrap(),
        );
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let point = Point3::new(5.0, 5.0, 1.0);
        let mut sol = SolutionEnd::new();
        sol.solution_value = 1.0;
        sol.parameters[0] = 0.500_05;
        sol.parameters[1] = 0.5;
        // the result is nearer the point than the guess (0.3, 0.5), farther than the
        // guess (0.5, 0.5)
        let nearer_guess = Point2::new(0.3, 0.5);
        let foot_guess = Point2::new(0.5, 0.5);
        let k = Kernel::default();
        let good = |k: &Kernel, guess: Point2| {
            good_drop_result(k, &s, &domain, point, guess, &sol).unwrap()
        };
        // A result 5e-4 off along the surface is not one the local solve converged to
        // (tight tolerance 6e-12 here), whatever the guess (tangency-labs/smlib@eaa998a);
        // the distance test is covered on the domain boundary by
        // `issue_1852_good_drop_compares_the_actual_guess_distance`.
        assert!(!good(&k, nearer_guess));
        assert!(!good(&k, foot_guess));
    }

    /// WR-56 (tangency-labs/smlib@eaa998a): with the opt-in, `sm_GoodDropResult` takes
    /// a local result as the foot only when `|Fu| + |Fv|` is under the local solve's
    /// tight tolerance `EFF_ZERO * (1 + max|P|)`, and refuses an interior result with
    /// either component over it; upstream takes any foot whose components sum under
    /// 1e-4 (and an interior one each under 1e-3). The point lies on the plane `d`
    /// from the result along `S_u`; the guess is the result itself, so the distance
    /// test never refuses.
    #[test]
    fn wr_56_good_drop_result_takes_only_a_tightly_converged_foot() {
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let s = Surface::from(Plane::from_normal(Point3::ZERO, Vec3::Z));
        let k = Kernel::default();
        let result_uv = Point2::new(0.5, 0.5);
        let (result_point, su, _) =
            evaluate_1st_derivatives(&k, &s, result_uv, Side::Left, Side::Left).unwrap();
        let su = su.unitize_or_z();
        let mut sol = SolutionEnd::new();
        sol.solution_value = 1.0;
        *sol.param_mut(0).unwrap() = result_uv.x;
        *sol.param_mut(1).unwrap() = result_uv.y;
        let good = |k: &Kernel, d: f64| {
            let p = result_point + d * su;
            good_drop_result(k, &s, &domain, p, result_uv, &sol).unwrap()
        };
        let tight = EFF_ZERO * (1.0 + (result_point + 1e-6 * su).max_dimension());
        assert!(tight < 1e-11);
        // Only the foot within the tight tolerance (upstream took every foot within
        // 1e-4, and an interior one up to 1e-3 that passed the distance test).
        assert!(!good(&k, 1e-6));
        assert!(!good(&k, 5e-5));
        assert!(!good(&k, 5e-4));
        assert!(good(&k, 1e-13));
        assert!(!good(&k, 2e-3));
    }

    /// HANG-32: the public projection entry rejects a supplied approximation
    /// tolerance that is not finite, positive and normal before it prepares any cache
    /// or geometry; the FFI already refuses the same inputs. The unsupported Hermite
    /// curve keeps the accepted cases on the cheap path to the existing
    /// `not an SmBSplineCurve` refusal (no intersector), so this is a contract test,
    /// not a successful projection.
    #[test]
    fn hang_32_projection_rejects_non_normal_approximation_tolerance() {
        let k = Kernel::default();
        let s = plane();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let unsupported = Curve::from(HermiteCurve::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Point3::new(1.0, 0.0, 0.0),
            Vec3::X,
            3,
        ));
        let call = |approx: Option<f64>, vector: Vec3| {
            s.create_parallel_projection_curves(
                &k,
                &domain,
                &unsupported,
                vector,
                Some(1.0),
                approx,
                None,
            )
        };

        let rejected = |approx: f64| match call(Some(approx), Vec3::Z) {
            Err(SolidError::InvalidInput { operation, reason }) => {
                assert_eq!(operation, OP_PROJ);
                assert_eq!(
                    reason,
                    "approximation tolerance must be finite, positive and normal (HANG-32)"
                );
            }
            other => panic!("approximation tolerance {approx:e} was not rejected: {other:?}"),
        };
        for approx in [
            f64::from_bits(1),
            f64::from_bits(0x000F_FFFF_FFFF_FFFF),
            0.0,
            -0.0,
            -1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            rejected(approx);
        }

        // The precondition accepts `None` and every finite positive normal value, with
        // no upper cap: each reaches the later unsupported-kind refusal.
        for approx in [None, Some(f64::MIN_POSITIVE), Some(1e-6), Some(f64::MAX)] {
            match call(approx, Vec3::Z) {
                Err(SolidError::InvalidInput { operation, reason }) => {
                    assert_eq!(operation, OP_PROJ);
                    assert_eq!(reason, "not an SmBSplineCurve");
                }
                other => {
                    panic!("approximation tolerance {approx:?} was rejected too early: {other:?}")
                }
            }
        }

        // The zero projection vector keeps its precedence over the new check.
        match call(Some(f64::from_bits(1)), Vec3::ZERO) {
            Err(SolidError::InvalidInput { operation, reason }) => {
                assert_eq!(operation, OP_PROJ);
                assert_eq!(reason, "zero projection vector");
            }
            other => panic!("zero vector did not take precedence: {other:?}"),
        }
    }

    #[test]
    fn plane_normal_is_axis() {
        let k = &Kernel::default();
        let s = plane();
        let n = s
            .evaluate_normal(k, Point2::new(0.2, 0.3), Side::Left, Side::Left)
            .unwrap();
        assert!((n.z - 1.0).abs() < 1e-12);
    }

    #[test]
    fn base_normal_of_plane_part() {
        let k = &Kernel::default();
        let s = plane();
        let n = base_evaluate_normal(k, &s, Point2::new(0.2, 0.3), Side::Left, Side::Left).unwrap();
        assert!((n.z.abs() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn best_answer_init() {
        assert_eq!(
            point_solve_best_answer_sq(SolverOperation::Maximize, None).unwrap(),
            0.0
        );
        assert_eq!(
            pair_solve_best_answer_sq(SolverOperation::Signed3dDirectedMinimize, Some(-2.0), false)
                .unwrap(),
            -4.0
        );
        assert!(point_solve_best_answer_sq(SolverOperation::AtDistance, None).is_err());
    }

    #[test]
    fn inward_vector_points_to_middle() {
        let k = &Kernel::default();
        let s = plane();
        let d = s.natural_uv_domain_if_built();
        let v = compute_inward_vector(k, &s, d.min()).unwrap();
        assert!((v.length() - 1.0).abs() < 1e-12);
    }

    /// tangency-labs/solidcore#1852 (WR-56): `sm_GoodDropResult` stores the result
    /// distance in `dDsqGuess` and the guess distance in `dDsqResult`, so its last
    /// test rejects a drop that improved on the guess and takes one that got worse;
    /// the port takes only a result at its guess (a moved one, nearer or not, goes to
    /// the global solve, #17773). Every case reaches the final comparison: the
    /// result lies on the domain's `u = 0` side and the point on the plane `1/2048`
    /// beyond it along `-S_u`, so `Fu` is `-1/2048` (allowed on that side) and `Fv`
    /// is zero. The foot test (tangency-labs/smlib@eaa998a) does not take it, and on
    /// that side no interior refusal applies, so the comparison decides.
    #[test]
    fn issue_1852_good_drop_compares_the_actual_guess_distance() {
        let h = 1.0 / 2048.0;
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let s = Surface::from(Plane::from_normal(Point3::ZERO, Vec3::Z));
        let k = Kernel::default();
        let result_uv = Point2::new(0.0, 0.5);
        let (result_point, su, _) =
            evaluate_1st_derivatives(&k, &s, result_uv, Side::Left, Side::Left).unwrap();
        let pt_to_drop = result_point - h * su;
        let mut sol = SolutionEnd::new();
        sol.solution_value = 1.0;
        *sol.param_mut(0).unwrap() = result_uv.x;
        *sol.param_mut(1).unwrap() = result_uv.y;

        // The result is closer than the guess: upstream rejected it (its swapped
        // names make the guess look farther), and so does the port: a nearer result
        // is not shown to be the nearest point (#17773).
        let nearer_guess = result_uv + Point2::new(0.1, 0.0);
        // The guess is closer than the result: upstream accepted it; the port sends
        // it to the global solve, as every moved result.
        let farther_guess = result_uv - Point2::new(h, 0.0);
        // Equidistant but moved: upstream accepted it; the port sends it to the
        // global solve too.
        let equal_guess = result_uv - Point2::new(2.0 * h, 0.0);

        let good =
            |guess: Point2| good_drop_result(&k, &s, &domain, pt_to_drop, guess, &sol).unwrap();
        assert!(!good(nearer_guess));
        assert!(!good(farther_guess));
        assert!(!good(equal_guess));
        // A result at its guess is taken; a moved one passing every other test is a
        // candidate for the global solve to decide.
        assert!(good(result_uv));
        let verdict =
            |guess: Point2| drop_result_verdict(&k, &s, &domain, pt_to_drop, guess, &sol).unwrap();
        for g in [nearer_guess, farther_guess, equal_guess] {
            assert_eq!(verdict(g), DropVerdict::MovedFoot);
        }
    }

    /// The surface of the goldens case `surface.surface_p5` gen0494: a quadratic x
    /// linear B-spline whose whole `u = u_min` row of poles is one point (an apex),
    /// and its NURB.
    fn wr56_apex_patch() -> (Surface, crate::nurbs::srf_basic::Surface) {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        const NO_WEIGHT: f64 = -f64::MAX;
        let rows: [[[f64; 3]; 4]; 5] = [
            [[-1.0, 1.5, -0.3528299405334874]; 4],
            [
                [1.1391515183914103, 0.1895073079961052, 0.004900509158002478],
                [1.0708103395113426, 0.8720049041597548, -0.6986994559112379],
                [1.0299464879505382, 1.8721875018478356, 0.5513240971150135],
                [0.9886903687364608, 2.8721080300372805, -0.48747652542845554],
            ],
            [
                [
                    2.1070309924156483,
                    0.11252880589006203,
                    -0.09370566140577241,
                ],
                [1.8849670020261053, 0.8723426468667175, -0.4988989261051539],
                [2.011556087011981, 1.9943285182684183, 0.025765388172125484],
                [1.907948877077642, 3.0838646904906293, -0.3489740696354065],
            ],
            [
                [2.9979566621921303, 0.04456506475475272, -0.7170664294387074],
                [2.96929757059988, 0.9358628089642543, -0.36760236227136067],
                [3.097639384127755, 1.8705066502896766, -0.4996455533550941],
                [3.019229993279216, 3.1669045079545723, 0.3281058049061327],
            ],
            [
                [
                    3.965244874290516,
                    -0.14668692832331526,
                    -0.06349669667494616,
                ],
                [3.907750128272427, 0.9123093020535409, -0.8132176028786268],
                [3.879469837315649, 1.8031101430879306, -0.25026091166160747],
                [3.869116187812298, 2.8362574458656624, 0.3290943172231638],
            ],
        ];
        let net = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|&[x, y, z]| CPoint::new(x, y, z, NO_WEIGHT))
                    .collect()
            })
            .collect();
        let u0 = 0.5130221717994283;
        let u1 = 3.34766559576863;
        let u = vec![
            u0,
            u0,
            u0,
            2.1430395924882157,
            2.860429223096711,
            u1,
            u1,
            u1,
        ];
        let v = vec![0.0, 0.0, 0.15893773335490313, 0.4332409252690698, 1.0, 1.0];
        let nl = NlSurface::new(net, 2, 1, u, v).unwrap();
        let mut s = BSplineSurface::from_nurb(nl.clone(), false);
        s.set_b_spline_surface_form(BSplineSurfaceForm::from_code(11).unwrap());
        (Surface::from(s), nl)
    }

    /// WR-56, the goldens case `surface.surface_p7` gen1133: a local result at the guess
    /// itself (on the low `u` and `v` sides of the domain, so only the distance test
    /// decides) is not farther than its guess. `EvaluatePoint` and
    /// `Evaluate1stDerivatives` give points one ulp apart there (distances 1.4e-17
    /// apart), so measuring the guess with the one and the result with the other
    /// refused it (on the fixed path; upstream's swapped names took it by the same
    /// ulp); a result at its guess is measured with its own point.
    #[test]
    fn wr56_a_result_at_its_guess_is_not_farther_than_it() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let rows: [[[f64; 3]; 3]; 4] = [
            [
                [
                    -0.07296530912965596,
                    -0.13382827179692552,
                    0.3125667436025059,
                ],
                [0.01658945595744149, 1.1585060264215579, 0.2233463644045514],
                [0.17084750753940459, 1.8042104340655583, 0.2204320166305955],
            ],
            [
                [1.124479345643036, 0.07892894130757921, -0.2544119249279014],
                [0.9615756188060413, 1.0219778380212683, -0.2715618821244925],
                [1.092391702103946, 2.093603799947143, -0.316753420972412],
            ],
            [
                [1.9856421638499013, 0.11995203969368912, -0.1156204836566543],
                [2.0294866006275982, 0.9932631100376418, -0.22997466919577964],
                [1.8926576235496195, 1.811117753252593, 0.12993999364080164],
            ],
            [
                [3.093427183178206, -0.1053012036490268, -0.2067762023192355],
                [2.859093226931018, 0.8968430268449183, -0.15153709187625078],
                [
                    2.9190967480132652,
                    1.8283899891115807,
                    -0.061125560771756994,
                ],
            ],
        ];
        let net = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|&[x, y, z]| CPoint::new(x, y, z, -f64::MAX))
                    .collect()
            })
            .collect();
        let u0 = 0.8609971713540157;
        let u1 = 3.5508292632660834;
        let u = vec![u0, u0, 1.1222893888182777, 1.8763197218556462, u1, u1];
        let v = vec![0.0, 0.0, 0.5987377657284333, 1.0, 1.0];
        let mut b = BSplineSurface::from_nurb(NlSurface::new(net, 1, 1, u, v).unwrap(), false);
        b.set_b_spline_surface_form(BSplineSurfaceForm::from_code(11).unwrap());
        let s = Surface::from(b);
        let k = Kernel::default();
        let dom = Extent2d::from_bounds(
            1.6227666457241092,
            0.07002218305834061,
            3.3091732897880504,
            0.7675665673892663,
        );
        let uv = Point2::new(0.8609994164241573, 0.04752690390728609);
        let p = Point3::new(
            -0.07300334888722718,
            -0.13391703284631928,
            0.31251048415221666,
        );
        // the two evaluations differ in the last bit here
        let by_point = s.evaluate_point(&k, uv).unwrap();
        let (by_derivs, su, sv) =
            evaluate_1st_derivatives(&k, &s, uv, Side::Left, Side::Left).unwrap();
        assert_ne!(by_point, by_derivs);
        // and the result's point is the farther one, so measuring the guess with
        // `EvaluatePoint` (distances in order) would refuse the result
        assert!(p.distance_squared(by_derivs) > p.distance_squared(by_point));
        // both sides of the domain allow the gap's components (only the distance test
        // decides)
        assert!(uv.x < dom.min().x && uv.y < dom.min().y);
        let gap = p - by_derivs;
        assert!(gap.dot(su.unitize_or_z()) < 0.0 && gap.dot(sv.unitize_or_z()) < 0.0);
        let mut sol = SolutionEnd::new();
        sol.solution_value = 0.5;
        *sol.param_mut(0).unwrap() = uv.x;
        *sol.param_mut(1).unwrap() = uv.y;
        assert!(good_drop_result(&k, &s, &dom, p, uv, &sol).unwrap());
    }

    /// A lower bound on the distance from `p` to a non-rational Bezier patch of degrees
    /// (2, 1) with control net `net` (3 rows in u, 2 in v), or `None` past `budget`
    /// sub-patches: the patch lies in the convex hull of its net, so in the net's
    /// bounding box; a sub-patch whose box (grown by `margin`) is at least `bound`
    /// from `p` is done, else it is split in half (de Casteljau) along the direction
    /// whose control polygon is longer. Returns `bound` when every piece is done.
    fn bezier21_distance_at_least(
        net: [[Point3; 2]; 3],
        p: Point3,
        bound: f64,
        margin: f64,
        budget: usize,
    ) -> Option<f64> {
        let mut stack = vec![net];
        let mut pieces = 0;
        while let Some(n) = stack.pop() {
            pieces += 1;
            if pieces > budget {
                return None;
            }
            let pts = n.iter().flatten();
            let lo = pts
                .clone()
                .fold(Vec3::new(f64::MAX, f64::MAX, f64::MAX), |a, q| {
                    Vec3::new(a.x.min(q.x), a.y.min(q.y), a.z.min(q.z))
                });
            let hi = pts.fold(Vec3::new(f64::MIN, f64::MIN, f64::MIN), |a, q| {
                Vec3::new(a.x.max(q.x), a.y.max(q.y), a.z.max(q.z))
            });
            let gap = |x: f64, l: f64, h: f64| (l - margin - x).max(x - h - margin).max(0.0);
            let d = Vec3::new(
                gap(p.x, lo.x, hi.x),
                gap(p.y, lo.y, hi.y),
                gap(p.z, lo.z, hi.z),
            );
            if d.length() >= bound {
                continue;
            }
            let u_len = (0..2)
                .map(|j| n[0][j].distance(n[1][j]) + n[1][j].distance(n[2][j]))
                .fold(0.0, f64::max);
            let v_len = (0..3)
                .map(|i| n[i][0].distance(n[i][1]))
                .fold(0.0, f64::max);
            if u_len >= v_len {
                let mut left = n;
                let mut right = n;
                for j in 0..2 {
                    let a01 = (n[0][j] + n[1][j]) * 0.5;
                    let a12 = (n[1][j] + n[2][j]) * 0.5;
                    let mid = (a01 + a12) * 0.5;
                    left[1][j] = a01;
                    left[2][j] = mid;
                    right[0][j] = mid;
                    right[1][j] = a12;
                }
                stack.push(left);
                stack.push(right);
            } else {
                let mut low = n;
                let mut high = n;
                for i in 0..3 {
                    let mid = (n[i][0] + n[i][1]) * 0.5;
                    low[i][1] = mid;
                    high[i][0] = mid;
                }
                stack.push(low);
                stack.push(high);
            }
        }
        Some(bound)
    }

    /// WR-56, the goldens case `surface.surface_p5` gen0494: a point 7.6e-5 from an
    /// apex (a whole row of poles) and 3.36e-5 off the surface, dropped with
    /// [`SolverOperation::Intersect`] from a guess. The local solve stops at the foot
    /// next to the apex, where the gap's component along the unit `S_v` (`|S_v|`
    /// 7.7e-5) is 5.7e-11, over the tight tolerance 2.5e-12, so the foot test sends the
    /// drop to the global solve. That finds no intersection within the intersection
    /// tolerance 2e-5, as the same drop without a guess does: the point is at least
    /// 3.3e-5 from the surface (a convex-hull bound over the Bezier patches, below).
    /// Upstream's 1e-4 foot test returned the foot as a successful intersection only
    /// when given that guess. A minimise drop from the same guess still returns the
    /// foot, at the distance the global solve finds.
    #[test]
    fn wr56_intersect_drop_from_a_guess_answers_as_without_one() {
        use crate::geom::tol::ZONE_TOL_3D;
        use crate::nurbs::srf_tool::p1::decompose_to_bez;
        use crate::surface::surface::p4::NoObject;
        use crate::surface::surface::p5::DropPointOptions;
        // `SM_XSECT_TOL_3D`, the drop's tolerance for a surface without a face
        // (`drop_point_from`: `face_zone_tol_3d()` or `XSECT_TOL_3D`, p5.rs)
        let xsect_tol_3d = 2.0 * ZONE_TOL_3D;
        let (s, nl) = wr56_apex_patch();
        let k = Kernel::default();
        let p = Point3::new(-0.9999526462492969, 1.5000491995315461, -0.3527975781749486);
        let dom = Extent2d::from_bounds(0.5130221717994283, 0.0, 3.34766559576863, 1.0);
        let guess = Point2::new(1.9248388350119723, 0.4139249704993634);
        let opts = |op: SolverOperation, guess_uv: Option<Point2>| DropPointOptions {
            guess_uv,
            operation: op,
            tgt_seam_side: Some(Vec3::new(
                -0.48155218659663124,
                -0.5708253216475445,
                0.7039419181183777,
            )),
            want_solutions: false,
        };
        let drop = |op, g| s.drop_point::<NoObject>(&k, p, &dom, &opts(op, g)).unwrap();

        // The local solve stops at the foot next to the apex; the foot test refuses it.
        let local = s
            .local_point_solve::<NoObject>(&k, &dom, SolverOperation::Intersect, p, guess)
            .unwrap();
        assert!(local.found);
        let foot_uv = Point2::new(
            local.solution.start.param(0).unwrap(),
            local.solution.start.param(1).unwrap(),
        );
        assert!(foot_uv.x - dom.min().x < 3e-5, "{foot_uv:?}");
        assert!(!good_drop_result(&k, &s, &dom, p, guess, &local.solution.start).unwrap());

        // Intersect: no answer, with the guess as without it.
        let with_guess = drop(SolverOperation::Intersect, Some(guess));
        let without = drop(SolverOperation::Intersect, None);
        assert!(!with_guess.success && !without.success);
        assert_eq!(with_guess.gap, BIG_DOUBLE);
        assert_eq!(without.gap, BIG_DOUBLE);

        // Minimise from the guess: the foot, at the global solve's distance.
        let minimise = drop(SolverOperation::Minimize, Some(guess));
        assert!(minimise.success);
        let global = s
            .global_point_solve::<NoObject>(
                &k,
                None,
                &dom,
                SolverOperation::Minimize,
                p,
                xsect_tol_3d,
                None,
                SolutionRequested::All,
            )
            .unwrap();
        let nearest = global
            .as_slice()
            .iter()
            .map(|sl| sl.start.solution_value)
            .fold(f64::INFINITY, f64::min);
        assert!(
            (minimise.gap - nearest).abs() < 1e-15,
            "{} {nearest}",
            minimise.gap
        );
        assert!(
            minimise.gap > 3.3e-5 && minimise.gap < 3.4e-5,
            "{}",
            minimise.gap
        );

        // Certificate: every point of the surface is at least 3.3e-5 from `p`, so no
        // point is within the intersection tolerance. The Bezier patches' control
        // points come from the B-spline's by affine combinations with weights in
        // [0, 1] (a few ulps of coordinates under 4: under 1e-14), and the subdivision
        // midpoints add an ulp per level; the 1e-12 margin covers both.
        let patches = decompose_to_bez(&nl).unwrap();
        let bound = 3.3e-5;
        let u_breaks = [
            dom.min().x,
            2.1430395924882157,
            2.860429223096711,
            dom.max().x,
        ];
        let v_breaks = [0.0, 0.15893773335490313, 0.4332409252690698, 1.0];
        let mut count = 0;
        for (i, row) in patches.iter().enumerate() {
            for (j, patch) in row.iter().enumerate() {
                let c = patch.cpts();
                assert_eq!((c.len(), c[0].len()), (3, 2));
                let pt = |i: usize, j: usize| Point3::new(c[i][j].x, c[i][j].y, c[i][j].z);
                let net = [
                    [pt(0, 0), pt(0, 1)],
                    [pt(1, 0), pt(1, 1)],
                    [pt(2, 0), pt(2, 1)],
                ];
                // the patch is the surface's span (i, j): it interpolates its corners
                for (a, b) in [(0, 0), (0, 1), (2, 0), (2, 1)] {
                    let uv = Point2::new(u_breaks[i + a / 2], v_breaks[j + b]);
                    let corner = s.evaluate_point(&k, uv).unwrap();
                    assert!(corner.distance(net[a][b]) < 1e-14, "{i} {j} {a} {b}");
                }
                // and agrees with it at the u-midpoints of both v ends: with the corners
                // that is six points of a 3 x 2 grid, which determine a degree (2, 1)
                // patch, so the patch is the span (up to the rounding above)
                for b in 0..2 {
                    let mid = (net[0][b] + net[1][b] * 2.0 + net[2][b]) * 0.25;
                    let u_mid = 0.5 * (u_breaks[i] + u_breaks[i + 1]);
                    let on_span = s
                        .evaluate_point(&k, Point2::new(u_mid, v_breaks[j + b]))
                        .unwrap();
                    assert!(on_span.distance(mid) < 1e-14, "{i} {j} mid {b}");
                }
                assert_eq!(
                    bezier21_distance_at_least(net, p, bound, 1e-12, 1_000_000),
                    Some(bound)
                );
                count += 1;
            }
        }
        assert_eq!(count, 9);
        assert!(bound > xsect_tol_3d);
    }

    fn wr57_double_root_patch_u(u_min: f64, u_max: f64) -> Surface {
        use crate::nurbs::math::CPoint;

        // S(u, v) = v * (1, 16 * (s - 0.25) * (s - 0.75), 0), s = (u - u_min) / (u_max - u_min):
        // singular along v = 0, with exact +X non-singular tangents at s = 0.25 and s = 0.75
        // and symmetric sample dot products at ii = 2 (2/9) and ii = 7 (7/9).
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 3.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, -5.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 3.0, 0.0, NOW),
            ],
        ];
        let u_knots = [u_min, u_min, u_min, u_max, u_max, u_max];
        let v_knots = [0.0, 0.0, 1.0, 1.0];
        Surface::from(
            BSplineSurface::from_data(2, 1, 2, 1, 5, 3, &net, &u_knots, &v_knots).unwrap(),
        )
    }

    fn wr57_double_root_patch_v(v_min: f64, v_max: f64) -> Surface {
        use crate::nurbs::math::CPoint;

        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 0.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 3.0, 0.0, NOW),
                CPoint::new(1.0, -5.0, 0.0, NOW),
                CPoint::new(1.0, 3.0, 0.0, NOW),
            ],
        ];
        let u_knots = [0.0, 0.0, 1.0, 1.0];
        let v_knots = [v_min, v_min, v_min, v_max, v_max, v_max];
        Surface::from(
            BSplineSurface::from_data(1, 2, 1, 2, 3, 5, &net, &u_knots, &v_knots).unwrap(),
        )
    }

    /// WR-57 (#2209): on a sphere reparameterized to `[0, 360]` or `[0, 2 * PI]` in `u`,
    /// the south-pole seam tie-break (`ii = 0` vs `ii = 9` for `+X`) compares the sampled
    /// parameters with `dS`, so `input_s = 5.0` and `input_s = 0.8` keep `u = 0.0`
    /// (upstream compares the `[0, 1]` fractions and flips them to `360.0` and `2 * PI`).
    #[test]
    fn wr57_sphere_pole_seam_tiebreak_on_non_unit_and_unit_domains() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::PI;
        use crate::surface::sphere::Sphere;

        let k = Kernel::default();
        let sphere = Sphere::create_canonical(&k, &Axis2Placement::default(), 1.0).unwrap();

        // Native `[0, 1]` singular domain: the seam side nearest the input.
        let unit_surf = Surface::from(sphere.clone());
        assert_eq!(
            unit_surf
                .natural_uv_domain_with_nurb(&k)
                .unwrap()
                .u_interval(),
            Extent1d::from_min_max(0.0, 1.0)
        );
        for input_s in [-2.0, 0.0, 0.1, 0.49, 0.51, 0.9, 1.0, 5.0] {
            let r = unit_surf
                .find_degen_param_for_direction(
                    &k,
                    Point2::new(input_s, 0.0),
                    Vec3::X,
                    true,
                    SurfParamType::U,
                    1e-9,
                )
                .unwrap();
            assert!(r.converged);
            let expected = if input_s < 0.5 { 0.0 } else { 1.0 };
            assert!((r.uv.x - expected).abs() < 1e-9, "{input_s} {r:?}");
        }

        // `[0, 360]` angular domain with `input_s = 5.0`: `5.0` is `5.0` from `0.0` vs
        // `355.0` from `360.0` (upstream: `|1.0 - 5.0| = 4.0 < |0.0 - 5.0| = 5.0`).
        let mut sphere_deg = sphere.clone();
        sphere_deg
            .reparameterize(&k, &Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0))
            .unwrap();
        let surf_deg = Surface::from(sphere_deg);
        let r_deg = surf_deg
            .find_degen_param_for_direction(
                &k,
                Point2::new(5.0, 0.0),
                Vec3::X,
                true,
                SurfParamType::U,
                1e-9,
            )
            .unwrap();
        assert!(r_deg.converged);
        assert!(r_deg.uv.x.abs() < 1e-9, "{r_deg:?}");

        // `[0, 2 * PI]` angular domain with `input_s = 0.8` rad (`0.8` from `0.0` vs
        // `2 * PI - 0.8` from `2 * PI`; upstream: `|1.0 - 0.8| = 0.2 < |0.0 - 0.8| = 0.8`).
        let mut sphere_rad = sphere;
        sphere_rad
            .reparameterize(&k, &Extent2d::from_bounds(0.0, 0.0, 2.0 * PI, 1.0))
            .unwrap();
        let surf_rad = Surface::from(sphere_rad);
        let r_rad = surf_rad
            .find_degen_param_for_direction(
                &k,
                Point2::new(0.8, 0.0),
                Vec3::X,
                true,
                SurfParamType::U,
                1e-9,
            )
            .unwrap();
        assert!(r_rad.converged);
        assert!(r_rad.uv.x.abs() < 1e-9, "{r_rad:?}");
    }

    /// WR-57 (#2209): on B-spline degenerate patches with interior double solutions on
    /// `[10, 20]` and `[-20, -10]` (for both `SurfParamType::U` and `SurfParamType::V`),
    /// the tie-break chooses the sampled parameter closer to `dS` (upstream chooses the
    /// sample fraction closer in `[0, 1]`: `17.5`, `17.5`, `-17.5` and `17.5` below).
    #[test]
    fn wr57_nurbs_degenerate_patch_shifted_domains_and_both_singular_directions() {
        let k = Kernel::default();
        let solve = |s: &Surface, uv: Point2, dir: Vec3, from_pole: bool, sdir| {
            s.find_degen_param_for_direction(&k, uv, dir, from_pole, sdir, 1e-9)
                .unwrap()
        };

        // Positive shifted `U` domain `[10, 20]`, interior roots at `12.5` and `17.5`.
        let pos_u = wr57_double_root_patch_u(10.0, 20.0);
        let r = solve(
            &pos_u,
            Point2::new(12.0, 0.0),
            Vec3::X,
            true,
            SurfParamType::U,
        );
        assert!(r.converged);
        assert!((r.uv.x - 12.5).abs() < 1e-9);

        // Inbound direction (`dir_from_pole = false` with `-X`) exercises the negated
        // direction branch with the same tie-break.
        let r = solve(
            &pos_u,
            Point2::new(12.0, 0.0),
            -Vec3::X,
            false,
            SurfParamType::U,
        );
        assert!(r.converged);
        assert!((r.uv.x - 12.5).abs() < 1e-9);

        // When `input_s = 18.0` is genuinely near `17.5`, `17.5`.
        let r = solve(
            &pos_u,
            Point2::new(18.0, 0.0),
            Vec3::X,
            true,
            SurfParamType::U,
        );
        assert!(r.converged);
        assert!((r.uv.x - 17.5).abs() < 1e-9);

        // Negative shifted `U` domain `[-20, -10]`, interior roots at `-17.5` and `-12.5`:
        // at `input_s = -12.0`, `7/9` (`-12.5`; upstream keeps `2/9` because `-12.0 < 0.5`).
        let neg_u = wr57_double_root_patch_u(-20.0, -10.0);
        let r = solve(
            &neg_u,
            Point2::new(-12.0, 0.0),
            Vec3::X,
            true,
            SurfParamType::U,
        );
        assert!(r.converged);
        assert!((r.uv.x + 12.5).abs() < 1e-9);

        // `SurfParamType::V` on `[0, 1] x [10, 20]`, interior roots at `v = 12.5` and `17.5`.
        let pos_v = wr57_double_root_patch_v(10.0, 20.0);
        let r = solve(
            &pos_v,
            Point2::new(0.0, 12.0),
            Vec3::X,
            true,
            SurfParamType::V,
        );
        assert!(r.converged);
        assert!((r.uv.y - 12.5).abs() < 1e-9);

        // `[0, 1]` singular `U` domain: the root on the input's side.
        let unit_u = wr57_double_root_patch_u(0.0, 1.0);
        for input_s in [-2.0, 0.0, 0.2, 0.49, 0.51, 0.8, 1.0, 5.0] {
            let r = solve(
                &unit_u,
                Point2::new(input_s, 0.0),
                Vec3::X,
                true,
                SurfParamType::U,
            );
            assert!(r.converged);
            let expected = if input_s < 0.5 { 0.25 } else { 0.75 };
            assert!((r.uv.x - expected).abs() < 1e-9, "{input_s} {r:?}");
        }
    }

    /// Goldens `surface.surface_p7` gen0435's surface: degree 1 in `u`, its first control
    /// row one point; with its `u` knots and `v_max`.
    fn wr57_gen0435_surface() -> (Surface, [f64; 6], f64) {
        use crate::nurbs::b_spline_surface::BSplineSurfaceForm;
        use crate::nurbs::math::CPoint;

        let row = |pts: [[f64; 3]; 5]| -> Vec<CPoint> {
            pts.iter()
                .map(|p| CPoint::new(p[0], p[1], p[2], NOW))
                .collect()
        };
        let apex = [-1.0, 2.0, -0.42762430077910596];
        let net = vec![
            row([apex; 5]),
            row([
                [0.8738399672861462, -0.1510673462795813, 0.08069159132641086],
                [0.9955225473139466, 0.8179111377519757, 0.09316127625739742],
                [
                    1.1855740800365888,
                    2.0289789047176336,
                    -0.024571212509314846,
                ],
                [0.9112063435757395, 3.07697621860427, -0.2954704463402183],
                [1.1499146183418412, 3.8074327151708607, -0.0919756876720027],
            ]),
            row([
                [
                    2.024971807131176,
                    -0.050149056834845024,
                    0.18932201154263176,
                ],
                [1.9615761832766014, 0.9341773729782138, 0.26049682361654586],
                [2.197490683170156, 1.9116684401463968, 0.09319886307041407],
                [2.1975640559333542, 2.9841928879636317, -0.2419945783159688],
                [2.1545771893058223, 3.927938197137191, 0.29213736310073635],
            ]),
            row([
                [2.8364304364683575, 0.1866403391078159, 0.24545945198203217],
                [2.902087042066616, 1.1544412869142817, -0.3290366735256661],
                [3.1338647757747866, 1.8893554917288837, 0.21583864191961022],
                [3.122212155322879, 3.0905268397911705, -0.0577996414565985],
                [2.980910454495871, 4.193695387966584, 0.17962351804190546],
            ]),
        ];
        let u_knots = [
            1.715616006893217,
            1.715616006893217,
            1.8355757863944349,
            1.8428010635514407,
            2.5658414227962067,
            2.5658414227962067,
        ];
        let (v0, v1) = (1.3850930582803622, 2.7106658347953982);
        let v_knots = [v0, v0, v0, v0, 1.8553827458277017, v1, v1, v1, v1];
        let mut bs = BSplineSurface::from_data(3, 4, 1, 3, 5, 8, &net, &u_knots, &v_knots).unwrap();
        bs.set_b_spline_surface_form(BSplineSurfaceForm::HelicalSweep);
        let s = Surface::from(bs);
        (s, u_knots, v1)
    }

    /// WR-57 (goldens `surface.surface_p7` gen0435): the surface is degree 1 in `u` and
    /// its first control row is one point, so on the first `u` span
    /// `S_v(u, v_max) = a(u) * S_v^row1(v_max)` with `a(u) > 0` for `u > u_min`: the unit
    /// tangent there is exactly `unit(P[1][4] - P[1][3])`, and every `u` of the span
    /// aligns equally with `dir`. The input's `u`, 1.6e-7 above `u_min`, is the
    /// near-best guess; so close to the collapsed corner its Newton solve does not
    /// converge, and the second solve starts at the best sample, sample 0 (the first of
    /// the equal samples), and converges there. Started at `s_ivl.evaluate(0) = u_min`
    /// instead, where `a = 0` and the tangent is undefined, it fails (`SM_ERR`);
    /// upstream's fraction tie-break lands at `u = 1.8101`, the far end of the plateau.
    #[test]
    fn wr57_newton_starts_at_the_sample_not_the_collapsed_corner() {
        let (s, u_knots, v1) = wr57_gen0435_surface();
        let k = Kernel::default();

        let uv = Point2::new(1.7156161692711094, v1);
        let dir = Vec3::new(0.9109237931558096, -0.11434982158434526, 0.6569538269953288);
        let r = s
            .find_degen_param_for_direction(&k, uv, dir, false, SurfParamType::U, 1e-9)
            .unwrap();
        assert!(r.converged, "{r:?}");
        assert_eq!(r.uv.y, v1);

        // on the first span, strictly inside it (not the collapsed corner)
        let u_min = u_knots[0];
        let span_end = u_knots[2];
        assert!(r.uv.x > u_min && r.uv.x < span_end, "{r:?}");

        // at the best sample, sample 0 of the pulled-in sample domain
        let sample0 = u_min + 0.025 * (u_knots[5] - u_min);
        assert!(
            (r.uv.x - sample0).abs() < 1e-4,
            "{r:?} vs sample 0 at {sample0}"
        );

        // and aligned exactly as the plateau's closed form
        let p13 = Vec3::new(0.9112063435757395, 3.07697621860427, -0.2954704463402183);
        let p14 = Vec3::new(1.1499146183418412, 3.8074327151708607, -0.0919756876720027);
        let want = (p14 - p13).unitize().unwrap().dot(dir.unitize().unwrap());
        let m = s
            .evaluate(&k, r.uv, 1, 1, flags(Side::Left, Side::Left, true))
            .unwrap();
        let got = at(&m, 0, 1)
            .unwrap()
            .unitize()
            .unwrap()
            .dot(dir.unitize().unwrap());
        assert!(
            (got - want).abs() < 1e-12,
            "alignment {got} vs closed form {want}"
        );
    }

    /// WR-57 (#17856 r2): at gen0435's collapsed corner (`u_min`, where the first
    /// control row is one point) the derivative across the singular direction is zero,
    /// so its certified error is not below its length and the slopes have no bound:
    /// the charges are then infinite, and no sign of `F` or `F'` is proven there, where
    /// a zero charge would let the raw float signs decide. Inside the span they are
    /// bounded.
    #[test]
    fn wr57_an_unbounded_charge_proves_no_sign() {
        let (s, u_knots, v1) = wr57_gen0435_surface();
        let k = Kernel::default();
        let eval = certified_alignment_evaluator(&k, &s)
            .unwrap()
            .expect("a certified evaluator");
        let uv = Point2::new(1.7156161692711094, v1);
        let dir = Vec3::new(0.9109237931558096, -0.11434982158434526, 0.6569538269953288)
            .unitize()
            .unwrap();
        let u_min = u_knots[0];
        assert_eq!(
            alignment_slopes(&eval, uv, dir, SurfParamType::U, u_min),
            None
        );
        let kept = KeptSlopes::default();
        let (cf, cfp, curvature) = charges_or_unproven(
            Some(&eval),
            &kept,
            uv,
            dir,
            SurfParamType::U,
            u_min,
            0.25,
            -0.5,
        );
        assert!(
            cf == f64::INFINITY && cfp == f64::INFINITY && curvature == f64::INFINITY,
            "{cf} {cfp} {curvature}"
        );
        // (neither sign of a finite `F` is proven against it)
        let signed = |f: f64| f > cf || f < -cf;
        assert!(!signed(0.25) && !signed(-0.25));
        let inside = alignment_slopes(&eval, uv, dir, SurfParamType::U, 1.78)
            .expect("bounded inside the span");
        assert!(
            inside.f_error.is_finite() && inside.f_error < 1e-6,
            "{inside:?}"
        );
        let (cf, _, _) = charges_or_unproven(
            Some(&eval),
            &kept,
            uv,
            dir,
            SurfParamType::U,
            1.78,
            inside.f,
            0.0,
        );
        assert!(cf.is_finite(), "{cf}");
        // (the search keeps the slopes it evaluated, not the failed ones, and a kept
        // parameter asked about again, with another `f`/`f_prime`, charges exactly what
        // a fresh evaluation does)
        assert_eq!(kept.borrow().as_slice(), &[(1.78f64.to_bits(), inside)]);
        for (f, f_prime) in [(inside.f, 0.0), (0.5, -2.0), (-1.0e-3, 3.0)] {
            let again = charges_or_unproven(
                Some(&eval),
                &kept,
                uv,
                dir,
                SurfParamType::U,
                1.78,
                f,
                f_prime,
            );
            let fresh = charges_or_unproven(
                Some(&eval),
                &KeptSlopes::default(),
                uv,
                dir,
                SurfParamType::U,
                1.78,
                f,
                f_prime,
            );
            assert_eq!(again, fresh);
            assert_eq!(Some(again), slope_charges(&inside, f, f_prime));
        }
        assert_eq!(kept.borrow().len(), 1);
        // (a kind without a certified evaluator proves no slope sign, and keeps the
        // solve's own curvature for its stationary test)
        assert_eq!(
            charges_or_unproven(None, &kept, uv, dir, SurfParamType::U, u_min, 0.25, -0.5),
            (f64::INFINITY, 0.0, f64::INFINITY)
        );
    }

    /// WR-57 (goldens `topology.brep_mirror` mat0076, which hung): on gen0435's plateau
    /// (the first `u` span, where every `u` aligns equally with `dir`, see above) an input
    /// inside the span is itself an answer, and it is kept: it is the near-best guess
    /// nearest the input, and its Newton solve stops at once (`F = 0`). Started at the
    /// nearest sample instead (sample 0), the solve stops there and returns it, 0.04
    /// away; a drop curve inverting points near such a pole then jumps at every step.
    #[test]
    fn wr57_plateau_keeps_the_input_parameter() {
        let (s, u_knots, v1) = wr57_gen0435_surface();
        let k = Kernel::default();
        let dir = Vec3::new(0.9109237931558096, -0.11434982158434526, 0.6569538269953288);
        let u_in = 1.78;
        assert!(u_knots[0] < u_in && u_in < u_knots[2]);
        let r = s
            .find_degen_param_for_direction(
                &k,
                Point2::new(u_in, v1),
                dir,
                false,
                SurfParamType::U,
                1e-9,
            )
            .unwrap();
        assert!(r.converged, "{r:?}");
        assert_eq!(r.uv, Point2::new(u_in, v1));
    }

    /// A goldens case's B-spline surface, as the `surface.surface_p7` runner builds it.
    fn wr57_case_surface(
        p: usize,
        q: usize,
        u: &[f64],
        v: &[f64],
        form: u64,
        net: &[&[[f64; 4]]],
    ) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurfaceForm;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;

        let net = net
            .iter()
            .map(|r| {
                r.iter()
                    .map(|&[x, y, z, w]| CPoint::new(x, y, z, w))
                    .collect()
            })
            .collect();
        let nl = NlSurface::new(net, p, q, u.to_vec(), v.to_vec()).unwrap();
        let mut bs = BSplineSurface::from_nurb(nl, false);
        bs.set_b_spline_surface_form(BSplineSurfaceForm::from_code(form).unwrap());
        Surface::from(bs)
    }

    /// Goldens `surface.surface_p7` gen0114's surface (a rational-form cubic by quadratic
    /// B-spline, one interior `v` knot).
    fn wr57_gen0114_surface() -> Surface {
        use crate::nurbs::math::NOW;
        wr57_case_surface(
            3,
            2,
            &[
                -0.32446101115588677,
                -0.32446101115588677,
                -0.32446101115588677,
                -0.32446101115588677,
                0.2991082956226988,
                1.1334521839603298,
                1.1334521839603298,
                1.1334521839603298,
                1.1334521839603298,
            ],
            &[
                1.5665666640091418,
                1.5665666640091418,
                1.5665666640091418,
                2.0193823295327666,
                2.234324184886897,
                2.234324184886897,
                2.234324184886897,
            ],
            9,
            &[
                &[
                    [-1.0, 1.5, -0.15153150430064888, NOW],
                    [-1.0, 1.5, -0.15153150430064888, NOW],
                    [-1.0, 1.5, -0.15153150430064888, NOW],
                    [-1.0, 1.5, -0.15153150430064888, NOW],
                ],
                &[
                    [
                        0.9346349187538413,
                        -0.16025675335582035,
                        0.012554679830505372,
                        NOW,
                    ],
                    [
                        1.0238249645276218,
                        0.9670835588172848,
                        0.005199989479247688,
                        NOW,
                    ],
                    [
                        0.8836590819881716,
                        2.1718040264713885,
                        -0.03605789282354702,
                        NOW,
                    ],
                    [
                        0.8100680734850909,
                        3.029914419263989,
                        -0.028590026806983578,
                        NOW,
                    ],
                ],
                &[
                    [
                        2.0812083164083437,
                        0.1042449000603431,
                        0.033454506579291415,
                        NOW,
                    ],
                    [
                        1.8334092351486402,
                        0.8783196404547143,
                        0.020330173697674918,
                        NOW,
                    ],
                    [
                        1.8076124761268801,
                        1.8538152956620184,
                        0.0031217807615215266,
                        NOW,
                    ],
                    [
                        2.0575036852100275,
                        2.816172550559675,
                        -0.025997700295699783,
                        NOW,
                    ],
                ],
                &[
                    [
                        3.0775493249815398,
                        0.11542964057817956,
                        0.021762582745271528,
                        NOW,
                    ],
                    [
                        2.875510225870819,
                        0.9480442638540545,
                        0.03428871973876774,
                        NOW,
                    ],
                    [
                        3.1091781655812785,
                        2.000990310795575,
                        -0.0029049977583734763,
                        NOW,
                    ],
                    [
                        3.1869893078338136,
                        3.0868308232625754,
                        -0.02606005035151585,
                        NOW,
                    ],
                ],
                &[
                    [
                        3.833969286001174,
                        -0.10744550913698117,
                        0.028138706867984385,
                        NOW,
                    ],
                    [
                        3.9699382649146298,
                        0.8642542486265794,
                        0.00959694707569341,
                        NOW,
                    ],
                    [
                        3.8066465977473203,
                        2.18659814041234,
                        0.008803661549190146,
                        NOW,
                    ],
                    [
                        3.8253178134416728,
                        3.106907113681807,
                        0.005208593101187217,
                        NOW,
                    ],
                ],
            ],
        )
    }

    /// Goldens `surface.surface_p7` gen2955's surface (a rational bilinear B-spline with
    /// interior `u` knots `-1.1772...` and `0.8548...`).
    fn wr57_gen2955_surface() -> Surface {
        wr57_case_surface(
            1,
            1,
            &[
                -1.3254852418418386,
                -1.3254852418418386,
                -1.1772239791907688,
                0.8548968118086484,
                1.2523941973855002,
                1.2523941973855002,
            ],
            &[
                -1.9302366276332217,
                -1.9302366276332217,
                -0.9989840508755348,
                -0.710211746252218,
                -0.710211746252218,
            ],
            5,
            &[
                &[
                    [
                        -0.09108594431728984,
                        0.06726425996230058,
                        0.16225047069519544,
                        0.8340679260142728,
                    ],
                    [
                        0.06133422022949313,
                        1.0134173456873652,
                        -0.24296016511994936,
                        0.95422890056938,
                    ],
                    [
                        0.2603032360049141,
                        2.5775692505482084,
                        0.5121972867283143,
                        1.4040164287307144,
                    ],
                ],
                &[
                    [
                        0.6200578072999983,
                        -0.10201901237298894,
                        -0.13757287286090655,
                        0.5406586822956583,
                    ],
                    [
                        1.0082264814718493,
                        1.1557172242872473,
                        0.1218822067575605,
                        1.0910707075668147,
                    ],
                    [
                        0.751450364198601,
                        1.8304748531708714,
                        -0.03805609219977589,
                        0.8957020799968565,
                    ],
                ],
                &[
                    [
                        1.4062620044990386,
                        -0.09905531410179921,
                        0.4796068860144954,
                        0.7769848544707163,
                    ],
                    [
                        2.7460132132740718,
                        1.4894323679796777,
                        0.5851191049049435,
                        1.2589830227175194,
                    ],
                    [
                        3.919588399952234,
                        4.1750810012155535,
                        -0.5531962886367542,
                        1.9432684479346973,
                    ],
                ],
                &[
                    [
                        2.8689316792848185,
                        0.17165325862213687,
                        0.06399826410260992,
                        0.9304502894968791,
                    ],
                    [
                        2.472750767626506,
                        0.8512967598430061,
                        -0.19474881121283197,
                        0.8622581664330136,
                    ],
                    [
                        2.047024856382304,
                        1.3449767471260274,
                        0.43988409891353214,
                        0.725936352123764,
                    ],
                ],
            ],
        )
    }

    /// Goldens `surface.surface_p8` gen1302's surface (quadratic by linear, one interior
    /// `v` knot).
    fn wr57_gen1302_surface() -> Surface {
        wr57_case_surface(
            2,
            1,
            &[0.0, 0.0, 0.0, 0.7143527121849615, 1.0, 1.0, 1.0],
            &[
                1.159185021476047,
                1.159185021476047,
                1.5099273821736103,
                1.7333678245508755,
                1.7333678245508755,
            ],
            11,
            &[
                &[
                    [
                        -0.8612502506812623,
                        0.8612502506812623,
                        -0.12836797026688865,
                        0.8612502506812623,
                    ],
                    [
                        -1.5376146985135923,
                        1.5376146985135923,
                        -0.22917900777920558,
                        1.5376146985135923,
                    ],
                    [
                        -1.4081314819461375,
                        1.4081314819461375,
                        -0.209879741763034,
                        1.4081314819461375,
                    ],
                ],
                &[
                    [
                        0.9979531669974242,
                        0.09742283061658573,
                        0.5131219845229927,
                        1.0000729935941015,
                    ],
                    [
                        1.930745120925356,
                        2.0541013571046043,
                        -1.0317456419409419,
                        1.9244394871371076,
                    ],
                    [
                        0.7006180286316215,
                        1.2451744976234154,
                        -0.2787446425607277,
                        0.6549898423317401,
                    ],
                ],
                &[
                    [
                        3.149842520029806,
                        0.01731749982166718,
                        -0.6897879702289559,
                        1.4981100716204439,
                    ],
                    [
                        2.759176262730861,
                        1.03424316466755,
                        -0.6846977999648701,
                        1.2749933569554919,
                    ],
                    [
                        2.6604684019985565,
                        2.6110123593274297,
                        -0.1930400616016503,
                        1.432138762628583,
                    ],
                ],
                &[
                    [
                        5.869446702653353,
                        0.3293333771083319,
                        0.42408325412134745,
                        1.9768590222912008,
                    ],
                    [
                        3.6669679987890214,
                        1.4163398036805488,
                        0.26323783346197394,
                        1.2684675977219309,
                    ],
                    [
                        4.234343046110121,
                        2.981131594310747,
                        -0.7840684941738906,
                        1.4443778991125038,
                    ],
                ],
            ],
        )
    }

    /// The alignment `unit(w) . unit(dir)` that `FindDegenParamForDirection` maximises,
    /// `w` the derivative across the singular direction at `uv`.
    fn wr57_alignment(s: &Surface, k: &Kernel, uv: Point2, dir: Vec3, sd: SurfParamType) -> f64 {
        let (_, su, sv) = s.evaluate_1st_derivatives(k, uv, false, false).unwrap();
        let w = if sd == SurfParamType::U { sv } else { su };
        w.unitize().unwrap().dot(dir.unitize().unwrap())
    }

    /// WR-57 (goldens `surface.surface_p7` gen0114): the alignment is largest at the
    /// interval's start, `v_min`, where it falls inward (`F = A'(v_min) = -0.269`); the
    /// Newton solve from the best sample ends at an interior root of `F` with `F' > 0`, a
    /// minimum of the alignment, which upstream returns as converged. The answer is the
    /// end, a maximum of `A` on the closed interval.
    #[test]
    fn wr57_an_end_maximum_replaces_an_interior_minimum() {
        let s = wr57_gen0114_surface();
        let k = Kernel::default();
        let uv = Point2::new(1.1334521839603298, 2.0888639673485128);
        let dir = Vec3::new(
            -0.5651479095496454,
            0.26960174577835194,
            -0.8706275464533069,
        );
        let r = s
            .find_degen_param_for_direction(&k, uv, dir, true, SurfParamType::V, 1e-9)
            .unwrap();
        assert!(r.converged, "{r:?}");
        let v_min = 1.5665666640091418;
        assert_eq!(r.uv.y, v_min, "{r:?}");
        // the alignment falls inward from the end: the end is a maximum (the input `u`
        // is the domain's maximum and the search is from the pole, so it aligns with
        // `-dir`)
        let a = |v: f64| wr57_alignment(&s, &k, Point2::new(uv.x, v), -dir, SurfParamType::V);
        assert!(
            a(v_min) > a(v_min + 1e-6),
            "{} vs {}",
            a(v_min),
            a(v_min + 1e-6)
        );
    }

    /// WR-57 (goldens `surface.surface_p7` gen2955): the surface is bilinear, so the
    /// alignment's slope `F = A'` jumps at the `u` knot `0.8548968118086484`, from `+`
    /// on its left to `-` on its right: a kink maximum where `F` has no root. The solve's
    /// bisection stops beside the knot with `|F|` about 0.1; upstream returns that stop
    /// as converged. The answer is the knot itself.
    #[test]
    fn wr57_a_kink_maximum_is_the_knot() {
        let s = wr57_gen2955_surface();
        let k = Kernel::default();
        let uv = Point2::new(-1.3254828514677233, -1.9302366276332217);
        let dir = Vec3::new(0.8875674152136386, 0.5623161016560287, 0.008156115300685718);
        let r = s
            .find_degen_param_for_direction(&k, uv, dir, true, SurfParamType::U, 1e-9)
            .unwrap();
        assert!(r.converged, "{r:?}");
        let knot = 0.8548968118086484;
        assert_eq!(r.uv.x, knot, "{r:?}");
        // a strict maximum: the alignment falls on both sides
        let a = |u: f64| wr57_alignment(&s, &k, Point2::new(u, uv.y), dir, SurfParamType::U);
        assert!(a(knot) > a(knot - 1e-6) && a(knot) > a(knot + 1e-6));
    }

    /// WR-57 (goldens `surface.surface_p8` gen1302, the arguments its
    /// `InvertPointNearSingularity` passes): from the input `v = 1.3623` the solve
    /// reaches a strict local maximum at `v = 1.4461` (`F' = -1.53`), aligned 0.97669;
    /// the sample at `v = 1.6435` is aligned better, so that maximum is not the largest.
    /// The answer is the maximum the best sample's solve reaches, `v = 1.6452`, aligned
    /// 0.98359.
    #[test]
    fn wr57_a_maximum_below_the_best_sample_is_not_kept() {
        let s = wr57_gen1302_surface();
        let k = Kernel::default();
        let uv = Point2::new(0.0, 1.3623429996570933);
        let dir = Vec3::new(
            0.0830790268399677,
            0.011803425127355327,
            0.0008823108237226707,
        );
        let r = s
            .find_degen_param_for_direction(&k, uv, dir, true, SurfParamType::V, 1e-4)
            .unwrap();
        assert!(r.converged, "{r:?}");
        assert!((r.uv.y - 1.6452).abs() < 1e-3, "{r:?}");
        let a = |v: f64| wr57_alignment(&s, &k, Point2::new(0.0, v), dir, SurfParamType::V);
        // better aligned than the input's maximum, and itself a maximum
        assert!(a(r.uv.y) > a(1.4460943352873443) + 1e-3, "{}", a(r.uv.y));
        assert!(a(r.uv.y) >= a(r.uv.y - 1e-6) && a(r.uv.y) >= a(r.uv.y + 1e-6));
    }

    /// The global solve failures keep the operation, status, kind and entity of the bare
    /// `Upstream` statuses they replace (a sample).
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::SurfaceFailure;
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 3] = [
            (
                OP_SOLVE,
                SurfaceFailure::SurfaceCacheHasNoTree,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                OP_SEAM,
                SurfaceFailure::AtPole,
                crate::error::SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                OP_DEGEN,
                SurfaceFailure::NoTangentTowardDirection,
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

    /// A cache that could not be built keeps the failure that stopped it as its cause. A
    /// port failure is kept too, and makes the answer a port failure, not a status answer.
    #[test]
    fn a_cache_failure_chains_its_cause_including_a_port_failure() {
        use crate::error::surface::SurfaceFailure;
        let inner = SolidError::sm_err("surface::inner");
        let e = chained(
            OP_SOLVE,
            SurfaceFailure::SurfaceCacheNotBuilt,
            inner.clone(),
        );
        assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.cause(), Some(&inner));
        assert!(e.is_status_answer());
        let port = SolidError::port_invariant("surface::inner", "x");
        let e = chained(OP_SOLVE, SurfaceFailure::SurfaceCacheNotBuilt, port.clone());
        assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.cause(), Some(&port));
        assert!(!e.is_status_answer());
        assert!(e.is_port_failure());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
