
    use super::*;
    use crate::nurbs::b_spline_surface::LocationType;

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    #[test]
    fn ssi_derivative_request_counts() {
        use std::cell::Cell;
        let k = Kernel::default();
        let s0 = plane();
        let s1 = Surface::from(Plane::from_normal(Point3::new(0.0, 0.0, 3.0), Vec3::Z));
        let mut results = Vec::new();
        for order in [2, 1] {
            let counts = Cell::new([0; 3]);
            let mut evaluator = SsiNormalizeEnfo::new(&k, &s0, &s1, 1e-12, Vec3::X, 0.0);
            evaluator.request_order = order;
            evaluator.request_sink = Some(&counts);
            let mut f = [0.0; 4];
            let mut jac = Matrix::new(4, 4);
            evaluator
                .evaluate(&[0.3, 0.4, 0.6, 0.7], &mut f, Some(&mut jac))
                .unwrap();
            assert_eq!(counts.get()[order], 18);
            assert_eq!(counts.get().iter().sum::<usize>(), 18);
            eprintln!(
                "SSI order={order}: surface derivative requests={:?}",
                counts.get()
            );
            let mut bits = f.map(f64::to_bits).to_vec();
            for row in 0..4 {
                for col in 0..4 {
                    bits.push(jac.at(row, col).unwrap().to_bits());
                }
            }
            results.push(bits);
        }
        assert_eq!(results[0], results[1]);
    }

    #[test]
    fn plane_step_inversion_uses_the_plane_overrides() {
        // GlobalPointSolve finds the point, then the plane's own (virtual) IsSingularity
        // and IsClosed answer FALSE instead of reaching the unported base bodies
        let s = plane();
        let k = Kernel::default();
        let dom = Extent2d::from_points(Point2::new(-2.0, -2.0), Point2::new(2.0, 2.0));
        let p = s.evaluate_point(&k, Point2::new(0.25, 0.5)).unwrap();
        let (uv, loc) = s.step_inversion(&k, &dom, p, 1e-6, None).unwrap();
        assert!((uv.x - 0.25).abs() < 1e-9 && (uv.y - 0.5).abs() < 1e-9);
        assert_eq!(loc, LocationType::Interior);
    }

    #[test]
    fn plane_normal_through_the_evaluator() {
        let k = &Kernel::default();
        let s = plane();
        let mut e = SurfaceEval::with_uv(k, Some(&s), 0.3, 0.2);
        let n = e.normal(k).unwrap();
        assert!((n.z.abs() - 1.0).abs() < 1e-12 && n.x.abs() < 1e-12);
    }

    #[test]
    fn point_on_the_normal_of_a_plane() {
        let k = &Kernel::default();
        let s = plane();
        let uv = Point2::new(0.3, 0.2);
        let on = s.evaluate_point(k, uv).unwrap();
        let n = s.evaluate_normal(k, uv, Side::Left, Side::Left).unwrap();
        let r = is_point_on_normal(k, &s, None, uv, on + n * 5.0, None, 1e-6).unwrap();
        assert!(r.good_point);
        assert!((r.drop_to_surf - 5.0).abs() < 1e-12);
        let off = is_point_on_normal(
            k,
            &s,
            None,
            uv,
            on + n * 5.0 + Vec3::new(1.0, 0.0, 0.0),
            None,
            1e-6,
        )
        .unwrap();
        assert!(!off.good_point);
        assert_eq!(off.reason, NormalTestReason::NotWithinTolerance);
        assert!(pass_sp_convergence_test(k, &s, uv, on + n, 1e-6).unwrap());
    }

    #[test]
    fn a_line_through_a_plane_crosses_it() {
        let k = &Kernel::default();
        let s = plane();
        let c = Curve::from(Line::from_points(
            Vec3::new(0.1, 0.2, -1.0),
            Vec3::new(0.1, 0.2, 1.0),
            3,
        ));
        let uv = Point2::new(0.1, 0.2);
        let dom = s.natural_uv_domain_if_built();
        let r = classify_curve_surface_xsect_point(
            k,
            &s,
            &dom,
            &c,
            &Extent1d::from_min_max(0.0, 1.0),
            uv,
            0.5,
        )
        .unwrap();
        assert_eq!(r.point_type, TsectCurveType::Crossing);
        assert!(!r.found_guess);
    }

    /// `seam` and `curve` agree at 65 parameters across the seam's interval, to 1e-12 of
    /// the seam's size: one curve, parameter for parameter.
    fn same_curve(k: &Kernel, seam: &CrvOnSurf, curve: &Curve) {
        let ivl = seam.natural_interval();
        let (a, z) = (
            seam.evaluate_point(k, ivl.min()).unwrap(),
            seam.evaluate_point(k, ivl.max()).unwrap(),
        );
        let size = 1.0 + (z - a).length() + a.length();
        for i in 0..=64 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 64.0;
            let d =
                (seam.evaluate_point(k, t).unwrap() - curve.evaluate_point(k, t).unwrap()).length();
            assert!(d <= 1e-12 * size, "t {t}: {d}");
        }
    }

    /// tangency-labs/solidcraft#11574: a native cone's or cylinder's seam runs along a
    /// ruling, a line that is the seam curve on the surface parameter for parameter,
    /// whichever NURB direction is the sweep, inside out or not, bounded or not. A
    /// sphere's and a torus's seams have none.
    #[test]
    fn a_cones_seam_is_its_ruling_as_a_line_parameter_for_parameter() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        use crate::surface::sphere::Sphere;
        use crate::surface::torus::{Torus, TorusOptions};
        let k = Kernel::default();
        let frame =
            Axis2Placement::new(Vec3::new(1.0, -2.0, 3.0), Vec3::new(0.0, 0.6, 0.8), Vec3::X);
        // (bottom radius, top radius or semi-angle, height): a cylinder, a cone, an
        // infinite cylinder and an infinite cone (a height not above 0)
        let shapes = [
            (2.0, 2.0, 3.0),
            (2.0, 0.5, 3.0),
            (2.0, 0.0, 0.0),
            (2.0, 20.0, 0.0),
        ];
        let mut lines = 0;
        for (bottom, top, height) in shapes {
            for swap_uv in [false, true] {
                for inside_out in [false, true] {
                    let cone = Cone::create_canonical(
                        &k, &frame, bottom, top, height, swap_uv, inside_out,
                    )
                    .unwrap();
                    let s = Surface::from(cone);
                    let mut seams = 0;
                    for param in [SurfParamType::U, SurfParamType::V] {
                        let Some(seam) = s.create_seam_curve(&k, param, false).unwrap() else {
                            continue;
                        };
                        seams += 1;
                        let case = format!("{bottom} {top} {height} swap {swap_uv} inside out {inside_out} {param:?}");
                        let line = s.seam_ruling(&k, param, &seam).unwrap();
                        let line = line.unwrap_or_else(|| panic!("{case}: a ruling"));
                        assert!(line.is_analytic(), "{case}: a line");
                        assert_eq!(line.natural_interval(), seam.natural_interval(), "{case}");
                        same_curve(&k, &seam, &line);
                        lines += 1;
                    }
                    assert_eq!(
                        seams, 1,
                        "{bottom} {top} {height} {swap_uv} {inside_out}: one seam, the sweep's"
                    );
                }
            }
        }
        assert_eq!(lines, 16);
        let sphere = Surface::from(Sphere::create_canonical(&k, &frame, 2.0).unwrap());
        let torus = Surface::from(
            Torus::create_canonical(&k, &frame, 3.0, 1.0, TorusOptions::default(), None).unwrap(),
        );
        for s in [&sphere, &torus] {
            for param in [SurfParamType::U, SurfParamType::V] {
                if let Some(seam) = s.create_seam_curve(&k, param, false).unwrap() {
                    assert!(
                        s.seam_ruling(&k, param, &seam).unwrap().is_none(),
                        "{param:?}: no ruling"
                    );
                }
            }
        }
    }

    #[test]
    fn a_plane_has_no_seam() {
        let k = Kernel::new(&crate::kernel::KernelOptions::default());
        assert!(plane()
            .create_seam_curve(&k, SurfParamType::U, false)
            .unwrap()
            .is_none());
    }

    #[test]
    fn normal_section_of_a_plane_is_flat() {
        let k = &Kernel::default();
        let s = plane();
        let flags = EvaluateFlags {
            u_side: Side::Left,
            v_side: Side::Left,
            only_upper_half: true,
            non_zero_tangents: true,
        };
        let m = s.evaluate(k, Point2::new(0.1, 0.1), 2, 2, flags).unwrap();
        let mut pvv = [[Vec3::UNDEF; 3]; 3];
        for (i, row) in pvv.iter_mut().enumerate() {
            for (j, slot) in row.iter_mut().enumerate() {
                if i + j <= 2 {
                    *slot = m[i][j];
                }
            }
        }
        pvv[2][2] = Vec3::new(0.0, 0.0, 1.0);
        let (tangent, curvature) =
            evaluate_normal_section(&mut pvv, Vec3::new(1.0, 1.0, 0.0)).unwrap();
        assert!(curvature.abs() < 1e-12);
        assert!((tangent.length() - 1.0).abs() < 1e-12);
    }

    /// The arch `(u, v, z(u))`, `z(u) = 2u(1 - u)`, as a B-spline over `[0, 1]^2`:
    /// quadratic in `u` (control `x` 0, 1/2, 1 and `z` 0, 1, 0), linear in `v`. Its ends
    /// `u = 0` and `u = 1` are interpolated exactly.
    fn arch() -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        let row = |x: f64, z: f64| vec![CPoint::new(x, 0.0, z, 1.0), CPoint::new(x, 1.0, z, 1.0)];
        let pw = vec![row(0.0, 0.0), row(0.5, 1.0), row(1.0, 0.0)];
        Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                2,
                1,
                5,
                3,
                &pw,
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        )
    }

    /// #20438: a target distance bounds a minimise. The arch's nearest points to
    /// `(1/2, 1/2, -10)` are `sqrt(100.25)` away (closed
    /// form: `f >= (u - 1/2)^2 + 100 + 20z = 100.25 + 39u(1 - u)` with `z = 2u(1 - u)`,
    /// equality at `v = 1/2`, `u` 0 or 1): with a target of 10
    /// (farther than the tolerance below them) nothing is reported, with 11 they are.
    /// The new solver ignored the target and reported its point.
    #[test]
    fn a_target_distance_bounds_a_minimize() {
        let k = &Kernel::default();
        let s = arch();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let test = Point3::new(0.5, 0.5, -10.0);
        let solve = |target: f64| {
            s.global_point_solve::<NoObject>(
                k,
                None,
                &dom,
                SolverOperation::Minimize,
                test,
                1e-6,
                Some(target),
                SolutionRequested::Single,
            )
            .unwrap()
        };
        assert!(solve(10.0).is_empty(), "{:?}", solve(10.0).as_slice());
        let near = solve(11.0);
        assert_eq!(near.len(), 1, "{:?}", near.as_slice());
        assert!((near.as_slice()[0].start.solution_value - 100.25_f64.sqrt()).abs() < 1e-9);
    }

    /// #20438 (review): a target distance never empties a minimise that has a point
    /// within it. On this quadratic-by-linear patch (the goldens' `matrix_0069` of
    /// `surface.surface_point_solve_p3`) the new solver's one candidate is a corner
    /// 1.85595 away (#20483), while the point at `uv = (u1, 0.715)` is nearer, about
    /// 1.83809 (evaluated here, a witness). With a target of 1.847 between them the
    /// bound dropped the corner and reported nothing; the tree solve now answers, and
    /// its point is within the target and no farther than the witness.
    #[test]
    fn a_target_distance_never_empties_a_minimize_with_a_point_within_it() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        let k = &Kernel::default();
        let (u0, u1) = (0.6180686791137355, 3.5225152313052512);
        let c = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, 1.0);
        let pw = vec![
            vec![
                c(
                    -0.17305149026657834,
                    -0.03346908101705068,
                    0.12396611893554604,
                ),
                c(0.08583970969907223, 1.0253179032590498, -0.5613949912243834),
            ],
            vec![
                c(
                    0.8044779710024103,
                    -0.17434933740555447,
                    -0.09841187988082518,
                ),
                c(1.007550194126116, 0.8615878352372972, -0.4012642745306253),
            ],
            vec![
                c(2.1396832703821573, 0.17500811210056272, 0.5199135561009172),
                c(1.8351039035975116, 0.9379205668584327, 0.14562033638753827),
            ],
        ];
        let s = Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                2,
                1,
                5,
                3,
                &pw,
                &[u0, u0, u0, u1, u1, u1],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let dom = Extent2d::from_bounds(u0, 0.0, u1, 1.0);
        let test = Point3::new(1.9758618749156707, 1.5474606483386255, 1.8929611293797999);
        let tol = 2.1396832703821572e-6;
        let target = 1.847;
        let witness = s
            .evaluate_point(k, Point2::new(u1, 0.715))
            .unwrap()
            .distance(test);
        assert!(witness < target - tol, "{witness}");
        let corner = s
            .evaluate_point(k, Point2::new(u1, 1.0))
            .unwrap()
            .distance(test);
        assert!(corner > target + tol, "{corner}");
        let check = |found: &[Solution<NoObject>], how: &str| {
            assert_eq!(found.len(), 1, "{how}: {found:?}");
            let sol = &found[0];
            let uv = Point2::new(sol.start.parameters[0], sol.start.parameters[1]);
            let d = s.evaluate_point(k, uv).unwrap().distance(test);
            assert!(
                (d - sol.start.solution_value).abs() <= tol,
                "{how}: {d} {sol:?}"
            );
            assert!(d <= witness + tol, "{how}: {d} > {witness}");
        };
        let dispatched = s
            .global_point_solve::<NoObject>(
                k,
                None,
                &dom,
                SolverOperation::Minimize,
                test,
                tol,
                Some(target),
                SolutionRequested::Single,
            )
            .unwrap();
        check(dispatched.as_slice(), "global_point_solve");
        let direct = s
            .global_point_solve_1::<NoObject>(
                k,
                &dom,
                SolverOperation::Minimize,
                test,
                tol,
                Some(target),
                SolutionRequested::Single,
                None,
            )
            .unwrap();
        check(direct.as_slice(), "global_point_solve_1");
        // a face's surface: the fallback tree solve needs no trimmed cache of the face
        // (which cannot be built without its B-rep), and leaves the surface's own cache
        // slot as it was
        let mut owned = s.clone();
        let owner = crate::geom::object::ObjectRef {
            type_code: FACE_TYPE,
            key: crate::geom::attribute::ObjectKey(42),
        };
        let _ = owned.set_owner(Some(owner));
        let on_face = owned
            .tree_solve_within_target::<NoObject>(
                k,
                &dom,
                SolverOperation::Minimize,
                test,
                tol,
                Some(target),
                SolutionRequested::Single,
                None,
            )
            .unwrap()
            .expect("the tree solve answers")
            .0;
        check(on_face.as_slice(), "the tree solve on a face's surface");
        assert_eq!(owned.owner(), Some(owner));
        assert!(!owned.has_trim_cache());

        // The bound-aware Single entry ranks the original far candidate below the
        // tree's nearer witness. It must not report a domain exclusion alongside it.
        let bounded = s
            .global_point_solve_point_test_off_bounded::<NoObject>(k, None, &dom, test, 1e-6, 1.847)
            .unwrap();
        assert!(bounded.dropped_lower_bound.is_none());
        let nearest = bounded.solutions.as_slice().first().unwrap();
        let uv = Point2::new(
            nearest.start.param(0).unwrap(),
            nearest.start.param(1).unwrap(),
        );
        let distance = s.evaluate_point(k, uv).unwrap().distance(test);
        assert!(distance <= 1.847 + 1e-6, "{distance}");
    }

    /// The arch's exact minimum from (1/2,1/2,-10) is sqrt(100.25).
    /// A target of 9 is excluded even by its initial hull; a target of 11
    /// includes that minimum and must retain an actual surface witness.
    #[test]
    fn a_bounded_solve_returns_its_domain_distance_certificate() {
        let k = Kernel::default();
        let surface = arch();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let point = Point3::new(0.5, 0.5, -10.0);
        let solve = |target| {
            surface
                .global_point_solve_point_test_off_bounded::<NoObject>(
                    &k, None, &domain, point, 1e-6, target,
                )
                .unwrap()
        };
        let far = solve(9.0);
        assert!(far.solutions.is_empty());
        let lower = far.dropped_lower_bound.unwrap();
        assert!(lower > 9.0 + 1e-6 && lower <= 100.25_f64.sqrt(), "{lower}");
        let near = solve(11.0);
        assert!(near.dropped_lower_bound.is_none());
        let answer = near.solutions.as_slice().first().unwrap();
        let uv = Point2::new(
            answer.start.param(0).unwrap(),
            answer.start.param(1).unwrap(),
        );
        let distance = surface.evaluate_point(&k, uv).unwrap().distance(point);
        assert!((distance - answer.start.solution_value).abs() < 1e-10);
        assert!(distance <= 11.0 + 1e-6);
    }

    #[test]
    fn is_on_seam_uses_3d_tolerance_near_singular_pole_of_open_patch() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let c = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, 1.0);
        // Open bilinear triangular fan: `v = 0` collapses to `(0, 0, 0)` while `v = 1` opens to
        // width 2. Near the pole (`v = 0.001`), `|dS/du| = 0.002`, so `tol_2d_u = tol_3d / 0.002 = 5.0`
        // would falsely declare the 2 mm opening closed in `U` if passed as `is_closed`'s 3D tol.
        let pw = vec![
            vec![c(0.0, 0.0, 0.0), c(-1.0, 10.0, 0.0)],
            vec![c(0.0, 0.0, 0.0), c(1.0, 10.0, 0.0)],
        ];
        let open_fan = Surface::from(
            BSplineSurface::from_data(
                1,
                1,
                1,
                1,
                3,
                3,
                &pw,
                &[0.0, 0.0, 1.0, 1.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let near_pole = open_fan
            .is_on_seam(&k, Point2::new(0.5, 0.001), Some(1e-2))
            .unwrap();
        assert!(
            !near_pole.on_seam,
            "expected open fan not to report a seam: {near_pole:?}"
        );

        // A genuinely periodic cylinder still reports `on_seam: true` along its `u = 0` seam.
        let placement = Axis2Placement::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        let cyl = Surface::from(
            Cone::create_canonical(&k, &placement, 5.0, 5.0, 10.0, false, false).unwrap(),
        );
        let u0 = cyl
            .natural_uv_domain_with_nurb(&k)
            .unwrap()
            .u_interval()
            .min();
        let on_cyl_seam = cyl
            .is_on_seam(&k, Point2::new(u0, 5.0), Some(1e-2))
            .unwrap();
        assert!(
            on_cyl_seam.on_seam,
            "expected cylinder seam at u={u0}: {on_cyl_seam:?}"
        );
        assert_eq!(on_cyl_seam.seam_dir, SurfParamType::U);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
