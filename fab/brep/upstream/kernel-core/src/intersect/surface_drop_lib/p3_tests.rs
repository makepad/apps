
    use super::*;
    use crate::error::SM_ERR;
    use crate::geom::vector2d::Vec2;
    use crate::math::det;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;
    use crate::surface::surface::p2::DropCurveFail;
    use crate::surface::surface::p4::NoObject;

    fn plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    /// A degree 1 B-spline collapsed to the point `p`.
    fn point_curve(p: Point3) -> Curve {
        let pw = vec![
            CPoint::new(p.x, p.y, p.z, NOW),
            CPoint::new(p.x, p.y, p.z, NOW),
        ];
        let nurb = NurbCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
    }

    #[test]
    fn uncontained_domain_is_recorded() {
        let k = Kernel::default();
        let mut fail: DropCurveFail<NoObject> = DropCurveFail::default();
        let r = plane().drop_curve_base(
            &k,
            &Extent2d::from_bounds(-1.0, 0.0, 1.0, 1.0),
            &point_curve(Point3::new(0.5, 0.5, 0.0)),
            &Extent1d::from_min_max(0.0, 1.0),
            1e-4,
            true,
            Some(DropFailRecord {
                fail: &mut fail,
                surface: None,
                curve: None,
            }),
        );
        assert!(
            matches!(&r, Err(e) if e.intersect_failure().is_some() && e.sm_status() == Some(SM_ERR))
        );
        assert_eq!(fail.outcome, DropOutcome::Stopped(DropStop::OutsideDomain));
        assert_eq!(
            fail.create_path_type,
            CreateUvTrimCurvePathType::DropDomainUncontainedFail
        );
        assert_eq!(fail.drop_domain_is_contained, 0);
        assert_eq!(fail.closed_u, UNSURE);
    }

    /// The start drops along the normal (a good first drop), but a point curve's
    /// `GetNextPoint` never succeeds, so no curve is made (the C++ agrees: difftest
    /// fixture `plane_point_above`).
    #[test]
    fn point_off_the_plane_gives_no_curve() {
        let k = Kernel::default();
        let mut fail: DropCurveFail<NoObject> = DropCurveFail::default();
        let out = plane()
            .drop_curve_base(
                &k,
                &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                &point_curve(Point3::new(0.5, 0.25, 0.5)),
                &Extent1d::from_min_max(0.0, 1.0),
                1e-4,
                true,
                Some(DropFailRecord {
                    fail: &mut fail,
                    surface: None,
                    curve: None,
                }),
            )
            .unwrap();
        assert!(out.uv_curves.is_empty());
        assert_eq!(
            fail.create_path_type,
            CreateUvTrimCurvePathType::DropStartPointFail
        );
        assert_eq!(fail.degen_curve, 1);
        assert_eq!(fail.srf_closure, SurfParamType::Neither);
    }

    /// `SmApproxTol3d` takes `fabs` (and maps `SM_USE_DEFAULT`) on entry
    /// (SmTol.cpp:109, SmTol.h:167-168): a negative tolerance runs as its absolute
    /// value (review of PR #136).
    #[test]
    fn negative_tolerance_runs_as_its_absolute_value() {
        let k = Kernel::default();
        let run = |tol: f64| {
            let mut fail: DropCurveFail<NoObject> = DropCurveFail::default();
            let r = plane().drop_curve_base(
                &k,
                &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                &point_curve(Point3::new(0.5, 0.5, 0.1)),
                &Extent1d::from_min_max(0.0, 1.0),
                tol,
                true,
                Some(DropFailRecord {
                    fail: &mut fail,
                    surface: None,
                    curve: None,
                }),
            );
            let o = r.map(|o| (o.uv_curves.len(), o.max_drop_to_surf, o.max_approx_dev));
            (format!("{o:?}"), fail.outcome, fail.create_path_type)
        };
        assert_eq!(run(-1.0), run(1.0));
        assert_eq!(run(-1.0e-4), run(1.0e-4));
        assert_eq!(
            run(crate::geom::tol::USE_DEFAULT),
            run(k.tolerances.zone_tol_3d / 2.0)
        );
    }

    #[test]
    fn restored_endpoints_keep_the_initial_approximation_recovery_policy() {
        let interval = Extent1d::from_min_max(0.0, 1.0);
        for code in [
            PointOutcome::NotConverging,
            PointOutcome::NotWithinTolerance,
        ] {
            for keep_all in [false, true] {
                let mut endpoint = DropPt::new(0.5, Some(false));
                endpoint.on_pole = Some(false);
                endpoint.leaving_domain = Some(false);
                endpoint.approx_dev = 0.5e-4;
                assert_eq!(
                    accepted_endpoint_status(code, &mut endpoint, &interval, keep_all, 1e-4,),
                    if keep_all {
                        PointOutcome::Success
                    } else {
                        code
                    }
                );
                assert_eq!(endpoint.good_drop == Some(true), keep_all);
                endpoint.good_drop = Some(false);
                endpoint.approx_dev = 1e-4;
                assert_eq!(
                    accepted_endpoint_status(code, &mut endpoint, &interval, keep_all, 1e-4,),
                    code,
                    "the existing strict approximation bound is retained"
                );
            }
            for (pole, leaving) in [(true, false), (false, true)] {
                let mut endpoint = DropPt::new(0.5, Some(false));
                endpoint.on_pole = Some(pole);
                endpoint.leaving_domain = Some(leaving);
                endpoint.approx_dev = 0.0;
                assert_eq!(
                    accepted_endpoint_status(code, &mut endpoint, &interval, true, 1e-4,),
                    PointOutcome::OutsideOfDomain,
                    "approximation recovery cannot accept an interior pole or exit"
                );
                assert_ne!(endpoint.good_drop, Some(true));
            }
        }
    }

    #[test]
    fn successful_redrops_reject_interior_poles_and_domain_exits() {
        let interval = Extent1d::from_min_max(0.0, 1.0);
        for (pole, leaving, expected) in [
            (Some(false), Some(false), PointOutcome::Success),
            (Some(true), Some(false), PointOutcome::OutsideOfDomain),
            (Some(false), Some(true), PointOutcome::OutsideOfDomain),
            (Some(true), Some(true), PointOutcome::OutsideOfDomain),
            (None, Some(false), PointOutcome::OutsideOfDomain),
            (Some(false), None, PointOutcome::OutsideOfDomain),
            (None, None, PointOutcome::OutsideOfDomain),
        ] {
            let mut end = DropPt::new(0.5, Some(false));
            end.on_pole = pole;
            end.leaving_domain = leaving;
            assert_eq!(
                checked_endpoint_status(PointOutcome::Success, &end, &interval),
                expected
            );
            // Reaching a pole or leaving at a curve endpoint remains allowed,
            // including the initial path's existing boundary roundoff allowance.
            for t in [0.0, EFF_ZERO / 2.0, 1.0] {
                end.t = t;
                assert_eq!(
                    checked_endpoint_status(PointOutcome::Success, &end, &interval),
                    PointOutcome::Success
                );
            }
        }
        // Checking an ordinary endpoint must not turn a failed solve into success.
        let mut end = DropPt::new(0.5, Some(false));
        end.on_pole = Some(false);
        end.leaving_domain = Some(false);
        assert_eq!(
            checked_endpoint_status(PointOutcome::NotConverging, &end, &interval),
            PointOutcome::NotConverging
        );
    }

    /// The redrop's own decision: a redrop that succeeded in its solve but landed on an
    /// interior pole or left the domain is refused (the caller then keeps the saved
    /// endpoint), and one at the curve's end or off both is taken.
    #[test]
    fn a_redrop_at_an_interior_pole_or_domain_exit_is_not_taken() {
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let redrop = |t: f64, pole: bool, leaving: bool| {
            let mut end = DropPt::new(t, Some(false));
            end.on_pole = Some(pole);
            end.leaving_domain = Some(leaving);
            end
        };
        let take =
            |end: DropPt| accepted_redrop(PointOutcome::Success, end, &interval, false, 1e-4);
        let ordinary = take(redrop(0.5, false, false)).expect("an ordinary redrop is taken");
        assert_eq!(ordinary.t, 0.5);
        assert!(take(redrop(0.5, true, false)).is_none());
        assert!(take(redrop(0.5, false, true)).is_none());
        assert!(take(redrop(1.0, true, true)).is_some());
        // the approximation recovery never takes an interior pole either
        assert!(accepted_redrop(
            PointOutcome::NotConverging,
            redrop(0.5, true, false),
            &interval,
            true,
            1e-4
        )
        .is_none());
    }

    #[test]
    fn subdivided_tolerant_seam_traces_keep_their_parameter_side() {
        // A closed, nonperiodic triangular tube. The source crosses its seam
        // tangentially within the drop tolerance, but its initial three-degree
        // departure defeats the one-degree iso-curve shortcut.
        let k = Kernel::default();
        let ring = [(1.0, 0.0), (-0.5, 1.0), (-0.5, -1.0), (1.0, 0.0)];
        let net = [0.0, 1.0]
            .into_iter()
            .map(|z| {
                ring.iter()
                    .map(|&(x, y)| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let nurb = crate::nurbs::srf_basic::Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let source = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(1.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 0.02, 1.0 / 3.0, NOW),
                    CPoint::new(1.0, -0.02, 2.0 / 3.0, NOW),
                    CPoint::new(1.0, 0.0, 1.0, NOW),
                ],
                3,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let out = surface
            .drop_curve_base::<NoObject>(
                &k,
                &Extent2d::from_bounds(0.0, 0.0, 1.0, 3.0),
                &source,
                &Extent1d::from_min_max(0.0, 1.0),
                0.01,
                true,
                None,
            )
            .unwrap();
        assert_eq!(out.uv_curves.len(), 2, "both seam sides remain available");
        for curve in &out.uv_curves {
            let (points, _) = curve.control_polygon().unwrap();
            assert!(
                points.windows(2).all(|p| (p[1].y - p[0].y).abs() < 1.5),
                "an arbitrarily short span must not carry a full seam jump: {points:?}"
            );
        }
        assert!(out.max_drop_to_surf <= 0.01, "{out:?}");
        assert!(out.max_approx_dev <= 0.01, "{out:?}");
    }

    /// The span walk polls the kernel's token once per step (#20575), so a drop stopped by a
    /// poll limit is stopped by the walk's own poll. A curve on a flat B-spline patch is
    /// dropped under a counting token: the unbounded drop gives a curve and a count of polls,
    /// and the same drop under a limit at each of those polls is refused as cancelled where it polls. The
    /// refusal at the walk's poll names this operation; the other polls of the drop (the start
    /// solve, the next-point solve) name their own. Without the walk's poll no limit would
    /// name this operation, so the assertion fails.
    #[test]
    fn a_poll_limit_stops_the_span_walk_with_its_own_refusal() {
        use crate::kernel::CancelToken;

        let net = [0.0, 1.0]
            .into_iter()
            .map(|u| {
                [0.0, 1.0]
                    .into_iter()
                    .map(|v| CPoint::new(u, v, 0.0, NOW))
                    .collect()
            })
            .collect();
        let nurb = crate::nurbs::srf_basic::Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let source = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.1, 0.1, 0.0, NOW),
                    CPoint::new(0.4, 0.9, 0.0, NOW),
                    CPoint::new(0.6, 0.1, 0.0, NOW),
                    CPoint::new(0.9, 0.9, 0.0, NOW),
                ],
                3,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let drop = |k: &Kernel| {
            surface.drop_curve_base::<NoObject>(
                k,
                &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                &source,
                &Extent1d::from_min_max(0.0, 1.0),
                1.0e-3,
                true,
                None,
            )
        };

        // no token: the drop makes its curve
        let free = drop(&Kernel::default()).unwrap();
        assert!(!free.uv_curves.is_empty());

        // a token that only counts: the polls the whole drop makes
        let counting = CancelToken::after_polls(u64::MAX);
        let mut k = Kernel::default();
        k.set_cancel_token(counting.clone());
        let counted = drop(&k).unwrap();
        assert_eq!(counted.uv_curves.len(), free.uv_curves.len());
        let total = counting.polls().unwrap();
        assert!(total > 0);

        // a limit at each poll stops the drop; one past the last lets it finish
        let mut refused_by_the_walk = 0;
        for limit in 1..=total {
            let mut k = Kernel::default();
            k.set_cancel_token(CancelToken::after_polls(limit));
            if let Err(SolidError::Cancelled { operation }) = drop(&k) {
                if operation == OP {
                    refused_by_the_walk += 1;
                }
            }
        }
        assert!(
            refused_by_the_walk > 0,
            "no limit stopped the drop at the span walk's own poll"
        );
        let mut k = Kernel::default();
        k.set_cancel_token(CancelToken::after_polls(total + 1));
        assert_eq!(drop(&k).unwrap().uv_curves.len(), free.uv_curves.len());
    }

    // ---- WR-100: the V degeneracy test ------------------------------------------------

    const WR100_NORMAL_KNOTS: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    const WR100_TINY_KNOTS: [f64; 6] = [0.0, 0.0, 0.0, 1.0e-15, 1.0e-15, 1.0e-15];

    /// The WR-100 witness surface (fixture `natural_domain_degeneracy.json`): a
    /// non-rational degree 2x2 B-spline over a 3x3 net, its `u`/`v` knot vectors given.
    fn wr100_surface(u: [f64; 6], v: [f64; 6]) -> Surface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 0.5, 0.1, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(0.5, 0.0, 0.1, NOW),
                CPoint::new(0.5, 0.5, 0.2, NOW),
                CPoint::new(0.5, 1.0, 0.1, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 0.5, 0.1, NOW),
                CPoint::new(1.0, 1.0, 0.0, NOW),
            ],
        ];
        Surface::from(
            BSplineSurface::from_data(2, 2, 2, 2, 5, 5, &net, &u, &v).expect("witness surface"),
        )
    }

    /// [`Surface::drop_curve`] (the public dispatch, not the private base) with the
    /// witness point curve at `(10, 10, 10)` over `domain` and a failure record.
    fn wr100_drop(
        k: &Kernel,
        surface: &Surface,
        domain: [f64; 4],
    ) -> (Result<PlaneDropCurve>, DropCurveFail<NoObject>) {
        let mut fail: DropCurveFail<NoObject> = DropCurveFail::default();
        let r = surface.drop_curve::<NoObject>(
            k,
            &Extent2d::from_bounds(domain[0], domain[1], domain[2], domain[3]),
            &point_curve(Point3::new(10.0, 10.0, 10.0)),
            &Extent1d::from_min_max(0.0, 1.0),
            1.0e-4,
            true,
            Some(DropFailRecord {
                fail: &mut fail,
                surface: None,
                curve: None,
            }),
            true,
        );
        (r, fail)
    }

    /// The V-degenerate witness: `sm_FixupKnotVector` collapses the `1e-15` span, so the
    /// natural domain is `[0,0,1,0]` (U length 1, V length 0), not a `1e-15` span. The
    /// natural lengths classify the degeneracy independently of the record's flags.
    #[test]
    fn wr100_v_domain_degeneracy_flag_reports_a_degenerate_v_surface() {
        let k = Kernel::default();
        let srf = wr100_surface(WR100_NORMAL_KNOTS, WR100_TINY_KNOTS);
        let nat = srf.natural_uv_domain_with_nurb(&k).expect("natural domain");
        assert_eq!((nat.x_length(), nat.y_length()), (1.0, 0.0));
        assert!(nat.x_length() >= EFF_ZERO);
        assert!(nat.y_length() < EFF_ZERO);

        let (r, fail) = wr100_drop(&k, &srf, [0.0, 1.0, 1.0, 1.0]);
        assert!(
            matches!(&r, Err(e) if e.intersect_failure().is_some() && e.sm_status() == Some(SM_ERR))
        );
        assert_eq!(
            fail.outcome,
            DropOutcome::Stopped(DropStop::DegenerateSurface)
        );
        assert_eq!(
            fail.create_path_type,
            CreateUvTrimCurvePathType::DegenSurfaceFail
        );
        assert_eq!((fail.degen_surf_u, fail.degen_surf_v), (0, 1));
    }

    /// The U-degenerate counterpart: U length 0 (degenerate) and V length 1, so with the
    /// fix the record's V flag is 0. The status and path were already `1034 / 17`:
    /// the U flag alone triggered the early exit; the wrong V flag only coincided.
    #[test]
    fn wr100_u_domain_degeneracy_keeps_its_status_and_clears_the_v_flag() {
        let k = Kernel::default();
        let srf = wr100_surface(WR100_TINY_KNOTS, WR100_NORMAL_KNOTS);
        let nat = srf.natural_uv_domain_with_nurb(&k).expect("natural domain");
        assert_eq!((nat.x_length(), nat.y_length()), (0.0, 1.0));
        assert!(nat.x_length() < EFF_ZERO);
        assert!(nat.y_length() >= EFF_ZERO);

        let (r, fail) = wr100_drop(&k, &srf, [1.0, 0.0, 1.0, 1.0]);
        assert!(
            matches!(&r, Err(e) if e.intersect_failure().is_some() && e.sm_status() == Some(SM_ERR))
        );
        assert_eq!(
            fail.outcome,
            DropOutcome::Stopped(DropStop::DegenerateSurface)
        );
        assert_eq!(
            fail.create_path_type,
            CreateUvTrimCurvePathType::DegenSurfaceFail
        );
        assert_eq!((fail.degen_surf_u, fail.degen_surf_v), (1, 0));
    }

    /// The positive control: both natural lengths are 1, so neither degeneracy applies
    /// (`1020 / 19` first-drop failure, both flags 0).
    #[test]
    fn wr100_normal_domain_is_unaffected_by_the_v_domain_fix() {
        let srf = wr100_surface(WR100_NORMAL_KNOTS, WR100_NORMAL_KNOTS);
        let k = Kernel::default();
        let nat = srf.natural_uv_domain_with_nurb(&k).expect("natural domain");
        assert_eq!((nat.x_length(), nat.y_length()), (1.0, 1.0));
        let (r, fail) = wr100_drop(&k, &srf, [0.0, 0.0, 1.0, 1.0]);
        // `FirstDropUncontainedFail` returns the (empty) output, not an error.
        assert!(r
            .expect("first drop failure returns the output")
            .uv_curves
            .is_empty());
        assert_eq!(
            (
                fail.outcome,
                fail.create_path_type,
                fail.degen_surf_u,
                fail.degen_surf_v,
            ),
            (
                DropOutcome::Stopped(DropStop::OutsideDomain),
                CreateUvTrimCurvePathType::FirstDropUncontainedFail,
                0,
                0
            )
        );
    }

    /// A plane patch over `[0, 2]^2` that is only `C0` in u across `u = 1`: the point
    /// `(x(u) + v / 2, stretch v, 0)` with `x = u` up to `u = 1` and `x = 1 + 3 (u - 1)`
    /// past it (cubic in u, the knot 1 three times; linear in v). `Su` is `(1, 0, 0)` before
    /// the line and `(3, 0, 0)` past it, and `Sv = (1/2, stretch, 0)` is not perpendicular
    /// to it.
    fn sheared_plane_with_a_c0_knot_line(stretch: f64) -> Surface {
        let net: Vec<Vec<CPoint>> = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 2.0, 3.0, 4.0]
            .iter()
            .map(|&x| {
                vec![
                    CPoint::new(x, 0.0, 0.0, NOW),
                    CPoint::new(x + 1.0, 2.0 * stretch, 0.0, NOW),
                ]
            })
            .collect();
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0];
        let v = [0.0, 0.0, 2.0, 2.0];
        Surface::from(BSplineSurface::from_data(6, 1, 3, 1, 10, 3, &net, &u, &v).unwrap())
    }

    /// The straight line `(1.6 + 0.05 t, 0.2 + 0.5 t, 1e-7)`, `t` in `[0, 3]`, 1e-7 above
    /// [`sheared_plane_with_a_c0_knot_line`], and its exact UV curve there: `v = 0.2 +
    /// 0.5 t` and `x - v / 2 = 1.5 - 0.2 t`, which is `1` at `t = 2.5`. Before that the
    /// line is past `u = 1`, `u = 1 + (0.5 - 0.2 t) / 3`; after it `u = 1.5 - 0.2 t`.
    /// So the UV curve is two straight pieces that meet on the knot line at a corner:
    /// its tangent is `(-0.2 / 3, 0.5)` before `t = 2.5` and `(-0.2, 0.5)` after.
    /// On the surface stretched in v (`stretch`) the line is stretched with it, and its UV
    /// curve is the same.
    fn line_across_the_knot_line(t: f64, stretch: f64) -> (Point3, Point2) {
        let w = 1.5 - 0.2 * t;
        let u = if w > 1.0 { 1.0 + (w - 1.0) / 3.0 } else { w };
        (
            Point3::new(1.6 + 0.05 * t, stretch * (0.2 + 0.5 * t), 1e-7),
            Point2::new(u, 0.2 + 0.5 * t),
        )
    }

    /// [`line_across_the_knot_line`] at a third of the speed, `(1.35 - 0.05 t, 0.2 +
    /// 0.1 t, 1e-7)`, `t` in `[0, 3]`: its exact UV curve is `v = 0.2 + 0.1 t` and
    /// `x - v / 2 = 1.25 - 0.1 t`, which is `1` at `t = 2.5`. The 3D speed is
    /// `sqrt(0.05^2 + 0.1^2)`, so a `t` step of a few `1e-6` moves the line by well
    /// under the pole tolerance.
    fn slow_line_across_the_knot_line(t: f64) -> (Point3, Point2) {
        let u = 1.25 - 0.1 * t;
        let v = 0.2 + 0.1 * t;
        (Point3::new(1.35 - 0.05 * t, v, 1e-7), Point2::new(u, v))
    }

    /// WR-753 in the drop: where the dropped curve crosses a `C0` knot line of the
    /// surface its UV curve turns a corner, so the pieces end on the line, the one that
    /// arrives with the tangent of the side it came from and the one that leaves with
    /// that of the side it runs to. The line of [`line_across_the_knot_line`] is dropped
    /// as one span (the crossing is found inside it) and as two spans that meet at the
    /// crossing (its drop point there is a rounding error off the line). Either way the
    /// UV curve is the exact one: two straight pieces, their joint on `u = 1` at `t =
    /// 2.5`, with the two closed-form tangents there. The line is off the surface (by a
    /// tenth of the tolerance), so each tangent is dropped onto an offset of the surface,
    /// which has to answer from the side asked; and `Su . C'` is positive where the line
    /// runs to smaller u, so the side cannot be read from its sign.
    ///
    /// Upstream's pieces share one tangent at every joint. Dropped as one span, the
    /// line was halved towards the crossing and left a piece 1.8e-4 long across it;
    /// dropped as two, the second span started with the first one's tangent, and was
    /// halved the same way.
    ///
    /// On the surface stretched 20 times in v (strongly uneven: its UV tolerance in u is
    /// about 7 times the one in v), a curve knot whose drop point lies beside the line,
    /// within half the UV tolerance but past the parameter zero (1e-7 in u, 1.5e-6 in t
    /// before the crossing or 5e-7 after it; T-5017's edge curve has such knots), is folded:
    /// the walk runs on past it, so the UV curve is the same two pieces. Ending a span at
    /// that knot left a sliver piece between it and the line.
    #[test]
    fn a_dropped_curve_turns_its_corner_on_the_surfaces_c0_knot_line() {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 0.0, 2.0, 2.0);
        let interval = Extent1d::from_min_max(0.0, 3.0);
        let polyline = |knots: &[f64], stretch: f64| {
            let points: Vec<Point3> = knots
                .iter()
                .map(|&t| line_across_the_knot_line(t, stretch).0)
                .collect();
            let mut multiplicities = vec![1; knots.len()];
            multiplicities[0] = 2;
            multiplicities[knots.len() - 1] = 2;
            Curve::from(
                BSplineCurve::create_canonical(&CanonicalData {
                    dim: 3,
                    degree: 1,
                    control_points: &points,
                    form: BSplineCurveForm::Unspecified,
                    knot_multiplicities: &multiplicities,
                    knots,
                    knot_type: KnotType::Unspecified,
                    weights: None,
                    trim: None,
                })
                .unwrap(),
            )
        };
        for (what, stretch, knots) in [
            ("one span", 1.0, &[0.0, 3.0][..]),
            ("two spans", 1.0, &[0.0, 2.5, 3.0][..]),
            ("one span, stretched", 20.0, &[0.0, 3.0][..]),
            (
                "a knot just before the line",
                20.0,
                &[0.0, 2.5 - 1.5e-6, 3.0][..],
            ),
            (
                "a knot just past the line",
                20.0,
                &[0.0, 2.5 + 5e-7, 3.0][..],
            ),
        ] {
            let surface = sheared_plane_with_a_c0_knot_line(stretch);
            let curve = polyline(knots, stretch);
            let dropped = surface
                .drop_curve::<NoObject>(&k, &domain, &curve, &interval, 1e-6, true, None, true)
                .unwrap();
            assert_eq!(dropped.uv_curves.len(), 1, "{what}");
            assert!(dropped.max_approx_dev < 1e-6, "{what}: {dropped:?}");
            let uv = &dropped.uv_curves[0];

            // two pieces, their joint at the crossing and on the knot line
            let (knots, _) = uv.knots(&k, None).unwrap();
            assert_eq!(knots.len(), 3, "{what}: {knots:?}");
            let joint = knots[1];
            assert!((joint - 2.5).abs() < 1e-6, "{what}: {joint}");
            assert_eq!(uv.evaluate_point(&k, joint).unwrap().x, 1.0, "{what}");

            // the tangent of each side, in closed form
            let arriving = uv.evaluate(&k, joint, 1, false, true).unwrap()[1];
            let leaving = uv.evaluate(&k, joint, 1, true, true).unwrap()[1];
            for (side, got, want) in [
                ("arriving", arriving, [-0.2 / 3.0, 0.5]),
                ("leaving", leaving, [-0.2, 0.5]),
            ] {
                assert!(
                    (got.x - want[0]).abs() < 1e-9 && (got.y - want[1]).abs() < 1e-9,
                    "{what}, {side}: {got:?}"
                );
            }

            // the exact UV curve, to the parameter zero the joint is placed within
            for i in 0..=3000 {
                let t = f64::from(i) * 1e-3;
                let got = uv.evaluate_point(&k, t).unwrap();
                let want = line_across_the_knot_line(t, stretch).1;
                assert!(
                    (got.x - want.x).abs() < 1e-7 && (got.y - want.y).abs() < 1e-7,
                    "{what} at {t}: {got:?}, exact {want:?}"
                );
            }
        }
    }

    /// A closed rational B-spline cylinder of radius `r` about Z from `z = 0` to `h`,
    /// closed in U (`[0, 1]`) or V (`[0, 1]`) depending on `closed_in_v`, seam at
    /// `(r, 0, z)`.
    fn closed_cylinder_surface(r: f64, h: f64, closed_in_v: bool) -> Surface {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let ring = [
            (r, 0.0, 1.0),
            (r, r, w),
            (0.0, r, 1.0),
            (-r, r, w),
            (-r, 0.0, 1.0),
            (-r, -r, w),
            (0.0, -r, 1.0),
            (r, -r, w),
            (r, 0.0, 1.0),
        ];
        let closed_knots = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let open_knots = vec![0.0, 0.0, h, h];
        let (net, p, q, u_knots, v_knots) = if closed_in_v {
            let net = [0.0, h]
                .into_iter()
                .map(|z| {
                    ring.iter()
                        .map(|&(x, y, wt)| CPoint::new(x * wt, y * wt, z * wt, wt))
                        .collect()
                })
                .collect();
            (net, 1, 2, open_knots, closed_knots)
        } else {
            let net = ring
                .iter()
                .map(|&(x, y, wt)| {
                    vec![
                        CPoint::new(x * wt, y * wt, 0.0, wt),
                        CPoint::new(x * wt, y * wt, h * wt, wt),
                    ]
                })
                .collect();
            (net, 2, 1, closed_knots, open_knots)
        };
        let nurb = crate::nurbs::srf_basic::Surface::new(net, p, q, u_knots, v_knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    #[test]
    fn crossing_a_closed_seam_splits_into_two_pieces_in_both_directions_and_axes() {
        let k = Kernel::default();
        let (r, h, d, a, tol) = (10.0, 40.0, 20.0, 3.0, 1e-6);

        for closed_in_v in [false, true] {
            let surface = closed_cylinder_surface(r, h, closed_in_v);
            let dom = surface.natural_uv_domain_with_nurb(&k).unwrap();
            for (y0, y1) in [(-a, a), (a, -a)] {
                let line = Curve::from(
                    BSplineCurve::create_line_segment(
                        3,
                        Point3::new(d, y0, 20.0),
                        Point3::new(d, y1, 20.0),
                    )
                    .unwrap(),
                );
                let ivl = line.natural_interval();
                let dropped = surface
                    .drop_and_trim_curve::<NoObject>(&k, &dom, &line, &ivl, tol, true, false, None)
                    .unwrap();
                assert_eq!(
                    dropped.uv_curves.len(),
                    2,
                    "closed_in_v={closed_in_v}, y={y0}->{y1}: expected 2 UV pieces"
                );
                let c0 = &dropped.uv_curves[0];
                let c1 = &dropped.uv_curves[1];
                let ivl0 = c0.natural_interval();
                let ivl1 = c1.natural_interval();
                assert!(
                    (ivl0.min() - ivl.min()).abs() < 1e-9
                        && (ivl0.max() - ivl1.min()).abs() < 1e-9
                        && (ivl1.max() - ivl.max()).abs() < 1e-9,
                    "pieces partition interval: {ivl0:?} and {ivl1:?}"
                );
                let end0 = c0.evaluate_point(&k, ivl0.max()).unwrap();
                let start1 = c1.evaluate_point(&k, ivl1.min()).unwrap();
                let (seam0, other0, seam1, other1) = if closed_in_v {
                    (end0.y, end0.x, start1.y, start1.x)
                } else {
                    (end0.x, end0.y, start1.x, start1.y)
                };
                assert!(
                    (seam0 - seam1).abs() > 0.99,
                    "opposite seam sides: end0={end0:?}, start1={start1:?}"
                );
                assert!(
                    (other0 - other1).abs() < 1e-6 && (other0 - 20.0).abs() < 1e-6,
                    "same height at seam: {other0} vs {other1}"
                );
                // Every sampled point lifts to the exact radial foot on the cylinder.
                for uv_c in &dropped.uv_curves {
                    let uivl = uv_c.natural_interval();
                    for i in 0..=10 {
                        let t = uivl.min() + (uivl.max() - uivl.min()) * (f64::from(i) / 10.0);
                        let uv = uv_c.evaluate_point(&k, t).unwrap();
                        let srf_pt = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                        let crv_pt = line.evaluate_point(&k, t).unwrap();
                        let rad = det::hypot(crv_pt.x, crv_pt.y);
                        let want = Point3::new(r * crv_pt.x / rad, r * crv_pt.y / rad, crv_pt.z);
                        assert!(
                            srf_pt.distance(want) < 5.0 * tol,
                            "closed_in_v={closed_in_v} at t={t}: {srf_pt:?} vs {want:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn crossing_a_closed_seam_twice_produces_three_pieces() {
        let k = Kernel::default();
        let surface = closed_cylinder_surface(10.0, 40.0, false);
        let dom = surface.natural_uv_domain_with_nurb(&k).unwrap();
        // Cubic curve in x = 20 with y control points (-2, +5, +5, -2): crosses y = 0 twice.
        let wave = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(20.0, -2.0, 10.0, NOW),
                    CPoint::new(20.0, 5.0, 16.0, NOW),
                    CPoint::new(20.0, 5.0, 24.0, NOW),
                    CPoint::new(20.0, -2.0, 30.0, NOW),
                ],
                3,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let dropped = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &dom,
                &wave,
                &wave.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert_eq!(dropped.uv_curves.len(), 3, "two seam crossings -> 3 pieces");
        let ivls: Vec<_> = dropped
            .uv_curves
            .iter()
            .map(Curve::natural_interval)
            .collect();
        assert!(
            (ivls[0].min() - 0.0).abs() < 1e-9
                && (ivls[0].max() - ivls[1].min()).abs() < 1e-9
                && (ivls[1].max() - ivls[2].min()).abs() < 1e-9
                && (ivls[2].max() - 1.0).abs() < 1e-9,
            "pieces must partition [0, 1]: {ivls:?}"
        );
        for pair in dropped.uv_curves.windows(2) {
            let end_prev = pair[0]
                .evaluate_point(&k, pair[0].natural_interval().max())
                .unwrap();
            let start_next = pair[1]
                .evaluate_point(&k, pair[1].natural_interval().min())
                .unwrap();
            assert!(
                (end_prev.x - start_next.x).abs() > 0.99
                    && (end_prev.y - start_next.y).abs() < 1e-6,
                "crossing must jump seam at matching height: {end_prev:?} -> {start_next:?}"
            );
        }
        for uv_c in &dropped.uv_curves {
            let uivl = uv_c.natural_interval();
            for i in 0..=10 {
                let t = uivl.min() + (uivl.max() - uivl.min()) * (f64::from(i) / 10.0);
                let uv = uv_c.evaluate_point(&k, t).unwrap();
                let srf_pt = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                let crv_pt = wave.evaluate_point(&k, t).unwrap();
                let rad = det::hypot(crv_pt.x, crv_pt.y);
                let want = Point3::new(10.0 * crv_pt.x / rad, 10.0 * crv_pt.y / rad, crv_pt.z);
                assert!(
                    srf_pt.distance(want) < 5e-6,
                    "double-crossing lift mismatch at t={t}: {srf_pt:?} vs {want:?}"
                );
            }
        }
    }

    #[test]
    fn sub_domain_and_non_seam_exit_do_not_wrap_or_leak_partial_pieces() {
        let k = Kernel::default();
        let surface = closed_cylinder_surface(10.0, 40.0, false);
        let full_dom = surface.natural_uv_domain_with_nurb(&k).unwrap();

        // 1. Half-cylinder sub-domain [0, 0.5]: u = 0 is a face boundary, not an interior seam.
        let half_dom = Extent2d::from_bounds(0.0, 0.0, 0.5, 40.0);
        let across_zero = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(20.0, 2.0, 20.0),
                Point3::new(20.0, -2.0, 20.0),
            )
            .unwrap(),
        );
        let out_half = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &half_dom,
                &across_zero,
                &across_zero.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert!(
            out_half.uv_curves.is_empty(),
            "half-cylinder must not wrap across u = 0"
        );

        // 1b. Slightly inset domain [1e-8, 1.0]: u = 0 lies outside the working drop domain,
        // so wrapping must stay disabled (while the full-domain control still splits).
        let inset_dom = Extent2d::from_bounds(1e-8, 0.0, 1.0, 40.0);
        let out_inset = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &inset_dom,
                &across_zero,
                &across_zero.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert!(
            out_inset.uv_curves.is_empty(),
            "inset drop domain [1e-8, 1] must not wrap to u = 0 outside the domain"
        );
        let out_full_ctrl = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &full_dom,
                &across_zero,
                &across_zero.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert_eq!(
            out_full_ctrl.uv_curves.len(),
            2,
            "full-domain control must still split into 2 pieces across the seam"
        );

        // 2. Full cylinder, curve crosses the U seam and then exits the top (z = 45 > 40):
        // abandoning the trace must not leave the pre-seam piece behind.
        let exits_top = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(20.0, -2.0, 25.0),
                Point3::new(20.0, 2.0, 45.0),
            )
            .unwrap(),
        );
        let out_exit = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &full_dom,
                &exits_top,
                &exits_top.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert!(
            out_exit.uv_curves.is_empty(),
            "exiting a non-seam boundary after crossing a seam must abandon atomically"
        );

        // 3. Full cylinder, curve crosses the U seam, reaches the top boundary (z = 40) at a
        // knot, and exits past z = 40 by less than `approx_tol_3d` (with 3D end gap >> tol):
        // the short-tail exit allowance must also roll back the pre-seam piece atomically.
        let short_exit_top = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(20.0, -2.0, 30.0, NOW),
                    CPoint::new(20.0, 2.0, 40.0, NOW),
                    CPoint::new(20.0, 2.0, 40.0 + 5e-7, NOW),
                ],
                1,
                vec![0.0, 0.0, 0.999_999, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let out_short_exit = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &full_dom,
                &short_exit_top,
                &short_exit_top.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert!(
            out_short_exit.uv_curves.is_empty(),
            "short-tail non-seam exit after crossing a seam must roll back partial pieces"
        );

        // 4. Single-piece `drop_curve_base` keeps its contract of never returning partial-interval
        // seam-split pieces (callers such as `srf_srf_intersection` expect each UV curve to cover
        // the whole interval).
        let out_base = surface
            .drop_curve_base::<NoObject>(
                &k,
                &full_dom,
                &across_zero,
                &across_zero.natural_interval(),
                1e-6,
                true,
                None,
            )
            .unwrap();
        assert!(
            out_base.uv_curves.is_empty(),
            "single-piece drop_curve_base must not split across a closed seam"
        );
    }

    #[test]
    fn seam_crossing_refuses_no_foot_probe_and_enforces_approx_tol_3d() {
        let k = Kernel::default();
        let surface = closed_cylinder_surface(10.0, 40.0, false);
        let dom = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let seam_wrap = SeamWrap::new(true, false, &dom, &dom);
        let tol = 1e-4;

        // 1. `drop_point_near_seam` holds every probe to `approx_tol_3d` (matching
        // `DropPt::set_properties`), rejecting a point displaced past the top rim by 2 * tol
        // along the cylinder axis (normal-line deviation = 2 * tol, drop distance = 0).
        let above_rim = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(10.0, 0.0, 40.0 + 2.0 * tol),
                Point3::new(10.0, 0.1, 40.0 + 2.0 * tol),
            )
            .unwrap(),
        );
        let no_foot = drop_point_near_seam(
            &k,
            &surface,
            &dom,
            seam_wrap,
            &above_rim,
            0.0,
            Point2::new(0.0, 40.0),
            tol,
        )
        .unwrap();
        assert!(
            no_foot.is_none(),
            "normal-line deviation 2*tol must be rejected under approx_tol_3d: {no_foot:?}"
        );

        // 1b. Negative signed drop (`drop_param = -9` on the inward side of the radius-10
        // cylinder) keeps the same signed `max(1, drop_param) * approx_tol_3d = tol` gate
        // as `DropPt::set_properties`, rejecting a `2 * tol` residual.
        let inward_above_rim = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(1.0, 0.0, 40.0 + 2.0 * tol),
                Point3::new(1.0, 0.1, 40.0 + 2.0 * tol),
            )
            .unwrap(),
        );
        let no_inward_foot = drop_point_near_seam(
            &k,
            &surface,
            &dom,
            seam_wrap,
            &inward_above_rim,
            0.0,
            Point2::new(0.0, 40.0),
            tol,
        )
        .unwrap();
        assert!(
            no_inward_foot.is_none(),
            "negative signed drop with 2*tol residual must be rejected: {no_inward_foot:?}"
        );

        // 2. A curve whose endpoints lie on opposite sides of the U seam at z = 20, but whose
        // midpoint probe (t = 0.5) rises to z = 45 above the cylinder top before returning to
        // cross the seam at z = 20: `drop_point_near_seam` returns `None` at t = 0.5, and
        // `seam_crossing` must return `None` rather than falling back to an unchecked residual.
        let detour = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(20.0, -1.0, 20.0, NOW),
                    CPoint::new(20.0, -0.4, 45.0, NOW),
                    CPoint::new(20.0, 0.0, 20.0, NOW),
                    CPoint::new(20.0, 1.0, 20.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 0.5, 0.75, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let start_uv = drop_point_near_seam(
            &k,
            &surface,
            &dom,
            seam_wrap,
            &detour,
            0.0,
            Point2::new(0.99, 20.0),
            tol,
        )
        .unwrap()
        .expect("start endpoint must drop cleanly");
        let end_uv = drop_point_near_seam(
            &k,
            &surface,
            &dom,
            seam_wrap,
            &detour,
            1.0,
            Point2::new(0.01, 20.0),
            tol,
        )
        .unwrap()
        .expect("end endpoint must drop cleanly");
        let mut start = DropPt::new(0.0, Some(false));
        let crv0 = detour.evaluate(&k, 0.0, 2, false, true).unwrap();
        for (dst, src) in start.crv_pd.iter_mut().zip(crv0.iter()) {
            *dst = *src;
        }
        start.uv_pd[0] = start_uv;
        let mut offset = DropOffset::new(0.0, SS_NONE);
        let status = start
            .set_properties(&k, &surface, &mut offset, SS_NONE, tol, &dom, false)
            .unwrap();
        assert_eq!(status, PointOutcome::Success);

        let crossing = seam_crossing(
            &k,
            &surface,
            &mut offset,
            SS_NONE,
            &dom,
            seam_wrap,
            SurfParamType::U,
            &detour,
            tol,
            true,
            &start,
            1.0,
            end_uv,
        )
        .unwrap();
        assert!(
            crossing.is_none(),
            "seam_crossing must reject a bracket whose probe has no normal foot: {crossing:?}"
        );
    }

    #[test]
    fn seam_touch_at_knot_and_doubly_closed_single_axis_wrap() {
        let k = Kernel::default();
        let surface = closed_cylinder_surface(10.0, 40.0, false);
        let dom = surface.natural_uv_domain_with_nurb(&k).unwrap();

        // 1. V-shaped polyline approaching the U seam transversely (~76 deg > 30 deg dead
        // band) from y < 0 (u near 1.0), touching the seam at its interior knot t = 0.5, and
        // turning back into y < 0: the incoming tangent classifies the knot as leaving, but
        // the outgoing tangent points back into the arriving chart, so the drop must stay on
        // the arriving side without wrapping to u = 0.
        let bounce = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(20.0, -4.0, 19.0, NOW),
                    CPoint::new(20.0, 0.0, 20.0, NOW),
                    CPoint::new(20.0, -4.0, 21.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 0.5, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let out_bounce = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &dom,
                &bounce,
                &bounce.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert_eq!(
            out_bounce.uv_curves.len(),
            2,
            "touch-and-turn at seam knot flushes at the corner knot on the arriving chart: {:?}",
            out_bounce.uv_curves.len()
        );
        let ivl0 = out_bounce.uv_curves[0].natural_interval();
        let ivl1 = out_bounce.uv_curves[1].natural_interval();
        assert!(
            (ivl0.min() - 0.0).abs() < 1e-9
                && (ivl0.max() - 0.5).abs() < 1e-9
                && (ivl1.min() - 0.5).abs() < 1e-9
                && (ivl1.max() - 1.0).abs() < 1e-9,
            "touch-and-turn must partition [0, 1] at the corner knot 0.5: {ivl0:?}, {ivl1:?}"
        );
        let arrive_uv = out_bounce.uv_curves[0]
            .evaluate_point(&k, ivl0.max())
            .unwrap();
        let depart_uv = out_bounce.uv_curves[1]
            .evaluate_point(&k, ivl1.min())
            .unwrap();
        assert!(
            (arrive_uv.x - 1.0).abs() < 1e-9
                && (depart_uv.x - 1.0).abs() < 1e-9
                && (arrive_uv.y - depart_uv.y).abs() < 1e-6,
            "touch-and-turn must stay on u = 1.0 without wrapping to u = 0: {arrive_uv:?} -> {depart_uv:?}"
        );
        for uv_c in &out_bounce.uv_curves {
            let uivl = uv_c.natural_interval();
            for i in 0..=10 {
                let t = uivl.min() + (uivl.max() - uivl.min()) * (f64::from(i) / 10.0);
                let uv = uv_c.evaluate_point(&k, t).unwrap();
                assert!(
                    uv.x > 0.5,
                    "touch-and-turn at t={t} must stay on the u -> 1 side, got {uv:?}"
                );
                let srf_pt = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                let crv_pt = bounce.evaluate_point(&k, t).unwrap();
                let rad = det::hypot(crv_pt.x, crv_pt.y);
                let want = Point3::new(10.0 * crv_pt.x / rad, 10.0 * crv_pt.y / rad, crv_pt.z);
                assert!(
                    srf_pt.distance(want) < 5e-6,
                    "touch-and-turn lift mismatch at t={t}: {srf_pt:?} vs {want:?}"
                );
            }
        }

        // 2. Doubly closed seam wrap: a U-seam event at (UMax, VMax - delta) where V's root
        // occurs at a later source parameter (even when `delta <= other_zero` with small `v'`,
        // or inside V's zone band) must wrap ONLY U, leaving V unchanged so arriving and
        // departing UVs name the same 3D point; only a simultaneous corner crossing (both
        // roots within `t_zero` of `pt.t`) wraps both axes.
        let both_wrap = SeamWrap::new(true, true, &dom, &dom);
        let t_zero = EFF_ZERO_PARAM * 2.0;
        let delta = 1e-4;
        let mut pt = DropPt::new(0.5, Some(false));
        pt.uv_pd[0] = Point2::new(1.0, 40.0 - delta);
        pt.uv_pd[1] = Vec2::new(1.0, 1.0);
        pt.on_pole = Some(false);
        pt.leaving_domain = Some(true);
        let (arr, dep, crossed) = both_wrap
            .exit_crossing(&k, &surface, &pt, &dom, 1e-3, 1e-3, t_zero)
            .unwrap()
            .expect("U exit must be recognized");
        assert_eq!(crossed, CrossedSeam { u: true, v: false });
        assert_eq!(arr, Point2::new(1.0, 40.0 - delta));
        assert_eq!(dep, Point2::new(0.0, 40.0 - delta));
        assert_eq!(
            both_wrap
                .wrap_for_outgoing(
                    &k,
                    &surface,
                    &dom,
                    &bounce,
                    0.5,
                    1.0,
                    arr,
                    Vec2::new(1.0, 1.0),
                    1e-6,
                    1e-6,
                    1e-6,
                    crossed,
                )
                .unwrap(),
            Some(Point2::new(0.0, 40.0 - delta))
        );
        // Outgoing tangent turning back into the arriving chart must not wrap.
        assert_eq!(
            both_wrap
                .wrap_for_outgoing(
                    &k,
                    &surface,
                    &dom,
                    &bounce,
                    0.5,
                    1.0,
                    arr,
                    Vec2::new(-1.0, 1.0),
                    1e-6,
                    1e-6,
                    1e-6,
                    crossed,
                )
                .unwrap(),
            None
        );

        // 2b. Proximity-only trap: V lies within `other_zero` (`1e-8`) of VMax with positive
        // `dv/dt = 1e-6`, so V's actual crossing parameter is `t + 0.01 >> t + t_zero`.
        // `exit_crossing` must wrap ONLY U and leave V unwrapped until its own crossing.
        pt.uv_pd[0] = Point2::new(1.0, 40.0 - 1e-8);
        pt.uv_pd[1] = Vec2::new(1.0, 1e-6);
        let (arr_later, dep_later, crossed_later) = both_wrap
            .exit_crossing(&k, &surface, &pt, &dom, 1e-3, 1e-3, t_zero)
            .unwrap()
            .expect("U exit must be recognized");
        assert_eq!(crossed_later, CrossedSeam { u: true, v: false });
        assert_eq!(arr_later, Point2::new(1.0, 40.0 - 1e-8));
        assert_eq!(dep_later, Point2::new(0.0, 40.0 - 1e-8));

        // 3. Zero first-order outgoing U tangent at a curve knot: distinguish a second-order
        // crossing (`y = +(t - 0.5)^2`, crosses to the `u = 0` side) from its mirror-image
        // second-order bounce (`y = -(t - 0.5)^2`, stays on the `u = 1` side).
        for (is_crossing, end_y) in [(true, 4.0_f64), (false, -4.0_f64)] {
            let curve_2nd = Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(
                    vec![
                        CPoint::new(20.0, -4.0, 19.0, NOW),
                        CPoint::new(20.0, -2.0, 19.5, NOW),
                        CPoint::new(20.0, 0.0, 20.0, NOW),
                        CPoint::new(20.0, 0.0, 21.0, NOW),
                        CPoint::new(20.0, end_y, 22.0, NOW),
                    ],
                    2,
                    vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
                )
                .unwrap(),
                3,
                false,
            ));
            let dropped = surface
                .drop_and_trim_curve::<NoObject>(
                    &k,
                    &dom,
                    &curve_2nd,
                    &curve_2nd.natural_interval(),
                    1e-6,
                    true,
                    false,
                    None,
                )
                .unwrap();
            assert_eq!(
                dropped.uv_curves.len(),
                2,
                "is_crossing={is_crossing}: expected 2 UV pieces split at knot 0.5"
            );
            let ivl0 = dropped.uv_curves[0].natural_interval();
            let ivl1 = dropped.uv_curves[1].natural_interval();
            assert!(
                (ivl0.min() - 0.0).abs() < 1e-9
                    && (ivl0.max() - 0.5).abs() < 1e-9
                    && (ivl1.min() - 0.5).abs() < 1e-9
                    && (ivl1.max() - 1.0).abs() < 1e-9,
                "is_crossing={is_crossing}: pieces must partition [0, 1] at 0.5: {ivl0:?}, {ivl1:?}"
            );
            let arrive = dropped.uv_curves[0].evaluate_point(&k, ivl0.max()).unwrap();
            let depart = dropped.uv_curves[1].evaluate_point(&k, ivl1.min()).unwrap();
            assert!(
                (arrive.x - 1.0).abs() < 1e-9,
                "is_crossing={is_crossing}: arriving piece must end on u = 1.0, got {arrive:?}"
            );
            if is_crossing {
                assert!(
                    depart.x.abs() < 1e-9,
                    "second-order crossing must wrap departing piece to u = 0.0, got {depart:?}"
                );
                let after = dropped.uv_curves[1].evaluate_point(&k, 0.75).unwrap();
                assert!(
                    after.x < 0.5,
                    "second-order crossing must stay on the u > 0 side, got {after:?}"
                );
            } else {
                assert!(
                    (depart.x - 1.0).abs() < 1e-9,
                    "second-order bounce must stay on u = 1.0, got {depart:?}"
                );
                let after = dropped.uv_curves[1].evaluate_point(&k, 0.75).unwrap();
                assert!(
                    after.x > 0.5,
                    "second-order bounce must stay on the u < 1 side, got {after:?}"
                );
            }
            for uv_c in &dropped.uv_curves {
                let uivl = uv_c.natural_interval();
                for i in 0..=10 {
                    let t = uivl.min() + (uivl.max() - uivl.min()) * (f64::from(i) / 10.0);
                    let uv = uv_c.evaluate_point(&k, t).unwrap();
                    let srf_pt = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                    let crv_pt = curve_2nd.evaluate_point(&k, t).unwrap();
                    let rad = det::hypot(crv_pt.x, crv_pt.y);
                    let want = Point3::new(10.0 * crv_pt.x / rad, 10.0 * crv_pt.y / rad, crv_pt.z);
                    assert!(
                        srf_pt.distance(want) < 5e-6,
                        "is_crossing={is_crossing} lift mismatch at t={t}: {srf_pt:?} vs {want:?}"
                    );
                }
            }
        }

        // 4. Shallow transverse crossing (~26.6 deg, inside `DropPt::set_properties`'s 30 deg
        // dead band) whose interior curve knot lands directly on the seam at t = 0.5: must
        // split into 2 UV pieces meeting on opposite seam sides just like a crossing between
        // knots.
        let shallow_knot = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(20.0, -0.5, 19.0, NOW),
                    CPoint::new(20.0, 0.0, 20.0, NOW),
                    CPoint::new(20.0, 0.5, 21.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 0.5, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let out_shallow = surface
            .drop_and_trim_curve::<NoObject>(
                &k,
                &dom,
                &shallow_knot,
                &shallow_knot.natural_interval(),
                1e-6,
                true,
                false,
                None,
            )
            .unwrap();
        assert_eq!(
            out_shallow.uv_curves.len(),
            2,
            "shallow crossing at knot t=0.5 must split into 2 pieces"
        );
        let sivl0 = out_shallow.uv_curves[0].natural_interval();
        let sivl1 = out_shallow.uv_curves[1].natural_interval();
        assert!(
            (sivl0.min() - 0.0).abs() < 1e-9
                && (sivl0.max() - 0.5).abs() < 1e-9
                && (sivl1.min() - 0.5).abs() < 1e-9
                && (sivl1.max() - 1.0).abs() < 1e-9,
            "shallow knot crossing must partition [0, 1] at 0.5: {sivl0:?}, {sivl1:?}"
        );
        let s_arr = out_shallow.uv_curves[0]
            .evaluate_point(&k, sivl0.max())
            .unwrap();
        let s_dep = out_shallow.uv_curves[1]
            .evaluate_point(&k, sivl1.min())
            .unwrap();
        assert!(
            (s_arr.x - 1.0).abs() < 1e-9
                && s_dep.x.abs() < 1e-9
                && (s_arr.y - 20.0).abs() < 1e-6
                && (s_dep.y - 20.0).abs() < 1e-6,
            "shallow knot crossing must jump seam cleanly: {s_arr:?} -> {s_dep:?}"
        );

        // 5. `snapped_exit_crossing` must re-check `max(1, drop_to_surf) * approx_tol_3d` at
        // the snapped seam UV and reject an endpoint whose snap violates that gate.
        let seam_wrap = SeamWrap::new(true, false, &dom, &dom);
        let mut off_seam_pt = DropPt::new(0.5, Some(false));
        off_seam_pt.crv_pd[0] = Point3::new(20.0, -0.05, 20.0);
        off_seam_pt.crv_pd[1] = Vec3::new(0.0, 1.0, 0.0);
        off_seam_pt.uv_pd[0] = Point2::new(1.0 - 4e-4, 20.0);
        off_seam_pt.uv_pd[1] = Vec2::new(1.0, 0.0);
        off_seam_pt.on_pole = Some(false);
        off_seam_pt.leaving_domain = Some(true);
        let mut offset = DropOffset::new(0.0, SS_NONE);
        let rejected = seam_wrap
            .snapped_exit_crossing(
                &k,
                &surface,
                &mut offset,
                SS_NONE,
                &off_seam_pt,
                &dom,
                1e-3,
                1e-3,
                1e-6,
                t_zero,
            )
            .unwrap();
        assert!(
            rejected.is_none(),
            "snapped_exit_crossing must reject a snap whose stored UV fails approx_tol_3d: {rejected:?}"
        );
    }

    /// The plane `(u, v, 0)` over `[0, 3] x [0, 1]` as a bilinear B-spline patch, so its
    /// drop is the general one (a `Plane` maps a curve onto itself without tracing it).
    fn bilinear_plane() -> Surface {
        let net: Vec<Vec<CPoint>> = [0.0, 3.0]
            .iter()
            .map(|&x| vec![CPoint::new(x, 0.0, 0.0, NOW), CPoint::new(x, 1.0, 0.0, NOW)])
            .collect();
        let u = [0.0, 0.0, 3.0, 3.0];
        let v = [0.0, 0.0, 1.0, 1.0];
        Surface::from(BSplineSurface::from_data(1, 1, 1, 1, 3, 3, &net, &u, &v).unwrap())
    }

    /// The B-spline of `degree` through the Bezier pieces of `points` over `knots`, each
    /// interior knot of multiplicity `degree`.
    fn bezier_pieces(degree: usize, points: &[Point3], knots: &[f64]) -> Curve {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let mut multiplicities = vec![degree; knots.len()];
        multiplicities[0] = degree + 1;
        multiplicities[knots.len() - 1] = degree + 1;
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree,
                control_points: points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &multiplicities,
                knots,
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        )
    }

    /// A span leaving a knot where the curve slows down. The polyline `(0, 0.5, 0)`,
    /// `(1, 0.5, 0)`, `(2, 0.5, 0)` with knots `0`, `0.2`, `1.2` runs at speed 5, then at
    /// speed 1: one straight line whose parameterisation is not `C1` at `t = 0.2`. On
    /// [`bilinear_plane`] its exact UV curve is `u = 5 t`, then `u = 0.8 + t`, with `v = 0.5`,
    /// and each span's Hermite is that curve once its end tangents are the curve's own.
    /// Upstream started the span after the knot with the tangent the span before arrived
    /// with, `u' = 5` against `1`. A Hermite with `u' = 5` at its start, `1` at its end and a
    /// chord of `1` per unit parameter has the derivative `12 s^2 - 16 s + 5` (Bernstein
    /// coefficients `5`, `-3`, `1`), least `-1/3` at `s = 2/3`: it runs back inside itself at
    /// any length, and is kept once short enough to pass the distance test.
    #[test]
    fn a_drop_span_leaving_a_curve_knot_where_the_curve_slows_starts_with_the_speed_ahead() {
        let k = Kernel::default();
        let surface = bilinear_plane();
        let domain = Extent2d::from_bounds(0.0, 0.0, 3.0, 1.0);
        let interval = Extent1d::from_min_max(0.0, 1.2);
        let points = [0.0, 1.0, 2.0].map(|x| Point3::new(x, 0.5, 0.0));
        let curve = bezier_pieces(1, &points, &[0.0, 0.2, 1.2]);
        let dropped = surface
            .drop_curve::<NoObject>(&k, &domain, &curve, &interval, 1e-3, true, None, true)
            .unwrap();
        assert_eq!(dropped.uv_curves.len(), 1, "{dropped:?}");
        let uv = &dropped.uv_curves[0];
        let exact = |t: f64| if t <= 0.2 { 5.0 * t } else { 0.8 + t };
        let (mut least, mut worst) = (f64::MAX, 0.0_f64);
        for i in 0..=12_000 {
            let t = f64::from(i) * 1e-4;
            let d = uv.evaluate(&k, t, 1, true, true).unwrap();
            least = least.min(d[1].x);
            worst = worst
                .max((d[0].x - exact(t)).abs())
                .max((d[0].y - 0.5).abs());
        }
        assert!(
            least > 0.0 && worst < 1e-12,
            "least u' {least} (the fold's is -1/3), {worst} off the exact UV curve"
        );
        assert_eq!(uv.knots(&k, None).unwrap().0, vec![0.0, 0.2, 1.2]);
    }

    /// Two knots of the dropped curve all but on one another, inside it: the parabola
    /// `u = t`, `v = t^2 / 8` on [`bilinear_plane`], in pieces with knots at `1` and `1 + gap`.
    /// A span between them has its four control points within `gap`, which
    /// `SmBSplineCurve::Test #15` refuses under its pole tolerance of `1e-6`: where the two are
    /// one but for rounding, a tenth of that, the walk runs on past the second knot. Farther
    /// apart both knots stay, also just inside the pole tolerance (solidcraft#39078), and so do
    /// two close ones where the curve changes speed at the second.
    #[test]
    fn two_curve_knots_all_but_on_one_another_leave_no_sliver_span() {
        let k = Kernel::default();
        let surface = bilinear_plane();
        let domain = Extent2d::from_bounds(0.0, 0.0, 3.0, 1.0);
        let interval = Extent1d::from_min_max(0.0, 2.0);
        let trim = |gap: f64, end: f64| {
            // `t^2` over `[a, b]` has the Bernstein coefficients `a^2`, `a b`, `b^2`
            let at = |x: f64, a: f64, b: f64| Point3::new(x, a * b / 8.0, 0.0);
            let near = 1.0 + gap;
            let points = [
                at(0.0, 0.0, 0.0),
                at(0.5, 0.0, 1.0),
                at(1.0, 1.0, 1.0),
                at(1.0 + gap / 2.0, 1.0, near),
                at(near, near, near),
                at((near + end) / 2.0, near, 2.0),
                at(end, 2.0, 2.0),
            ];
            let curve = bezier_pieces(2, &points, &[0.0, 1.0, near, 2.0]);
            let dropped = surface
                .drop_curve::<NoObject>(&k, &domain, &curve, &interval, 1e-5, true, None, true)
                .unwrap();
            assert_eq!(dropped.uv_curves.len(), 1, "{dropped:?}");
            let uv = &dropped.uv_curves[0];
            let worst = (0..=2000)
                .map(|i| {
                    let t = f64::from(i) * 1e-3;
                    let u = if t <= near {
                        t
                    } else {
                        end - (end - near) * (2.0 - t) / (2.0 - near)
                    };
                    let p = uv.evaluate_point(&k, t).unwrap();
                    (p.x - u).abs().max((p.y - t * t / 8.0).abs())
                })
                .fold(0.0_f64, f64::max);
            assert!(worst < 1e-6, "{worst} off the exact UV curve");
            uv.knots(&k, None).unwrap().0
        };
        for gap in [4e-9, 5e-8] {
            let knots = trim(gap, 2.0);
            assert!(knots.contains(&1.0), "{gap}: {knots:?}");
            assert!(
                knots.windows(2).all(|w| w[1] - w[0] > 1e-6),
                "{gap}: {knots:?}"
            );
        }
        for (gap, end) in [(1e-3, 2.0), (9.7e-7, 2.0), (5e-7, 2.0), (5e-8, 3.0)] {
            let knots = trim(gap, end);
            assert!(
                knots.contains(&1.0) && knots.contains(&(1.0 + gap)),
                "{gap}: {knots:?}"
            );
        }
    }

    /// Guards the start's boundary state, which stays the walk's: a full re-drop of the start
    /// loses the trim. A curve along the side `v = 0` of
    /// [`bilinear_plane`]: the straight quadratic `(0, 0)` to `(1, 0)` over `t` in `[0, 1]`,
    /// speed 1, then the quadratic `(1, 0)`, `(1.002, -1.4e-3)`, `(2, 0)` over `[1, 2]`, which
    /// leaves the knot at velocity `(4e-3, -2.8e-3)`, 35 degrees out of the domain, and stays
    /// within `7e-4` of the side (`y = -2.8e-3 s (1 - s)`), inside the tolerance of `1e-3`. Its
    /// trim runs along the side over the whole interval, to `(2, 0)`. Taking the boundary
    /// state of the start dropped again with the derivative ahead, and not only its tangent,
    /// marks it as leaving the domain, and the walk gives the whole curve up.
    #[test]
    fn a_drop_along_the_domains_side_goes_on_past_a_curve_knot_that_turns_out_of_it() {
        let k = Kernel::default();
        let surface = bilinear_plane();
        let domain = Extent2d::from_bounds(0.0, 0.0, 3.0, 1.0);
        let interval = Extent1d::from_min_max(0.0, 2.0);
        let points = [
            (0.0, 0.0),
            (0.5, 0.0),
            (1.0, 0.0),
            (1.002, -1.4e-3),
            (2.0, 0.0),
        ]
        .map(|(x, y)| Point3::new(x, y, 0.0));
        let curve = bezier_pieces(2, &points, &[0.0, 1.0, 2.0]);
        let tol = 1e-3;
        let dropped = surface
            .drop_curve::<NoObject>(&k, &domain, &curve, &interval, tol, true, None, true)
            .unwrap();
        assert_eq!(dropped.uv_curves.len(), 1, "{dropped:?}");
        let uv = &dropped.uv_curves[0];
        let ivl = uv.natural_interval();
        assert_eq!((ivl.min(), ivl.max()), (0.0, 2.0));
        let end = uv.evaluate_point(&k, 2.0).unwrap();
        assert!(
            (end.x - 2.0).abs() < 1e-9 && end.y.abs() < 1e-9,
            "ends at {end:?}"
        );
        for i in 0..=2000 {
            let t = f64::from(i) * 1e-3;
            let p = uv.evaluate_point(&k, t).unwrap();
            let c = curve.evaluate_point(&k, t).unwrap();
            assert!(
                det::hypot(p.x - c.x, p.y - c.y) <= tol,
                "at {t}: uv {p:?}, curve {c:?}"
            );
        }
    }

    /// A knot on a side of the domain keeps its tangent. The polyline `(0, 0, 0)`, `(1, 0, 0)`,
    /// `(1, 0, 1)` with knots `0`, `1`, `2` on the plane `(u, 0, v)` over `[0, 3] x [0, 2]` made
    /// by extrusion, a surface whose boundary fix-up has no bound (`boundary_moves`), runs along
    /// the side `v = 0` and turns 90 degrees into the domain at `t = 1`, at speed 1 throughout.
    /// With the derivative ahead the one span from the knot is exact, so it is not halved, and
    /// the fix-up then moves the control point beside the knot, `(1, 1/3)`, onto the side: the
    /// trim starts at speed 0 and is `s (1 - s)^2` behind the curve, `4/27` at `s = 1/3`, against
    /// a tolerance of `1e-3`. With the tangent the span arrives with, `(1, 0)`, the Hermite of a
    /// span of length `L` is off by `L s (1 - s)^2` in both `u` and `v` before the fix-up and
    /// the same after it: halving stops at `L = 1/256`, where that is `sqrt(2) 4/27/256`,
    /// `8.2e-4`.
    #[test]
    fn a_drop_turning_off_the_domains_side_at_a_curve_knot_stays_within_the_tolerance() {
        use crate::surface::surf_of_extrusion::SurfOfExtrusion;
        let k = Kernel::default();
        let points = [0.0, 3.0].map(|x| Point3::new(x, 0.0, 0.0));
        let domain = Extent2d::from_bounds(0.0, 0.0, 3.0, 2.0);
        let mut extrusion = SurfOfExtrusion::new(
            &k,
            bezier_pieces(1, &points, &[0.0, 3.0]),
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            domain,
            false,
        )
        .unwrap();
        extrusion.make_nurb(&k).unwrap();
        let surface = Surface::from(extrusion);
        let interval = Extent1d::from_min_max(0.0, 2.0);
        let points = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)].map(|(x, z)| Point3::new(x, 0.0, z));
        let curve = bezier_pieces(1, &points, &[0.0, 1.0, 2.0]);
        let tol = 1e-3;
        let dropped = surface
            .drop_curve::<NoObject>(&k, &domain, &curve, &interval, tol, true, None, true)
            .unwrap();
        assert_eq!(dropped.uv_curves.len(), 1, "{dropped:?}");
        let uv = &dropped.uv_curves[0];
        let mut worst = (0.0_f64, 0.0);
        for i in 0..=40_000 {
            let t = f64::from(i) * 5e-5;
            let p = uv.evaluate_point(&k, t).unwrap();
            let c = curve.evaluate_point(&k, t).unwrap();
            let s = surface.evaluate_point(&k, Point2::new(p.x, p.y)).unwrap();
            if s.distance(c) > worst.0 {
                worst = (s.distance(c), t);
            }
        }
        assert!(worst.0 <= tol, "{} off the curve at {}", worst.0, worst.1);
    }

    /// A rational patch that runs out to a point: cubic in u over `[0, 1]`, a rational
    /// quadratic in v over `[0, 1]`, its column at `u = 0` collapsed to `(0, 0, 5)` but for
    /// a spread of `2 * spread` across v (the rounding a fillet that runs out to a point
    /// keeps in its control points), so its first v derivative there is tiny but not zero.
    /// Its side `v = 0` is the straight line `(2 u, -u, 5)` from the collapsed side.
    fn run_out_patch(spread: f64) -> Surface {
        let w = 0.8;
        let net: Vec<Vec<CPoint>> = (0..4)
            .map(|i| {
                let s = f64::from(i) / 3.0;
                let x = 2.0 * s;
                let (a, h) = if i == 0 { (spread, 0.0) } else { (s, 0.3 * s) };
                vec![
                    CPoint::new(x, -a, 5.0, 1.0),
                    CPoint::new(x * w, 0.0, (5.0 + h) * w, w),
                    CPoint::new(x, a, 5.0, 1.0),
                ]
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let nurb = crate::nurbs::srf_basic::Surface::new(net, 3, 2, u, v).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// A trim edge into a collapsed side that is not exactly one point (B13). The side
    /// `v = 0` of [`run_out_patch`], as the straight line from the collapsed point
    /// `(0, 0, 5)` to `(2, -1, 5)`, is dropped both ways. At the collapsed side every v is
    /// the same point within the spread, and the v component of the UV tangent there is
    /// unbounded (`S_v` is about the spread), so a span's Hermite polygon at that end ran
    /// hundreds of domains out in v while only its ends were clamped. Every control point
    /// of the dropped UV curve lies in the domain, and the curve maps onto the line within
    /// the tolerance.
    #[test]
    fn a_drop_from_a_nearly_collapsed_side_keeps_its_polygon_in_the_domain() {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let k = Kernel::default();
        let tol = 1e-6;
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let pole = Point3::new(0.0, 0.0, 5.0);
        let far = Point3::new(2.0, -1.0, 5.0);
        let surface = run_out_patch(2e-12);
        for (what, a, b) in [("from the side", pole, far), ("into the side", far, pole)] {
            let line = Curve::from(
                BSplineCurve::create_canonical(&CanonicalData {
                    dim: 3,
                    degree: 1,
                    control_points: &[a, b],
                    form: BSplineCurveForm::Unspecified,
                    knot_multiplicities: &[2, 2],
                    knots: &[0.0, 1.0],
                    knot_type: KnotType::Unspecified,
                    weights: None,
                    trim: None,
                })
                .unwrap(),
            );
            let dropped = surface
                .drop_curve::<NoObject>(&k, &domain, &line, &interval, tol, true, None, true)
                .unwrap();
            assert!(!dropped.uv_curves.is_empty(), "{what}: {dropped:?}");
            for uv in &dropped.uv_curves {
                let crate::curve::curve::CurveKind::BSpline(bsp) = uv.kind() else {
                    panic!("{what}: {uv:?}");
                };
                for p in bsp.control_points().unwrap() {
                    let w = if p.w == NOW { 1.0 } else { p.w };
                    let (u, v) = (p.x / w, p.y / w);
                    assert!(
                        (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v),
                        "{what}: control point ({u}, {v}) outside the domain"
                    );
                }
                let (t0, t1) = {
                    let (knots, _) = uv.knots(&k, None).unwrap();
                    (knots[0], knots[knots.len() - 1])
                };
                for i in 0..=1000 {
                    let t = t0 + (t1 - t0) * f64::from(i) / 1000.0;
                    let q = uv.evaluate_point(&k, t).unwrap();
                    let s = surface.evaluate_point(&k, Point2::new(q.x, q.y)).unwrap();
                    // distance to the segment a b
                    let ab = b - a;
                    let f = ((s - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                    let off = s.distance(a + ab * f);
                    assert!(off <= tol, "{what}: {off} off the line at t = {t} ({q:?})");
                }
            }
        }
    }

    #[test]
    fn accepted_pole_span_stays_within_the_tested_tolerance_after_emission() {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;

        use super::super::p2::{add_to_curve_bounded, flush_curve_bounded};

        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let eps = 2e-12;
        let tol = 1e-6;

        // S(u,v)=(u,(eps+u)*v,0), so the u=0 side is nearly collapsed.
        let net = [0.0, 0.5, 1.0]
            .map(|u| {
                [0.0, 0.5, 1.0]
                    .map(|v| CPoint::new(u, (eps + u) * v, 0.0, 1.0))
                    .to_vec()
            })
            .to_vec();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let nurbs = crate::nurbs::srf_basic::Surface::new(net, 2, 2, knots.clone(), knots).unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(nurbs, false));

        // u(t)=t and v(t) has cubic Bézier controls [0.5, -0.05, 0.4, 0.5].
        // The curve stays inside: B0+B3 >= 0.25 and B1 <= 4/9.
        // Multiply v(t) by (eps+t) in Bernstein form to make its exact 3D image.
        let v = [0.5, -0.05, 0.4, 0.5];
        let points = [0_usize, 1, 2, 3, 4].map(|i| {
            let t = i as f64 / 4.0;
            let left = v.get(i).copied().unwrap_or(0.0) * (1.0 - t) * eps;
            let right = i.checked_sub(1).map_or(0.0, |j| v[j] * t * (1.0 + eps));
            Vec3::new(t, left + right, 0.0)
        });
        let curve = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 4,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[5, 5],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );

        let drop_point = |t: f64, y: f64, dy: f64| {
            let mut point = DropPt::new(t, Some(false));
            point.uv_pd = [Point2::new(t, y), Vec2::new(1.0, dy)];
            point.on_pole = Some(false);
            point
        };
        let start = drop_point(0.0, v[0], 3.0 * (v[1] - v[0]));
        let end = drop_point(1.0, v[3], 3.0 * (v[3] - v[2]));
        let tested = start
            .test_span_accuracy(&k, &surface, &domain, &curve, &end, tol, 1e-9, 1e-9, true)
            .unwrap();
        assert!(tested.passes);
        let candidate = near_pole_polygon(&k, &surface, &domain, &start, &end, tol)
            .unwrap()
            .unwrap();
        assert_eq!(candidate.map(|p| p.y), [0.5, 0.4, 0.4, 0.5]);
        assert!(
            pole_span_gap(&k, &surface, &curve, &domain, candidate, (0.0, 1.0), tol)
                .unwrap()
                .is_none()
        );

        let mut polygon = Vec::new();
        let mut knots = Vec::new();
        let mut curves = Vec::new();
        let mut changed = false;
        let bound = MoveBound::of(&k, &surface, tol - tested.max_approx_dev).unwrap();
        add_to_curve_bounded(
            &k,
            &surface,
            &domain,
            &start,
            &end,
            &mut polygon,
            &mut knots,
            tol,
            1e-9,
            1e-9,
            &mut curves,
            &mut changed,
            Some(&bound),
        )
        .unwrap();
        assert_eq!(polygon.len(), 4);
        if let Err(error) = flush_curve_bounded(
            &domain,
            &mut polygon,
            &mut knots,
            1e-9,
            1e-9,
            &mut curves,
            &mut changed,
            Some((&k, &bound)),
        ) {
            assert!(bound.refused(), "{error}");
            assert!(curves.is_empty());
            return;
        }
        assert_eq!(curves.len(), 1);
        let emitted = Curve::from(curves.pop().unwrap());
        let midpoint = emitted.evaluate_point(&k, 0.5).unwrap();
        let mapped = surface
            .evaluate_point(&k, Point2::new(midpoint.x, midpoint.y))
            .unwrap();
        let expected = curve.evaluate_point(&k, 0.5).unwrap();
        let error = mapped.distance(expected);
        assert!(
            error <= tol,
            "{error} mm off the input curve with a {tol} mm tolerance"
        );
    }

    /// `S(u, v) = (u, (eps + u) v, 0)` over `[0, 1]^2`: its side `u = 0` is collapsed to a
    /// point within `eps` but not to one point.
    fn nearly_collapsed_sheet(eps: f64) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        let net = [0.0, 0.5, 1.0]
            .map(|u| {
                [0.0, 0.5, 1.0]
                    .map(|v| CPoint::new(u, (eps + u) * v, 0.0, 1.0))
                    .to_vec()
            })
            .to_vec();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let nurbs = crate::nurbs::srf_basic::Surface::new(net, 2, 2, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurbs, false))
    }

    /// A span starting on the nearly collapsed side whose tangent runs out of the domain
    /// gets a straightened polygon that moves its start along the side, from v = 0.3 to
    /// v = 0.5. That polygon is emitted only where its start begins a new curve: after
    /// another span, the previous span would end at v = 0.3 and this one start at v = 0.5,
    /// so the flush would split a single-piece drop at that point.
    /// Its end is not moved, so where the interval goes on past it doesn't matter.
    #[test]
    fn a_straightened_pole_start_is_kept_only_where_it_begins_a_curve() {
        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let surface = nearly_collapsed_sheet(2e-12);
        let drop_point = |t: f64, uv: (f64, f64), d: (f64, f64)| {
            let mut point = DropPt::new(t, Some(false));
            point.uv_pd = [Point2::new(uv.0, uv.1), Vec2::new(d.0, d.1)];
            point.on_pole = Some(false);
            point
        };
        // p2 = p1 + d / 3 = (1/3, 0.3 - 1): below the domain, beside the collapsed side
        let start = drop_point(0.0, (0.0, 0.3), (1.0, -3.0));
        let end = drop_point(1.0, (1.0, 0.5), (1.0, 0.0));
        let polygon = near_pole_polygon(&k, &surface, &domain, &start, &end, 1e-6)
            .unwrap()
            .unwrap();
        assert_eq!(polygon.map(|p| p.y), [0.5, 0.5, 0.5, 0.5]);
        assert_eq!(
            polygon[0],
            Point2::new(0.0, 0.5),
            "the start moved along the side"
        );
        assert_eq!(polygon[3], end.uv_pd[0], "the end is where it was dropped");
        assert!(
            !pole_polygon_fits(&polygon, &start, &end, false, true),
            "after a span"
        );
        assert!(
            !pole_polygon_fits(&polygon, &start, &end, false, false),
            "mid-curve"
        );
        assert!(
            pole_polygon_fits(&polygon, &start, &end, true, false),
            "a new curve"
        );
        assert!(
            pole_polygon_fits(&polygon, &start, &end, true, true),
            "the whole curve"
        );
    }

    /// A straightened pole span runs its knot on to the curve's end at a short-tail exit
    /// only where it is proved again over the longer range. The
    /// curve runs in from `S(0.5, 0.5)` to `S(0, 0.5)` over `t` in `[0, 1/2]`, then along the
    /// nearly collapsed side to `S(0, 0.9)` over `[1/2, 1]`: that tail is `0.4 eps` long, so
    /// its end is within the tolerance of the span's emitted end, which was all the old
    /// check asked. The span's polygon is the exact first half. Over its own range its
    /// image is on the curve, while run on to `t = 1` it is compared with the curve at
    /// twice the parameter: at its middle `S(0.25, 0.5)` against `C(1/2) = S(0, 0.5)`,
    /// 0.25 mm apart, far past the tolerance, so the knot is not run on.
    #[test]
    fn a_straightened_pole_span_is_proved_again_before_its_knot_runs_on() {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let eps = 2e-12;
        let tol = 1e-6;
        let surface = nearly_collapsed_sheet(eps);
        let at = |u: f64, v: f64| surface.evaluate_point(&k, Point2::new(u, v)).unwrap();
        let points = [at(0.5, 0.5), at(0.0, 0.5), at(0.0, 0.9)];
        let curve = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[2, 1, 2],
                knots: &[0.0, 0.5, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        // u from 0.5 to 0 at v = 0.5, linear in its parameter: the first half exactly
        let polygon = [0.5, 1.0 / 3.0, 1.0 / 6.0, 0.0].map(|u| Point2::new(u, 0.5));
        let own = pole_tail_gap(
            &k,
            &surface,
            &curve,
            &domain,
            polygon,
            (0.0, 0.5),
            curve.evaluate_point(&k, 0.5).unwrap(),
            tol,
        )
        .unwrap();
        assert!(own.is_some_and(|gap| gap <= tol), "{own:?}");
        let curve_end = curve.evaluate_point(&k, 1.0).unwrap();
        let end_gap = at(0.0, 0.5).distance(curve_end);
        assert!(end_gap < tol, "the old check passes: {end_gap}");
        let run_on = pole_tail_gap(
            &k,
            &surface,
            &curve,
            &domain,
            polygon,
            (0.0, 1.0),
            curve_end,
            tol,
        )
        .unwrap();
        assert_eq!(run_on, None);
    }

    /// #29195: an edge whose own knot lies within `Test #15`'s pole tolerance
    /// (`ZONE_TOL_3D / 10`) of the surface's `C0` knot line it crosses is not split at
    /// the crossing: the piece between the crossing and the knot would be flushed as a
    /// cubic Hermite span whose four control points lie within the tolerance of one
    /// another, which `SmBSplineCurve::Test #15` refuses as `Bad Repeated CPts`. The
    /// span keeps its whole range, and the trim still follows the exact UV curve.
    #[test]
    fn a_crossing_within_the_pole_tolerance_of_a_knot_is_not_split_off() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let k = Kernel::default();
        let surface = sheared_plane_with_a_c0_knot_line(1.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 2.0, 2.0);
        let interval = Extent1d::from_min_max(0.0, 3.0);

        // the line crosses the knot line at t = 2.5, and carries its own knot a
        // `1e-6 mm` step past it: the piece between the crossing and the knot is about
        // `0.14 * delta` long in (u, v), under the pole tolerance the check compares
        // the trim's control points in
        let delta = 2.0e-6;
        let knot = 2.5 + delta;
        let points: Vec<Point3> = [0.0, knot, 3.0]
            .iter()
            .map(|&t| slow_line_across_the_knot_line(t).0)
            .collect();
        let curve = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[2, 1, 2],
                knots: &[0.0, knot, 3.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );

        let dropped = surface
            .drop_curve::<NoObject>(&k, &domain, &curve, &interval, 1e-6, true, None, true)
            .unwrap();
        assert_eq!(dropped.uv_curves.len(), 1);
        let CurveKind::BSpline(uv) = dropped.uv_curves[0].kind() else {
            unreachable!()
        };

        // the crossing was not split off: no knot between the crossing at `2.5` and
        // the curve's own knot at `2.5 + delta` (the drop, without the skip, ends the
        // trace at the crossing)
        let (knots, _) = uv.knots(None).unwrap();
        assert!(
            knots
                .iter()
                .all(|&kn| !((2.499_999..2.5 + delta).contains(&kn))),
            "the crossing was split off: {knots:?}"
        );

        // and `SmBSplineCurve::Test #15` passes on the trim: every span of the
        // piecewise curve, taken alone, has its control points farther than the pole
        // tolerance apart. The flush's interior knots carry multiplicity 3, so each
        // span's four control points are consecutive in the canonical data; each run
        // of four, taken as its own Bezier, is refused exactly as the check refuses a
        // flushed span (the check that refused the sliver before the skip).
        let canonical = uv.canonical().unwrap();
        assert_eq!(canonical.degree, 3);
        assert_eq!(canonical.dim, 2);
        for (i, span) in canonical.control_points.windows(4).step_by(3).enumerate() {
            let piece = BSplineCurve::create_canonical(&CanonicalData {
                dim: 2,
                degree: 3,
                control_points: span,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[4, 4],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap();
            assert!(
                !piece
                    .has_repeated_end_control_points(&k, ZONE_TOL_3D)
                    .unwrap(),
                "span {i} of the trim has control points within the pole tolerance"
            );
        }

        // and still follows the exact UV curve: mapped onto the surface, the trim runs
        // along the line
        let (p0, p3) = (
            slow_line_across_the_knot_line(0.0).0,
            slow_line_across_the_knot_line(3.0).0,
        );
        let dir = (p3 - p0).unitize_or_z();
        for i in 0..=2000 {
            let t = f64::from(i) * 1.5e-3;
            let on_trim = surface
                .evaluate_point(
                    &k,
                    Point2::new(
                        uv.evaluate_point(t).unwrap().x,
                        uv.evaluate_point(t).unwrap().y,
                    ),
                )
                .unwrap();
            let off = on_trim - p0;
            let dist = (off - dir * (off.dot(dir))).length();
            assert!(dist <= 1e-6, "at {t}: {on_trim:?} is {dist} off the line");
        }
    }

    /// A crossing far from a span end is still split at, as upstream: the trace of the
    /// same line with its knot a visible step past the knot line ends at the crossing.
    #[test]
    fn a_crossing_clear_of_a_span_end_is_split_at() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let k = Kernel::default();
        let surface = sheared_plane_with_a_c0_knot_line(1.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 2.0, 2.0);
        let interval = Extent1d::from_min_max(0.0, 3.0);

        let delta = 0.1;
        let knot = 2.5 + delta;
        let points: Vec<Point3> = [0.0, knot, 3.0]
            .iter()
            .map(|&t| slow_line_across_the_knot_line(t).0)
            .collect();
        let curve = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[2, 1, 2],
                knots: &[0.0, knot, 3.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );

        let dropped = surface
            .drop_curve::<NoObject>(&k, &domain, &curve, &interval, 1e-6, true, None, true)
            .unwrap();
        let CurveKind::BSpline(uv) = dropped.uv_curves[0].kind() else {
            unreachable!()
        };
        // the crossing at `2.5` was split at
        let (knots, _) = uv.knots(None).unwrap();
        assert!(
            knots.iter().any(|&kn| (2.4999..2.5001).contains(&kn)),
            "the crossing was not split at: {knots:?}"
        );
    }

    /// Review of #34763 (#32208): a drop tighter than the zone tolerance still takes a
    /// start within the zone tolerance of a cone's apex for the apex. The apex of a
    /// body's cone is a vertex placed within the zone tolerance (1e-5), and a drop's own
    /// tolerance can be tighter (its default is half the zone tolerance). On a cone 15
    /// round and 20 high, a point curve on the surface 2e-6 to 9e-6 from the apex drops
    /// to the pole line `v = v max` over all of `u`, and a line from such a point down
    /// a generator to the base circle drops to that generator, `u` constant, at drop
    /// tolerances 1e-7, 1e-6 and 5e-6.
    #[test]
    fn a_drop_tighter_than_the_zone_tolerance_keeps_an_apex_start_on_the_pole() {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let mut cone = Cone::new_bounded(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            15.0,
            0.0,
            0.0,
            360.0,
            20.0,
            false,
            false,
            false,
        );
        cone.make_nurb(&k).unwrap();
        let surface = Surface::from(cone);
        let d = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let apex = Vec3::new(0.0, 0.0, 20.0);
        // the generator at 1 radian
        let base = Vec3::new(15.0 * det::cos(1.0), 15.0 * det::sin(1.0), 0.0);
        let up = (apex - base).unitize().unwrap();
        for off in [2e-6, 5e-6, 9e-6] {
            // on the surface, `off` from the apex down the generator
            let near = apex - up * off;
            for tol in [1e-7, 1e-6, 5e-6] {
                let case = format!("{off:e} from the apex at {tol:e}");

                let point = point_curve(near);
                let out = surface
                    .drop_curve_base::<NoObject>(
                        &k,
                        &d,
                        &point,
                        &point.natural_interval(),
                        tol,
                        true,
                        None,
                    )
                    .unwrap();
                assert_eq!(out.uv_curves.len(), 1, "point {case}");
                let uv = &out.uv_curves[0];
                let ivl = uv.natural_interval();
                let (a, b) = (
                    uv.evaluate_point(ivl.min()).unwrap(),
                    uv.evaluate_point(ivl.max()).unwrap(),
                );
                assert_eq!((a.y, b.y), (d.v_max(), d.v_max()), "point {case}");
                let mut us = [a.x, b.x];
                us.sort_by(f64::total_cmp);
                assert_eq!(us, [d.u_min(), d.u_max()], "point {case}");

                let line = Curve::from(BSplineCurve::create_line_segment(3, near, base).unwrap());
                let out = surface
                    .drop_curve_base::<NoObject>(
                        &k,
                        &d,
                        &line,
                        &line.natural_interval(),
                        tol,
                        true,
                        None,
                    )
                    .unwrap();
                assert_eq!(out.uv_curves.len(), 1, "line {case}");
                let uv = &out.uv_curves[0];
                let ivl = uv.natural_interval();
                let (a, b) = (
                    uv.evaluate_point(ivl.min()).unwrap(),
                    uv.evaluate_point(ivl.max()).unwrap(),
                );
                assert!((a.x - b.x).abs() <= 1e-12, "line {case}: {a:?} to {b:?}");
                let end = surface.evaluate_point(&k, Point2::new(b.x, b.y)).unwrap();
                assert!(end.closer_than(tol, base), "line {case}: ends at {end:?}");
                let start = surface.evaluate_point(&k, Point2::new(a.x, a.y)).unwrap();
                assert!(
                    start.closer_than(tol, near),
                    "line {case}: starts at {start:?}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
