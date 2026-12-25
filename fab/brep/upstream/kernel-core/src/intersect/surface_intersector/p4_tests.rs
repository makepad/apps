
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
            terminal_contact: false,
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

        // The bound grows with the start points: once more for each further 50 (#32635).
        for (starts, times) in [(50, 1), (51, 2), (480, 10)] {
            si.start_points = vec![prev; starts];
            si.set_trace_budget(true);
            assert_eq!(
                si.trace_steps_left,
                MAX_START_LOOP_TRACE_STEPS * times,
                "{starts}"
            );
        }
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
                terminal_contact: false,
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

    /// The two planes of the junction tests, half a degree apart, which meet in the line
    /// `(x, 0.5, 0)`.
    fn planes_half_a_degree_apart() -> (Surface, Surface) {
        let (sin, cos) = crate::math::det::sin_cos(0.5_f64.to_radians());
        (
            plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            plane(
                [0.0, 0.5 - 0.5 * cos, -0.5 * sin],
                [1.0, 0.0, 0.0],
                [0.0, cos, sin],
            ),
        )
    }

    /// The curve points of a trace along `+x` on the line `(x, 0.5, 0)` of
    /// [`planes_half_a_degree_apart`], one per `(x, curve parameter, singular)`.
    fn trace_along_x(v: &mut Junction<'_>, k: &Kernel, at: &[(f64, f64, bool)]) -> Vec<TsectId> {
        let mut ids = Vec::new();
        for &(x, t, singular) in at {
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
            if singular {
                p.point_type = IntersectionPointType::Singularity;
            }
            p.curve_parameter = t;
            ids.push(v.si.alloc_point(p));
        }
        v.si.curve_points = ids.clone();
        ids
    }

    /// A found curve that ends at `(0.6, 0.5, 0)`, on the line of [`trace_along_x`].
    fn found_curve_ending_on_the_line() -> [Curve; 1] {
        let segment = crate::nurbs::b_spline_curve::BSplineCurve::create_line_segment(
            3,
            Vec3::new(0.6, 0.9, 0.0),
            Vec3::new(0.6, 0.5, 0.0),
        );
        [Curve::from(segment.unwrap())]
    }

    /// The trace of `v` ends at the foot `(0.6, 0.5, 0)` of the found curve's end with
    /// the tangent `+x`, as a singular point, after the points `kept`.
    fn assert_ends_on_the_line(v: &Junction<'_>, kept: &[TsectId]) {
        let points = v.si.curve_points.clone();
        assert_eq!(points.len(), kept.len() + 1);
        assert_eq!(&points[..kept.len()], kept);
        let end = v.si.point(points[kept.len()]).unwrap();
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
    }

    /// #26766: the trace along the line of two planes half a degree apart has stepped
    /// from `x = 0.5` onto a junction twice: to a singular point half the tolerance short
    /// of the end `(0.6, 0.5, 0)` of a found curve, then to one four tolerances past it.
    /// The found end is not more than the tolerance ahead of the first of the two, so no
    /// span from that point ends there, and both singular points used to stay: the trace
    /// ended past the junction after a span of half the tolerance between two estimates
    /// of it. It ends at the foot of the found end on the line of its last point before
    /// the junction, `x = 0.5`, and the two estimates are gone.
    #[test]
    fn a_trace_two_steps_onto_a_junction_ends_on_the_line_of_its_last_point_before_it() {
        let k = &Kernel::default();
        let (a, b) = planes_half_a_degree_apart();
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let tol = si.this_approx_tol_3d;
        assert!(tol > 0.0 && tol < 0.01, "{tol}");
        let mut v = Junction { si };
        let ids = trace_along_x(
            &mut v,
            k,
            &[
                (0.1, 0.0, false),
                (0.5, 0.4, false),
                (0.6 - 0.5 * tol, 0.5 - 0.5 * tol, true),
                (0.6 + 4.0 * tol, 0.5 + 4.0 * tol, true),
            ],
        );
        let found = found_curve_ending_on_the_line();
        assert!(stop_at_found_curve_end(&mut v, k, ids[0], ids[3], &found, [1e-9; 2]).unwrap());
        assert_ends_on_the_line(&v, &ids[..2]);
    }

    /// #26766, the cabin block at a 3 mm wall: a span from `x = 0.5` ends on a singular point
    /// two tolerances short of the end `(0.6, 0.5, 0)` of a found curve, so the end is ahead
    /// of the span (`t > 1`) and no span passes it: in the cabin block the next step left the
    /// junction along another branch and the trace turned back on itself, a cusp. A singular
    /// point is solved to ten tolerances, so an end that near ahead of one is the junction
    /// the trace has reached: its points from the junction on are replaced by the end's foot
    /// on the line of its last point before the junction (here the end itself: it lies on
    /// that line). Where the last point is an ordinary one the end is still
    /// ahead, and the trace goes on; ten tolerances and more ahead of a singular point, too.
    #[test]
    fn a_singular_point_just_short_of_a_found_curve_end_has_reached_it() {
        let k = &Kernel::default();
        let (a, b) = planes_half_a_degree_apart();
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let tol = si.this_approx_tol_3d;
        // (eleven tolerances short stays past `x = 0.5`)
        assert!(tol > 0.0 && tol < 0.005, "{tol}");
        let mut v = Junction { si };
        let found = found_curve_ending_on_the_line();
        let uv_tol = [1e-9; 2];
        for (short, singular, reached) in [
            (2.0 * tol, false, false),
            (2.0 * tol, true, true),
            (11.0 * tol, true, false),
        ] {
            let at = [
                (0.1, 0.0, false),
                (0.5, 0.4, false),
                (0.6 - short, 0.5 - short, singular),
            ];
            let ids = trace_along_x(&mut v, k, &at);
            let (start, prev, last) = (ids[0], ids[1], ids[2]);
            let found_end = v.si.reaches_found_curve_end(k, start, prev, last, &found);
            let found_end = found_end.unwrap();
            assert_eq!(found_end.is_some(), reached, "{short} {singular}");
            if let Some((t, end)) = found_end {
                assert!((t - 0.1 / (0.1 - short)).abs() < 1e-9, "{t}");
                assert!(end.distance(Point3::new(0.6, 0.5, 0.0)) < 1e-12, "{end:?}");
            }
            let stopped = stop_at_found_curve_end(&mut v, k, start, last, &found, uv_tol).unwrap();
            assert_eq!(stopped, reached, "{short} {singular}");
            if reached {
                assert_ends_on_the_line(&v, &ids[..2]);
            } else {
                assert_eq!(v.si.curve_points, ids);
            }
        }
    }

    /// #26766: on the same line, a span from `x = 0.5` that ends half the tolerance past
    /// the end `(0.6, 0.5, 0)` of a found curve passes that end at `0.1 / (0.1 + tol / 2)`
    /// of its length, more than the 95% up to which an end counts as passed: an end
    /// further along may be a corner that the trace is about to reach. Where the span ends
    /// on an ordinary point that holds, and the trace goes on. Where it ends on a singular
    /// point, the trace is on the junction that the found curve ended on, and no later
    /// span passes that end: it used to step on from one estimate of the junction to the
    /// next. It has reached the end, and stops with that point.
    #[test]
    fn a_span_that_ends_on_a_junction_has_reached_a_found_curve_end_anywhere_along_it() {
        let k = &Kernel::default();
        let (a, b) = planes_half_a_degree_apart();
        let si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        let tol = si.this_approx_tol_3d;
        assert!(tol > 0.0 && tol < 0.01, "{tol}");
        let mut v = Junction { si };
        let past = 0.5 * tol;
        let at = [
            (0.1, 0.0, false),
            (0.5, 0.4, false),
            (0.6 + past, 0.5 + past, false),
        ];
        let ids = trace_along_x(&mut v, k, &at);
        let (start, prev, last) = (ids[0], ids[1], ids[2]);
        let found = found_curve_ending_on_the_line();
        let uv_tol = [1e-9; 2];

        // an ordinary last point: the end is still ahead of the trace
        let reached = v.si.reaches_found_curve_end(k, start, prev, last, &found);
        assert_eq!(reached.unwrap(), None);
        assert!(!stop_at_found_curve_end(&mut v, k, start, last, &found, uv_tol).unwrap());
        assert_eq!(v.si.curve_points, ids);

        // a singular last point: the trace is on the junction
        v.si.point_mut(last).unwrap().point_type = IntersectionPointType::Singularity;
        let reached = v.si.reaches_found_curve_end(k, start, prev, last, &found);
        let (t, end) = reached.unwrap().unwrap();
        assert!((t - 0.1 / (0.1 + past)).abs() < 1e-9, "{t}");
        assert!(t > 0.95, "{t}");
        assert!(end.distance(Point3::new(0.6, 0.5, 0.0)) < 1e-12, "{end:?}");
        assert!(stop_at_found_curve_end(&mut v, k, start, last, &found, uv_tol).unwrap());
        assert_eq!(v.si.curve_points, ids);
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

    /// #26784: a coil walks ten times its reach in one stall window and is not stopped. The
    /// window is 200 points, equally spaced in angle, along 5 turns of a helix of radius r = 5
    /// and pitch 0.3 r = 1.5. Its path is under the helix's length, 5 hypot(2 pi r, 1.5) =
    /// 157.259, by the chords' shortfall: about (10 pi / 199)^2 / 24 = 1.04e-3 of it, so above
    /// 0.998 of it. Its reach is at least the diameter 2 r = 10 and at most hypot(2 r, 5 * 1.5)
    /// = 12.5, so the path is at least 12.56 times the reach. The window's reach is no speck of
    /// the trace's: not of the 5 turns' own, nor of a coil 100 diameters long (reach at least
    /// 1000). Only a coil a thousand times the window's reach long would be stopped. The
    /// stalled trace's window walks 119.13 times its reach of 6.148e-6 after 927.6 of reach.
    #[test]
    fn a_coil_window_walks_ten_times_its_reach_and_is_not_stopped() {
        use crate::math::{det, PI};
        let (r, pitch, n) = (5.0f64, 1.5f64, STALL_WINDOW_POINTS);
        let at = |i: usize| {
            let t = 10.0 * PI * i as f64 / (n - 1) as f64;
            Point3::new(r * det::cos(t), r * det::sin(t), pitch * t / (2.0 * PI))
        };
        let path: f64 = (1..n).map(|i| at(i).distance(at(i - 1))).sum();
        let reach = (0..n).map(|i| at(i).distance(at(0))).fold(0.0f64, f64::max);
        let length = 5.0 * det::hypot(2.0 * PI * r, pitch);
        assert!((157.258..157.259).contains(&length), "{length}");
        assert!(path < length && path > 0.998 * length, "{path}");
        assert!((2.0 * r..=12.5).contains(&reach), "{reach}");
        assert!(path >= STALL_PATH_TO_REACH * reach, "{path} {reach}");
        assert!(!stall_window_stops(path, reach, reach));
        assert!(!stall_window_stops(path, reach, 100.0 * 2.0 * r));
        assert!(stall_window_stops(path, reach, 1001.0 * reach));
        assert!(stall_window_stops(119.13 * 6.148e-6, 6.148e-6, 927.6));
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
                    si.span_images_certified(k, a, b, step),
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

    /// Regression for #30084: tracing a small torus (R = 0.2, r = 0.056) against a
    /// bitangent Villarceau plane (normal (0.28, 0, 0.96)) crosses the interior saddle
    /// point (-0.18432, 0, 0.05376) without reusing a stale `Singularity` flag in the
    /// step-growth loop or reversing its tangent.
    #[test]
    fn trace_crosses_bitangent_torus_saddle_without_backtracking() {
        use crate::intersect::adv_surface_intersector::AdvSurfaceIntersector;
        use crate::surface::plane::Plane;
        use crate::surface::surface::p2::TsectCurveType;
        use crate::surface::surface::p4::NoObject;
        use crate::surface::torus::{Torus, TorusOptions};

        let k = &Kernel::default();
        let torus = Surface::from(
            Torus::new(
                k,
                Point3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
                0.2,
                0.056,
                TorusOptions::default(),
            )
            .unwrap(),
        );
        let plane = Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::new(0.96, 0.0, -0.28),
            Vec3::Y,
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
        ));
        let tdom = torus.natural_uv_domain_with_nurb(k).unwrap();
        let pdom = plane.natural_uv_domain_with_nurb(k).unwrap();
        let sols = torus
            .global_surface_intersect(k, &tdom, &plane, &pdom, [true, true], Some(1e-5), None)
            .unwrap();
        let crossing_count = sols
            .curve_types
            .iter()
            .filter(|&&t| t == TsectCurveType::Crossing)
            .count();
        let touching_count = sols
            .curve_types
            .iter()
            .filter(|&&t| t == TsectCurveType::Touching)
            .count();
        assert_eq!(
            (crossing_count, touching_count),
            (6, 2),
            "expected 6 crossing arcs and 2 touching nodes, got types {:?}",
            sols.curve_types
        );
        // None of the crossing arcs may collapse to a spurious closed loop at the saddle.
        for (idx, (c, &ty)) in sols.curves_3d.iter().zip(&sols.curve_types).enumerate() {
            if ty == TsectCurveType::Crossing {
                let ivl = c.natural_interval();
                let p0 = c.evaluate_point(k, ivl.min()).unwrap();
                let p1 = c.evaluate_point(k, ivl.max()).unwrap();
                assert!(
                    p0.distance(p1) > 0.1,
                    "crossing curve {idx} must span between distinct vertices, not loop at the saddle: {p0:?} -> {p1:?}"
                );
            }
        }

        // Direct trace across the interior saddle: tangents stay continuously oriented
        // (no 180-degree reversal) and the trace finishes cleanly in under 40 points.
        let mut asi: AdvSurfaceIntersector<'_, '_, NoObject> =
            AdvSurfaceIntersector::new(k, &torus, &tdom, &plane, &pdom, false).unwrap();
        let uv0 = Point2::new(0.75, 0.0);
        let p0 = torus.evaluate_point(k, uv0).unwrap();
        let uv1 = Point2::new(p0.dot(Vec3::new(0.96, 0.0, -0.28)), p0.dot(Vec3::Y));
        let mut sp = TsectPnt::zeroed();
        asi.base
            .compute_point_values(k, [uv0, uv1], &mut sp, None, None)
            .unwrap();
        let sid = asi.base.alloc_point(sp);
        asi.base.trace_curve(k, sid, &[]).unwrap();
        let pts = asi.base.curve_points();
        assert!(
            pts.len() >= 10 && pts.len() < 40,
            "direct trace should cross the saddle cleanly without bouncing: {} points",
            pts.len()
        );
        for pair in pts.windows(2) {
            let a = asi.base.point(pair[0]).unwrap();
            let b = asi.base.point(pair[1]).unwrap();
            assert!(
                a.crv_deriv().dot(b.crv_deriv()) > 0.0,
                "tangent reversed between t={} and t={}: {:?} -> {:?}",
                a.curve_parameter,
                b.curve_parameter,
                a.crv_deriv(),
                b.crv_deriv()
            );
        }
    }

    /// Issue #36057: when a bounded trace stops just short of an explicit boundary
    /// `end_point`, `close_to_boundary_end_point` appends a certified closing span onto it,
    /// while refusing points behind the trace's end or past the tolerance band.
    #[test]
    fn close_to_boundary_end_point_appends_certified_span_only_ahead_on_boundary() {
        let k = &Kernel::default();
        let (a, b) = two_planes();
        let make_pt = |si: &SurfaceIntersector<'_>, x: f64, param: f64| -> TsectPnt {
            let mut p = TsectPnt::new();
            let uv = Point2::new(x, 0.5);
            si.compute_point_values(k, [uv, uv], &mut p, None, None)
                .unwrap();
            *p.crv_deriv_mut() = Vec3::new(1.0, 0.0, 0.0);
            *p.uv_deriv_mut(SrfIndex::First) = Point2::new(1.0, 0.0);
            *p.uv_deriv_mut(SrfIndex::Second) = Point2::new(1.0, 0.0);
            p.curve_parameter = param;
            p
        };

        // Ahead on boundary past ZONE_TOL_3D and within tolerance: appends the closing span onto x = 1.0.
        let mut si = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        si.this_approx_tol_3d = 1.0e-4;
        let tol = si.this_approx_tol_3d;
        let p0 = si.alloc_point(make_pt(&si, 0.5, 0.0));
        let p1 = si.alloc_point(make_pt(&si, 1.0 - 0.5 * tol, 0.5 - 0.5 * tol));
        let ep = si.alloc_point(make_pt(&si, 1.0, -1.0));
        si.add_point_to_curve(p0).unwrap();
        si.add_point_to_curve(p1).unwrap();
        si.end_point = Some(ep);
        close_to_boundary_end_point(&mut si, k).unwrap();
        assert_eq!(si.curve_points().len(), 3);
        let last = si.point(*si.curve_points().last().unwrap()).unwrap();
        assert!((last.crv_pos().x - 1.0).abs() < 1e-12);
        assert!(si.point(ep).unwrap().curve_parameter >= 0.0);

        // Behind the trace's end: must not append.
        let mut si_behind = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        si_behind.this_approx_tol_3d = tol;
        let bp0 = si_behind.alloc_point(make_pt(&si_behind, 0.5, 0.0));
        let bp1 = si_behind.alloc_point(make_pt(&si_behind, 0.0 + 0.5 * tol, 0.5));
        let bep = si_behind.alloc_point(make_pt(&si_behind, 0.0, -1.0));
        si_behind.add_point_to_curve(bp0).unwrap();
        si_behind.add_point_to_curve(bp1).unwrap();
        si_behind.end_point = Some(bep);
        close_to_boundary_end_point(&mut si_behind, k).unwrap();
        assert_eq!(si_behind.curve_points().len(), 2);
        assert!(si_behind.point(bep).unwrap().curve_parameter < 0.0);

        // Beyond tolerance band: must not append.
        let mut si_far = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        si_far.this_approx_tol_3d = tol;
        let fp0 = si_far.alloc_point(make_pt(&si_far, 0.5, 0.0));
        let fp1 = si_far.alloc_point(make_pt(&si_far, 0.9, 0.4));
        let fep = si_far.alloc_point(make_pt(&si_far, 1.0, -1.0));
        si_far.add_point_to_curve(fp0).unwrap();
        si_far.add_point_to_curve(fp1).unwrap();
        si_far.end_point = Some(fep);
        close_to_boundary_end_point(&mut si_far, k).unwrap();
        assert_eq!(si_far.curve_points().len(), 2);
        assert!(si_far.point(fep).unwrap().curve_parameter < 0.0);

        // On first domain's boundary (u = 1.0) but outside the second domain (u <= 0.9995):
        // must not append even when the gap (5e-4) is inside tolerance (1e-3).
        let dom2_short = Extent2d::from_bounds(0.0, 0.0, 0.9995, 1.0);
        let mut si_oob = SurfaceIntersector::new(k, &a, &unit(), &b, &dom2_short, false).unwrap();
        si_oob.this_approx_tol_3d = 0.001;
        let op0 = si_oob.alloc_point(make_pt(&si_oob, 0.5, 0.0));
        let op1 = si_oob.alloc_point(make_pt(&si_oob, 0.9995, 0.4995));
        let oep = si_oob.alloc_point(make_pt(&si_oob, 1.0, -1.0));
        si_oob.add_point_to_curve(op0).unwrap();
        si_oob.add_point_to_curve(op1).unwrap();
        si_oob.end_point = Some(oep);
        close_to_boundary_end_point(&mut si_oob, k).unwrap();
        assert_eq!(si_oob.curve_points().len(), 2);
        assert!(si_oob.point(oep).unwrap().curve_parameter < 0.0);

        // Micro-gap already within ZONE_TOL_3D (1e-5): must not append a tiny end span.
        let mut si_tiny = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        si_tiny.this_approx_tol_3d = tol;
        let tp0 = si_tiny.alloc_point(make_pt(&si_tiny, 0.5, 0.0));
        let tp1 = si_tiny.alloc_point(make_pt(&si_tiny, 1.0 - 5.0e-6, 0.5 - 5.0e-6));
        let tep = si_tiny.alloc_point(make_pt(&si_tiny, 1.0, -1.0));
        si_tiny.add_point_to_curve(tp0).unwrap();
        si_tiny.add_point_to_curve(tp1).unwrap();
        si_tiny.end_point = Some(tep);
        close_to_boundary_end_point(&mut si_tiny, k).unwrap();
        assert_eq!(si_tiny.curve_points().len(), 2);
        assert!(si_tiny.point(tep).unwrap().curve_parameter < 0.0);

        // Trailing sub-pole shrinking span immediately before `last`: must fold `last`
        // into the closing span so no interior `Bad Repeated CPts` span is left behind.
        let mut si_fold = SurfaceIntersector::new(k, &a, &unit(), &b, &unit(), false).unwrap();
        si_fold.this_approx_tol_3d = tol;
        let lp0 = si_fold.alloc_point(make_pt(&si_fold, 0.5, 0.0));
        let lp1 = si_fold.alloc_point(make_pt(
            &si_fold,
            1.0 - 0.5 * tol - 1.0e-6,
            0.5 - 0.5 * tol - 1.0e-6,
        ));
        let lp2 = si_fold.alloc_point(make_pt(&si_fold, 1.0 - 0.5 * tol, 0.5 - 0.5 * tol));
        let lep = si_fold.alloc_point(make_pt(&si_fold, 1.0, -1.0));
        si_fold.add_point_to_curve(lp0).unwrap();
        si_fold.add_point_to_curve(lp1).unwrap();
        si_fold.add_point_to_curve(lp2).unwrap();
        si_fold.end_point = Some(lep);
        close_to_boundary_end_point(&mut si_fold, k).unwrap();
        assert_eq!(si_fold.curve_points().len(), 3);
        let fold_last = si_fold
            .point(*si_fold.curve_points().last().unwrap())
            .unwrap();
        assert!((fold_last.crv_pos().x - 1.0).abs() < 1e-12);
        assert!(si_fold.point(lep).unwrap().curve_parameter >= 0.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
