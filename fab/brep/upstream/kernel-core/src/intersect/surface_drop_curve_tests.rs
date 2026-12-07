
    use super::*;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::surface::plane::Plane;

    fn plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
        ))
    }

    fn segment(a: Point3, b: Point3) -> Curve {
        Curve::from(Line::create_line_segment(3, a, b, None).unwrap())
    }

    #[test]
    fn kind() {
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(crate::intersect::surface_tracer::TYPE));
        assert!(!is_kind_of(1));
        assert_eq!(TYPE_STRING, "SmSurfaceDropCurve_TYPE");
    }

    #[test]
    fn add_break_sorts_and_dedups() {
        let mut b = Vec::new();
        add_break(&mut b, 1.0);
        add_break(&mut b, 0.0);
        add_break(&mut b, 0.5);
        add_break(&mut b, 0.5 + 1e-12);
        add_break(&mut b, 2.0);
        assert_eq!(b, vec![0.0, 0.5, 1.0, 2.0]);
    }

    #[test]
    fn grazing() {
        let k = &Kernel::default();
        let a = segment(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        let b = segment(Vec3::new(0.0, 1.0, 0.0), Vec3::new(2.0, 1.0, 0.0));
        let c = segment(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        assert!(is_grazing_intersection(k, &a, 0.5, &b, 0.5).unwrap());
        assert!(!is_grazing_intersection(k, &a, 0.5, &c, 0.5).unwrap());
    }

    #[test]
    fn test_point_on_plane() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let t = test_point(
            k,
            &s,
            &d,
            Vec2::new(1.0, 2.0),
            Vec3::new(1.0, 2.0, 3.0),
            0.1,
        )
        .unwrap();
        assert!(t.good_point);
        assert!((t.surf_drop_dist - 3.0).abs() < 1e-12);
        let t = test_point(
            k,
            &s,
            &d,
            Vec2::new(1.0, 2.0),
            Vec3::new(2.0, 2.0, 3.0),
            0.1,
        )
        .unwrap();
        assert!(!t.good_point);
        assert_eq!(t.surf_drop_dist, 0.0);
    }

    #[test]
    fn point_values_on_plane() {
        let k = &Kernel::default();
        let s = plane();
        let c = segment(Vec3::new(0.0, 0.0, 1.0), Vec3::new(4.0, 3.0, 1.0));
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t =
            SurfaceDropCurve::new(k, &s, &d, &c, &Extent1d::from_min_max(0.0, 1.0)).unwrap();
        t.working_interval = Extent1d::from_min_max(0.0, 1.0);
        t.working_uv_domain = d;
        let mut p = TracePoint::new();
        p.curve_parameter = 0.5;
        t.compute_point_values_with_prev(&Kernel::default(), Vec2::new(2.0, 1.5), &mut p, None)
            .unwrap();
        assert!((p.surf_drop_dist - 1.0).abs() < 1e-12);
        assert!(p.surf_norm_line_dist < 1e-12);
        assert!((p.curve_uv[1].x - 4.0).abs() < 1e-12);
        assert!((p.curve_uv[1].y - 3.0).abs() < 1e-12);
    }

    #[test]
    fn step_size_spans() {
        let k = &Kernel::default();
        let s = plane();
        let c = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t =
            SurfaceDropCurve::new(k, &s, &d, &c, &Extent1d::from_min_max(0.0, 1.0)).unwrap();
        assert!(t.step_size(0.5, 0.1).is_err());
        t.working_interval = Extent1d::from_min_max(0.0, 1.0);
        t.curve_knot_vector = Some(vec![0.0, 0.5, 1.0]);
        assert_eq!(t.step_size(1.0, 0.1).unwrap(), 0.0);
        assert_eq!(t.step_size(0.5, 0.0).unwrap(), 0.5);
        assert_eq!(t.step_size(0.1, 0.2).unwrap(), 0.2);
        assert!((t.step_size(0.4, 0.2).unwrap() - 0.1).abs() < 1e-15);
        t.curve_knot_vector = Some(Vec::new());
        assert!(t.step_size(0.5, 0.1).is_err());
    }

    #[test]
    fn hooks() {
        let k = &Kernel::default();
        let s = plane();
        let c = segment(Vec3::new(0.0, 0.0, 1.0), Vec3::new(4.0, 3.0, 1.0));
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t =
            SurfaceDropCurve::new(k, &s, &d, &c, &Extent1d::from_min_max(0.0, 1.0)).unwrap();
        let k = Kernel::default();
        assert!(!t.is_point_on_curve(&k, Vec3::ZERO, &[]).unwrap());
        assert!(!SurfaceTrace::test_point(&mut t, &k, &mut TracePoint::new()).unwrap());
        // LocalPointSolve_1 is ported (surface.surface_point_solve_p3)
        assert!(t
            .drop_local_point_solve(&k, Vec2::ZERO, &mut TracePoint::new())
            .is_ok());
        // no breaks yet: a null array upstream
        let id = t.base.new_point(TracePoint::zeroed());
        let mut out = TraceOutput::default();
        assert!(t.trace_curve_2(&k, id, &mut out).is_err());
    }

    /// A line along a cone's seam drops to both of the seam's UV lines, `u` min and `u`
    /// max: two UV curves of one 3D piece, from which an edge use's side is chosen (the
    /// offset of a cone's seam edge use keeps its original's side).
    #[test]
    fn a_line_along_a_cone_seam_drops_to_both_seam_lines() {
        let k = &Kernel::default();
        let mut cone = crate::surface::cone::Cone::new_bounded(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            5.0,
            2.5,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        cone.make_nurb(k).unwrap();
        let s = Surface::from(cone);
        let d = s.natural_uv_domain_with_nurb(k).unwrap();
        // the generator at angle 0, the seam
        let seam = segment(Vec3::new(5.0, 0.0, 0.0), Vec3::new(2.5, 0.0, 10.0));
        let dropped = s
            .drop_and_trim_curve::<NoObject>(
                k,
                &d,
                &seam,
                &seam.natural_interval(),
                1e-6,
                true,
                true,
                None,
            )
            .unwrap();
        assert_eq!(dropped.uv_curves.len(), 2);
        let mut sides = Vec::new();
        for uv in &dropped.uv_curves {
            let ivl = uv.natural_interval();
            let (a, b) = (
                uv.evaluate_point(k, ivl.min()).unwrap(),
                uv.evaluate_point(k, ivl.max()).unwrap(),
            );
            // a u-constant line over the whole height
            assert_eq!(a.x, b.x);
            assert!((a.y - b.y).abs() >= d.v_max() - d.v_min() - 1e-9);
            sides.push(a.x);
        }
        sides.sort_by(f64::total_cmp);
        assert_eq!(sides, vec![d.u_min(), d.u_max()]);
    }

    #[test]
    fn interior_drop_on_plane() {
        let k = &Kernel::default();
        let s = plane();
        let c = segment(Vec3::new(1.0, 1.0, 0.5), Vec3::new(4.0, 3.0, 0.5));
        let d = Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0);
        let mut t =
            SurfaceDropCurve::new(k, &s, &d, &c, &Extent1d::from_min_max(0.0, 1.0)).unwrap();
        let mut out = TraceOutput::default();
        t.interior_curves(&Kernel::default(), &mut out).unwrap();
        assert_eq!(out.uv_curves.len(), 1);
        assert_eq!(out.max_drop_dists.len(), 1);
    }

    /// The arch `(u, v, 2u(1 - u))` over `[0, 1]^2`, a B-spline: quadratic in `u`,
    /// linear in `v`.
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

    /// #23057: the drop of the point just past a singular start skips the start only
    /// when it proves that no surface point lies within its bound. The arch's nearest
    /// points to `(1/2, 1/2, -10)` are `sqrt(100.25)` away (closed form:
    /// `f >= 100.25 + 39u(1 - u)`, equality at `v = 1/2`, `u` 0 or 1), so a drop bounded
    /// by 1 is proved empty (every leaf's box is farther than 1) and starts nothing;
    /// unbounded it finds a foot; an empty drop not proved so (a leaf the tree had to
    /// solve, as above the arch's top within 9.499995 of `(1/2, 1/2, 10)`, whose nearest
    /// point is 9.5 away; no candidate; or a tree solve that failed) is still the error
    /// "the drop found no foot point".
    #[test]
    fn a_singular_start_is_skipped_only_on_a_proved_empty_drop() {
        let k = &Kernel::default();
        let s = arch();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let below = Point3::new(0.5, 0.5, -10.0);
        let drop = |bound: Option<f64>| {
            surface_global_point_solve_answer(
                k,
                &s,
                &dom,
                SolverOperation::Minimize,
                below,
                EFF_ZERO,
                bound,
                SolutionRequested::All,
            )
            .unwrap()
        };

        // bounded by 1, far below the nearest point: proved empty, the start is skipped
        let (found, answer) = drop(Some(1.0));
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(answer, EmptyAnswer::NoPointWithinTarget);
        assert_eq!(singular_step_off(&found, answer, 0).unwrap(), None);

        // unbounded: the foot is found and taken
        let (found, answer) = drop(None);
        let foot = singular_step_off(&found, answer, 0).unwrap().unwrap();
        let d = s.evaluate_point(k, foot).unwrap().distance(below);
        assert!((d - 100.25_f64.sqrt()).abs() < 1e-6, "{foot:?} at {d}");

        // above the arch's top, (1/2, 1/2, 1/2), the nearest point of (1/2, 1/2, 10) is
        // 9.5 away, and the tree's boxes, hulls of the patches' control nets padded by
        // 1e-5, come within 9.49999 of it: bounded by 9.499995 the tree must solve the
        // leaf at the top, whose solve finds 9.5 and culls it. Its box does not prove
        // that nothing lies within the bound, so the empty drop is unproved and stays
        // the error
        let above = Point3::new(0.5, 0.5, 10.0);
        let (found, answer) = surface_global_point_solve_answer(
            k,
            &s,
            &dom,
            SolverOperation::Minimize,
            above,
            EFF_ZERO,
            Some(9.499_995),
            SolutionRequested::All,
        )
        .unwrap();
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(answer, EmptyAnswer::Unproved);
        let err = singular_step_off(&found, answer, 0).unwrap_err();
        assert!(
            err.to_string().contains("the drop found no foot point"),
            "{err}"
        );

        // an empty drop that is not proved empty stays the error
        let err = singular_step_off(&[], EmptyAnswer::Unproved, 0).unwrap_err();
        assert!(
            err.to_string().contains("the drop found no foot point"),
            "{err}"
        );
        // and a found foot is taken whatever the answer says
        let p = Point2::new(0.25, 0.5);
        assert_eq!(
            singular_step_off(&[p], EmptyAnswer::Unproved, 3).unwrap(),
            Some(p)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
