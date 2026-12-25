
    use super::*;
    use cad_geom::vec_geom::Vec3Geom as _;

    /// A small deterministic generator for test data.
    pub(crate) struct Lcg(pub(crate) u64);
    impl Lcg {
        pub(crate) fn unit(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    const KNOTS: [f64; 12] = [0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.5, 0.9, 1.0, 1.0, 1.0, 1.0];

    fn samples() -> Vec<f64> {
        (0..=200).map(|k| k as f64 / 200.0).collect()
    }

    /// #38273: the bilinear patch on (0, 0), (40, 0), (12, 12), (0, 40), which folds over itself at
    /// (12, 12): seen from above, its area is the loop's 480 (the fold counts against it), and the
    /// area it covers per unit there is the cross product of the sides at that corner,
    /// (12, -28) x (-28, 12) = -640; at (0, 0) it is 1600. Seen from below all signs turn. With
    /// (30, 30) for the corner nothing faces away.
    #[test]
    fn a_patch_seen_from_above_says_where_it_folds() {
        let up = Vec3 { x: 0.0, y: 0.0, z: 1.0 };
        let down = Vec3 { x: 0.0, y: 0.0, z: -1.0 };
        let ends = || vec![0.0, 0.0, 1.0, 1.0];
        let patch = |k: f64| {
            let net = [[0.0, 0.0], [40.0, 0.0], [0.0, 40.0], [k, k]].map(|[x, y]| Vec3 { x, y, z: 2.0 });
            NurbsSurface::new([1, 1], [ends(), ends()], &net, &[1.0; 4]).unwrap()
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9 * b.abs();
        let (area, [least, greatest]) = patch(12.0).seen_along(up).unwrap();
        assert!(near(area, 480.0) && near(least, -640.0) && near(greatest, 1600.0), "{area} {least} {greatest}");
        let (area, [least, greatest]) = patch(12.0).seen_along(down).unwrap();
        assert!(near(area, -480.0) && near(least, -1600.0) && near(greatest, 640.0), "{area} {least} {greatest}");
        let (area, [least, _]) = patch(30.0).seen_along(up).unwrap();
        assert!(near(area, 1200.0) && least > 0.0, "{area} {least}");
    }

    /// A square tube 6 × 8 across and 24 long, closed on a seam along z: its four corners lie on
    /// the seam and say only that it is 24 long, but the control point across the square's
    /// diagonal at the far end is `√(6² + 8² + 24²) = 26` from the first. Weights move no control
    /// point: with the homogeneous points scaled by them, the reach is the same. A surface shrunk
    /// to a point reaches 0.
    #[test]
    fn a_surfaces_reach_is_the_farthest_control_point_from_its_first() {
        let ring = [(1.0, 2.0), (7.0, 2.0), (7.0, 10.0), (1.0, 10.0), (1.0, 2.0)];
        let points: Vec<Vec3> = [3.0, 27.0].iter().flat_map(|&z| ring.iter().map(move |&(x, y)| Vec3::new(x, y, z))).collect();
        let knots = [vec![0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0], vec![0.0, 0.0, 1.0, 1.0]];
        for weights in [[1.0; 10], [1.0, 2.0, 0.5, 4.0, 1.0, 0.25, 1.0, 2.0, 8.0, 1.0]] {
            let tube = NurbsSurface::new([1, 1], knots.clone(), &points, &weights).unwrap();
            assert!((tube.reach() - 26.0).abs() < 1e-12, "{}", tube.reach());
        }
        let point = NurbsSurface::new([1, 1], knots, &[Vec3::new(5.0, 5.0, 5.0); 10], &[1.0; 10]).unwrap();
        assert_eq!(point.reach(), 0.0);
    }

    #[test]
    fn basis_partition_of_unity_non_negative_compact_support() {
        let p = 3;
        let n = KNOTS.len() - p - 1;
        for u in samples() {
            let side = if u >= 1.0 { Side::Left } else { Side::Right };
            let mut sum = 0.0;
            for i in 0..n {
                let local = &KNOTS[i..i + p + 2];
                let b = local_basis(local, u, side, 0)[0];
                assert!(b >= -1e-15, "N{i}({u}) = {b}");
                if u < local[0] || u > local[p + 1] {
                    assert_eq!(b, 0.0, "N{i} is not zero outside its support at {u}");
                }
                sum += b;
            }
            assert!((sum - 1.0).abs() < 1e-14, "Σ N({u}) = {sum}");
        }
    }

    #[test]
    fn basis_derivatives_match_finite_differences() {
        let p = 3;
        let h = 1e-6;
        let mut worst = 0.0f64;
        for i in 0..KNOTS.len() - p - 1 {
            let local = &KNOTS[i..i + p + 2];
            for u in samples() {
                if KNOTS.iter().any(|k| (k - u).abs() < 2.0 * h) {
                    continue;
                }
                let d = local_basis(local, u, Side::Right, 2);
                let f = |x: f64| local_basis(local, x, Side::Right, 0)[0];
                let fd1 = (f(u + h) - f(u - h)) / (2.0 * h);
                let df = |x: f64| local_basis(local, x, Side::Right, 1)[1];
                let fd2 = (df(u + h) - df(u - h)) / (2.0 * h);
                worst = worst.max((d[1] - fd1).abs()).max((d[2] - fd2).abs() / 100.0);
            }
        }
        assert!(worst < 1e-5, "derivative error {worst}");
    }

    /// A cubic with as many knots as a spline may have, its control points at y 1 up to its middle
    /// and at y -1 past it, over [0, 1]. A stretch from inside one half to inside the other cannot
    /// take the knots its two cuts add to the whole curve's, but it strays by 1 from the axis and
    /// is told so; within 1.5 of the axis everywhere, it does not stray by that. The whole curve,
    /// clamped already, is cut nowhere.
    #[test]
    fn a_stretch_of_a_spline_at_the_knot_limit_is_still_judged() {
        let n = MAX_KNOTS - 4;
        let spans = (n - 3) as f64;
        let mut knots = vec![0.0; 3];
        knots.extend((0..=n - 3).map(|i| i as f64 / spans));
        knots.extend([1.0; 3]);
        assert_eq!(knots.len(), MAX_KNOTS);
        let at = |x: f64, y: f64| Vec3 { x, y, z: 0.0 };
        let ctrl: Vec<HPoint> = (0..n)
            .map(|i| HPoint::weighted(at(i as f64 / (n - 1) as f64, if i < n / 2 { 1.0 } else { -1.0 }), 1.0))
            .collect();
        assert!(segment(3, &knots, &ctrl, 0.3, 0.7).is_err());
        for range in [[0.3, 0.7], [0.0, 1.0]] {
            let ends = [at(range[0], 0.0), at(range[1], 0.0)];
            assert!(strays(&knots, &ctrl, range, ends, 0.5), "{range:?}");
            assert!(!strays(&knots, &ctrl, range, ends, 1.5), "{range:?}");
        }
    }

    #[test]
    fn span_search_finds_the_last_non_empty_span_at_or_before_u() {
        let p = 3;
        let knots = [0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.5, 0.9, 0.9, 0.9, 1.0, 1.0, 1.0, 1.0];
        let n = knots.len() - p - 1;
        for k in 0..=1000 {
            let u = k as f64 / 1000.0;
            // The plain search: the last span [knots[i], knots[i+1]) with knots[i] ≤ u.
            let want = (p..n).filter(|&i| knots[i] <= u && knots[i] < knots[i + 1]).max().unwrap();
            assert_eq!(find_span(&knots, p, n, u), Some(want), "u = {u}");
        }
        assert_eq!(find_span(&knots, p, n, 1.5), None);
        assert_eq!(find_span(&knots, p, n, f64::NAN), None);
    }

    #[test]
    fn a_parameter_a_rounding_past_the_domain_end_is_the_end() {
        // Poppy Humanoid's interval: the last even step, t0 + (t1 − t0)·1, rounds one ulp past t1.
        let (t0, t1) = (0.013209624271103393f64, 1.2985843833752286f64);
        let past = t0 + (t1 - t0) * 1.0;
        assert!(past > t1);
        let knots = [t0, t0, t0, t1, t1, t1];
        assert_eq!(find_span(&knots, 2, 3, past), find_span(&knots, 2, 3, t1));
        assert_eq!(find_span(&knots, 2, 3, t0 - f64::EPSILON), find_span(&knots, 2, 3, t0));
        // A parameter outside the domain by more than rounding is still none.
        assert_eq!(find_span(&knots, 2, 3, t1 + 1e-9), None);
    }

    #[test]
    fn a_domain_whose_ends_cross_by_rounding_has_a_span_and_does_not_panic() {
        // knots[p] one ulp above knots[n]: the domain's ends cross by less than the rounding
        // allowed, which `f64::clamp` (min above max) used to panic on. The kernel's search,
        // which geom now calls, clamps with max/min and answers.
        let knots = [0.0, 1.0 + f64::EPSILON, 1.0, 2.0];
        assert_eq!(find_span(&knots, 1, 2, 1.0), Some(1));
    }

    /// A segment reads only the knots of the spans it cuts (and p past each end): a bad knot
    /// there is refused, one far from the cut is not read. So cutting a curve into its spans
    /// costs the same per cut however long the curve is.
    #[test]
    fn a_segment_checks_the_knots_it_cuts() {
        let p = 3;
        let mut knots = vec![0.0; p + 1];
        knots.extend((1..40).map(|i| f64::from(i) / 40.0));
        knots.extend([1.0; 4]);
        let ctrl: Vec<HPoint> = (0..knots.len() - p - 1).map(|i| HPoint::weighted(Vec3::new(i as f64, 0.0, 0.0), 1.0)).collect();
        let (a, b) = (0.1 + 0.01, 0.2 - 0.01);
        let mut far = knots.clone();
        far[30] = 0.71; // out of order, far from [a, b]
        assert!(segment(p, &far, &ctrl, a, b).is_ok());
        let mut near = knots.clone();
        near[6] = 0.12; // out of order, inside the cut
        assert!(segment(p, &near, &ctrl, a, b).is_err());
        // Also when the cut needs no insertion (both ends already have multiplicity p).
        assert!(segment(p, &near, &ctrl, 0.0, 1.0).is_err());
    }

    fn curve(p: usize, knots: &[f64], ctrl: &[HPoint], u: f64) -> Vec3 {
        let n = ctrl.len();
        let side = if u >= knots[n] { Side::Left } else { Side::Right };
        let mut acc = HPoint::ZERO;
        for (i, c) in ctrl.iter().enumerate() {
            acc += *c * local_basis(&knots[i..i + p + 2], u, side, 0)[0];
        }
        acc.project().unwrap()
    }

    #[test]
    fn arbitrary_parameter_lines_retain_rational_surface_positions_in_both_directions() {
        let surface = random_surface(117, KNOTS.to_vec(), KNOTS.to_vec(), [3, 3]);
        for (a, b) in [
            ([0.0, 0.0], [1.0, 1.0]),
            ([0.0, 4e-14], [1.0, 1.0 - 4e-14]),
            ([0.0, 0.0], [1.0, 1.0 - 4e-13]),
            ([0.11, 0.17], [0.93, 0.81]),
            ([0.9, 0.13], [0.07, 0.87]),
            ([0.7, 1.0], [0.7, 0.0]),
            ([1.0, 0.2], [0.0, 0.2]),
        ] {
            for (a, b) in [(a, b), (b, a)] {
                let (knots, ctrl) = surface.parameter_line(a, b).unwrap();
                let degree = knots.len() - ctrl.len() - 1;
                for i in 0..=100 {
                    let t = i as f64 / 100.0;
                    let want = surface.eval(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t).unwrap();
                    assert!(curve(degree, &knots, &ctrl, t).dist(want) < 1e-9, "{a:?}->{b:?}, {t}");
                }
            }
        }
        for (a, b) in [([0.5, 0.5], [0.5, 0.5]), ([f64::NAN, 0.0], [1.0, 1.0]), ([-0.1, 0.0], [1.0, 1.0])] {
            assert!(surface.parameter_line(a, b).is_err());
        }
    }
    #[test]
    fn parameter_line_budget_accounts_for_the_varying_directions() {
        let surface = random_surface(117, KNOTS.to_vec(), KNOTS.to_vec(), [3, 3]);
        for (a, b) in [([0.0, 0.27], [1.0, 0.27]), ([1.0, 0.27], [0.0, 0.27])] {
            let mut remaining = 700;
            let expected = surface.parameter_line(a, b).unwrap();
            assert_eq!(surface.parameter_line_bounded(a, b, &mut remaining).unwrap(), expected);
            assert!((0..700).contains(&remaining));
            assert!(surface.parameter_line_bounded(a, b, &mut 1).is_err());
        }
        assert!(surface.parameter_line_bounded([0.0, 0.0], [1.0, 1.0], &mut 700).is_err());
    }
    #[test]
    fn parameter_line_keeps_distinct_coordinates_in_a_tiny_knot_domain() {
        let width = 1e-15;
        let points = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X + Vec3::Y];
        let surface = NurbsSurface::new([1, 1], [vec![0.0, 0.0, width, width], vec![0.0, 0.0, 1.0, 1.0]], &points, &[1.0; 4]).unwrap();
        let (a, b) = ([width / 4.0, 0.1], [3.0 * width / 4.0, 0.9]);
        let (_, ctrl) = surface.parameter_line(a, b).unwrap();
        assert!(ctrl.first().unwrap().project().unwrap().dist(Vec3::new(0.25, 0.1, 0.0)) < 1e-14);
        assert!(ctrl.last().unwrap().project().unwrap().dist(Vec3::new(0.75, 0.9, 0.0)) < 1e-14);
        assert_eq!(surface.eval(solidcore_numerics::next_up(width), solidcore_numerics::next_up(1.0_f64)).unwrap(), points[3]);
    }
    #[test]
    fn a_translated_parameter_line_refuses_a_discontinuous_knot() {
        let points: Vec<_> = [0.0, 1.0].into_iter().flat_map(|y| [0.0, 1.0, 1.125, 2.0].map(|x| Vec3::new(1e9 + x, y, 0.0))).collect();
        let surface = NurbsSurface::new([1, 1], [vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]], &points, &[1.0; 8]).unwrap();
        assert!(
            matches!(surface.parameter_line([0.0, 0.0], [1.0, 1.0]), Err(SplineError::Unsupported(message)) if message.contains("discontinuous"))
        );
    }
    #[test]
    fn a_parameter_line_refuses_a_small_nonzero_jump_between_independent_pieces() {
        let points: Vec<_> = [0.0, 1.0].into_iter().flat_map(|y| [0.0, 1.0, 1.0 + 5e-10, 2.0].map(|x| Vec3::new(x, y, 0.0))).collect();
        let surface = NurbsSurface::new([1, 1], [vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]], &points, &[1.0; 8]).unwrap();
        for (a, b) in [([0.0, 0.5], [1.0, 0.5]), ([1.0, 0.5], [0.0, 0.5])] {
            assert!(matches!(surface.parameter_line(a, b), Err(SplineError::Unsupported(message)) if message.contains("discontinuous")));
        }
    }
    #[test]
    fn restricted_tensor_charts_keep_rational_positions_and_two_derivatives_through_rotations() {
        let points: Vec<_> = (0..5)
            .flat_map(|v| {
                (0..4).map(move |u| {
                    let (u, v) = (f64::from(u), f64::from(v));
                    Vec3::new(u + 0.04 * v * v, v, 0.1 * u * u - 0.05 * v * v + 0.02 * u * v)
                })
            })
            .collect();
        let weights: Vec<_> = (0..20).map(|i| 1.0 + f64::from((i * 3) % 7) * 0.13).collect();
        let source = NurbsSurface::new(
            [2, 3],
            [vec![0.0, 0.0, 0.0, 0.375, 1.0, 1.0, 1.0], vec![0.0, 0.0, 0.0, 0.0, 0.625, 1.0, 1.0, 1.0, 1.0]],
            &points,
            &weights,
        )
        .unwrap();
        let original = nurbs_surface(&source);
        let rectangle = [[0.125, 0.25], [0.875, 0.25], [0.875, 0.75], [0.125, 0.75]];
        for rotation in 0..4 {
            let chart = std::array::from_fn(|i| rectangle[(rotation + i) % 4]);
            let child = source.restricted_chart(chart).unwrap();
            assert_eq!(child.domain(), [[0.0, 1.0], [0.0, 1.0]]);
            let child = nurbs_surface(&child);
            let u = std::array::from_fn::<_, 2, _>(|axis| chart[1][axis] - chart[0][axis]);
            let v = std::array::from_fn::<_, 2, _>(|axis| chart[3][axis] - chart[0][axis]);
            for (a, b) in [(0.02, 0.03), (0.3, 0.65), (0.5, 0.52), (0.98, 0.91)] {
                let uv = std::array::from_fn::<_, 2, _>(|axis| chart[0][axis] + a * u[axis] + b * v[axis]);
                let before = original.jet(uv[0], uv[1]).unwrap();
                let after = child.jet(a, b).unwrap();
                let first = |d: [f64; 2]| before.du * d[0] + before.dv * d[1];
                let second =
                    |a: [f64; 2], b: [f64; 2]| before.duu * (a[0] * b[0]) + before.duv * (a[0] * b[1] + a[1] * b[0]) + before.dvv * (a[1] * b[1]);
                assert!(before.point.dist(after.point) < 1e-12);
                assert!(after.du.dist(first(u)) < 1e-11 && after.dv.dist(first(v)) < 1e-11);
                assert!(after.duu.dist(second(u, u)) < 1e-10 && after.duv.dist(second(u, v)) < 1e-10 && after.dvv.dist(second(v, v)) < 1e-10);
            }
        }
        let mut invalid = rectangle;
        invalid[2][0] = 0.9;
        assert!(source.restricted_chart(invalid).is_err());
    }

    #[test]
    fn trimmed_isocurves_retain_rational_surface_positions() {
        let surface = random_surface(91, KNOTS.to_vec(), KNOTS.to_vec(), [3, 3]);
        for dir in [Dir::S, Dir::T] {
            for fixed in [0.0, 0.17, 0.5, 1.0] {
                for range in [[0.0, 1.0], [0.125, 0.7], [0.3, 0.9]] {
                    let (knots, ctrl) = surface.iso_curve_segment(dir, fixed, range).unwrap();
                    assert!(knots[..4].iter().all(|&k| k == range[0]));
                    assert!(knots[knots.len() - 4..].iter().all(|&k| k == range[1]));
                    for i in 0..=20 {
                        let t = if i == 20 { range[1] } else { range[0] + (range[1] - range[0]) * i as f64 / 20.0 };
                        let (u, v) = if dir == Dir::S { (t, fixed) } else { (fixed, t) };
                        assert!(curve(3, &knots, &ctrl, t).dist(surface.eval(u, v).unwrap()) < 1e-11);
                    }
                }
            }
        }
        for range in [[0.8, 0.2], [-0.1, 1.0], [0.0, f64::NAN]] {
            assert!(surface.iso_curve_segment(Dir::S, 0.5, range).is_err());
        }
        assert!(surface.iso_curve_segment(Dir::S, f64::INFINITY, [0.0, 1.0]).is_err());
    }

    /// T-5058: inserting every knot to a multiplicity in one pass gives exactly what one
    /// [`insert_knot`] per repeat gives, bit for bit, on clamped, open, rational and long curves,
    /// and input it cannot take in one pass (knots out of order, `us` decreasing or outside the
    /// domain) gives what the repeated insertion gives, errors too.
    #[test]
    fn insertion_to_a_multiplicity_is_repeated_boehm_insertion() {
        let repeated = |p: usize, knots: &[f64], ctrl: &[HPoint], us: &[f64], times: usize| -> SplineResult<(Vec<f64>, Vec<HPoint>)> {
            let (mut k, mut c) = (knots.to_vec(), ctrl.to_vec());
            for &u in us {
                while k.iter().filter(|x| **x == u).count() < times {
                    (k, c) = insert_knot(p, &k, &c, u)?;
                }
            }
            Ok((k, c))
        };
        type Bits = Result<(Vec<u64>, Vec<u64>), SplineError>;
        fn bits(r: &SplineResult<(Vec<f64>, Vec<HPoint>)>) -> Bits {
            r.clone().map(|(k, c)| (k.iter().map(|x| x.to_bits()).collect(), c.iter().flat_map(|q| [q.x, q.y, q.z, q.w].map(f64::to_bits)).collect()))
        }
        let mut rng = Lcg(5058);
        let mut cases: Vec<(usize, Vec<f64>, Vec<HPoint>)> = Vec::new();
        for (p, n) in [(1, 6), (2, 9), (3, 12), (3, 500), (5, 40)] {
            let ctrl: Vec<HPoint> =
                (0..n).map(|_| HPoint::weighted(Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 50.0, 0.25 + rng.unit())).collect();
            // Clamped, with uneven interior knots, some already repeated.
            let mut interior: Vec<f64> = (0..n - p - 1).map(|_| (rng.unit() * 8.0).round() / 8.0 * 0.98 + 0.01).collect();
            interior.sort_by(f64::total_cmp);
            let mut clamped = vec![0.0; p + 1];
            clamped.extend(&interior);
            clamped.extend(vec![1.0; p + 1]);
            cases.push((p, clamped, ctrl.clone()));
            // Open and uniform: its domain ends repeat once.
            cases.push((p, (0..n + p + 1).map(|i| i as f64 * 0.5).collect(), ctrl));
        }
        for (p, knots, ctrl) in &cases {
            let (lo, hi) = (knots[*p], knots[ctrl.len()]);
            let mut domain: Vec<f64> = knots.iter().copied().filter(|x| *x >= lo && *x <= hi).collect();
            domain.dedup();
            for times in [1, *p, p + 1] {
                let want = repeated(*p, knots, ctrl, &domain, times);
                assert!(want.is_ok(), "degree {p}, {} points", ctrl.len());
                assert_eq!(bits(&insert_to_multiplicity(*p, knots, ctrl, &domain, times)), bits(&want), "degree {p}, times {times}");
            }
            // New knots between the old ones, and the domain's ends.
            let fresh = [lo, lo + (hi - lo) * 0.123, lo + (hi - lo) * 0.5, hi];
            assert_eq!(bits(&insert_to_multiplicity(*p, knots, ctrl, &fresh, *p)), bits(&repeated(*p, knots, ctrl, &fresh, *p)));
            // What one pass cannot take: decreasing, past the domain, not a number.
            for us in [vec![hi, lo], vec![lo - 1.0], vec![hi + 1e-15], vec![f64::NAN]] {
                assert_eq!(bits(&insert_to_multiplicity(*p, knots, ctrl, &us, *p)), bits(&repeated(*p, knots, ctrl, &us, *p)), "{us:?}");
            }
        }
        let (p, knots, ctrl) = &cases[2];
        let mut shuffled = knots.clone();
        shuffled.swap(5, 9);
        assert_eq!(bits(&insert_to_multiplicity(*p, &shuffled, ctrl, &[0.5], *p)), bits(&repeated(*p, &shuffled, ctrl, &[0.5], *p)));
        assert!(insert_to_multiplicity(*p, &knots[1..], ctrl, &[0.5], *p).is_err());
    }

    #[test]
    fn boehm_insertion_keeps_the_curve() {
        let p = 3;
        let mut rng = Lcg(3);
        let ctrl: Vec<HPoint> = (0..8).map(|_| HPoint::weighted(Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 10.0, 0.5 + rng.unit())).collect();
        let (mut kn, mut pts) = (KNOTS.to_vec(), ctrl.clone());
        for u in [0.0, 0.1, 0.3, 0.3, 0.77, 1.0, 1.0] {
            (kn, pts) = insert_knot(p, &kn, &pts, u).unwrap();
        }
        let mut worst = 0.0f64;
        for u in samples() {
            worst = worst.max(curve(p, &KNOTS, &ctrl, u).dist(curve(p, &kn, &pts, u)));
        }
        assert!(worst < 1e-13, "deviation {worst}");
        assert!(insert_knot(p, &KNOTS, &ctrl, 1.5).is_err());
        assert!(insert_knot(p, &KNOTS, &ctrl, f64::NAN).is_err());
        // Beside a weight of 10¹², α = (1.5 − 2⁻⁵²)/1.5 is so near 1 that `1 − α` keeps a
        // quarter of the other factor wrong; from knot differences it stays on the curve.
        let ub = 1.5 - 2f64.det_powi(-52);
        let heavy = [
            HPoint::weighted(Vec3::new(0.0, 0.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(10.0, 20.0, 0.0), 1e12),
            HPoint::weighted(Vec3::new(20.0, 0.0, 0.0), 1.0),
        ];
        let open = [0.0, 0.0, 0.0, 1.5, 1.5, 1.5];
        let (kn, pts) = insert_knot(2, &open, &heavy, ub).unwrap();
        for u in [0.75, 1.4, ub, 1.5] {
            let off = curve(2, &open, &heavy, u).dist(curve(2, &kn, &pts, u));
            assert!(off < 1e-9, "{off:e} off the curve at {u}");
        }
    }

    #[test]
    fn insert_knot_rejects_domain_rounding_slack_outside_domain() {
        let p = 2;
        let ctrl3 = [
            HPoint::weighted(Vec3::new(0.0, 0.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(1.0, 2.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(2.0, 0.0, 0.0), 1.0),
        ];
        let ctrl5 = [
            HPoint::weighted(Vec3::new(0.0, 0.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(1.0, 1.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(2.0, 0.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(3.0, 1.0, 0.0), 1.0),
            HPoint::weighted(Vec3::new(4.0, 0.0, 0.0), 1.0),
        ];
        let cases: &[(&[f64], &[HPoint])] = &[
            (&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], &ctrl3),
            (&[-2.5, -2.5, -2.5, 10.0, 10.0, 10.0], &ctrl3),
            (&[-1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &ctrl5),
        ];
        for &(knots, ctrl) in cases {
            let n = ctrl.len();
            let (lo, hi) = (knots[p], knots[n]);
            let slack = lo.abs().max(hi.abs()).max(1.0) * f64::EPSILON;
            for u in [lo - slack, lo - 4.0 * slack, hi + slack, hi + 4.0 * slack] {
                assert!(find_span(knots, p, n, u).is_some(), "expected {u} inside find_span slack for {knots:?}");
                assert!(insert_knot(p, knots, ctrl, u).is_err(), "insert_knot must reject {u} for {knots:?}");
                assert!(insert_to_multiplicity(p, knots, ctrl, &[u], 2).is_err(), "insert_to_multiplicity must reject {u} for {knots:?}");
                assert!(insert_to_multiplicity(p, knots, ctrl, &[u], 0).is_err(), "insert_to_multiplicity(times=0) must reject {u} for {knots:?}");
            }
            for u in [lo, hi] {
                let (nk, nq) = insert_knot(p, knots, ctrl, u).unwrap();
                check_knots(&nk).unwrap();
                assert_eq!(nq.len(), n + 1);
            }
        }
        let unclamped = [-1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        assert!(insert_to_multiplicity(p, &unclamped, &ctrl5, &[0.0], 1).is_err());
        assert!(insert_to_multiplicity(p, &unclamped, &ctrl5, &[5.0], 1).is_err());
        assert!(insert_to_multiplicity(p, &unclamped, &ctrl5, &[0.0], 0).is_err());
        let s = random_surface(7, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [2, 2]);
        assert!(s.insert_knot(Dir::S, -f64::EPSILON).is_err());
        assert!(s.insert_knot(Dir::T, 1.0 + f64::EPSILON).is_err());
        assert!(s.insert_knot(Dir::S, 0.0).is_ok());
        assert!(s.insert_knot(Dir::T, 1.0).is_ok());
    }

    pub(crate) fn random_surface(seed: u64, ku: Vec<f64>, kv: Vec<f64>, degree: [usize; 2]) -> NurbsSurface {
        let mut rng = Lcg(seed);
        let n = (ku.len() - degree[0] - 1) * (kv.len() - degree[1] - 1);
        let pts: Vec<Vec3> = (0..n).map(|_| Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 10.0).collect();
        let w: Vec<f64> = (0..n).map(|_| 0.5 + rng.unit()).collect();
        NurbsSurface::new(degree, [ku, kv], &pts, &w).unwrap()
    }

    fn max_deviation(a: &NurbsSurface, b: &NurbsSurface) -> f64 {
        let [du, dv] = a.domain();
        let mut worst = 0.0f64;
        for i in 0..=30 {
            for j in 0..=30 {
                let u = du[0] + (du[1] - du[0]) * i as f64 / 30.0;
                let v = dv[0] + (dv[1] - dv[0]) * j as f64 / 30.0;
                worst = worst.max(a.eval(u, v).unwrap().dist(b.eval(u, v).unwrap()));
            }
        }
        worst
    }

    #[test]
    fn surface_knot_insertion_and_clamping_keep_the_surface() {
        let uniform: Vec<f64> = (0..10).map(|k| k as f64).collect();
        let s = random_surface(11, uniform.clone(), (0..9).map(|k| k as f64 * 0.5).collect(), [3, 3]);
        let r = s.insert_knot(Dir::S, 4.5).unwrap().insert_knot(Dir::T, 2.25).unwrap();
        assert!(max_deviation(&s, &r) < 1e-12);
        let c = s.clamped().unwrap();
        assert_eq!(c.domain(), s.domain());
        assert_eq!(&c.knots()[0][..4], &[3.0; 4]);
        assert_eq!(&c.knots()[1][c.knots()[1].len() - 4..], &[2.5; 4]);
        let dev = max_deviation(&s, &c);
        assert!(dev < 1e-12, "clamping moved the surface by {dev}");
        // A clamped surface interpolates its corner control points.
        let corner = c.eval(3.0, 1.5).unwrap();
        assert!(corner.dist(c.point(0, 0).project().unwrap()) < 1e-12);
    }

    #[test]
    fn the_gap_between_two_surfaces_is_measured_along_matching_parameter_lines() {
        let flat = |z: [f64; 2]| {
            let points = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| Vec3::new(x, y, if x == 0.0 { z[0] } else { z[1] }));
            NurbsSurface::new([1, 1], [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]], &points, &[1.0; 4]).unwrap()
        };
        let (a, b) = (flat([0.0, 0.0]), flat([0.0, 0.5]));
        let (near, far) = ([[0.0, 0.0], [0.0, 1.0]], [[1.0, 0.0], [1.0, 1.0]]);
        let gap = |line, other| a.widest_gap_along(line, &b, other, 8).unwrap();
        // They share the edge x = 0, stand 0.5 apart at x = 1, and that edge run backwards is not
        // the same line.
        assert_eq!(gap(near, near), 0.0);
        assert_eq!(gap(far, far), 0.5);
        assert_eq!(gap(near, [near[1], near[0]]), 1.0);
        // Off the domain there is nothing to measure.
        assert!(a.widest_gap_along([[0.0, 0.0], [0.0, 2.0]], &b, near, 8).is_err());
    }

    #[test]
    fn bezier_segments_lie_on_the_curve() {
        let mut rng = Lcg(5);
        let ctrl: Vec<HPoint> = (0..4).map(|_| HPoint::weighted(Vec3::new(rng.unit(), rng.unit(), 0.0), 0.5 + rng.unit())).collect();
        let seg = bezier_segment(&ctrl, 0.2, 0.7).unwrap();
        for k in 0..=10 {
            let x = k as f64 / 10.0;
            let want = bezier_point(&ctrl, 0.2 + 0.5 * x).project().unwrap();
            assert!(bezier_point(&seg, x).project().unwrap().dist(want) < 1e-14);
        }
        assert!(bezier_segment(&ctrl, 0.7, 0.2).is_err());
    }

    #[test]
    fn hostile_spline_input_is_refused() {
        let pts = [Vec3::ZERO; 16];
        let w = [1.0; 16];
        let k = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        assert!(NurbsSurface::new([3, 3], [k.clone(), k.clone()], &pts, &w).is_ok());
        assert!(NurbsSurface::new([3, 3], [vec![0.0, f64::NAN, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], k.clone()], &pts, &w).is_err());
        assert!(NurbsSurface::new([3, 3], [k.clone(), k.clone()], &pts, &[0.0; 16]).is_err());
        assert!(NurbsSurface::new([3, 3], [k.clone(), k.clone()], &pts[..15], &w[..15]).is_err());
        assert!(NurbsSurface::new([0, 3], [k.clone(), k.clone()], &pts, &w).is_err());
        assert!(NurbsSurface::new([9, 3], [k.clone(), k.clone()], &pts, &w).is_err());
        assert!(NurbsSurface::new([3, 3], [vec![1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], k.clone()], &pts, &w).is_err());
        assert!(check_knots(&vec![0.0; MAX_KNOTS + 1]).is_err());
        let s = NurbsSurface::new([3, 3], [k.clone(), k], &pts, &w).unwrap();
        assert!(s.eval(2.0, 0.5).is_err());
        assert!(s.eval(f64::NAN, 0.5).is_err());
        assert_eq!(local_basis(&[], 0.5, Side::Right, 1), vec![0.0, 0.0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
