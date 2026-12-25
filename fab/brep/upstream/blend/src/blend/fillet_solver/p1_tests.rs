
    use super::*;

    /// The solvers whose ball changes its radius along the round, so that
    /// `skins_varying_balls` holds their exact-circle skin to its balls (#15256): a
    /// variable radius and a constant distance (its radius follows the faces' angle),
    /// not a constant radius or the constant-radius-assisted solver.
    #[test]
    fn variable_radius_and_constant_distance_balls_vary() {
        use FilletSolverType as T;
        assert!(T::VariableRadius.ball_radius_varies());
        assert!(T::ConstDist.ball_radius_varies());
        for t in [
            T::Unknown,
            T::SurfSurf,
            T::ConstRadius,
            T::CurveBased,
            T::ConstRadiusAssisted,
        ] {
            assert!(!t.ball_radius_varies(), "{t:?}");
        }
    }

    /// A G^n section certificate that spent its work budget is not flattened to `SM_ERR`
    /// ([`as_sm_err`]) nor read as `TRUE` ([`bool_status`], [`singularity_status`]).
    #[test]
    fn a_certificate_past_its_budget_passes_the_solver_s_status_filters() {
        let e = SolidError::blend(
            "t",
            BlendFailure::NotCertified {
                halvings: 1,
                stations: 2,
            },
        );
        assert_eq!(as_sm_err(e.clone(), "op"), e);
        // any other failure becomes `SM_ERR`, a named cause that keeps the failure
        let stage = SolidError::sm_err("t");
        let flat = as_sm_err(stage.clone(), "op");
        assert_eq!(
            flat.blend_failure(),
            Some(&BlendFailure::Solver(SolverFailure::JacobianNotLoaded))
        );
        assert_eq!(flat.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(flat.cause(), Some(&stage));
        assert_eq!(bool_status(Err(e.clone())), Err(e.clone()));
        assert!(singularity_status(Err(e.clone())).is_err());
        assert_eq!(bool_status(Err(SolidError::sm_err("t"))), Ok(true));
    }

    #[test]
    fn audit_483_edge_domain_is_no_trimmed_curve_after_a_failed_trim() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let first = b.add_vertex(Vec3::ZERO).unwrap();
        let last = b.add_vertex(Vec3::X).unwrap();
        let edge = b.add_edge(first, last).unwrap();
        let curve = Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap());
        b.edge_mut(edge).unwrap().curve = Some(curve.clone());
        let ivl = Extent1d::from_min_max(0.5, 0.5);
        b.edge_mut(edge).unwrap().interval = ivl;
        let mut failing = curve.copy(&k).unwrap();
        let mut trim_ivl = ivl;
        assert!(failing.trim(&k, &mut trim_ivl, TrimMode::Notify).is_err());
        // fork 66b02de, and the default kernel: a copy that could not be trimmed is no
        // trimmed curve (upstream returned the untrimmed copy as the trimmed curve)
        assert!(check_edge_curve_domains(&k, &b, edge, false, false)
            .unwrap()
            .is_none());
        assert_eq!(
            edge::curve(&b, edge).unwrap().unwrap().natural_interval(),
            curve.natural_interval()
        );
        b.edge_mut(edge).unwrap().interval = Extent1d::from_min_max(0.25, 0.75);
        let copy = check_edge_curve_domains(&k, &b, edge, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(copy.natural_interval(), Extent1d::from_min_max(0.25, 0.75));
    }

    use crate::surface::plane::Plane;

    #[test]
    fn trim_callback_borrows_actual_solver_and_stops_after_failure() {
        use crate::blend::fillet_geom::p1::{FilletGeom, FilletGeomType};

        let k = Kernel::default();
        let mut pseudo = FilletBrep::new();
        let mut solver = FilletSolver::new(1e-5, 1e-3, 0.01);
        let ids: Vec<_> = (0..3)
            .map(|_| pseudo.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap()))
            .collect();
        solver.fillet_geoms.clone_from(&ids);
        let mut visited = Vec::new();
        let error = solver
            .trim_rails_with(|id, actual| {
                assert!(core::ptr::eq(actual, &raw const solver));
                visited.push(id);
                if Some(&id) == ids.get(1) {
                    return Err(SolidError::sm_err("second geometry trim"));
                }
                pseudo.geom_mut(id)?.deviations[0] = actual.approx_tol_3d;
                Ok(())
            })
            .unwrap_err();
        assert!(matches!(error, SolidError::Upstream { code: 1001, .. }));
        assert_eq!(visited, ids[..2]);
        assert_eq!(
            pseudo.geom(ids[0]).unwrap().deviations[0],
            solver.approx_tol_3d
        );
        assert_eq!(pseudo.geom(ids[1]).unwrap().deviations[0], 0.0);
        assert_eq!(pseudo.geom(ids[2]).unwrap().deviations[0], 0.0);
    }

    /// #38009: a box's edge is a quarter turn seen from inside (not convex) and three quarters
    /// seen from outside (convex): the side asked decides, not whichever side is convex.
    #[test]
    fn a_side_edge_is_judged_on_the_side_asked() {
        let mut k = Kernel::default();
        let mut target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let e = target.edges().ids().next().unwrap();
        let outside_region = target.infinite_region();
        let mut seen = [0, 0];
        for edge_use in edge::edgeuses(&target, e, None, None).unwrap() {
            let shell = eu::shell(&target, edge_use).unwrap().unwrap();
            let outside = target.shell(shell).unwrap().region == outside_region;
            let side = eu::faceuse(&target, edge_use).unwrap().unwrap();
            assert_eq!(
                sheet_side_edge_convexity(&k, &mut target, e, side, false).unwrap(),
                outside
            );
            seen[usize::from(outside)] += 1;
        }
        assert_eq!(seen, [2, 2]);
    }

    #[test]
    fn extension_lookup_uses_actual_oriented_endpoints_and_live_corners() {
        use crate::blend::fillet_corner::p3::FilletCornerKind;
        let mut k = Kernel::default();
        let target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let primary = eu::primary_edgeuse(&target, edge).unwrap().unwrap();
        let mate = eu::mate(&target, primary).unwrap().unwrap();
        let start = edge::start_vertex(&target, edge).unwrap();
        let end = edge::end_vertex(&target, edge).unwrap();
        let mut before = FilletCorner::new(FilletCornerKind::NByOne, start, None, None, 1e-5, 0.01);
        let mut after =
            FilletCorner::new(FilletCornerKind::Degenerate, end, None, None, 1e-5, 0.01);
        for edgeuses in [[primary, mate], [mate, primary]] {
            let mut solver = FilletSolver::new(1e-5, 1e-3, 0.01);
            solver.executive = Some(FilletExecutiveRef);
            solver.edgeuses = edgeuses.map(Some);
            let mut looked_up = Vec::new();
            solver
                .set_extension_flags_with_lookup(&target, |vertex| {
                    looked_up.push(vertex);
                    if vertex == start {
                        Ok(&before)
                    } else {
                        assert_eq!(vertex, end);
                        Ok(&after)
                    }
                })
                .unwrap();
            assert_eq!(looked_up, [start, end]);
            assert!(solver.extend_before);
            assert!(!solver.extend_after);
            before.blending = true;
            after.degenerate = false;
            solver
                .set_extension_flags_with_lookup(&target, |vertex| {
                    if vertex == start {
                        Ok(&before)
                    } else {
                        Ok(&after)
                    }
                })
                .unwrap();
            assert!(!solver.extend_before);
            assert!(solver.extend_after);
            before.blending = false;
            after.degenerate = true;
        }
    }

    #[test]
    fn extension_second_lookup_failure_preserves_both_flags() {
        use crate::blend::fillet_corner::p3::FilletCornerKind;
        let mut k = Kernel::default();
        let target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let primary = eu::primary_edgeuse(&target, edge).unwrap().unwrap();
        let mate = eu::mate(&target, primary).unwrap().unwrap();
        let corner = FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-5, 0.01);
        let mut solver = FilletSolver::new(1e-5, 1e-3, 0.01);
        solver.executive = Some(FilletExecutiveRef);
        solver.edgeuses = [Some(primary), Some(mate)];
        solver.extend_before = false;
        solver.extend_after = true;
        let mut calls = 0;
        let error = solver
            .set_extension_flags_with_lookup(&target, |_| {
                calls += 1;
                if calls == 1 {
                    Ok(&corner)
                } else {
                    Err(SolidError::sm_err("second actual corner lookup"))
                }
            })
            .unwrap_err();
        assert_eq!(calls, 2);
        assert!(matches!(error, SolidError::Upstream { code: 1001, .. }));
        assert!(!solver.extend_before);
        assert!(solver.extend_after);
    }

    /// `Evaluate`'s result and the EFO's `(F, F', found, guess_t)` after it.
    type Evaluated = (Result<(f64, f64, bool)>, (f64, f64, bool, f64));

    /// A solver with offsets of `bases` (orientations `orient`) and an EFO on surface 0,
    /// `SM_SP_U`, `iso = 0`, evaluated at `radius`; returns the result and the EFO's
    /// `(F, F', found, guess_t)` after the call.
    fn clipped(
        bases: [Surface; 2],
        orient: [f64; 2],
        other_dom: Extent2d,
        radius: f64,
    ) -> Evaluated {
        let k = &Kernel::default();
        let kern = Kernel::default();
        let mut fs = FilletSolver::new(1e-6, 0.1, 0.01);
        for (k, base) in bases.into_iter().enumerate() {
            let surface =
                OffsetSurface::new(&kern, 0.0, base, SurfaceId::Free(k as u32), SS_UNKNOWN)
                    .unwrap();
            fs.set_surface(
                k,
                Some(OffsetSurfaceSlot {
                    key: k as u64,
                    surface,
                }),
            )
            .unwrap();
        }
        fs.orientations = orient;
        let wide = Extent2d::from_points(Point2::new(-10.0, -10.0), Point2::new(10.0, 10.0));
        let uv = [Vec2::new(0.1, 0.2), Vec2::new(0.3, -0.2)];
        let mut e = FindClippedRadiusEfo::new(
            &mut fs,
            0,
            &[wide, other_dom],
            SurfParamType::U,
            0.0,
            uv,
            0.5,
        )
        .unwrap();
        let r = e.evaluate(k, radius);
        let after = (e.last_f_of_t, e.last_f_prime, e.last_found, e.guess_t);
        (r, after)
    }

    fn z_plane() -> Surface {
        Surface::from(Plane::from_normal(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    /// The plane of normal `(1, 2, 3)` whose unit offset passes through `(0, 0, 1)`.
    fn tilted() -> Surface {
        let n = Vec3::new(1.0, 2.0, 3.0);
        let u = n.unitize().unwrap();
        Surface::from(Plane::from_normal(Vec3::new(0.0, 0.0, 1.0) - u, n))
    }

    fn is_sm_err(r: &Result<(f64, f64, bool)>) -> bool {
        matches!(r, Err(e) if e.blend_failure().is_some() && e.upstream_status() == Some(crate::error::SM_ERR))
    }

    #[test]
    fn clipped_parallel_offsets_fail_at_the_first_intersection() {
        let wide = Extent2d::from_points(Point2::new(-10.0, -10.0), Point2::new(10.0, 10.0));
        let (r, (f, fp, found, guess)) = clipped([z_plane(), z_plane()], [1.0, -1.0], wide, 1.0);
        assert!(is_sm_err(&r), "{r:?}");
        assert_eq!(
            r.unwrap_err().blend_failure(),
            Some(&BlendFailure::Solver(
                SolverFailure::ClippedIsoMissesSurface { radius: 1.0 }
            ))
        );
        assert_eq!((f, fp, found, guess), (0.0, 0.0, false, 0.1));
    }

    #[test]
    fn clipped_tilted_plane_evaluates() {
        let wide = Extent2d::from_points(Point2::new(-10.0, -10.0), Point2::new(10.0, 10.0));
        let (r, _) = clipped([z_plane(), tilted()], [1.0, 1.0], wide, 1.0);
        let (f, fp, found) = r.unwrap();
        assert!(f.is_finite() && fp.is_finite() && fp != 0.0 && !found);
    }

    #[test]
    fn clipped_point_domain_fails_after_the_radius_step() {
        let point = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(0.0, 0.0));
        let (r, (f, fp, _, guess)) = clipped([z_plane(), tilted()], [1.0, 1.0], point, 1.0);
        assert!(is_sm_err(&r), "{r:?}");
        assert_eq!(
            r.as_ref().unwrap_err().blend_failure(),
            Some(&BlendFailure::Solver(
                SolverFailure::ClippedIsoMissesSurface {
                    radius: 1.0 + ZONE_TOL_3D
                }
            ))
        );
        // the first intersection set F and the guess, the second failed
        assert!(f != 0.0 && fp == 0.0 && guess != 0.1, "{f} {fp} {guess}");
    }

    #[test]
    fn clipped_far_domain_fails_at_the_first_intersection() {
        let far = Extent2d::from_points(Point2::new(50.0, 50.0), Point2::new(60.0, 60.0));
        let (r, (f, _, _, guess)) = clipped([z_plane(), tilted()], [1.0, 1.0], far, 1.0);
        assert!(is_sm_err(&r), "{r:?}");
        assert_eq!((f, guess), (0.0, 0.1));
    }

    #[test]
    fn constructor_geometry_gets_the_offset_copies_at_finish() {
        let kern = Kernel::default();
        let mut pseudo = FilletBrep::new();
        let mut fs =
            FilletSolver::new_in(&kern, &mut pseudo, FilletSolverId(7), 1e-6, 0.1, 0.01).unwrap();
        assert_eq!(fs.fillet_geoms().len(), 1);
        let g = fs.first_fillet_geom().unwrap();
        assert_eq!(fs.last_fillet_geom().unwrap(), g);
        {
            let geom = pseudo.geom(g).unwrap();
            // made before the solver had surfaces
            assert!(geom.off_surfs.iter().all(Option::is_none));
            assert_eq!(geom.fillet_solver(), Some(FilletSolverId(7)));
            assert_eq!(geom.fillet_geom_type(), FilletGeomType::Default);
        }
        let surface =
            OffsetSurface::new(&kern, 0.25, z_plane(), SurfaceId::Free(0), SS_UNKNOWN).unwrap();
        fs.set_surface(0, Some(OffsetSurfaceSlot { key: 0, surface }))
            .unwrap();
        fs.finish_construction(&kern, &mut pseudo).unwrap();
        let geom = pseudo.geom(g).unwrap();
        let own = geom.off_surfs[0].as_ref().unwrap();
        assert_eq!(own.surface.offset_distance(), 0.25);
        assert!(geom.off_surfs[1].is_none());
        // GetOffsetSurface: the geometry's own, else the solver's
        assert_eq!(
            geom.offset_surface(0, Some(&fs))
                .unwrap()
                .unwrap()
                .surface
                .offset_distance(),
            0.25
        );
        assert!(geom.offset_surface(1, Some(&fs)).unwrap().is_none());
        // the plain constructor has no geometry until it is added
        let mut bare = FilletSolver::new(1e-6, 0.1, 0.01);
        assert!(bare.fillet_geoms().is_empty());
        bare.finish_construction(&kern, &mut pseudo).unwrap();
        let g2 = bare
            .add_constructor_fillet_geom(&kern, &mut pseudo, FilletSolverId(8))
            .unwrap();
        assert_ne!(g, g2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
