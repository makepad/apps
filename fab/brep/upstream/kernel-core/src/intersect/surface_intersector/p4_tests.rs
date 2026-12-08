
    use super::*;
    use crate::surface::plane::Plane;

    fn plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::from(Plane::new(
            Vec3::from_array(o),
            Vec3::from_array(x),
            Vec3::from_array(y),
            Point2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn unit() -> Extent2d {
        Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
    }

    /// A closed curve 7 long, traced along part of it and extended past its end by the
    /// trace's domain, then back from its start until it closed onto that end: its curve
    /// points every 0.125 from the extension past the end's end (0) through the start to 7.
    /// The last through point is not a curve point: its parameter (the trace's own) is
    /// `through_at`.
    fn closed_extensions<'a>(
        a: &'a Surface,
        b: &'a Surface,
        through_at: f64,
    ) -> (SurfaceIntersector<'a>, TsectId) {
        let k = &Kernel::default();
        let mut si = SurfaceIntersector::new(k, a, &unit(), b, &unit(), false).unwrap();
        let ids: Vec<TsectId> = (0..=56)
            .map(|i| {
                let mut p = TsectPnt::zeroed();
                p.curve_parameter = f64::from(i) * 0.125;
                si.alloc_point(p)
            })
            .collect();
        si.curve_points = ids;
        let mut t = TsectPnt::zeroed();
        t.curve_parameter = through_at;
        let through = si.alloc_point(t);
        si.extension_closed = true;
        (si, through)
    }

    fn two_planes() -> (Surface, Surface) {
        (
            plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        )
    }

    fn kept(si: &SurfaceIntersector<'_>) -> (f64, f64) {
        let ps = si.curve_points();
        let at = |id: &TsectId| si.point(*id).unwrap().curve_parameter;
        (at(ps.first().unwrap()), at(ps.last().unwrap()))
    }

    /// The extension past the end ran 4.625 of the gap's 6.75 past the traced curve's end
    /// (at 0.25) without closing: each end keeps what it keeps when that extension closes.
    /// It keeps half of its run round the closed curve past the traced curve's end,
    /// 0.25 + 6.75 / 2 = 3.625, its first point at 4.875 - 3.625 = 1.25; the extension back
    /// keeps half of its run round to that end (half of 7 - 3.625), its last point the
    /// first past 4.875 + 1.6875 = 6.5625, 6.625.
    #[test]
    fn closed_extensions_share_the_gap_as_when_the_first_closes() {
        let (a, b) = two_planes();
        let (mut si, through) = closed_extensions(&a, &b, 0.25);
        keep_halves_of_closed_extensions(&mut si, 4.875, Some(through)).unwrap();
        assert_eq!(kept(&si), (1.25, 6.625));
        assert!(!si.extension_closed);
    }

    /// A traced curve longer than half the closed curve (its last through point at 3.75 in
    /// the trace's parameters) leaves the extension past the end within its half
    /// (3.75 + 3.25 / 2 = 5.375 past 4.875): it is never cut, and the one back keeps half
    /// of its own run, its last point at 4.875 + 1.0625, the first past it 6.0.
    #[test]
    fn closed_extensions_never_cut_into_the_traced_curve() {
        let (a, b) = two_planes();
        let (mut si, through) = closed_extensions(&a, &b, 3.75);
        keep_halves_of_closed_extensions(&mut si, 4.875, Some(through)).unwrap();
        assert_eq!(kept(&si), (0.0, 6.0));
    }

    /// An extension past the end within its half (the start at 3 here, the traced curve's end
    /// at 0.25, the closed curve 7 long: its half reaches 3.625) keeps all of it, and the one back keeps half of its own run, as
    /// when the first closes: its last point at 3 + 2 = 5. So does a trace whose last through
    /// point was not reached (a negative parameter): there is no extension past the end, and
    /// the one back keeps half of 7 - 4.875, its last point the first past 5.9375, 6.
    #[test]
    fn closed_extensions_within_half_keep_the_first_and_halve_the_second() {
        let (a, b) = two_planes();
        let (mut si, through) = closed_extensions(&a, &b, 0.25);
        keep_halves_of_closed_extensions(&mut si, 3.0, Some(through)).unwrap();
        assert_eq!(kept(&si), (0.0, 5.0));
        let (mut si, through) = closed_extensions(&a, &b, -1.0);
        keep_halves_of_closed_extensions(&mut si, 4.875, Some(through)).unwrap();
        assert_eq!(kept(&si), (0.0, 6.0));
    }

    #[test]
    fn tangent_start_point_is_a_single_point_curve() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let mut p = TsectPnt::new();
        p.point_type = IntersectionPointType::TangentPoint;
        p.curve_pv[0] = Vec3::new(0.5, 0.5, 0.0);
        p.curve_parameter = 3.0;
        let id = si.alloc_point(p);
        si.trace_curve(&Kernel::default(), id, &[]).unwrap();
        assert_eq!(si.curve_points(), &[id]);
        assert!(si.curve_is_closed);
        assert_eq!(si.point(id).unwrap().curve_parameter, 0.0);
    }

    /// WR-80: a trace that produced no points (its start point already on a found
    /// curve) is not traced back. Upstream reverses the empty curve, which is
    /// `SM_ERR_NULL_POINTER`; the trace-back of p4, p5 and the advanced intersector is
    /// this one call.
    #[test]
    fn empty_trace_is_not_traced_back() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let start = si.alloc_point(TsectPnt::zeroed());
        si.curve_trace_direction = 1.0;
        assert!(si.curve_points().is_empty());
        si.trace_back(k, start, &[]).unwrap();
        assert!(si.curve_points().is_empty());
        assert_eq!(si.curve_trace_direction, 1.0);
    }

    /// A trace with points is traced back. The planes `z = 0` and `y = 0.5` meet in
    /// the line `(x, 0.5, 0)`, `x` in `[0, 1]`; traced from `x = 0.5`, the first trace
    /// reaches one end, and the trace back the other, with the points in order along
    /// the line and their parameters rising from 0. The direction stays negated
    /// (upstream multiplies by 1.0).
    #[test]
    fn trace_with_points_is_traced_back() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        si.curve_trace_direction = 1.0;
        let mut p = TsectPnt::zeroed();
        p.point_type = IntersectionPointType::Unknown;
        let mid = Point2::new(0.5, 0.5);
        si.compute_point_values(k, [mid, mid], &mut p, None, None)
            .unwrap();
        assert_eq!(p.point_type, IntersectionPointType::Crossing);
        let start = si.alloc_point(p);
        let xs = |si: &SurfaceIntersector| -> Vec<f64> {
            si.curve_points()
                .iter()
                .map(|&id| si.point(id).unwrap().crv_pos().x)
                .collect()
        };

        si.trace_curve(k, start, &[]).unwrap();
        let first = xs(&si);
        let (lo, hi) = (
            first.iter().copied().fold(f64::INFINITY, f64::min),
            first.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        // one way only: from x = 0.5 to one end
        assert!(first.len() > 1, "{first:?}");
        assert!(
            (lo - 0.5).abs() < 1e-9 || (hi - 0.5).abs() < 1e-9,
            "{first:?}"
        );

        si.trace_back(k, start, &[]).unwrap();
        let both = xs(&si);
        assert!(both.len() > first.len(), "{both:?}");
        // both ends, in order along the line; the curve ends with the first trace's
        // points, from the start point on (reversed, extended, reversed back)
        let (lo, hi) = (
            both.iter().copied().fold(f64::INFINITY, f64::min),
            both.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        assert!(lo < 1e-6 && hi > 1.0 - 1e-6, "{both:?}");
        let rising = both.windows(2).all(|w| w[1] > w[0]);
        let falling = both.windows(2).all(|w| w[1] < w[0]);
        assert!(rising || falling, "{both:?}");
        assert_eq!(&both[both.len() - first.len()..], &first[..], "{both:?}");
        for p in si.curve_points() {
            let q = si.point(*p).unwrap().crv_pos();
            assert!(
                (q.y - 0.5).abs() < 1e-9 && q.z.abs() < 1e-9,
                "{q:?} is off the line"
            );
        }
        let params: Vec<f64> = si
            .curve_points()
            .iter()
            .map(|&id| si.point(id).unwrap().curve_parameter)
            .collect();
        assert_eq!(params[0], 0.0);
        assert!(params.windows(2).all(|w| w[1] > w[0]), "{params:?}");
        assert_eq!(si.curve_trace_direction, -1.0);
    }

    #[test]
    fn unknown_start_point_traces_nothing_more() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let mut p = TsectPnt::zeroed();
        p.point_type = IntersectionPointType::Unknown;
        *p.uv_pos_mut(SrfIndex::First) = Point2::new(0.5, 0.5);
        *p.uv_pos_mut(SrfIndex::Second) = Point2::new(0.5, 0.5);
        *p.uv_deriv_mut(SrfIndex::First) = Point2::new(1.0, 0.0);
        *p.uv_deriv_mut(SrfIndex::Second) = Point2::new(1.0, 0.0);
        let id = si.alloc_point(p);
        // RefinePoint fails for unknown points: no next point is ever good
        si.trace_curve(&Kernel::default(), id, &[]).unwrap();
        assert_eq!(si.curve_points(), &[id]);
        assert!(!si.curve_is_closed);
    }

    /// HANG-52: a bounded start-point loop refuses the trace step after its last one
    /// and records it, which `check_trace_budget` reports as the loop's too-many error
    /// (the loop ignores a failed trace's status); lifting the bound lifts the refusal.
    #[test]
    fn trace_steps_are_bounded_by_the_start_point_loop_budget() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let prev = si.alloc_point(TsectPnt::zeroed());
        let next = si.alloc_point(TsectPnt::zeroed());
        let mut st = Step {
            found_good_point: false,
            deviation: 0.0,
            angle_found: 0.0,
            clipped: false,
            hit_boundary: false,
        };
        assert_eq!(si.trace_steps_left, u64::MAX);
        si.check_trace_budget().unwrap();

        si.set_trace_budget(true);
        assert_eq!(si.trace_steps_left, MAX_START_LOOP_TRACE_STEPS);
        si.trace_steps_left = 2;
        for _ in 0..2 {
            assert!(trace_step(&mut si, k, prev, 0.1, next, &mut st).is_ok());
        }
        si.check_trace_budget().unwrap();
        assert!(matches!(
            trace_step(&mut si, k, prev, 0.1, next, &mut st),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            si.check_trace_budget(),
            Err(SolidError::InvalidInput { .. })
        ));

        si.set_trace_budget(false);
        si.check_trace_budget().unwrap();
        assert!(trace_step(&mut si, k, prev, 0.1, next, &mut st).is_ok());
    }

    #[test]
    fn linked_start_point_is_rejected() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let id = si.alloc_point(TsectPnt::zeroed());
        si.add_start_point(k, id).unwrap();
        assert!(matches!(
            si.trace_curve(&Kernel::default(), id, &[]),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn point_intersection_needs_points_on_both_surfaces() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let k = Kernel::default();
        let opts = PointIntersectionOptions::default();
        assert!(si.do_point_intersection(&k, &[], &opts).is_err());
        let mut p = TsectPnt::new();
        *p.uv_pos_mut(SrfIndex::First) = Point2::new(0.5, 0.1);
        *p.uv_pos_mut(SrfIndex::Second) = Point2::new(0.5, 0.5);
        let id = si.alloc_point(p);
        let r = si.do_point_intersection(&k, &[id], &opts);
        assert!(
            r.as_ref()
                .err()
                .and_then(SolidError::upstream_status)
                .is_some(),
            "{r:?}"
        );
        assert_eq!(si.point(id).unwrap().curve_parameter, -1.0);
    }

    /// A caller's `IntersectorVirtuals` whose `compute_point_values` re-enters the point
    /// intersection on its second call: the inner call clears the start points.
    struct Reentrant<'s> {
        si: SurfaceIntersector<'s>,
        calls: usize,
    }

    impl<'s> IntersectorVirtuals<'s> for Reentrant<'s> {
        fn intersector(&self) -> &SurfaceIntersector<'s> {
            &self.si
        }

        fn intersector_mut(&mut self) -> &mut SurfaceIntersector<'s> {
            &mut self.si
        }

        fn compute_point_values(
            &mut self,
            k: &Kernel,
            uv_values: [Point2; 2],
            point: &mut TsectPnt,
            previous: Option<&TsectPnt>,
            step_size: Option<f64>,
        ) -> Result<()> {
            self.calls += 1;
            if self.calls == 2 {
                let opts = PointIntersectionOptions::default();
                let inner = self.si.do_point_intersection(k, &[TsectId(99_999)], &opts);
                assert!(inner.is_err());
            }
            self.si
                .compute_point_values(k, uv_values, point, previous, step_size)
        }

        fn compute_next_point(
            &mut self,
            k: &Kernel,
            prev: TsectId,
            step_size: f64,
            next: TsectId,
        ) -> Result<NextPoint> {
            self.si.compute_next_point(k, prev, step_size, next)
        }

        fn flush_curve(&mut self, k: &Kernel, out: &mut TsectCurves) -> Result<()> {
            self.si.flush_curve(k, out)
        }
    }

    #[test]
    fn a_reentrant_override_that_loses_the_start_point_is_the_callers() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let mut v = Reentrant { si, calls: 0 };
        // two points on the planes' common line y = 0.5, z = 0
        let mut ids = Vec::new();
        for u in [0.3, 0.7] {
            let mut p = TsectPnt::new();
            *p.uv_pos_mut(SrfIndex::First) = Point2::new(u, 0.5);
            *p.uv_pos_mut(SrfIndex::Second) = Point2::new(u, 0.5);
            ids.push(v.si.alloc_point(p));
        }
        let opts = PointIntersectionOptions::default();
        let e = do_point_intersection_with(&mut v, k, &ids, &opts).unwrap_err();
        assert_eq!(v.calls, 2);
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::StartPointLost),
            "{e}"
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert!(!e.is_defect());
        assert_eq!(e.upstream_status(), Some(1006));
    }

    /// A caller's `IntersectorVirtuals` at a junction of branches: no step gives a good
    /// point, and a point's values name another branch (a tangent curve point along y).
    struct Junction<'s> {
        si: SurfaceIntersector<'s>,
    }

    impl<'s> IntersectorVirtuals<'s> for Junction<'s> {
        fn intersector(&self) -> &SurfaceIntersector<'s> {
            &self.si
        }

        fn intersector_mut(&mut self) -> &mut SurfaceIntersector<'s> {
            &mut self.si
        }

        fn compute_point_values(
            &mut self,
            k: &Kernel,
            uv_values: [Point2; 2],
            point: &mut TsectPnt,
            previous: Option<&TsectPnt>,
            step_size: Option<f64>,
        ) -> Result<()> {
            self.si
                .compute_point_values(k, uv_values, point, previous, step_size)?;
            point.point_type = IntersectionPointType::TangentCurve;
            *point.crv_deriv_mut() = Vec3::new(0.0, 1.0, 0.0);
            Ok(())
        }

        fn compute_next_point(
            &mut self,
            _k: &Kernel,
            _prev: TsectId,
            _step_size: f64,
            _next: TsectId,
        ) -> Result<NextPoint> {
            Ok(NextPoint {
                found_good_point: false,
                deviation_found: None,
                angle_found_rad: None,
                clipped: false,
                boundary_hit: false,
            })
        }

        fn flush_curve(&mut self, k: &Kernel, out: &mut TsectCurves) -> Result<()> {
            self.si.flush_curve(k, out)
        }
    }

    /// #26766: two planes half a degree apart meet in the line `(x, 0.5, 0)`. A trace along
    /// it from `x = 0.1` has stepped from `x = 0.5` to `x = 0.7`, past the end
    /// `(0.6, 0.5, 0)` of a found curve, where no shorter step gives a good point and a
    /// point's values name another branch. While the trace's last point is an ordinary one
    /// the stop rule steps, as the fork does, and the last point stays. Where it is a
    /// singular point the trace has run onto a junction: it ends at the foot of the found
    /// end on its own line, `x = 0.6`, with its own tangent, as a singular point; the
    /// overshooting point used to stay there too, and the trace ended at `x = 0.7`. With
    /// that end not ahead of the previous point along the line, the curve points stay as
    /// they are.
    #[test]
    fn a_trace_onto_a_junction_past_a_found_curve_end_ends_on_its_own_line() {
        let k = &Kernel::default();
        let (sin, cos) = crate::math::det::sin_cos(0.5_f64.to_radians());
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane(
            [0.0, 0.5 - 0.5 * cos, -0.5 * sin],
            [1.0, 0.0, 0.0],
            [0.0, cos, sin],
        );
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let mut v = Junction { si };
        // the trace's points, along +x
        let mut ids = Vec::new();
        for (x, t) in [(0.1, 0.0), (0.5, 0.4), (0.7, 0.6)] {
            let uv = Point2::new(x, 0.5);
            let mut p = TsectPnt::zeroed();
            p.point_type = IntersectionPointType::Unknown;
            v.si.compute_point_values(k, [uv, uv], &mut p, None, None)
                .unwrap();
            assert_eq!(p.point_type, IntersectionPointType::Crossing);
            assert!(p.tangent_plane_angle_rad < 1.0_f64.to_radians());
            if p.crv_deriv().x < 0.0 {
                *p.crv_deriv_mut() = -p.crv_deriv();
                for s in [SrfIndex::First, SrfIndex::Second] {
                    *p.uv_deriv_mut(s) = -p.uv_deriv(s);
                }
            }
            p.curve_parameter = t;
            ids.push(v.si.alloc_point(p));
        }
        let (start, prev, last) = (ids[0], ids[1], ids[2]);
        v.si.curve_points = ids.clone();
        let line = |p: [f64; 3], q: [f64; 3]| {
            let segment = crate::nurbs::b_spline_curve::BSplineCurve::create_line_segment(
                3,
                Vec3::from_array(p),
                Vec3::from_array(q),
            );
            Curve::from(segment.unwrap())
        };
        let uv_tol = [1e-9; 2];

        // a curve end at the previous point: nothing ahead of it to end on
        let at_prev = Point3::new(0.5, 0.5, 0.0);
        assert!(!end_on_previous_tangent(&mut v, k, prev, at_prev, uv_tol).unwrap());
        assert_eq!(v.si.curve_points, ids);

        let found = [line([0.6, 0.9, 0.0], [0.6, 0.5, 0.0])];
        // an ordinary last point: the stop rule steps, and no step gives a point here
        assert!(stop_at_found_curve_end(&mut v, k, start, last, &found, uv_tol).unwrap());
        assert_eq!(v.si.curve_points, ids);

        // a singular last point: the trace has run onto a junction
        v.si.point_mut(last).unwrap().point_type = IntersectionPointType::Singularity;
        assert!(stop_at_found_curve_end(&mut v, k, start, last, &found, uv_tol).unwrap());
        let points = v.si.curve_points.clone();
        assert_eq!(points.len(), 3);
        assert_eq!(&points[..2], &[start, prev]);
        assert_ne!(points[2], last);
        let end = v.si.point(points[2]).unwrap();
        assert!(
            end.crv_pos().distance(Point3::new(0.6, 0.5, 0.0)) < 1e-12,
            "{:?}",
            end.crv_pos()
        );
        assert!(
            end.crv_deriv().distance(Vec3::new(1.0, 0.0, 0.0)) < 1e-12,
            "{:?}",
            end.crv_deriv()
        );
        assert_eq!(end.point_type, IntersectionPointType::Singularity);
        assert!((end.curve_parameter - 0.5).abs() < 1e-12);
        for s in [SrfIndex::First, SrfIndex::Second] {
            assert!(end.uv_pos(s).distance(Point2::new(0.6, 0.5)) < 1e-12);
            assert!(end.uv_deriv(s).distance(Point2::new(1.0, 0.0)) < 1e-9);
        }
    }

    #[test]
    fn law_intersection_needs_two_offset_surfaces() {
        let k = &Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let curve = Curve::from(
            crate::curve::line::Line::create_line_segment(
                3,
                Vec3::ZERO,
                Vec3::new(1.0, 0.0, 0.0),
                None,
            )
            .unwrap(),
        );
        let opts = LawIntersectionOptions {
            law_orient: false,
            point_curve: &curve,
            point_curve_interval: Extent1d::from_min_max(0.0, 1.0),
            surface_orientations: [1.0, 1.0],
            use_normal_plane_averaging: false,
            approx_tol_3d: Some(0.25),
        };
        let p = si.alloc_point(TsectPnt::new());
        let q = si.alloc_point(TsectPnt::new());
        let mut law = FilletLaw::new(crate::blend::fillet_law::FilletLawKind::Base);
        let one = si
            .do_law_intersection(k, &[p], &opts, &mut law)
            .unwrap_err();
        assert_eq!(one.upstream_status(), Some(crate::error::SM_ERR), "{one}");
        assert_eq!(
            one.intersect_failure(),
            Some(&IntersectFailure::PointCountNotTaken { given: 1 })
        );
        assert_eq!(one.kind(), crate::error::ErrorKind::InvalidInput);
        let two = si
            .do_law_intersection(k, &[p, q], &opts, &mut law)
            .unwrap_err();
        assert_eq!(
            two.upstream_status(),
            Some(crate::error::SM_ERR_NULL_POINTER),
            "{two}"
        );
        assert_eq!(two.operation(), OP_DLI);
        assert_eq!(si.this_approx_tol_3d, 0.25);
    }

    #[test]
    fn interior_curves_reject_self_intersection_and_skip_near_pairs() {
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let k = Kernel::default();
        let mut si = SurfaceIntersector::new(&k, &a, &unit(), &a, &unit(), false).unwrap();
        let mut out = TsectCurves::default();
        assert!(si.find_interior_curves(&k, &mut out).is_err());

        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(&k, &a, &unit(), &b, &unit(), false).unwrap();
        // (completes since the generic IsoCurve holds a plane's iso boundaries, #76;
        // the curves are compared by difftest)
        let mut found = TsectCurves::default();
        si.find_interior_curves(&k, &mut found).unwrap();
        // a pair next to a curve already found is skipped
        out.curves_3d.push(Curve::from(
            crate::curve::line::Line::create_line_segment(
                3,
                Vec3::new(0.0, 0.5, 0.0),
                Vec3::new(1.0, 0.5, 0.0),
                None,
            )
            .unwrap(),
        ));
        let bx = Extent3d::from_bounds(0.4, 0.4, -0.1, 0.6, 0.6, 0.1);
        let pair = InteriorNodePair {
            bboxes: [bx, bx],
            uv_domains: [unit(), unit()],
        };
        si.find_interior_curves_from_node_pairs(&k, &[pair], &mut out)
            .unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        // a far pair reaches the local intersection (surface.surface_p11, ported): it
        // succeeds, or stops at an unported boundary solve (surface.surface_p8)
        let far = Extent3d::from_bounds(5.0, 5.0, 5.0, 6.0, 6.0, 6.0);
        let pair = InteriorNodePair {
            bboxes: [far, far],
            uv_domains: [unit(), unit()],
        };
        if let Err(e) = si.find_interior_curves_from_node_pairs(&k, &[pair], &mut out) {
            assert!(e.is_unported(), "{e}");
        }
    }

    #[test]
    fn interior_pair_caches_preserve_lazy_errors_and_call_isolation() {
        let k = Kernel::default();
        let a = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let b = plane([0.0, 0.5, -0.5], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let mut si = SurfaceIntersector::new(&k, &a, &unit(), &b, &unit(), false).unwrap();
        let line = Curve::from(
            crate::curve::line::Line::create_line_segment(
                3,
                Vec3::new(0.0, 0.5, 0.0),
                Vec3::new(1.0, 0.5, 0.0),
                None,
            )
            .unwrap(),
        );
        let invalid = Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::default());
        let near = Extent3d::from_bounds(0.4, 0.4, -0.1, 0.6, 0.6, 0.1);
        let far = Extent3d::from_bounds(5.0, 5.0, 5.0, 6.0, 6.0, 6.0);
        let pair = InteriorNodePair {
            bboxes: [near, near],
            uv_domains: [unit(), unit()],
        };
        let mut out = TsectCurves::default();
        out.curves_3d.extend([line, invalid]);

        // The near first curve hides the malformed second curve, even when the
        // first tree is reused by subsequent pairs.
        si.find_interior_curves_from_node_pairs(&k, &[pair; 8], &mut out)
            .unwrap();
        assert_eq!(out.curves_3d.len(), 2);
        assert_eq!(
            out.curves_3d[0].evaluate_point(&k, 0.5).unwrap(),
            Vec3::new(0.5, 0.5, 0.0)
        );
        let far_pair = InteriorNodePair {
            bboxes: [far, far],
            ..pair
        };
        let e = si
            .find_interior_curves_from_node_pairs(&k, &[pair, far_pair], &mut out)
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::CurveCacheNotBuilt)
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert!(e.cause().is_some(), "{e}");

        // Pair validation still precedes even the first curve-cache build.
        let disjoint = InteriorNodePair {
            bboxes: [near, far],
            ..pair
        };
        out.curves_3d.remove(0);
        let mut expanded = near;
        expanded.expand_absolute(si.this_approx_tol_3d);
        assert_eq!(
            si.find_interior_curves_from_node_pairs(&k, &[disjoint], &mut out),
            expanded.intersect(&far).map(|_| ())
        );
        si.find_interior_curves_from_node_pairs(&k, &[], &mut out)
            .unwrap();
        // No cache from the earlier call may survive replacing its output curve.
        let e = si
            .find_interior_curves_from_node_pairs(&k, &[pair], &mut out)
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::CurveCacheNotBuilt)
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    /// #16669 (`CodeRabbit` on #16670): a point the step-growth loop's `TestPoint` snaps to a
    /// through point, leaving the trace unfinished, ends a span no span test saw, which is
    /// certified before it is added. The unit sphere meets the plane z = 0.5 in a circle; the
    /// trace starts at u = `U0` heading toward u = 0 with steps that grow. The through point
    /// is a point of the circle whose sphere uv alone is moved 0.01 along u, so its sphere and
    /// plane uv disagree: a growth step's `TestPoint` snaps to it, but the span to it does not
    /// certify. The trace refuses the snap (`approach_certified`) with exactly that reason.
    /// Without the check the span from u = 0.15 to u = 0.1416 was added uncertified.
    #[test]
    fn a_span_snapped_during_step_growth_on_a_sphere_is_certified() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::sphere::Sphere;
        const U0: f64 = 0.15;
        let k = &Kernel::default();
        let sphere =
            Surface::from(Sphere::create_canonical(k, &Axis2Placement::default(), 1.0).unwrap());
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(-1.0, -1.0, 0.5),
                Vec3::new(1.0, -1.0, 0.5),
                Vec3::new(-1.0, 1.0, 0.5),
                Vec3::new(1.0, 1.0, 0.5),
            )
            .unwrap(),
        );
        let ds = sphere.natural_uv_domain_with_nurb(k).unwrap();
        let dp = plane.natural_uv_domain_with_nurb(k).unwrap();
        let mut si = SurfaceIntersector::new(k, &sphere, &ds, &plane, &dp, false).unwrap();
        // a point of the circle near the sphere's uv `(u, v)`
        let on_circle = |si: &SurfaceIntersector<'_>, u: f64, v: f64| -> TsectPnt {
            let s = sphere.evaluate_point(k, Point2::new(u, v)).unwrap();
            let guess = Point2::new((s.x + 1.0) / 2.0, (s.y + 1.0) / 2.0);
            let [a, b] = si
                .refine_point(
                    k,
                    Point2::new(u, v),
                    guess,
                    IntersectionPointType::Crossing,
                    None,
                    None,
                    false,
                )
                .unwrap()
                .unwrap();
            let mut p = TsectPnt::zeroed();
            p.point_type = IntersectionPointType::Unknown;
            si.compute_point_values(k, [a, b], &mut p, None, None)
                .unwrap();
            p
        };
        // the circle's v on the sphere: where it meets the seam meridian
        let v = {
            let p = on_circle(&si, 0.0, 0.6);
            p.uv_pos(SrfIndex::First).y
        };
        let start_pnt = on_circle(&si, U0, v);
        // steps of 0.05 that grow (100 times the tolerance, turning under a quarter of the
        // 20 degree limit on the circle of radius 0.866)
        si.this_approx_tol_3d = 5e-4;
        // a through point: the circle's point at sphere u = `at`, with only its sphere uv then
        // moved 0.01 along u. Its 3D point and plane uv stay where they were, so the sphere and
        // plane uv no longer name the same point and the snapped span's two images disagree;
        // its moved sphere uv lies inside a growth step's uv box, so TestPoint takes it
        let at = U0 - 0.1 / (2.0 * PI * 0.75_f64.sqrt());
        let mut far = on_circle(&si, at, v);
        let fu = far.uv_pos(SrfIndex::First);
        *far.uv_pos_mut(SrfIndex::First) = Point2::new(fu.x + 0.01, fu.y);
        let through = si.alloc_point(far);
        si.add_through_point(through).unwrap();
        // trace toward u = 0
        let du = start_pnt.uv_deriv(SrfIndex::First).x;
        si.curve_trace_direction = if du > 0.0 { -1.0 } else { 1.0 };
        let start = si.alloc_point(start_pnt);
        let r = si.trace_curve(k, start, &[]);
        if r.is_ok() {
            // name the span that should have been refused
            let ps = si.curve_points().to_vec();
            for w in ps.windows(2) {
                let (a, b) = (si.point(w[0]).unwrap(), si.point(w[1]).unwrap());
                let step = b.curve_parameter - a.curve_parameter;
                assert!(
                    si.span_images_certified(a, b, step),
                    "an uncertified span from u = {} to u = {} was added",
                    a.uv_pos(SrfIndex::First).x,
                    b.uv_pos(SrfIndex::First).x,
                );
            }
        }
        assert_eq!(
            r,
            Err(SolidError::intersect(
                OP_APPROACH,
                IntersectFailure::ApproachNotCertified {
                    points: MAX_APPROACH_POINTS,
                },
            )),
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
