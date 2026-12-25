
    use super::*;
    use crate::surface::plane::Plane;

    fn plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::from(Plane::new(
            Vec3::from_array(o),
            Vec3::from_array(x),
            Vec3::from_array(y),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn two_planes() -> (Surface, Surface) {
        (
            plane([0.0, -0.5, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0, 0.0, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        )
    }

    #[test]
    fn a_law_point_with_no_delta_step_keeps_the_last_tries_failure() {
        use crate::blend::fillet_law::FilletLawKind;
        use crate::curve::line::Line;
        use crate::surface::offset_surface::OffsetSurface;
        let k = &Kernel::default();
        let (a, b) = two_planes();
        // a law intersection meets the offsets of its surfaces
        let a = Surface::from(OffsetSurface::new(k, 0.0, a, true, 0).unwrap());
        let b = Surface::from(OffsetSurface::new(k, 0.0, b, true, 0).unwrap());
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        // the planes' common line, y = 0, z = 0
        let line = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3));
        let law = LawPointOptions {
            law_orient: false,
            point_curve: &line,
            point_curve_interval: Extent1d::from_min_max(0.0, 1.0),
            normals: [Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, -1.0, 0.0)],
            average_normals: false,
            surface_orientations: [1.0, 1.0],
        };
        let mut p = TsectPnt::new();
        // the basic intersector has no delta-step values: every try fails
        let e = si
            .compute_law_point_values(
                k,
                0.5,
                Point2::new(0.5, 0.5),
                Point2::new(0.5, 0.5),
                1e-6,
                &law,
                &mut FilletLaw::new(FilletLawKind::Linear {
                    start_radius: 0.1,
                    end_radius: 0.1,
                }),
                false,
                &mut p,
            )
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::NoDeltaStep {
                tries: LAW_DELTA_TRIES
            }),
            "{e}"
        );
        let cause = e.cause().expect("the last try's failure is kept");
        assert_eq!(
            cause.intersect_failure(),
            Some(&IntersectFailure::DeltaStepUnsupported),
            "{cause}"
        );
        assert!(e.is_refusal() == cause.is_refusal() && e.is_defect() == cause.is_defect());
    }

    #[test]
    fn crossing_point_of_two_planes() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let mut p = TsectPnt::new();
        si.compute_point_values(
            &Kernel::default(),
            [Point2::new(0.3, 0.5), Point2::new(0.3, 0.5)],
            &mut p,
            None,
            None,
        )
        .unwrap();
        assert_eq!(p.point_type, IntersectionPointType::Crossing);
        assert_eq!(p.crv_pos(), Vec3::new(0.3, 0.0, 0.0));
        assert!((p.crv_deriv().length() - 1.0).abs() < 1e-15);
        assert!((p.crv_deriv().x.abs() - 1.0).abs() < 1e-15);
        assert!((p.tangent_plane_angle_rad - PI / 2.0).abs() < 1e-15);
        assert!(!si
            .classify_boundary_start_point_intersection(&Kernel::default(), &p)
            .unwrap());
    }

    #[test]
    fn parallel_planes_make_a_tangent_point() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let mut p = TsectPnt::new();
        // no previous point: the singularity handling is SM_ERR
        assert!(si
            .compute_point_values(
                &Kernel::default(),
                [Point2::new(0.3, 0.5), Point2::new(0.3, 0.5)],
                &mut p,
                None,
                None
            )
            .is_err());
        p.point_type = IntersectionPointType::TangentPoint;
        assert!(si
            .classify_boundary_start_point_intersection(&Kernel::default(), &p)
            .unwrap());
    }

    #[test]
    fn flush_single_and_traced_points() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let mut out = TsectCurves::default();
        si.flush_curve(k, &mut out).unwrap();
        assert!(out.curves_3d.is_empty());

        let mut ids = Vec::new();
        for i in 0..4 {
            let t = 0.25 * f64::from(i);
            let mut p = TsectPnt::new();
            si.compute_point_values(
                &Kernel::default(),
                [Point2::new(t, 0.5), Point2::new(t, 0.5)],
                &mut p,
                None,
                None,
            )
            .unwrap();
            p.curve_parameter = t;
            ids.push(si.alloc_point(p));
        }
        let first = ids[0];
        si.add_point_to_curve(first).unwrap();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        assert_eq!(out.curve_types, vec![TsectCurveType::Touching]);
        assert!(si.curve_points().is_empty());

        for &id in &ids {
            si.add_point_to_curve(id).unwrap();
        }
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 2);
        assert_eq!(out.uv_curves[0].len(), 2);
        assert_eq!(out.curve_types[1], TsectCurveType::Crossing);

        // the single point is no longer unique
        si.add_point_to_curve(first).unwrap();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 2);
    }

    /// The points of a trace along `x` at `ts`, each on both planes at (t, 0.5), the tangent
    /// along +x, `curve_parameter = t`; `zero_tangent_first` makes the first a tangent end
    /// point (a zero curve tangent, as `compute_point_values` stores at a tangency).
    fn trace_along_x(
        k: &Kernel,
        si: &mut SurfaceIntersector,
        ts: &[f64],
        zero_tangent_first: bool,
    ) {
        for (i, &t) in ts.iter().enumerate() {
            let mut p = TsectPnt::new();
            si.compute_point_values(
                k,
                [Point2::new(t, 0.5), Point2::new(t, 0.5)],
                &mut p,
                None,
                None,
            )
            .unwrap();
            if p.crv_deriv().x < 0.0 {
                p.curve_pv[1] = -p.curve_pv[1];
                for s in 0..2 {
                    p.uv_curve_pv[s][1] = -p.uv_curve_pv[s][1];
                }
            }
            p.curve_parameter = t;
            if zero_tangent_first && i == 0 {
                p.curve_pv[1] = Vec3::ZERO;
            }
            let id = si.alloc_point(p);
            si.add_point_to_curve(id).unwrap();
        }
    }

    /// Marks the trace's points at `idx` singular (`SM_IP_SINGULARITY`), as the trace marks
    /// the points it places at a nexus of intersection curves.
    fn mark_singular(si: &mut SurfaceIntersector, idx: &[usize]) {
        let ids: Vec<_> = si.curve_points().to_vec();
        for &i in idx {
            si.point_mut(ids[i]).unwrap().point_type = IntersectionPointType::Singularity;
        }
    }

    /// A zero tangent at a trace end (a tangency) makes the collapse's accuracy test
    /// unevaluable: the run stays, as on the base, and the curve flushes. The six points keep
    /// five spans: 6 knots, multiplicities 4, 3, 3, 3, 3, 4 (cubic, C0 at each interior knot).
    #[test]
    fn zero_tangent_at_an_end_run_still_flushes() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let tol = si.this_approx_tol_3d();
        trace_along_x(
            k,
            &mut si,
            &[0.0, 0.3 * tol, 0.6 * tol, 0.9 * tol, 0.5, 1.0],
            true,
        );
        mark_singular(&mut si, &[0, 1, 2, 3]);
        let mut out = TsectCurves::default();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        let (knots, mults) = out.curves_3d[0].knots(k, None).unwrap();
        assert_eq!(knots.len(), 6);
        assert_eq!(mults, vec![4, 3, 3, 3, 3, 4]);
    }

    /// Two planes 2 degrees apart meeting along the x axis cross at under 5 degrees: the curve
    /// is near tangent whether or not an end run of points was collapsed to one span.
    #[test]
    fn a_collapsed_near_tangent_crossing_stays_near_tangent() {
        let k = &Kernel::default();
        let a = plane([0.0, -0.5, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        // cos and sin of 2 degrees
        let (cos, sin) = (0.999_390_827_019_095_8, 0.034_899_496_702_500_97);
        let b = plane(
            [0.0, -0.5 * cos, -0.5 * sin],
            [1.0, 0.0, 0.0],
            [0.0, cos, sin],
        );
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        trace_along_x(k, &mut si, &[0.0, 1e-4, 2e-4, 1.0], false);
        mark_singular(&mut si, &[0, 1, 2]);
        let mut out = TsectCurves::default();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curve_types, vec![TsectCurveType::NearTangent]);
        // the run did collapse: one span, two knots
        let (knots, _) = out.curves_3d[0].knots(k, None).unwrap();
        assert_eq!(knots.len(), 2);
    }

    /// A NaN curve parameter at the trace end is still refused (the base built a curve holding NaN):
    /// "keep the run" is for an unevaluable tangent only.
    #[test]
    fn a_nan_parameter_in_an_end_run_is_still_refused() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let tol = si.this_approx_tol_3d();
        trace_along_x(
            k,
            &mut si,
            &[0.0, 0.3 * tol, 0.6 * tol, 0.9 * tol, 0.5, 1.0],
            false,
        );
        mark_singular(&mut si, &[0, 1, 2, 3]);
        let ids: Vec<_> = si.curve_points().to_vec();
        si.point_mut(ids[5]).unwrap().curve_parameter = f64::NAN;
        let mut out = TsectCurves::default();
        assert!(si.flush_curve(k, &mut out).is_err());
        assert!(out.curves_3d.is_empty());
    }

    /// The points of a trace along `x` whose last four lie within the tolerance of its end:
    /// `0, 0.5, 1 - 0.9 tol, 1 - 0.6 tol, 1 - 0.3 tol, 1`.
    fn end_run_trace(k: &Kernel, si: &mut SurfaceIntersector) {
        let tol = si.this_approx_tol_3d();
        trace_along_x(
            k,
            si,
            &[
                0.0,
                0.5,
                1.0 - 0.9 * tol,
                1.0 - 0.6 * tol,
                1.0 - 0.3 * tol,
                1.0,
            ],
            false,
        );
    }

    /// A run of crossing points within the tolerance of a trace end keeps its spans: the
    /// trace computed each tangent from the surfaces, and the short spans are the trace's
    /// (the kernel rig's intersection curves keep theirs). Six points, five spans: 6 knots,
    /// multiplicities 4, 3, 3, 3, 3, 4.
    #[test]
    fn a_crossing_end_run_keeps_its_spans() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        end_run_trace(k, &mut si);
        let mut out = TsectCurves::default();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        let (knots, mults) = out.curves_3d[0].knots(k, None).unwrap();
        assert_eq!(knots.len(), 6);
        assert_eq!(mults, vec![4, 3, 3, 3, 3, 4]);
    }

    /// The same run of points at a singular end (a nexus of intersection curves, where the
    /// trace's tangents are not the surfaces' crossing direction) becomes one span: the
    /// knots 0, 0.5 and 1, multiplicities 4, 3, 4.
    #[test]
    fn a_singular_end_run_becomes_one_span() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        end_run_trace(k, &mut si);
        mark_singular(&mut si, &[2, 3, 4, 5]);
        let mut out = TsectCurves::default();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        let (knots, mults) = out.curves_3d[0].knots(k, None).unwrap();
        assert_eq!(knots, vec![0.0, 0.5, 1.0]);
        assert_eq!(mults, vec![4, 3, 4]);
    }

    /// #30534: a crossing trace whose final spans shrink below `SmBSplineCurve::Test #15`'s
    /// internal-pole tolerance (`ZONE_TOL_3D / 10 = 1e-6`) collapses those sub-pole spans so
    /// the flushed B-spline has no `Bad Repeated CPts`, while keeping normal crossing spans.
    #[test]
    fn a_crossing_sub_pole_span_is_collapsed_to_avoid_repeated_cpts() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        trace_along_x(
            k,
            &mut si,
            &[
                0.0,
                0.5,
                1.0 - 5.0e-6,
                1.0 - 1.5e-6,
                1.0 - 3.0e-7,
                1.0 - 7.0e-8,
                1.0,
            ],
            false,
        );
        let mut out = TsectCurves::default();
        si.flush_curve(k, &mut out).unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        let crate::curve::curve::CurveKind::BSpline(bs) = out.curves_3d[0].kind() else {
            panic!("expected BSplineCurve");
        };
        let pole_tol = crate::geom::tol::ZONE_TOL_3D / 10.0;
        assert!(
            !bs.has_internal_pole(k, pole_tol).unwrap(),
            "flushed curve must not retain sub-pole spans"
        );
        let (knots, _) = out.curves_3d[0].knots(k, None).unwrap();
        assert_eq!(knots, vec![0.0, 0.5, 1.0 - 5.0e-6, 1.0 - 1.5e-6, 1.0]);
    }

    #[test]
    fn unique_points() {
        let k = &Kernel::default();
        let p = TsectPnt::new();
        assert!(is_point_unique(k, Vec3::new(0.0, 0.0, 0.0), &[], &[], 1e-3).unwrap());
        let mut q = p.clone();
        q.curve_pv[0] = Vec3::new(0.0, 0.0, 1e-4);
        assert!(!is_point_unique(k, Vec3::new(0.0, 0.0, 0.0), &[&q], &[], 1e-3).unwrap());
    }

    /// Only the refusal of a tangent contact counts as one: bare, or reported for a
    /// refusal of the singularity handling. The same refusal reported for another
    /// failure (an evaluation that failed) does not.
    #[test]
    fn a_tangent_refusal_with_another_cause_is_not_one() {
        let refusal = || SolidError::intersect(OP_SING, IntersectFailure::Tangent);
        let wrap = |cause| {
            Failure::new(OP_SING, IntersectFailure::Tangent)
                .caused_by(cause)
                .into_error()
        };
        assert!(is_tangent_refusal(&refusal()));
        assert!(is_tangent_refusal(&wrap(refusal())));
        let other = SolidError::intersect(OP_SING, IntersectFailure::Failed("evaluation"));
        assert!(!is_tangent_refusal(&other));
        assert!(!is_tangent_refusal(&wrap(other)));
    }

    /// Two unit squares in the plane z = 0 that share the edge y = 1, 0 <= x <= 1: the
    /// boundary test answers with that edge, a tangent curve from (0, 1, 0) to (1, 1, 0).
    /// The normals are parallel at both ends, where the basic intersector refuses the
    /// point; that refusal used to fail the test.
    #[test]
    fn two_coplanar_squares_sharing_an_edge_graze_in_that_edge() {
        let k = &Kernel::default();
        let a = plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let mut p1 = PatchBoundaryBoundingPlanes::new(d);
        let mut p2 = PatchBoundaryBoundingPlanes::new(d);
        let mut out = TsectCurves::default();
        let bbox = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 2.0, 0.0);
        let r = si.do_boundary_plane_test(k, &mut p1, &mut p2, 1e-3, &bbox, &mut out);
        assert_eq!(r.unwrap(), BoundaryPlaneTestResult::Graze);
        assert_eq!(out.curve_types, vec![TsectCurveType::Tangent]);
        let edge = &out.curves_3d[0];
        let (knots, _) = edge.knots(k, None).unwrap();
        let mut ends =
            [knots[0], knots[knots.len() - 1]].map(|t| edge.evaluate_point(k, t).unwrap());
        ends.sort_by(|p, q| p.x.total_cmp(&q.x));
        for (end, x) in ends.iter().zip([0.0, 1.0]) {
            assert!((*end - Vec3::new(x, 1.0, 0.0)).length() < 1e-12, "{end:?}");
        }
        let mid = edge.evaluate_point(k, 0.5 * (knots[0] + knots[knots.len() - 1]));
        assert!((mid.unwrap() - Vec3::new(0.5, 1.0, 0.0)).length() < 1e-12);
    }

    #[test]
    fn plane_boundary_test_of_perpendicular_planes_is_unknown() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let k = Kernel::default();
        let mut p1 = PatchBoundaryBoundingPlanes::new(d);
        let mut p2 = PatchBoundaryBoundingPlanes::new(d);
        let mut out = TsectCurves::default();
        let bbox = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        let r = si.do_boundary_plane_test(&k, &mut p1, &mut p2, 1e-3, &bbox, &mut out);
        // (the bounding planes of a plane go through `SmPlane::CreateIsoParametricCurve`,
        // surface.plane_p1, ported): no pair of boundary planes has opposite normals
        assert_eq!(r.unwrap(), BoundaryPlaneTestResult::Unknown);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
