
    use super::*;
    use crate::curve::line::Line;
    use crate::geom::solution_array::ObjectKind;
    use crate::surface::plane::Plane;

    /// A solution object for the tests.
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Obj;

    impl SolutionObject for Obj {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Surface
        }
    }

    fn xy_plane() -> Surface {
        Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)))
    }

    /// A curve/surface solution `[t, u, v]`.
    fn csi_single(t: f64, u: f64, v: f64) -> Solution<Obj> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::SingleValue;
        s.num_variables = 3;
        s.start.parameters[0] = t;
        s.start.parameters[1] = u;
        s.start.parameters[2] = v;
        s
    }

    /// Two hits the parent's band merged are one contact only where the curve stays on the
    /// surface between them (tangency-labs/solidcraft#29889). Against the plane z = 0, with
    /// the hits at t = 0.25 and 0.75 of a line from x = 0 to x = 2 and their plane points
    /// 1 apart (the plane's unit scales):
    /// - the line in the plane stays on it at t = 0.375, 0.5, 0.625 (gap 0): one contact;
    /// - the same line raised to z = 1e-3 is 1e-3 off the plane there, more than the
    ///   tolerance 5e-6: two points;
    /// - two hits whose plane points lie 1e-7 apart are one point however the curve runs;
    /// - a solve without a curve parameter (`uv_at` 0) keeps the parent's verdict.
    #[test]
    fn hits_the_band_merged_stay_one_only_where_the_curve_stays_on_the_surface() {
        let k = Kernel::default();
        let plane = xy_plane();
        let mut base: GlobalSolver<'_, Obj> = GlobalSolver::new();
        base.set_3d_tolerance(5e-6);
        let line = |z: f64| {
            Curve::from(Line::from_points(
                Vec3::new(0.0, 0.0, z),
                Vec3::new(2.0, 0.0, z),
                3,
            ))
        };
        let (on, off) = (line(0.0), line(1e-3));
        let (a, b) = (csi_single(0.25, 0.0, 0.0), csi_single(0.75, 1.0, 0.0));
        let leaves = |curve: &Curve, s1: &Solution<Obj>, s2: &Solution<Obj>, uv_at: usize| {
            curve_leaves_surface_between(&k, &base, &plane, curve, s1, s2, uv_at).unwrap()
        };
        assert!(!leaves(&on, &a, &b, 1));
        assert!(leaves(&off, &a, &b, 1));
        assert!(leaves(&off, &b, &a, 1));
        let near = csi_single(0.75, 1e-7, 0.0);
        assert!(!leaves(&off, &a, &near, 1));
        let uv_only = (csi_single(0.0, 0.0, 0.0), csi_single(1.0, 0.0, 0.0));
        assert!(!leaves(&off, &uv_only.0, &uv_only.1, 0));
    }

    #[test]
    fn iso_curve_outside_requested_region_is_refused_at_a_singularity() {
        let k = Kernel::default();
        // S(u, v) = (u*v, v, 0): v=0 is the apex, excluded by the trim domain.
        let net = crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        let bare = Surface::from(net);
        let step = Surface::from(super::super::p1::StepSurface::new(bare.clone(), true).unwrap());
        let outside = Extent2d::from_bounds(0.2, 0.1, 0.9, 0.7);
        let includes_apex = Extent2d::from_bounds(0.2, 0.0, 0.9, 0.7);
        for surface in [bare, step] {
            assert!(surface
                .create_iso_parametric_curve(&k, SurfParamType::V, 0.0, 1e-5, Some(&outside), false)
                .is_err());
            for domain in [None, Some(&includes_apex)] {
                let iso = surface
                    .create_iso_parametric_curve(&k, SurfParamType::V, 0.0, 1e-5, domain, false)
                    .unwrap();
                assert_eq!(iso.curve.evaluate_point(&k, 0.5).unwrap(), Vec3::ZERO);
            }
        }
    }

    #[test]
    fn iso_curves_keep_the_requested_region_across_surface_kinds() {
        use crate::geom::transform::Transform;
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::srf_in_volume::SrfInVolume;
        use crate::surface::surface::p1::StepSurface;
        use crate::surface::volume::{Volume, VolumeKind};

        let k = Kernel::default();
        let plane = xy_plane();
        let surfaces = [
            plane.clone(),
            Surface::from(StepSurface::new(plane.clone(), true).unwrap()),
            Surface::from(OffsetSurface::new(&k, 0.25, plane.clone(), true, 0).unwrap()),
            Surface::from(
                SrfInVolume::new(
                    &k,
                    plane.clone(),
                    true,
                    Volume::new(VolumeKind::Transform(Transform::IDENTITY)),
                    0,
                    3,
                )
                .unwrap(),
            ),
        ];
        let domain = Extent2d::from_bounds(0.2, 0.1, 0.9, 0.7);
        for surface in surfaces {
            for param in [SurfParamType::U, SurfParamType::V] {
                let (fixed, varying) = if param == SurfParamType::U {
                    (domain.u_interval(), domain.v_interval())
                } else {
                    (domain.v_interval(), domain.u_interval())
                };
                for value in [
                    fixed.min() - 2.0 * EFF_ZERO_SQRT,
                    fixed.max() + 2.0 * EFF_ZERO_SQRT,
                ] {
                    assert!(surface
                        .create_iso_parametric_curve(&k, param, value, 1e-8, Some(&domain), true)
                        .is_err());
                }
                for (value, expected) in [
                    (fixed.min() - 0.5 * EFF_ZERO_SQRT, fixed.min()),
                    (fixed.max() + 0.5 * EFF_ZERO_SQRT, fixed.max()),
                    (0.5, 0.5),
                ] {
                    let iso = surface
                        .create_iso_parametric_curve(&k, param, value, 1e-8, Some(&domain), true)
                        .unwrap();
                    let interval = iso.curve.natural_interval();
                    for (t, varying_value) in [
                        (interval.min(), varying.min()),
                        (interval.max(), varying.max()),
                    ] {
                        let uv = if param == SurfParamType::U {
                            Point2::new(expected, varying_value)
                        } else {
                            Point2::new(varying_value, expected)
                        };
                        let want = surface.evaluate_point(&k, uv).unwrap();
                        let got = iso.curve.evaluate_point(&k, t).unwrap();
                        assert!(
                            want.distance(got) < 1e-8,
                            "{param:?}: expected {want:?}, got {got:?}"
                        );
                    }
                    let uv_curve = iso.uv_iso_curve.unwrap();
                    let uv = uv_curve
                        .evaluate_point(&k, uv_curve.natural_interval().min())
                        .unwrap();
                    let got = if param == SurfParamType::U {
                        uv.x
                    } else {
                        uv.y
                    };
                    assert_eq!(got, expected);
                }
            }
        }
        // No trim region: an unbounded plane still admits iso lines beyond its display net.
        let beyond_net = plane.natural_uv_domain_with_nurb(&k).unwrap().max().x + 1.0;
        assert!(plane
            .create_iso_parametric_curve(&k, SurfParamType::U, beyond_net, 1e-8, None, false)
            .is_ok());
    }

    #[test]
    fn plane_has_no_singularity() {
        let s = xy_plane();
        let r = s
            .is_singularity(&Kernel::default(), Point2::new(0.5, 0.5), EFF_ZERO, false)
            .unwrap();
        assert!(!r.singular);
        assert_eq!(r.direction, SurfParamType::Neither);
    }

    #[test]
    fn normal_off_a_singularity_is_the_surface_normal() {
        let s = xy_plane();
        let n = s
            .evaluate_normal_at_singularity(&Kernel::default(), Point2::new(0.25, 0.75), EFF_ZERO)
            .unwrap();
        assert_eq!(n, Vec3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn intersect_drop_converges_on_a_plane() {
        let k = &Kernel::default();
        let s = xy_plane();
        let dom = s.natural_uv_domain_if_built();
        let p = Vec3::new(0.3, 0.4, 2.0);
        let r = s
            .local_point_solve_0::<Obj>(
                k,
                &dom,
                SolverOperation::Intersect,
                p,
                Point2::new(0.0, 0.0),
            )
            .unwrap();
        assert!(r.found);
        assert!((r.solution.start.solution_value - 2.0).abs() < 1e-9);
        assert_eq!(r.reason, TerminationReason::FoundAnswerConverged);
    }

    #[test]
    fn new_point_solver_projects_to_the_plane() {
        let s = xy_plane();
        let dom = s.natural_uv_domain_if_built();
        let r = s.local_point_solve::<Obj>(
            &Kernel::default(),
            &dom,
            SolverOperation::Minimize,
            Vec3::new(0.0, 0.0, 1.0),
            Point2::new(0.0, 0.0),
        );
        let result = r.unwrap();
        assert!(result.found);
        assert_eq!(result.solution.solution_type, SolutionType::SingleValue);
        assert_eq!(result.solution.start.parameters[0], 0.0);
        assert_eq!(result.solution.start.parameters[1], 0.0);
        assert_eq!(result.solution.start.solution_value, 1.0);
        // a maximise solve runs LocalPointSolve_0, whose Newton solve is not ported
        let r = s.local_point_solve::<Obj>(
            &Kernel::default(),
            &dom,
            SolverOperation::Maximize,
            Vec3::new(0.0, 0.0, 1.0),
            Point2::new(0.0, 0.0),
        );
        assert!(r.is_ok(), "{r:?}");
    }

    #[test]
    fn drop_point_uses_the_fast_drop_of_a_plane() {
        let k = &Kernel::default();
        let s = xy_plane();
        let dom = s.natural_uv_domain_if_built();
        let c = dom.evaluate(0.5, 0.5);
        let p = s.evaluate_point(k, c).unwrap() + Vec3::new(0.0, 0.0, 1.5);
        let opts = DropPointOptions {
            operation: SolverOperation::Normalize,
            ..DropPointOptions::default()
        };
        let r = s
            .drop_point::<Obj>(&Kernel::default(), p, &dom, &opts)
            .unwrap();
        assert!(r.success);
        assert!((r.gap - 1.5).abs() < 1e-9);
        assert!((r.result_uv.x - c.x).abs() < 1e-9 && (r.result_uv.y - c.y).abs() < 1e-9);
    }

    /// A regular planar spline reaches the generic point-drop path. A guess can help find
    /// its foot, but an intersection still needs a gap inside the drop's own tolerance.
    #[test]
    fn intersect_drop_respects_its_tolerance_with_or_without_a_guess() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as Net;

        let k = Kernel::default();
        let rows = [0.0, 1.0]
            .into_iter()
            .map(|x| {
                [0.0, 1.0]
                    .into_iter()
                    .map(|y| CPoint::new(x, y, 0.0, NOW))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let net = Net::new(rows, 1, 1, knots.clone(), knots).unwrap();
        let surface = Surface::from(BSplineSurface::from_gw_nurb(&net));
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let mut failures = Vec::new();
        for gap in [0.5 * XSECT_TOL_3D, 1.5 * XSECT_TOL_3D] {
            for (name, point, foot, moved_guess) in [
                (
                    "interior",
                    Vec3::new(0.5, 0.5, gap),
                    Point2::new(0.5, 0.5),
                    Point2::new(0.375, 0.5),
                ),
                (
                    "boundary",
                    Vec3::new(-gap, 0.5, 0.0),
                    Point2::new(0.0, 0.5),
                    Point2::new(0.125, 0.5),
                ),
            ] {
                let expected = gap <= XSECT_TOL_3D;
                // The local solve may find a closest point beyond the intersection tolerance.
                // Its caller must decide whether that point is an intersection.
                let local = surface
                    .local_point_solve::<Obj>(&k, &domain, SolverOperation::Intersect, point, foot)
                    .unwrap();
                assert!(local.found, "{name}, {gap:e}: {local:?}");
                assert!(
                    (local.solution.start.solution_value - gap).abs() < 1e-12,
                    "{local:?}"
                );
                if name == "boundary" {
                    assert_eq!(
                        drop_result_verdict(
                            &k,
                            &surface,
                            &domain,
                            point,
                            moved_guess,
                            &local.solution.start
                        )
                        .unwrap(),
                        DropVerdict::MovedFoot,
                    );
                }
                for guess_uv in [None, Some(foot), Some(moved_guess)] {
                    let options = DropPointOptions {
                        guess_uv,
                        operation: SolverOperation::Intersect,
                        ..DropPointOptions::default()
                    };
                    let answer = surface
                        .drop_point::<Obj>(&k, point, &domain, &options)
                        .unwrap();
                    if answer.success != expected {
                        failures.push(format!(
                            "{name}, gap {gap:e}, guess {guess_uv:?}: {answer:?}"
                        ));
                    }
                    if answer.success {
                        let measured =
                            point.distance(surface.evaluate_point(&k, answer.result_uv).unwrap());
                        assert!(
                            (answer.gap - measured).abs() < 1e-12,
                            "{answer:?}, actual gap {measured:e}"
                        );
                    }
                }
                let nearest = surface
                    .drop_point::<Obj>(
                        &k,
                        point,
                        &domain,
                        &DropPointOptions {
                            guess_uv: Some(foot),
                            operation: SolverOperation::Minimize,
                            ..DropPointOptions::default()
                        },
                    )
                    .unwrap();
                assert!(
                    nearest.success && (nearest.gap - gap).abs() < 1e-12,
                    "{nearest:?}"
                );
            }
        }
        assert!(
            failures.is_empty(),
            "intersection tolerance disagreed with:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn filter_keeps_exact_solutions() {
        let k = &Kernel::default();
        let s = xy_plane();
        let dom = s.natural_uv_domain_if_built();
        let line =
            Line::create_line_segment(3, Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), None)
                .unwrap();
        let curve = Curve::from(line);
        let mut sol = Solution::<Obj>::new();
        sol.solution_type = SolutionType::SingleValue;
        sol.num_variables = 3;
        sol.start.solution_value = 0.0;
        let conts = [ContinuityType::C0; 2];
        let keep = filter_solution(
            k,
            &s,
            &dom,
            &curve,
            &Extent1d::from_min_max(0.0, 1.0),
            conts,
            conts,
            conts,
            &sol,
        )
        .unwrap();
        assert!(keep);
    }

    /// A context that lends no face: every cache is the surface's own plain one.
    struct PlainCaches;

    impl SurfaceSolveContext<NoObject> for PlainCaches {
        fn build_surface_cache(
            &mut self,
            k: &Kernel,
            surface: &Surface,
            handle: Option<NoObject>,
        ) -> Result<crate::surface::surface_cache::p1::SurfaceCache<NoObject>> {
            super::super::p1::get_surface_cache(k, surface, handle)
        }

        fn face_queries(
            &self,
        ) -> Option<&dyn crate::surface::surface_cache::face_context::FaceQueries<NoObject>>
        {
            None
        }
    }

    /// Without faces, the context path of `CoverOtherCoincidentSurface` leaves the
    /// same results and the same (possibly expanded) surfaces as the plain path.
    #[test]
    fn cover_with_context_matches_the_plain_path_without_faces() {
        type Case = (fn() -> Surface, Option<Extent2d>);
        let k = Kernel::default();
        let tilted = || Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0.0, 1e-3, 1.0)));
        let sub = Extent2d::from_points(Point2::new(0.25, 0.25), Point2::new(0.5, 0.75));
        let pairs: [Case; 3] = [(xy_plane, None), (xy_plane, Some(sub)), (tilted, None)];
        for (other_of, this_domain) in pairs {
            for want_merged in [false, true] {
                let (mut a0, mut b0) = (xy_plane(), other_of());
                let plain = a0.cover_other_coincident_surface_deferring_trims(
                    &k,
                    &mut b0,
                    1e-6,
                    this_domain.as_ref(),
                    None,
                    want_merged,
                );
                let (mut a1, mut b1) = (xy_plane(), other_of());
                let mut caches = PlainCaches;
                let with = a1.cover_other_coincident_surface_deferring_trims_with_context(
                    &k,
                    &mut b1,
                    1e-6,
                    this_domain.as_ref(),
                    None,
                    want_merged,
                    CoverSolveContext {
                        context: &mut caches,
                        handles: [None, None],
                    },
                    true,
                );
                match (plain, with) {
                    (Ok(p), Ok(w)) => {
                        assert_eq!(p.covering_is_other, w.covering_is_other);
                        assert_eq!(p.max_dist.to_bits(), w.max_dist.to_bits());
                        assert_eq!(p.merged_domain, w.merged_domain);
                        assert_eq!(p.remove_uv_trim_curves_of, w.remove_uv_trim_curves_of);
                    }
                    (Err(p), Err(w)) => assert_eq!(p, w),
                    (p, w) => panic!("plain {p:?} vs context {w:?}"),
                }
                assert_eq!(
                    a0.natural_uv_domain_if_built(),
                    a1.natural_uv_domain_if_built()
                );
                assert_eq!(
                    b0.natural_uv_domain_if_built(),
                    b1.natural_uv_domain_if_built()
                );
            }
        }
    }

    #[test]
    fn a_plane_covers_an_identical_plane() {
        let mut a = xy_plane();
        let mut b = xy_plane();
        let r = a
            .cover_other_coincident_surface_deferring_trims(
                &Kernel::default(),
                &mut b,
                1e-6,
                None,
                None,
                false,
            )
            .unwrap();
        assert_eq!(r.covering_is_other, Some(false));
        assert!(r.max_dist <= 1e-6);
    }

    /// The singularity routines' failures keep the operation, status, kind and entity of the bare
    /// `Upstream` statuses they replace (a sample).
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::{SolveInput, SurfaceFailure};
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 2] = [
            (
                OP_SING,
                SurfaceFailure::InputNotGiven {
                    what: SolveInput::Surface,
                },
                crate::error::SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                "surface::surface::p5::evaluate_normal_at_singularity",
                SurfaceFailure::NormalsCancel,
                crate::error::SM_ERR_INVALID_INPUT,
                ErrorKind::Degenerate,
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

    #[test]
    fn local_surface_surface_intersect_xyz_accepts_face_owned_surfaces() {
        use crate::geom::assert_array::labels::FACE_TYPE;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        use crate::surface::plane::Plane;

        let dom = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        let owned_plane = |origin: Vec3, u: Vec3, v: Vec3, key: u64| {
            let mut s = Surface::from(Plane::new(origin, u, v, Vec2::new(1.0, 1.0), &dom));
            s.set_owner(Some(ObjectRef {
                type_code: FACE_TYPE,
                key: ObjectKey(key),
            }));
            s.set_owner_zone_tol_3d(Some(1e-5));
            s
        };
        let s1 = owned_plane(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            1,
        );
        let s2 = owned_plane(
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            2,
        );
        let s3 = owned_plane(
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            3,
        );

        let guess = Point3::new(1.0, 2.0, 3.0);
        for doing_boolean in [false, true] {
            let mut k = Kernel::default();
            k.context.set_doing_boolean(doing_boolean);
            let (found, sol) = s1
                .local_surface_surface_intersect_xyz::<NoObject>(
                    &k, &dom, &s2, &dom, &s3, &dom, guess, None,
                )
                .expect("face-owned 3-surface local intersection must not require SmFace");
            assert!(found);
            let p = s1
                .evaluate_point(
                    &k,
                    Point2::new(sol.start.param(0).unwrap(), sol.start.param(1).unwrap()),
                )
                .unwrap();
            assert!(p.distance(guess) < 1e-12, "got {p:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
