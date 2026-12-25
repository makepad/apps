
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

    /// The wall of a tube of radius `r` about z from z = 0 to `h`: four quarter arcs in `u`
    /// over `[0, 1]` from the seam at angle 0, and the height in `v` over `[0, h]`.
    fn tube_wall(r: f64, h: f64) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let net: Vec<Vec<CPoint>> = [
            (r, 0.0, 1.0),
            (r, r, w),
            (0.0, r, 1.0),
            (-r, r, w),
            (-r, 0.0, 1.0),
            (-r, -r, w),
            (0.0, -r, 1.0),
            (r, -r, w),
            (r, 0.0, 1.0),
        ]
        .into_iter()
        .map(|(x, y, wt)| {
            vec![
                CPoint::new(x * wt, y * wt, 0.0, wt),
                CPoint::new(x * wt, y * wt, h * wt, wt),
            ]
        })
        .collect();
        let u = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let nurb =
            crate::nurbs::srf_basic::Surface::new(net, 2, 1, u, vec![0.0, 0.0, h, h]).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The closed cubic spline with one span between neighbours of `n` points spaced evenly
    /// round the circle of radius `r`, the first at `first` steps of `2 pi / n`, over `[0, n]`,
    /// whose height at the point at the angle `a` is `mid + wave * cos(a)`.
    ///
    /// With `t = 2 pi / n`, the uniform cubic B-spline of control points `P_i` is at
    /// `(P_(i-1) + 4 P_i + P_(i+1)) / 6` at its knot `i`. Control points at the angles `i t`
    /// on a circle of radius `c` so give `c (4 + 2 cos t) / 6` there: `c = 6 r / (4 + 2 cos t)`
    /// meets the points, and the same factor makes the heights' wave. Clamped at its two ends,
    /// the spline's control points are its start, `(2 P_0 + P_1) / 3`, `P_1` to `P_(n-1)`,
    /// `(P_(n-1) + 2 P_n) / 3` and its end.
    fn ring(r: f64, n: u32, first: f64, mid: f64, wave: f64) -> Curve {
        use crate::math::det;
        use crate::nurbs::math::{CPoint, NOW};
        let step = 2.0 * std::f64::consts::PI / f64::from(n);
        let scale = 6.0 / (4.0 + 2.0 * det::cos(step));
        let control = |i: u32| {
            let a = (f64::from(i % n) + first) * step;
            Vec3::new(
                r * scale * det::cos(a),
                r * scale * det::sin(a),
                mid + wave * scale * det::cos(a),
            )
        };
        let end = (1.0 / 6.0) * (control(n - 1) + 4.0 * control(0) + control(1));
        let mut points = vec![end, (1.0 / 3.0) * (2.0 * control(0) + control(1))];
        points.extend((1..n).map(control));
        points.push((1.0 / 3.0) * (control(n - 1) + 2.0 * control(0)));
        points.push(end);
        let mut knots = vec![0.0; 4];
        knots.extend((1..n).map(f64::from));
        knots.extend([f64::from(n); 4]);
        let points = points
            .into_iter()
            .map(|p| CPoint::new(p.x, p.y, p.z, NOW))
            .collect();
        Curve::from(BSplineCurve::from_nurb(
            crate::nurbs::crv_basic::Curve::new(points, 3, knots).unwrap(),
            3,
            false,
        ))
    }

    /// The breaks of `curve` dropped onto the wall `s` as a curve near it, and the parameter
    /// intervals its UV curves cover, in order. Every UV curve is checked to lift to the point of
    /// the wall (radius `r`) square to the curve's point, at the same height.
    fn breaks_and_pieces(s: &Surface, r: f64, curve: &Curve) -> (Vec<f64>, Vec<[f64; 2]>) {
        let k = &Kernel::default();
        let tol = 1e-6;
        let d = s.natural_uv_domain_with_nurb(k).unwrap();
        let mut drop = SurfaceDropCurve::new(k, s, &d, curve, &curve.natural_interval()).unwrap();
        drop.set_curve_is_on_surface(false);
        let mut cache =
            crate::intersect::surface_tracer::tracer_surface_cache::<NoObject>(k, &drop.base)
                .unwrap();
        let out = drop
            .drop_trace(k, &mut cache, Some(tol), None, None)
            .unwrap();
        let mut pieces = Vec::new();
        for uv in &out.uv_curves {
            let ivl = uv.natural_interval();
            for i in 0..=20 {
                let t = ivl.evaluate(f64::from(i) / 20.0);
                let at = uv.evaluate_point(k, t).unwrap();
                let lifted = s.evaluate_point(k, Point2::new(at.x, at.y)).unwrap();
                let p = curve.evaluate_point(k, t).unwrap();
                let radius = crate::math::det::hypot(p.x, p.y);
                let foot = Vec3::new(r * p.x / radius, r * p.y / radius, p.z);
                assert!(
                    lifted.distance(foot) < 5.0 * tol,
                    "at {t}: {lifted:?} {foot:?}"
                );
            }
            pieces.push([ivl.min(), ivl.max()]);
        }
        pieces.sort_by(|a, b| a[0].total_cmp(&b[0]));
        (drop.curve_breaks.clone().unwrap(), pieces)
    }

    fn assert_near(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{got:?} against {want:?}");
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-6, "{got:?} against {want:?}");
        }
    }

    /// #36885: a ring 0.7 above the rim of a tube of radius 20 crosses neither rim, so only its
    /// own ends, on the seam, break it, however few points it goes through, though the rim is
    /// nearer than 1 % of its length (1.26). It drops whole.
    #[test]
    fn a_ring_close_to_a_rim_breaks_only_at_its_ends() {
        let s = tube_wall(20.0, 20.0);
        for n in [16, 32] {
            for d in [0.7, 0.8] {
                let end = f64::from(n);
                let (breaks, pieces) = breaks_and_pieces(&s, 20.0, &ring(20.0, n, 0.0, d, 0.0));
                assert_near(&breaks, &[0.0, end]);
                assert_near(&pieces.concat(), &[0.0, end]);
            }
        }
    }

    /// A ring that starts half a step past the seam meets the seam half a step before its end, in
    /// the middle of a span, where it lies inside the wall by more than the tolerance: both its
    /// ends and the seam break it, and both pieces drop.
    #[test]
    fn a_ring_that_meets_the_seam_off_the_wall_drops_whole() {
        let s = tube_wall(20.0, 20.0);
        let (breaks, pieces) = breaks_and_pieces(&s, 20.0, &ring(20.0, 16, 0.5, 0.7, 0.0));
        assert_near(&breaks, &[0.0, 15.5, 16.0]);
        assert_near(&pieces.concat(), &[0.0, 15.5, 15.5, 16.0]);
    }

    /// The height `0.05 cos(a)` passes the rim at z = 0 at a quarter and three quarters of the
    /// turn, at 0.05 / 20 of a radian (0.14 degrees): by the ring's symmetry about those points
    /// exactly at 4 and 12 of its 16 spans. Both crossings break it, and the parts above the rim
    /// drop. A ring crossing steeply (height `5 cos(a)`) breaks there as well.
    #[test]
    fn a_ring_across_a_rim_breaks_where_it_crosses() {
        let s = tube_wall(20.0, 20.0);
        for wave in [0.05, 5.0] {
            let (breaks, pieces) = breaks_and_pieces(&s, 20.0, &ring(20.0, 16, 0.0, 0.0, wave));
            assert_near(&breaks, &[0.0, 4.0, 12.0, 16.0]);
            assert_near(&pieces.concat(), &[0.0, 4.0, 12.0, 16.0]);
        }
    }

    /// The height `0.5 + 0.5 cos(a)` touches the rim at z = 0 at half the turn, at 8 of 16
    /// spans, and is above it elsewhere. Whether or not the touching point breaks the ring, no
    /// other point does, and the pieces cover all of it.
    #[test]
    fn a_ring_touching_a_rim_drops_whole() {
        let s = tube_wall(20.0, 20.0);
        let (breaks, pieces) = breaks_and_pieces(&s, 20.0, &ring(20.0, 16, 0.0, 0.5, 0.5));
        assert!(
            breaks
                .iter()
                .all(|t| [0.0, 8.0, 16.0].iter().any(|w| (t - w).abs() < 1e-2)),
            "{breaks:?}"
        );
        assert_eq!(pieces.first().unwrap()[0], 0.0);
        assert_eq!(pieces.last().unwrap()[1], 16.0);
        for pair in pieces.windows(2) {
            assert!((pair[0][1] - pair[1][0]).abs() < 1e-9, "{pieces:?}");
        }
    }

    /// The normal of the wall at (20, 0, 5) goes through the axis: that point is the nearest one
    /// of the wall to (19, 0, 5) and to (25, 0, 5), and the farthest one round the wall from
    /// (-20, 0, 5), 40 away.
    #[test]
    fn the_opposite_wall_is_no_foot() {
        let k = &Kernel::default();
        let s = tube_wall(20.0, 20.0);
        let d = s.natural_uv_domain_with_nurb(k).unwrap();
        let foot = |x: f64, tol: f64| {
            let uv = Point2::new(0.0, 5.0);
            is_boundary_foot(k, &s, &d, uv, Vec3::new(x, 0.0, 5.0), tol).unwrap()
        };
        assert!(foot(20.0, 1e-6));
        assert!(foot(19.0, 1e-6));
        assert!(foot(25.0, 1e-6));
        assert!(!foot(-20.0, 1e-6));
        // a drop that takes points as far off as this one takes this foot, too
        assert!(foot(-20.0, 50.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
