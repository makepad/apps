
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::geom::solution_array::ObjectKind;
    use crate::geom::vector3d::Vec3;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;

    /// After a move the solutions are in first-parameter order again, so the merge and
    /// cull passes after the move see each next to its neighbours, whether or not the
    /// refined solutions were sorted before.
    #[test]
    fn moved_contacts_go_back_into_first_parameter_order() {
        let key = |s: &(f64, u8)| s.0;
        // the solution at 0.2 moved to an end at 0.9, past the one at 0.5
        let all = [(0.1, 0), (0.9, 1), (0.5, 2), (1.0, 3)];
        let order = sorted_without(&all, &[], key);
        assert_eq!(order, vec![(0.1, 0), (0.5, 2), (0.9, 1), (1.0, 3)]);
        // equal keys keep their order
        let all = [(0.0, 0), (0.4, 1), (0.6, 2), (0.0, 3)];
        let order = sorted_without(&all, &[], key);
        assert_eq!(order, vec![(0.0, 0), (0.0, 3), (0.4, 1), (0.6, 2)]);
        // unmoved solutions out of order (refinement can swap close ones) are sorted too
        let all = [(0.3, 0), (0.2, 1), (2.0, 2), (0.6, 3)];
        let order = sorted_without(&all, &[], key);
        assert_eq!(order, vec![(0.2, 1), (0.3, 0), (0.6, 3), (2.0, 2)]);
        // a contact named twice is taken out; an index out of range removes nothing
        let order = sorted_without(&all, &[0, 9], key);
        assert_eq!(order, vec![(0.2, 1), (0.6, 3), (2.0, 2)]);
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(u8);

    impl SolutionObject for H {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Curve
        }
    }

    fn polyline(pts: &[[f64; 3]]) -> Curve {
        let n = pts.len() - 1;
        let mut cur = allocate_nurb_curve(n, 1, n + 2).unwrap();
        for (d, s) in cur.cpts_mut().iter_mut().zip(pts) {
            d.x = s[0];
            d.y = s[1];
            d.z = s[2];
            d.w = -f64::MAX;
        }
        let mut u = vec![0.0, 0.0];
        for i in 1..n {
            u.push(i as f64 / n as f64);
        }
        u.extend([1.0, 1.0]);
        cur.knots_mut().copy_from_slice(&u);
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    fn opts() -> CurveIntersectOptions<H> {
        CurveIntersectOptions {
            handles: [Some(H(0)), Some(H(1))],
            analytic_handles: [Some(H(2)), Some(H(3))],
            ..CurveIntersectOptions::default()
        }
    }

    fn unit() -> Extent1d {
        Extent1d::from_min_max(0.0, 1.0)
    }

    /// A solution `[t0, t1]` (a point) or `[t0, t1]..[e0, e1]` (a range).
    fn sol(kind: SolutionType, start: [f64; 2], end: [f64; 2]) -> Solution<H> {
        let mut s = Solution::new();
        s.solution_type = kind;
        s.num_variables = 2;
        s.start.parameters[..2].copy_from_slice(&start);
        s.end.parameters[..2].copy_from_slice(&end);
        s
    }

    /// A coincident range that ends at the second curve's end and starts inside it trims the
    /// second curve's interval to the part before the range, as the other three cases trim
    /// their own curve's (#33642). `a` runs from x = 2.5 back along the x axis to (1, 0), down
    /// to (1, -1) and up across `b`'s first leg at (0.5, 0.5); `b` comes down that leg to
    /// (1, 0) and runs along the x axis to (2, 0), its end. They coincide from (1, 0) to
    /// (2, 0): inside `a` (t 1/9 to 1/3), at `b`'s end (t 0.5 to 1). The crossing at (0.5,
    /// 0.5) is at `a`'s t 5/6 and `b`'s t 0.25; the second curve's trim put on the first
    /// curve left `a` only t 0 to 0.5, and the crossing was not found.
    #[test]
    fn a_coincidence_at_the_second_curves_end_trims_the_second_curve() {
        let k = Kernel::default();
        let a = polyline(&[
            [2.5, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, -1.0, 0.0],
            [0.0, 2.0, 0.0],
        ]);
        let b = polyline(&[[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
        let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
        // the coincidence checker gives the range the trim reads: inside `a`, at `b`'s end
        let checked = a
            .global_coincidence_checker(&k, &unit(), &b, &unit(), 1e-6, false, opts().handles)
            .unwrap();
        assert!(
            checked
                .solutions
                .iter()
                .any(|s| s.solution_type == SolutionType::RangeOfValues
                    && near(s.start.parameters[1].max(s.end.parameters[1]), 1.0)
                    && (s.start.parameters[1].min(s.end.parameters[1]) - 0.5).abs() < 1e-4
                    && s.start.parameters[0].min(s.end.parameters[0]) > 0.1),
            "{:?}",
            checked.solutions
        );
        let sols = a
            .global_curve_intersect(&k, &unit(), &b, &unit(), 1e-6, &opts())
            .unwrap();
        let found: Vec<_> = (0..sols.len())
            .map(|i| {
                let s = sols.get(i).unwrap();
                (
                    s.solution_type,
                    s.start.parameters[0],
                    s.start.parameters[1],
                    s.end.parameters[0],
                    s.end.parameters[1],
                )
            })
            .collect();
        assert!(
            found.iter().any(|f| f.0 == SolutionType::SingleValue
                && near(f.1, 5.0 / 6.0)
                && near(f.2, 0.25)),
            "the crossing at (0.5, 0.5): {found:?}"
        );
        assert!(
            found.iter().any(|f| f.0 == SolutionType::RangeOfValues
                && near(f.1.min(f.3), 1.0 / 9.0)
                && near(f.1.max(f.3), 1.0 / 3.0)
                && near(f.2.min(f.4), 0.5)
                && near(f.2.max(f.4), 1.0)),
            "the coincident range: {found:?}"
        );
    }

    /// A point contact beside a coincident range is not moved across that range onto the
    /// curve end the range already reaches (where it would be dropped as named twice): the
    /// contact stays where the solve put it, for the later passes to combine with the range.
    /// The offset rows `overlap_pc_extrudeHoles1_f*_k0.37_out_rnd` lost such points (the
    /// curves coincide from the start to the point) and built unsound bodies reported as
    /// success. A lone contact with the same stretch still moves, and so does a chain of
    /// point contacts along one tangential stretch (b27's sliver round): they all land on the
    /// end, and the later ones are dropped as named twice.
    #[test]
    fn a_contact_beside_a_coincident_range_is_not_moved_across_it() {
        let k = Kernel::default();
        // identical over t in [0, 0.5], apart past it
        let a = polyline(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
        let b = polyline(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]]);
        let tol = 1e-3;
        let range = sol(SolutionType::RangeOfValues, [0.0, 0.0], [0.48, 0.48]);
        let point = sol(SolutionType::SingleValue, [0.5, 0.5], [0.0, 0.0]);
        let mut sols = SolutionArray::new();
        sols.add(&range);
        sols.add(&point);
        move_contacts_to_curve_ends(&k, &a, &unit(), &b, &unit(), tol, [false; 2], &mut sols)
            .unwrap();
        assert_eq!(sols.len(), 2, "the point is kept");
        let kept = sols.get(1).unwrap();
        assert_eq!(kept.solution_type, SolutionType::SingleValue);
        assert_eq!(kept.start.parameters[..2], [0.5, 0.5], "and not moved");
        assert_eq!(sols.get(0).unwrap().end.parameters[..2], [0.48, 0.48]);

        // the same point alone: its contact runs on to the start of both curves (certified),
        // so it moves there
        let mut alone = SolutionArray::new();
        alone.add(&point);
        move_contacts_to_curve_ends(&k, &a, &unit(), &b, &unit(), tol, [false; 2], &mut alone)
            .unwrap();
        assert_eq!(alone.len(), 1);
        assert_eq!(alone.get(0).unwrap().start.parameters[..2], [0.0, 0.0]);

        // a chain of points on one stretch: all move to the start, one is kept
        let mut chain = SolutionArray::new();
        for t in [0.1, 0.3, 0.5] {
            chain.add(&sol(SolutionType::SingleValue, [t, t], [0.0, 0.0]));
        }
        move_contacts_to_curve_ends(&k, &a, &unit(), &b, &unit(), tol, [false; 2], &mut chain)
            .unwrap();
        assert_eq!(chain.len(), 1);
        assert_eq!(chain.get(0).unwrap().start.parameters[..2], [0.0, 0.0]);

        // A source end drops onto the bounded target's start, even though the
        // actual oblique crossing is interior to both curves. Its mask applies
        // through this indirect route as well as when moving to a target end.
        let zone = 1e-5;
        let oblique = polyline(&[
            [-3.0 * zone, 0.0, 4.8 * zone],
            [0.0, 0.0, 1.8 * zone],
            [1.9 * zone, 0.0, -0.1 * zone],
        ]);
        let bounded = polyline(&[[0.0, 0.0, 0.0], [0.0, 0.0, 6.0 * zone]]);
        let crossing = sol(SolutionType::SingleValue, [0.5, 0.3], [0.0, 0.0]);
        for (mask, expected) in [([false; 2], [1.0, 0.0]), ([true, false], [0.5, 0.3])] {
            let mut contact = SolutionArray::new();
            contact.add(&crossing);
            move_contacts_to_curve_ends(
                &k,
                &oblique,
                &unit(),
                &bounded,
                &unit(),
                2.0 * zone,
                mask,
                &mut contact,
            )
            .unwrap();
            assert_eq!(contact.len(), 1);
            assert_eq!(contact.get(0).unwrap().start.parameters[..2], expected);
        }

        let crosses = |others: &[Solution<H>], gone: &[usize]| {
            let mut s = SolutionArray::new();
            s.add(&point);
            for o in others {
                s.add(o);
            }
            crosses_a_range(&s, 0, gone, 0, [0.5, 0.0], [0.5, 0.0])
        };
        // a range only touching the stretch's end, or to the kernel's zero, does not block
        let touching = sol(SolutionType::RangeOfValues, [0.5, 0.5], [0.52, 0.52]);
        let at_zero = sol(SolutionType::RangeOfValues, [0.5 - 1e-13, 0.6], [0.7, 0.7]);
        assert!(!crosses(&[touching, at_zero], &[]));
        // nor does a point inside it
        assert!(!crosses(
            &[sol(SolutionType::SingleValue, [0.2, 0.2], [0.0, 0.0])],
            &[]
        ));
        // a range inside the stretch in the drop curve's parameter only blocks it
        let inside_drop = sol(SolutionType::RangeOfValues, [0.9, 0.2], [0.95, 0.25]);
        assert!(crosses(&[inside_drop], &[]));
        // ... unless it is already dropped
        assert!(!crosses(&[inside_drop], &[1]));
        // NaN refuses
        let nan = sol(SolutionType::RangeOfValues, [f64::NAN, 0.9], [0.95, 0.95]);
        assert!(crosses(&[nan], &[]));
    }

    #[test]
    fn helpers() {
        assert!(is_between(0.5, 0.0, 1.0));
        assert!(is_between(0.5, 1.0, 0.0));
        assert!(!is_between(0.0, 0.0, 1.0));
        assert_eq!(min4(3.0, 2.0, 4.0, 1.0), 1.0);
    }

    #[test]
    fn far_apart_curves_have_no_solutions() {
        let k = Kernel::default();
        let a = polyline(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]]);
        let b = polyline(&[[0.0, 50.0, 0.0], [1.0, 51.0, 0.0], [2.0, 50.0, 0.0]]);
        match a.global_curve_intersect(&k, &unit(), &b, &unit(), 1e-6, &opts()) {
            Ok(s) => assert!(s.is_empty()),
            Err(e) => assert!(e.is_unported()),
        }
    }

    /// With the memo on, a pair whose caches the memo holds is answered from their trees'
    /// top boxes (#14453), and those are the boxes of fresh builds' trees, bit for bit: a
    /// pair apart gives no solutions, and a crossing pair the solutions of the memo off,
    /// call after call.
    #[test]
    fn memoised_top_boxes_answer_as_fresh_caches() {
        let on = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let a = polyline(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]]);
        let far = polyline(&[[0.0, 50.0, 0.0], [1.0, 51.0, 0.0], [2.0, 50.0, 0.0]]);
        let across = polyline(&[[0.0, 0.2, 0.0], [1.0, 0.1, 0.0], [2.0, 0.3, 0.0]]);
        assert!(
            memoized_top_box(&on, &a, None).is_none(),
            "nothing memoised yet"
        );
        for b in [&far, &across] {
            let fresh = a.global_curve_intersect(&off, &unit(), b, &unit(), 1e-6, &opts());
            for _ in 0..3 {
                let memo = a.global_curve_intersect(&on, &unit(), b, &unit(), 1e-6, &opts());
                assert_eq!(format!("{memo:?}"), format!("{fresh:?}"));
            }
            for c in [&a, b] {
                let built = build_cache::<H>(&off, c, Some(H(0)), None).unwrap();
                let tree = built.tree().unwrap();
                let top = tree.node(tree.top_node().unwrap()).unwrap().bbox;
                assert_eq!(memoized_top_box(&on, c, None), Some(top));
            }
        }
        let apart = a.global_curve_intersect(&on, &unit(), &far, &unit(), 1e-6, &opts());
        assert!(apart.unwrap().is_empty());
        assert!(
            memoized_top_box(&off, &a, None).is_none(),
            "the memo off reads nothing"
        );
    }

    /// The cached forms fill a kept slot when the curves' memoised top boxes are apart (the
    /// top-box return is only for the uncached form, whose slots are its own), and give the
    /// uncached solutions.
    #[test]
    fn kept_slots_are_filled_when_the_top_boxes_are_apart() {
        let k = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let a = polyline(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]]);
        let far = polyline(&[[0.0, 50.0, 0.0], [1.0, 51.0, 0.0], [2.0, 50.0, 0.0]]);
        // the uncached form builds and memoises both curves' caches
        let fresh = a.global_curve_intersect(&k, &unit(), &far, &unit(), 1e-6, &opts());
        assert!(memoized_top_box(&k, &a, None).is_some());
        assert!(memoized_top_box(&k, &far, None).is_some());
        let (mut slot_a, mut slot_b) = (None, None);
        let kept = a.global_curve_intersect_cached(
            &k,
            &unit(),
            &far,
            &unit(),
            1e-6,
            &opts(),
            &mut slot_a,
            &mut slot_b,
        );
        assert_eq!(format!("{kept:?}"), format!("{fresh:?}"));
        assert!(kept.unwrap().is_empty());
        assert!(
            slot_a.is_some() && slot_b.is_some(),
            "the kept slots are filled"
        );
    }

    #[test]
    fn crossing_hermites() {
        let k = Kernel::default();
        let a = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            3,
        ));
        let b = Curve::from(HermiteCurve::new(
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            3,
        ));
        // reaches the Newton intersection (unit curve.curve_p5) or finds the crossing
        match a.global_curve_intersect(&k, &unit(), &b, &unit(), 1e-6, &opts()) {
            Ok(s) => assert!(!s.is_empty()),
            Err(e) => assert!(e.is_unported()),
        }
    }

    /// Reused cache slots give the solutions of fresh caches, call after call, also
    /// for a self intersection (one slot).
    #[test]
    fn cached_slots_match_fresh_caches() {
        let k = Kernel::default();
        let a = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            3,
        ));
        let b = polyline(&[[0.0, 0.2, 0.0], [1.0, 0.1, 0.0], [2.0, 0.3, 0.0]]);
        let fresh = a.global_curve_intersect(&k, &unit(), &b, &unit(), 1e-6, &opts());
        let fresh_self = a.global_curve_intersect(&k, &unit(), &a, &unit(), 1e-6, &opts());
        let (mut slot_a, mut slot_b) = (None, None);
        for _ in 0..3 {
            let cached = a.global_curve_intersect_cached(
                &k,
                &unit(),
                &b,
                &unit(),
                1e-6,
                &opts(),
                &mut slot_a,
                &mut slot_b,
            );
            assert_eq!(format!("{cached:?}"), format!("{fresh:?}"));
            let cached_self = a.global_curve_intersect_cached(
                &k,
                &unit(),
                &a,
                &unit(),
                1e-6,
                &opts(),
                &mut slot_a,
                &mut None,
            );
            assert_eq!(format!("{cached_self:?}"), format!("{fresh_self:?}"));
        }
        if fresh.is_ok() {
            assert!(slot_a.is_some() && slot_b.is_some());
        }
    }

    /// The unnamed solve with reused cache slots gives the solutions of the
    /// uncached unnamed solve, call after call.
    #[test]
    fn unnamed_cached_slots_match_fresh_caches() {
        let k = Kernel::default();
        let a = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            3,
        ));
        let b = polyline(&[[0.0, 0.2, 0.0], [1.0, 0.1, 0.0], [2.0, 0.3, 0.0]]);
        let none = CurveIntersectOptions::<H>::default();
        let fresh = a.global_curve_intersect(&k, &unit(), &b, &unit(), 1e-6, &none);
        let (mut slot_a, mut slot_b) = (None, None);
        for _ in 0..3 {
            let cached: Result<SolutionArray<H>> = a.global_curve_intersect_unnamed_cached(
                &k,
                &unit(),
                &b,
                &unit(),
                1e-6,
                false,
                &mut slot_a,
                &mut slot_b,
            );
            assert_eq!(format!("{cached:?}"), format!("{fresh:?}"));
        }
        if fresh.is_ok() {
            assert!(slot_a.is_some() && slot_b.is_some());
        }
    }

    /// A Bezier curve over `[0, 1]`, without weights, from the power-basis coefficients
    /// of each coordinate (`power[j]` multiplies `s^j`): its Bernstein points are
    /// `b_i = sum_{j <= i} C(i, j) / C(n, j) a_j`.
    fn power_bezier(power: &[[f64; 3]]) -> Curve {
        let p = power.len() - 1;
        let choose = |n: usize, k: usize| -> f64 {
            (0..k).fold(1.0, |c, i| c * (n - i) as f64 / (i + 1) as f64)
        };
        let mut cur = allocate_nurb_curve(p, p, 2 * p + 1).unwrap();
        for (i, d) in cur.cpts_mut().iter_mut().enumerate() {
            let mut b = [0.0; 3];
            for (j, a) in power.iter().enumerate().take(i + 1) {
                for c in 0..3 {
                    b[c] += choose(i, j) / choose(p, j) * a[c];
                }
            }
            d.x = b[0];
            d.y = b[1];
            d.z = b[2];
            d.w = -f64::MAX;
        }
        let mut u = vec![0.0; p + 1];
        u.extend(vec![1.0; p + 1]);
        cur.knots_mut().copy_from_slice(&u);
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    /// The planar parabola `(s, s², 0)` over `[0, 1]`.
    fn floor_parabola() -> Curve {
        power_bezier(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]])
    }

    /// Review r3 (M1): two meetings within the meeting zero, not exact. The curve
    /// `(s, s² + X² - δ², e)` (`X = s - 1/2`, `δ = 1/8`, `e = 5e-13`) crosses over the
    /// floor parabola `(s, s², 0)` in the plane at X = ±δ, `e` above it, within the
    /// scaled zero (`EFF_ZERO (1 + size)`, 2e-12 here) there: both are meetings to the
    /// touch's test. The subdivision drops a pair of pieces only when their hulls are
    /// apart by more than that zero, so the pairs at both meetings stay and the curves
    /// are not certified to meet at most once (dropping on any positive margin, every
    /// pair went along z, and "they do not meet" was certified).
    #[test]
    fn two_meetings_within_the_meeting_zero_are_not_at_most_once() {
        let (delta, e) = (0.125, 5e-13);
        // s² + (s² - s + 1/4) - δ²
        let above_it = power_bezier(&[
            [0.0, 0.25 - delta * delta, e],
            [1.0, -1.0, 0.0],
            [0.0, 2.0, 0.0],
        ]);
        let floor = floor_parabola();
        let k = Kernel::default();
        for s in [0.5 - delta, 0.5 + delta] {
            let (p, q) = (
                above_it.evaluate_point(&k, s).unwrap(),
                floor.evaluate_point(&k, s).unwrap(),
            );
            let zero = EFF_ZERO * (1.0 + max2(p.max_dimension(), q.max_dimension()));
            assert!(p.distance(q) <= zero, "{s}: {p:?} {q:?}");
            assert!(p.distance(q) >= 0.5 * e, "{s}: {p:?} {q:?}");
        }
        let whole = (0.0, 1.0);
        assert!(!curves_meet_at_most_once(
            &k, &above_it, whole, &floor, whole
        ));
        assert!(!curves_meet_at_most_once(
            &k, &floor, whole, &above_it, whole
        ));
    }

    /// Review r7 (M2): a line and a parabola `(s, dr + c (s - 1/2)², 0)` that never
    /// meet exactly (`dr` above the line) but stay within the scaled zero of it over the
    /// whole stretch (`c` tiny): a near overlap at the zero, not a touch. The convex
    /// offset puts the (empty) set of exact meetings in one interval, so without a bound
    /// on the run within the zero this was certified the stretch's only contact. The same
    /// offset with a parabola that does bend away (`c = 1`) is a touch within the zero
    /// and stays certified.
    #[test]
    fn a_run_within_the_zero_over_the_stretch_is_not_a_lone_touch() {
        let k = Kernel::default();
        let line = polyline(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
        // (s, dr + c (s² - s + 1/4))
        let parabola = |dr: f64, c: f64| {
            power_bezier(&[[0.0, dr + 0.25 * c, 0.0], [1.0, -c, 0.0], [0.0, c, 0.0]])
        };
        let whole = (0.0, 1.0);
        let flat = parabola(5e-13, 1e-12);
        for s in [0.0, 0.5, 1.0] {
            let p = flat.evaluate_point(&k, s).unwrap();
            let q = line.evaluate_point(&k, s).unwrap();
            let zero = EFF_ZERO * (1.0 + max2(p.max_dimension(), q.max_dimension()));
            assert!(p.distance(q) <= zero, "{s}: {p:?} {q:?}");
            assert!(p.distance(q) > 0.0, "{s}: {p:?} {q:?}");
        }
        assert!(!touch_is_alone(&k, &line, whole, &flat, whole, [0.5, 0.5], 1e-5).unwrap());
        assert!(!touch_is_alone(&k, &flat, whole, &line, whole, [0.5, 0.5], 1e-5).unwrap());
        let bent = parabola(1e-13, 1.0);
        assert!(touch_is_alone(&k, &line, whole, &bent, whole, [0.5, 0.5], 1e-5).unwrap());
        assert!(touch_is_alone(&k, &bent, whole, &line, whole, [0.5, 0.5], 1e-5).unwrap());
    }

    /// #18828: the foot's inner side face cuts the plate's corner cylinder (radius 2 about
    /// x = -3, z = 8.3, along y) in an ellipse whose top, P = (-3, -15.817157, 10.3),
    /// touches the foot's top edge, the line along the side face at z = 10.3. In the
    /// Boolean the general solve stopped on both flanks of that double root, 2.68e-5 and
    /// 2.44e-5 from P along the line, where the curves are about 3e-11 apart, and the two
    /// point solutions became a 2.68e-5 edge from a vertex back to itself. Those two flank
    /// points are the one touch at P, either way round, and so are three points left on
    /// that stretch. A line 1e-3 below the top cuts the ellipse at two crossings 0.30
    /// apart, which stay two; so do the flank points without a contact tolerance when the
    /// line runs a hair inside the top.
    #[test]
    fn flank_points_of_a_line_tangent_to_an_ellipse_are_its_touch() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::curve::line::Line;
        let k = Kernel::default();
        let (a, b) = (
            Vec3::new(-3.0565447957777483, -15.938417685876269, 10.3),
            Vec3::new(-1.5555361814781503, -12.71949432476632, 10.3),
        );
        let d = (b - a).unitize_or_z();
        let centre = Vec3::new(-3.0, -15.817156980012088, 8.3);
        let ellipse = Curve::from(
            Ellipse::new(
                &k,
                centre,
                d,
                Vec3::Z,
                Extent1d::from_min_max(60.0, 120.0),
                2.0 / d.x,
                2.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let top = centre + 2.0 * Vec3::Z;
        let e_ivl = ellipse.natural_interval();
        // the points of the line `(a, b)` at `along` from P, dropped onto the ellipse: a
        // solution `[ellipse, line]` as the general solve gives it
        let solution = |line: &Curve, at: Vec3| {
            let dropped = ellipse
                .drop_point(&k, &e_ivl, at, None, 1e-3, None, SolverOperation::Minimize)
                .unwrap();
            let on_line = line
                .drop_point(
                    &k,
                    &line.natural_interval(),
                    at,
                    None,
                    1e-3,
                    None,
                    SolverOperation::Minimize,
                )
                .unwrap();
            let p = ellipse.evaluate_point(&k, dropped.parameter).unwrap();
            let q = line.evaluate_point(&k, on_line.parameter).unwrap();
            let mut s = sol(
                SolutionType::SingleValue,
                [dropped.parameter, on_line.parameter],
                [0.0, 0.0],
            );
            s.start.solution_value = p.distance(q);
            s
        };
        let run = |line: &Curve, flanks: &[Vec3], contact: f64, swapped: bool| {
            let mut sols = SolutionArray::new();
            for &f in flanks {
                let mut s = solution(line, f);
                if swapped {
                    s.start.parameters.swap(0, 1);
                }
                sols.add(&s);
            }
            let (this, other, ivl, other_ivl) = if swapped {
                (line, &ellipse, line.natural_interval(), e_ivl)
            } else {
                (&ellipse, line, e_ivl, line.natural_interval())
            };
            this.flank_points_of_an_ellipse_touch(
                &k, &mut sols, other, &ivl, &other_ivl, 2e-5, contact,
            )
            .unwrap();
            let e_at = usize::from(swapped);
            sols.as_slice()
                .iter()
                .map(|s| {
                    ellipse
                        .evaluate_point(&k, s.start.param(e_at).unwrap())
                        .unwrap()
                })
                .collect::<Vec<_>>()
        };
        let tangent = Curve::from(Line::from_points(a, b, 3));
        let flanks = [top - 2.68e-5 * d, top + 2.44e-5 * d];
        // (a third point on the stretch, on either side of the touch, joins it as well,
        // with or without a contact tolerance: the tangent line does not enter the ellipse)
        let thirds = [
            [flanks[0], top - 1.1e-5 * d, flanks[1]],
            [flanks[0], top + 0.9e-5 * d, flanks[1]],
        ];
        for swapped in [false, true] {
            for contact in [1e-5, 0.0] {
                let mut runs = vec![flanks.to_vec()];
                runs.extend(thirds.iter().map(|t| t.to_vec()));
                for points_in in runs {
                    let points = run(&tangent, &points_in, contact, swapped);
                    assert_eq!(points.len(), 1, "swapped {swapped}: {points:?}");
                    assert!(points[0].distance(top) < 1e-9, "{points:?} vs {top:?}");
                }
            }
        }
        // two crossings of a line 1e-3 below the top: x - x0 = ±√(2 · 1e-3 · ρ) with the
        // radius of curvature ρ = (2 / d.x)² / 2 at the top
        let below = Vec3::new(0.0, 0.0, -1e-3);
        let cut = Curve::from(Line::from_points(a + below, b + below, 3));
        let half = (2.0 * 1e-3 * det::powi(2.0 / d.x, 2) / 2.0).sqrt();
        let crossings = [top + below - half * d, top + below + half * d];
        assert_eq!(run(&cut, &crossings, 1e-5, false).len(), 2);
        // a hair (1e-9) inside the top, with no contact tolerance: the circle rule's zero
        // keeps upstream's two points
        let inside = Vec3::new(0.0, 0.0, -1e-9);
        let hair = Curve::from(Line::from_points(a + inside, b + inside, 3));
        assert_eq!(run(&hair, &flanks.map(|f| f + inside), 0.0, false).len(), 2);
        // and through the intersector, with the Boolean's tolerances and the ellipse as the
        // join built it (the side face's section of the corner cylinder: 3.4 degrees about
        // the top, its y axis down), for which the general solve returns the two flank
        // points 2.68e-5 and 2.44e-5 from P: one touch at P, either way round
        let section = Curve::from(
            Ellipse::new(
                &k,
                centre,
                Vec3::new(0.42261826174069966, 0.9063077870366499, 0.0),
                -Vec3::Z,
                Extent1d::from_min_max(268.379895042679, 271.79999999999984),
                4.732403166304994,
                2.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        for (this, other, e_at) in [(&section, &tangent, 0), (&tangent, &section, 1)] {
            let sols = this
                .global_curve_intersect_cached_with_zone_tols(
                    &k,
                    &this.natural_interval(),
                    other,
                    &other.natural_interval(),
                    2e-5,
                    &opts(),
                    &mut None,
                    &mut None,
                    [None, None],
                    1e-5,
                    [false; 2],
                )
                .unwrap();
            let points: Vec<Vec3> = sols
                .as_slice()
                .iter()
                .map(|s| {
                    section
                        .evaluate_point(&k, s.start.param(e_at).unwrap())
                        .unwrap()
                })
                .collect();
            assert_eq!(points.len(), 1, "ellipse at {e_at}: {points:?}");
            assert!(points[0].distance(top) < 1e-9, "{points:?} vs {top:?}");
        }
    }

    /// A circle of radius 5 about the origin going round `turns` times: a rational quadratic
    /// B-spline of four quarter spans a turn (knot spans of length 1, all inner knots double).
    fn wound_circle(turns: usize) -> Curve {
        let r = 5.0;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        // one turn's quarters: (end point, corner) from angle 0 counterclockwise
        let quarter = [
            ([r, 0.0], [r, r]),
            ([0.0, r], [-r, r]),
            ([-r, 0.0], [-r, -r]),
            ([0.0, -r], [r, -r]),
        ];
        let n = 4 * turns;
        let mut cur = allocate_nurb_curve(2 * n, 2, 2 * n + 3).unwrap();
        let mut pts = Vec::with_capacity(2 * n + 1);
        for q in 0..n {
            let (start, corner) = quarter[q % 4];
            pts.push((start, 1.0));
            pts.push((corner, w));
        }
        pts.push(([r, 0.0], 1.0));
        for (d, (p, wt)) in cur.cpts_mut().iter_mut().zip(pts) {
            d.x = p[0] * wt;
            d.y = p[1] * wt;
            d.z = 0.0;
            d.w = wt;
        }
        let mut u = vec![0.0; 3];
        for q in 1..n {
            u.extend([q as f64; 2]);
        }
        u.extend([n as f64; 3]);
        cur.knots_mut().copy_from_slice(&u);
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    /// A line that crosses a circle once a turn crosses a curve going round it twelve times
    /// twelve times, at the circle's point at angle `acos(2 / 5)` each turn (on the line at its
    /// one point, `y = sqrt(21)`). Every crossing is the same point of the line, and the merge
    /// of solutions took each next to the one before for the same solution found twice: it
    /// kept the passes of a closed curve's two ends apart (a tenth of the interval or more),
    /// but these are a twelfth apart, so one crossing was left (a thickened half disc's trim,
    /// a half circle extended to ten turns, lost the crossings that bound its edge).
    #[test]
    fn a_line_crosses_a_curve_going_round_many_times_once_a_turn() {
        let k = Kernel::default();
        let turns = 12;
        let curve = wound_circle(turns);
        let ivl = Extent1d::from_min_max(0.0, (4 * turns) as f64);
        let line = Curve::from(crate::curve::line::Line::from_points(
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 10.0, 0.0),
            3,
        ));
        // the curve is the circle: points of it lie at radius 5
        for i in 0..=480 {
            let p = curve.evaluate_point(&k, f64::from(i) / 10.0).unwrap();
            assert!((p.length() - 5.0).abs() < 1e-12, "{p:?}");
        }
        for tol in [1e-6, 1.1e-11] {
            let found = curve
                .global_curve_intersect(&k, &ivl, &line, &unit(), tol, &opts())
                .unwrap();
            let mut params: Vec<f64> = found
                .as_slice()
                .iter()
                .map(|s| s.start.parameters[0])
                .collect();
            params.sort_by(f64::total_cmp);
            assert_eq!(params.len(), turns, "tol {tol:e}: {params:?}");
            let y = 21.0_f64.sqrt();
            for (turn, &t) in params.iter().enumerate() {
                // one crossing in each turn's first quarter, on the line's one crossing point
                let first_quarter = (4 * turn) as f64;
                assert!(
                    t > first_quarter && t < first_quarter + 1.0,
                    "tol {tol:e}: {params:?}"
                );
                let p = curve.evaluate_point(&k, t).unwrap();
                assert!((p.x - 2.0).abs() < 1e-9 && (p.y - y).abs() < 1e-9, "{p:?}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
