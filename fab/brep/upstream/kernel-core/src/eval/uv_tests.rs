
    use super::*;

    #[test]
    fn domain_clamping_propagates_two_nan_bounds_in_each_direction() {
        for bad in 0..2 {
            let mut dom = Domain {
                range: [Some((0.0, 1.0)), Some((-2.0, 2.0))],
                period: [None, None],
            };
            dom.range[bad] = Some((f64::NAN, f64::NAN));
            let actual = dom.clamp([3.0, -3.0]);
            assert!(actual[bad].is_nan());
            assert_eq!(actual[1 - bad], [1.0, -2.0][1 - bad]);
        }
        let dom = Domain {
            range: [Some((f64::NAN, f64::NAN)); 2],
            period: [None, None],
        };
        assert!(dom.clamp([0.5, 0.5]).iter().all(|x| x.is_nan()));
    }

    #[test]
    fn domain_clamping_propagates_one_nan_bound_in_each_direction() {
        for bad in 0..2 {
            for range in [(f64::NAN, 2.0), (-2.0, f64::NAN)] {
                let mut dom = Domain {
                    range: [Some((0.0, 1.0)), Some((-2.0, 2.0))],
                    period: [None, None],
                };
                dom.range[bad] = Some(range);
                let actual = dom.clamp([3.0, -3.0]);
                assert!(actual[bad].is_nan(), "{bad}: {range:?} gave {actual:?}");
                assert_eq!(actual[1 - bad], [1.0, -2.0][1 - bad]);
            }
        }
    }

    #[test]
    fn domain_clamping_retains_valid_and_unclamped_ranges() {
        let mut dom = Domain {
            range: [Some((2.0, -2.0)), Some((0.0, 1.0))],
            period: [None, None],
        };
        assert_eq!(dom.clamp([3.0, -3.0]), [2.0, 0.0]);
        assert_eq!(dom.clamp([-3.0, 3.0]), [-2.0, 1.0]);
        assert_eq!(dom.clamp([0.5, 0.5]), [0.5, 0.5]);

        dom.range = [None, Some((f64::NAN, f64::NAN))];
        dom.period = [None, Some(1.0)];
        assert_eq!(dom.clamp([3.0, -3.0]), [3.0, -3.0]);

        dom.range = [Some((f64::NAN, 2.0)), Some((-2.0, f64::NAN))];
        dom.period = [None, None];
        assert!(dom.clamp([3.0, -3.0]).iter().all(|x| x.is_nan()));
        dom.range = [Some((f64::NEG_INFINITY, f64::INFINITY)); 2];
        assert_eq!(dom.clamp([3.0, -3.0]), [3.0, -3.0]);
    }

    #[test]
    fn closure_rejects_impossible_degrees_without_overflowing() {
        let knots = [vec![0.0, 0.0, 0.5, 1.0, 1.0], vec![0.0, 0.0, 0.5, 1.0, 1.0]];
        let mut ctrl = Vec::new();
        for y in [0.0, 1.0, 0.0] {
            for x in [0.0, 1.0, 0.0] {
                ctrl.push([x, y, 0.0, 1.0]);
            }
        }
        assert_eq!(closed([1, 1], &knots, [3, 3], &ctrl), [true, true]);
        for degree in [usize::MAX, usize::MAX - 1, usize::MAX - 2, usize::MAX - 3] {
            assert_eq!(closed([degree, 1], &knots, [3, 3], &ctrl), [false, true]);
            assert_eq!(closed([1, degree], &knots, [3, 3], &ctrl), [true, false]);
            assert_eq!(
                closed([degree, degree], &knots, [3, 3], &ctrl),
                [false, false]
            );
        }
    }

    fn cylinder() -> EvalSurface {
        EvalSurface::Revolved {
            profile: EvalCurve::new(
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![[3.0, 0.0, 0.0, 1.0], [3.0, 0.0, 4.0, 1.0]],
            ),
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            transform: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            swap: false,
        }
    }

    #[test]
    fn projects_points_back_to_their_parameters() {
        let s = cylinder();
        let dom = domain(&s);
        for &(u, v) in &[(0.1, 0.2), (0.5, 3.0), (0.9, 6.0), (0.0, 1.0)] {
            let (p, _) = s.eval(u, v).unwrap();
            let Some(uv) = project(&s, &dom, p, None, 1e-9) else {
                panic!("projects")
            };
            let (q, _) = s.eval(uv[0], uv[1]).unwrap();
            assert!(q.dist(p) < 1e-9);
            assert!((uv[0] - u).abs() < 1e-9);
        }
        // Off the surface by more than `accept`: no parameters.
        assert!(project(&s, &dom, Vec3::new(5.0, 0.0, 1.0), None, 1e-3).is_none());
    }

    /// A quadratic spline round a square in u (first and last columns the same), straight
    /// up in v, `last` moving its last u column.
    fn ring(last: [f64; 4], u_knots: Vec<f64>) -> EvalSurface {
        let around = [
            [2.0, 0.0, 0.0, 1.0],
            [2.0, 2.0, 0.0, 1.0],
            [-2.0, 2.0, 0.0, 1.0],
            [-2.0, -2.0, 0.0, 1.0],
            [2.0, -2.0, 0.0, 1.0],
            [2.0, 0.0, 0.0, 1.0],
        ];
        let mut ctrl = Vec::new();
        for z in [0.0, 3.0] {
            for (i, c) in around.iter().enumerate() {
                let c = if i == around.len() - 1 {
                    [
                        c[0] + last[0],
                        c[1] + last[1],
                        c[2] + last[2],
                        c[3] + last[3],
                    ]
                } else {
                    *c
                };
                ctrl.push([c[0] * c[3], c[1] * c[3], (c[2] + z) * c[3], c[3]]);
            }
        }
        EvalSurface::nurbs([2, 1], [u_knots, vec![0.0, 0.0, 1.0, 1.0]], [6, 2], ctrl)
    }

    #[test]
    fn a_spline_closed_on_itself_is_periodic_over_its_knot_interval() {
        let clamped = || vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0];
        let s = ring([0.0; 4], clamped());
        let EvalSurface::Nurbs(n) = &s else {
            panic!("a spline")
        };
        assert_eq!(
            closed(n.degree(), n.knots(), n.count(), n.ctrl()),
            [true, false]
        );
        assert_eq!(
            n.closed(),
            [true, false],
            "the constructor keeps what the test finds"
        );
        assert_eq!(domain(&s).period, [Some(1.0), None]);
        // A period away is the same point; inside the interval nothing moves.
        for (u, inside) in [(1.25, 0.25), (-0.25, 0.75), (3.6, 0.6)] {
            let (Some(a), Some(b)) = (s.derivs(u, 0.4), s.derivs(inside, 0.4)) else {
                panic!("evaluates")
            };
            assert!(
                a.0.dist(b.0) < 1e-12 && a.1.dist(b.1) < 1e-12,
                "{u}: {a:?} {b:?}"
            );
        }
        assert_eq!(s.wrap([1.0, 0.5]), [1.0, 0.5]);
        assert_eq!(s.wrap([1.25, 2.0]), [0.25, 2.0]);
        // A rounding past an end is that end, not the other one a period away.
        assert_eq!(s.wrap([1.0 + f64::EPSILON, 0.5]), [1.0, 0.5]);
        assert_eq!(s.wrap([-1e-17, 0.5]), [0.0, 0.5]);
        // Projection finds a point near the seam from either side.
        let p = s.derivs(0.02, 0.5).map_or(Vec3::ZERO, |d| d.0);
        let dom = domain(&s);
        let Some(q) = project(&s, &dom, p, Some([0.98, 0.5]), 1e-9) else {
            panic!("projects")
        };
        assert!(
            (unwrap(q[0], 0.98, dom.period[0]) - 1.02).abs() < 1e-9,
            "{q:?}"
        );
        // Knots whose outermost values do not repeat, as some writers write a periodic circle:
        // the interval still ends on knots of multiplicity 2, so the spline is closed there.
        let outer_once = ring(
            [0.0; 4],
            vec![-0.25, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.25],
        );
        assert_eq!(domain(&outer_once).period, [Some(1.0), None]);
        // Ends that only come near each other, a weight that differs, or unclamped knots: open,
        // and evaluated past the interval as before (the end span continued).
        for (what, open) in [
            ("ends apart", ring([0.0, 1e-6, 0.0, 0.0], clamped())),
            ("weights differ", ring([0.0, 0.0, 0.0, 1e-6], clamped())),
            (
                "unclamped",
                ring(
                    [0.0; 4],
                    vec![-0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5],
                ),
            ),
        ] {
            assert_eq!(domain(&open).period, [None, None], "{what}");
            assert_eq!(open.wrap([1.25, 0.5]), [1.25, 0.5], "{what}");
        }
    }

    /// A revolution of a whole circle (a torus, the profile a rational quadratic closed on
    /// itself) is periodic along the profile too, over its knot interval; a cylinder's line
    /// profile is not.
    #[test]
    fn a_revolution_of_a_closed_profile_is_periodic_along_it() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        // The circle of radius 1 about (3, 0, 0) in the xz plane, four quarter arcs.
        let pts = [
            [4.0, 0.0],
            [4.0, 1.0],
            [3.0, 1.0],
            [2.0, 1.0],
            [2.0, 0.0],
            [2.0, -1.0],
            [3.0, -1.0],
            [4.0, -1.0],
            [4.0, 0.0],
        ];
        let ctrl: Vec<[f64; 4]> = pts
            .iter()
            .enumerate()
            .map(|(i, [x, z])| {
                let wt = if i % 2 == 1 { w } else { 1.0 };
                [x * wt, 0.0, z * wt, wt]
            })
            .collect();
        let knots = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        for swap in [false, true] {
            let s = EvalSurface::Revolved {
                profile: EvalCurve::new(2, knots.clone(), ctrl.clone()),
                origin: Vec3::ZERO,
                axis: Vec3::Z,
                transform: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ],
                swap,
            };
            let (along, around) = if swap { (1, 0) } else { (0, 1) };
            let dom = domain(&s);
            assert_eq!(
                (dom.period[along], dom.period[around]),
                (Some(1.0), Some(std::f64::consts::TAU)),
                "swap {swap}"
            );
            let at = |t: f64, a: f64| if swap { [a, t] } else { [t, a] };
            let wrapped = s.wrap(at(1.3, 0.4));
            assert!(
                (wrapped[along] - 0.3).abs() < 1e-12 && wrapped[around] == 0.4,
                "swap {swap}: {wrapped:?}"
            );
            assert_eq!(
                s.wrap(at(0.3, 7.0)),
                at(0.3, 7.0),
                "the angle is left alone"
            );
            let (Some(p), Some(q)) = (
                s.derivs(at(1.3, 0.4)[0], at(1.3, 0.4)[1]),
                s.derivs(at(0.3, 0.4)[0], at(0.3, 0.4)[1]),
            ) else {
                panic!("evaluates")
            };
            assert!(p.0.dist(q.0) < 1e-12, "swap {swap}: {p:?} {q:?}");
        }
        assert_eq!(
            domain(&cylinder()).period,
            [None, Some(std::f64::consts::TAU)]
        );
    }

    #[test]
    fn unwraps_across_the_period() {
        let tau = std::f64::consts::TAU;
        assert!((unwrap(0.1, tau - 0.1, Some(tau)) - (tau + 0.1)).abs() < 1e-12);
        assert_eq!(unwrap(0.1, 6.0, None), 0.1);
    }

    #[test]
    fn project_cached_nurbs_starts_and_nearest_fast_path_match_fresh() {
        // Bi-quadratic curved NURBS patch: verify cached `Nurbs::starts()` + single-nearest
        // fast path in `project_with` produce bit-identical UV to fresh `Starts::default()`.
        let knots = [
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ];
        let mut ctrl = Vec::with_capacity(9);
        for iv in 0..3 {
            let v = f64::from(iv) * 0.5;
            for iu in 0..3 {
                let u = f64::from(iu) * 0.5;
                let z = 0.4 * (u - 0.5) * (u - 0.5) - 0.3 * (v - 0.5) * (v - 0.5) + 0.15 * u * v;
                ctrl.push([u * 10.0, v * 10.0, z * 10.0, 1.0]);
            }
        }
        let s = EvalSurface::nurbs([2, 2], knots, [3, 3], ctrl);
        let dom = domain(&s);
        for &(u, v, dz) in &[
            (0.12, 0.87, 0.0),
            (0.53, 0.41, 1e-5),
            (0.95, 0.05, -2e-4),
            (0.31, 0.69, 0.25),
        ] {
            let (base, _, _) = s.derivs(u, v).expect("evaluates");
            let p = Vec3::new(base.x, base.y, base.z + dz);
            for accept in [1e-3, 1e-6, f64::INFINITY] {
                let via_cached = project(&s, &dom, p, None, accept);
                let fresh_starts = Starts::default();
                let via_fresh = project_with(&s, &dom, &fresh_starts, p, None, accept);
                assert_eq!(
                    via_cached.map(|q| [q[0].to_bits(), q[1].to_bits()]),
                    via_fresh.map(|q| [q[0].to_bits(), q[1].to_bits()]),
                    "mismatch at ({u}, {v}, dz={dz}, accept={accept})"
                );
            }
        }
    }

    /// The spline's kept grid covers its own domain only: a projection over a corner of it
    /// first must not leave a later whole-domain projection with that corner's starts.
    #[test]
    fn a_restricted_projection_does_not_narrow_the_kept_grid() {
        let knots = [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]];
        let ctrl = vec![
            [0.0, 0.0, 0.0, 1.0],
            [10.0, 0.0, 0.0, 1.0],
            [0.0, 10.0, 0.0, 1.0],
            [10.0, 10.0, 5.0, 1.0],
        ];
        let s = EvalSurface::nurbs([1, 1], knots, [2, 2], ctrl);
        let full = domain(&s);
        let corner = Domain {
            range: [Some((0.0, 0.0)), Some((0.0, 0.0))],
            period: full.period,
        };
        let kept =
            |s: &EvalSurface| matches!(s, EvalSurface::Nurbs(n) if n.starts().0.get().is_some());
        let off = Vec3::new(3.0, 4.0, 1.0);
        let _ = project(&s, &corner, off, None, 1e-12);
        assert!(
            !kept(&s),
            "a corner's grid is not kept for the whole spline"
        );
        let (far, _, _) = s.derivs(0.9, 0.8).expect("evaluates");
        let fresh = project_with(&s, &full, &Starts::default(), far, None, 1e-9);
        assert!(fresh.is_some());
        assert_eq!(project(&s, &full, far, None, 1e-9), fresh);
        assert!(kept(&s), "the whole domain's grid is kept");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
