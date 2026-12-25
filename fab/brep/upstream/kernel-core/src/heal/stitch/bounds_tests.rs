
    use super::*;
    use crate::curve::crv_in_volume::CrvInVolume;
    use crate::geom::transform::Transform;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::surface::volume::{Volume, VolumeKind};
    use crate::{Kernel, Vec3};

    /// Retain the raw data: an ordinary clone/owned constructor tunes the knots.
    fn spline(points: Vec<CPoint>, degree: usize, knots: Vec<f64>) -> Curve {
        BSplineCurve::from_nurb(Nurbs::new(points, degree, knots).unwrap(), 3, true).into()
    }

    thread_local! {
        /// Passes over every control point of a spline ([`validate`], [`spline_data`]) on
        /// this thread.
        static WHOLE_SPLINE_READS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    pub(super) fn read_whole_spline() {
        WHOLE_SPLINE_READS.with(|n| n.set(n.get().saturating_add(1)));
    }

    fn whole_spline_reads() -> usize {
        WHOLE_SPLINE_READS.with(core::cell::Cell::get)
    }

    /// A cubic of `count` control points on a wave, its interior knots `1, 2, ...` clamped
    /// at both ends, each knot once more for each time it is in `extra` (four deep, a corner
    /// the rate is not proved across), and the weights `weight(i)`.
    fn wave(count: usize, weight: impl Fn(usize) -> f64, extra: &[usize]) -> Curve {
        let points = (0..count)
            .map(|i| {
                let x = i as f64;
                cp(x, ((7 * i) % 11) as f64 / 3.0 + 0.01 * x * x, weight(i))
            })
            .collect::<Vec<_>>();
        let mut knots = vec![0.0; 4];
        let mut interior = Vec::new();
        for k in 1..count - 3 {
            interior.push(k as f64);
            for _ in extra.iter().filter(|&&e| e == k) {
                interior.push(k as f64);
            }
        }
        // As many interior knots as the control points take: the last ones go.
        interior.truncate(count - 4);
        knots.extend(interior);
        let end = knots.last().copied().unwrap_or(0.0) + 1.0;
        knots.extend([end; 4]);
        spline(points, 3, knots)
    }

    /// A spline's cells in the centred pair bound are enclosed as checking it per cell
    /// encloses them: every box and rate is the same, bit for bit, and so is every refusal,
    /// over ranges inside spans, across knots, at the ends, past them and not a number.
    #[test]
    fn a_spline_checked_once_encloses_each_cell_as_checking_it_per_cell_does() {
        let bits = |b: Box3| b.map(|i| (i.lo.to_bits(), i.hi.to_bits()));
        let curves = [
            wave(40, |_| NOW, &[]),
            wave(40, |i| 1.0 + 0.25 * (i % 3) as f64, &[]),
            wave(40, |_| NOW, &[7, 7, 7, 12]),
            spline(
                vec![
                    cp(0.0, 0.0, NOW),
                    cp(1.0, 2.0, NOW),
                    cp(2.0, -1.0, NOW),
                    cp(3.0, 0.5, NOW),
                    cp(4.0, 0.0, NOW),
                ],
                2,
                vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
            ),
        ];
        let mut compared = 0;
        for curve in &curves {
            let celled = Celled::of(curve);
            assert!(matches!(celled, Celled::Spline(..)));
            let n = rational_base(curve).unwrap().unwrap();
            let (lo, hi) = (n.knots()[n.degree()], n.knots()[n.cpts().len()]);
            let mut ranges = vec![
                Ivl::new(f64::NAN, hi),
                Ivl::new(lo, f64::NAN),
                Ivl::new(lo - 0.5, lo + 0.5),
            ];
            for i in 0..=80 {
                let a = lo + (hi - lo) * f64::from(i) / 80.0;
                for w in [0.0, 1e-9, 0.13, 1.0, 2.5] {
                    ranges.push(Ivl::new(a, a + w));
                    ranges.push(Ivl::new(a - w, a));
                }
            }
            for &k in n.knots() {
                ranges.push(Ivl::from(k));
                ranges.push(Ivl::new(k - 0.5, k));
                ranges.push(Ivl::new(k, k + 0.5));
            }
            for r in ranges {
                let before = (
                    curve_box(curve, r).map(bits).ok(),
                    curve_rate(curve, r, 0).ok().flatten(),
                );
                let after = (celled.enclosure(r).map(bits).ok(), celled.rate(r));
                assert_eq!(before.0, after.0, "box over {r:?}");
                assert_eq!(
                    before.1.map(|(b, s)| (bits(b), s.to_bits())),
                    after.1.map(|(b, s)| (bits(b), s.to_bits())),
                    "rate over {r:?}"
                );
                compared += 1;
            }
        }
        assert!(compared > 3000, "{compared}");
    }

    /// The centred pair bound reads each spline's control points as a whole a fixed
    /// number of times, not once per cell: a pair of 400-point splines, each cell's box and
    /// rate reading only the spans the cell meets. It read them six times a cell before (four
    /// boxes and two rates each checking the whole spline, the rates copying it too).
    #[test]
    fn the_centred_bound_reads_each_whole_spline_a_fixed_number_of_times() {
        let first = wave(400, |_| NOW, &[]);
        let second = wave(401, |_| NOW, &[]);
        let before = whole_spline_reads();
        let bound = curves(&first, [3.0, 390.0], &second, [3.0, 390.0]).unwrap();
        let reads = whole_spline_reads() - before;
        assert!(bound.is_finite(), "{bound}");
        // Two checks of the pair's ranges, then one check and one data copy of each spline.
        assert!(reads <= 6, "{reads} whole-spline reads");
    }

    /// [`centred`]'s bound of `first` over `a` against `second` over `b` and the cells it
    /// enclosed, halving as `halving` says. With the rounding stop the bound is also
    /// [`curves`]'s for the pair, which dispatches it to [`centred`].
    fn centred_cells(
        first: &Curve,
        a: [f64; 2],
        second: &Curve,
        b: [f64; 2],
        halving: Halving,
    ) -> (f64, usize) {
        let (ar, br) = (checked_range(a).unwrap(), checked_range(b).unwrap());
        let all = f64::NEG_INFINITY;
        let (bound, cells) = centred(first, a, ar, second, b, br, (halving, all)).unwrap();
        if halving == Halving::StopsAtRounding {
            let through = curves(first, a, second, b).unwrap();
            assert_eq!(bound.to_bits(), through.to_bits(), "{a:?} {b:?}");
        }
        (bound, cells)
    }

    /// A polyline and the same polyline with a knot in the middle of each span, bounded
    /// window by window between the knots of both, as a body's repair checks a trim it
    /// cleaned against the original. The two agree to rounding on every window: each
    /// window's bound stops halving at its 32 starting cells, where seven of the eight
    /// went on to the 4,096-cell budget (4,064 cells), the derivative term never small
    /// against a bound that is itself rounding.
    #[test]
    fn a_piece_against_itself_stops_halving_at_the_rounding_of_their_difference() {
        let corners = [(0.1, 0.2), (1.3, 2.7), (3.1, 1.9), (4.7, 4.3), (6.1, 3.3)];
        let first = spline(
            corners.iter().map(|&(x, y)| cp(x, y, NOW)).collect(),
            1,
            vec![0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0],
        );
        let mut halves = vec![cp(0.1, 0.2, NOW)];
        for pair in corners.windows(2) {
            let [(x0, y0), (x1, y1)] = [pair[0], pair[1]];
            halves.push(cp(0.5 * (x0 + x1), 0.5 * (y0 + y1), NOW));
            halves.push(cp(x1, y1, NOW));
        }
        let mut knots = vec![0.0, 0.0];
        knots.extend((1..8).map(|k| 0.5 * f64::from(k)));
        knots.extend([4.0, 4.0]);
        let second = spline(halves, 1, knots);
        let bound = |halving: Halving| {
            (0..8)
                .map(|k| {
                    let range = [0.5 * f64::from(k), 0.5 * f64::from(k + 1)];
                    centred_cells(&first, range, &second, range, halving)
                })
                .fold((0.0_f64, 0), |(u, n), (b, c)| (u.max(b), n + c))
        };
        let (settled, cells) = bound(Halving::StopsAtRounding);
        let (halved, halved_cells) = bound(Halving::PastRounding);
        // Both rounding (the corners reach 6.1), the halved one a little lower.
        assert!(settled < 1.0e-13 && halved <= settled, "{settled} {halved}");
        assert_eq!(cells, 8 * 32, "{cells} cells");
        // Before, seven of the eight windows halved to the budget (4,064 cells each).
        assert!(halved_cells >= 7 * 4064, "{halved_cells} cells before");
    }

    /// Where two curves are apart by more than rounding, every bound and every count of
    /// cells is the same, bit for bit, whether halving stops at the rounding or not: a
    /// cell's derivative term within rounding is already small against such a bound. The
    /// pairs are a wave and itself a parameter `gap` later.
    #[test]
    fn curves_apart_are_bounded_as_before_the_rounding_stop() {
        let curve = wave(40, |_| NOW, &[]);
        let mut compared = 0;
        for gap in [1.0e-3, 1.0e-6, 1.0e-9] {
            for a in [
                [0.0, 36.0],
                [3.0, 9.5],
                [16.0, 17.0],
                [16.25, 16.75],
                [20.0, 35.9],
            ] {
                let b = [a[0] + gap, a[1] + gap];
                let (now, cells) = centred_cells(&curve, a, &curve, b, Halving::StopsAtRounding);
                let (before, cells_before) =
                    centred_cells(&curve, a, &curve, b, Halving::PastRounding);
                assert!(now > 1.0e-12, "{gap} over {a:?}: {now}");
                assert_eq!(now.to_bits(), before.to_bits(), "{gap} over {a:?}");
                assert_eq!(cells, cells_before, "{gap} over {a:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, 15);
    }

    /// A bound within `enough` is not refined: two curves about `1e-4` apart, asked about
    /// within `1e-3`, are settled on the 32 starting cells, and the bound still holds. Asked
    /// about within less than their distance, the bound is the refined one, bit for bit.
    #[test]
    fn a_bound_within_enough_is_not_refined_and_one_past_it_is_the_same() {
        let curve = wave(40, |_| NOW, &[]);
        let (a, b) = ([3.0, 3.25], [3.0 + 1.0e-4, 3.25 + 1.0e-4]);
        let (ar, br) = (checked_range(a).unwrap(), checked_range(b).unwrap());
        let asked = |enough: f64| {
            let stop = (Halving::StopsAtRounding, enough);
            let (bound, cells) = centred(&curve, a, ar, &curve, b, br, stop).unwrap();
            let through = curves_within(&curve, a, &curve, b, enough).unwrap();
            assert_eq!(bound.to_bits(), through.to_bits(), "within {enough}");
            (bound, cells)
        };
        let k = Kernel::default();
        let apart = (0..=200)
            .map(|i| {
                let t = a[0] + (a[1] - a[0]) * f64::from(i) / 200.0;
                let p = curve.evaluate_point(&k, t).unwrap();
                p.distance(curve.evaluate_point(&k, t + 1.0e-4).unwrap())
            })
            .fold(0.0_f64, f64::max);
        let (refined, all) = asked(f64::NEG_INFINITY);
        let (within, cells) = asked(1.0e-3);
        assert!(refined < 1.0e-3 && within <= 1.0e-3, "{refined} {within}");
        assert!(
            apart <= within && refined <= within,
            "{apart} {refined} {within}"
        );
        assert_eq!(cells, 32);
        assert!(all > cells, "{all} cells refined");
        let (past, past_cells) = asked(0.5 * apart);
        assert_eq!(past.to_bits(), refined.to_bits());
        assert_eq!(past_cells, all);
    }

    fn cp(x: f64, y: f64, w: f64) -> CPoint {
        CPoint { x, y, z: 0.0, w }
    }

    /// A curve far from the origin whose control points all lie within 1e-9 of (1, 1, 1)
    /// (the healer's degenerate wire edge): its bound from that point is about 1e-9, not
    /// the size of the span's plain interval evaluation, which widens with the points'
    /// distance from the origin (5.2 here).
    #[test]
    fn a_curve_far_from_the_origin_is_bounded_by_its_own_size() {
        let p = |z: f64| CPoint {
            x: 1.0,
            y: 1.0,
            z,
            w: NOW,
        };
        let c = BSplineCurve::from_nurb(
            Nurbs::new(
                vec![p(1.0), p(1.0), p(1.000_000_001)],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            true,
        )
        .into();
        let far = curve_to_point(
            &c,
            &Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        assert!((1e-9..=1.1e-9).contains(&far), "{far}");
    }

    #[test]
    fn whole_curve_bound_catches_the_interior_bump_five_samples_miss() {
        // A degree-one hat on [1/16, 3/16], peaking at 1/8. Every old sample
        // at 0, 1/4, 1/2, 3/4, 1 is exactly on the flat curve.
        let knots = vec![0.0, 0.0, 0.0625, 0.125, 0.1875, 1.0, 1.0];
        let flat = spline(
            vec![
                cp(0.0, 0.0, NOW),
                cp(0.0625, 0.0, NOW),
                cp(0.125, 0.0, NOW),
                cp(0.1875, 0.0, NOW),
                cp(1.0, 0.0, NOW),
            ],
            1,
            knots.clone(),
        );
        let bump = spline(
            vec![
                cp(0.0, 0.0, NOW),
                cp(0.0625, 0.0, NOW),
                cp(0.125, 1.0, NOW),
                cp(0.1875, 0.0, NOW),
                cp(1.0, 0.0, NOW),
            ],
            1,
            knots,
        );
        let k = Kernel::default();
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert_eq!(
                flat.evaluate_point(&k, t).unwrap(),
                bump.evaluate_point(&k, t).unwrap()
            );
        }
        assert_eq!(bump.evaluate_point(&k, 0.125).unwrap().y, 1.0);
        let bound = curves(&flat, [0.0, 1.0], &bump, [0.0, 1.0]).unwrap();
        assert!((1.0..1.0 + 1e-12).contains(&bound), "{bound}");
        let squeezed =
            curve_to_point(&bump, &Extent1d::from_min_max(0.0, 1.0), Vec3::ZERO).unwrap();
        assert!(squeezed >= 1.0);
    }

    #[test]
    fn positive_rational_weights_are_enclosed_without_a_polynomial_substitute() {
        // Y(t) = 4t(1-t)/(1+2t(1-t)), maximum 2/3 at 1/2.
        let rational = spline(
            vec![cp(0.0, 0.0, 1.0), cp(1.0, 2.0, 2.0), cp(1.0, 0.0, 1.0)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let line: Curve = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3).into();
        let bound = curves(&rational, [0.0, 1.0], &line, [0.0, 1.0]).unwrap();
        assert!((2.0 / 3.0..1.0).contains(&bound), "{bound}");
        let at_mid = point_at_curve(Vec3::new(0.5, 0.0, 0.0), &rational, 0.5).unwrap();
        assert!((2.0 / 3.0..2.0 / 3.0 + 1e-12).contains(&at_mid), "{at_mid}");
        assert_eq!(
            curves(&rational, [0.0, 1.0], &rational, [0.0, 1.0]).unwrap(),
            0.0
        );
    }

    #[test]
    fn reversed_and_subdomain_correspondences_cover_every_parameter() {
        let forward = spline(
            vec![cp(0.0, 0.0, NOW), cp(1.0, 0.0, NOW)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        );
        let reverse = spline(
            vec![cp(1.0, 0.0, NOW), cp(0.0, 0.0, NOW)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        );
        let bound = curves(&forward, [0.25, 0.75], &reverse, [0.75, 0.25]).unwrap();
        assert!(bound.is_finite() && bound < 0.1, "{bound}");
        let endpoint_bound = point_at_curve(Vec3::ZERO, &forward, 0.75).unwrap();
        assert!((0.75..0.75 + 1e-12).contains(&endpoint_bound));
        assert!(curves(&forward, [-0.1, 0.75], &reverse, [0.75, 0.25]).is_err());
    }

    #[test]
    fn point_and_growth_bounds_do_not_underflow_or_accept_nonfinite_results() {
        assert_eq!(points(Vec3::ZERO, Vec3::ZERO).unwrap(), 0.0);
        for tiny in [1e-200, f64::from_bits(1)] {
            let bound = points(Vec3::ZERO, Vec3::new(tiny, 0.0, 0.0)).unwrap();
            assert!(bound.is_finite() && bound >= tiny && bound > 0.0, "{bound}");
        }
        assert!(points(Vec3::ZERO, Vec3::new(1e300, 0.0, 0.0)).unwrap() >= 1e300);
        assert!(points(
            Vec3::new(-f64::MAX, 0.0, 0.0),
            Vec3::new(f64::MAX, 0.0, 0.0)
        )
        .is_err());
        assert!(points(Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 0.0)).is_err());
        assert_eq!(growth(1.0, 1.0).unwrap(), 0.0);
        assert_eq!(growth(2.0, 1.0).unwrap(), 0.0);
        assert!(growth(1.0, 2.0).unwrap() >= 1.0);
        assert!(growth(0.0, f64::from_bits(1)).unwrap() > 0.0);
        assert!(growth(-1.0, 0.0).is_err());
        assert!(growth(0.0, f64::INFINITY).is_err());
    }

    #[test]
    fn planar_conic_enclosures_hold_their_evaluations_on_every_cell() {
        use crate::curve::conic::{Conic, ConicType};
        let mut kinds = Vec::new();
        for kind in [
            ConicType::Ellipse,
            ConicType::Hyperbola,
            ConicType::Parabola,
            ConicType::Line,
        ] {
            let mut c = Conic::new(kind, 2.0, 0.5);
            c.transform_2d(0.7, crate::math::Point2::new(3.0, -1.0));
            kinds.push(c);
        }
        for c in kinds {
            let natural = c.natural_interval();
            // The ellipse's branch point t = 1 falls inside a cell.
            let (lo, hi) = match c.conic_type() {
                ConicType::Ellipse => (-1.0, 3.0),
                ConicType::Hyperbola => (-0.9, 0.9),
                _ => (-5.0, 5.0),
            };
            assert!(lo >= natural.min() && hi <= natural.max());
            let cells = 37;
            for i in 0..cells {
                let a = lo + (hi - lo) * f64::from(i) / f64::from(cells);
                let b = lo + (hi - lo) * f64::from(i + 1) / f64::from(cells);
                let enclosure = conic_box(&c, Ivl::new(a, b)).unwrap();
                for j in 0..=20 {
                    let t = a + (b - a) * f64::from(j) / 20.0;
                    let p = c.evaluate_point(t);
                    for (value, ivl) in [p.x, p.y, p.z].into_iter().zip(enclosure) {
                        assert!(ivl.lo <= value && value <= ivl.hi, "{c:?} at {t}");
                    }
                }
            }
        }
        // Past the hyperbola's asymptote, or outside the natural interval: refused.
        let h = Conic::new(ConicType::Hyperbola, 1.0, 1.0);
        assert!(conic_box(&h, Ivl::new(0.0, 1.0)).is_err());
        let unknown = Conic::new(ConicType::Unknown, 1.0, 1.0);
        assert!(matches!(
            conic_box(&unknown, Ivl::new(0.0, 0.5)),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn two_conics_of_one_kind_are_bounded_by_their_coefficient_difference() {
        use crate::curve::conic::{Conic, ConicType};
        // 2^-23 is exact, and so are 2 + 2^-23 and the origin it moves to.
        let d = 1.0 / 8_388_608.0;
        let first = Conic::new(ConicType::Ellipse, 2.0, 1.0);
        let mut second = Conic::new(ConicType::Ellipse, 2.0 + d, 1.0);
        second.transform_2d(0.0, crate::math::Point2::new(0.0, d));
        let a: Curve = first.into();
        let b: Curve = second.into();
        let bound = curves(&a, [-1.0, 3.0], &b, [-1.0, 3.0]).unwrap();
        // Closed form: the difference is (d g_x(t), d) with |g_x| <= 1, so its
        // largest norm is d sqrt(2), at t = 0 (g_x = 1).
        let exact = d * core::f64::consts::SQRT_2;
        assert!(
            bound >= exact * (1.0 - 1e-15) && bound <= exact * (1.0 + 1e-12),
            "{bound:e} against {exact:e}"
        );
        assert_eq!(curves(&a, [-1.0, 3.0], &a, [-1.0, 3.0]).unwrap(), 0.0);
    }

    #[test]
    fn malformed_weights_knots_storage_and_unsupported_kinds_fail_explicitly() {
        for weight in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let c = spline(
                vec![cp(0.0, 0.0, weight), cp(1.0, 0.0, 1.0)],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            );
            assert!(point_at_curve(Vec3::ZERO, &c, 0.5).is_err());
        }
        for (degree, knots) in [
            (1, vec![0.0, 1.0]),
            (1, vec![0.0; 4]),
            (1, vec![0.0, 1.0, 0.0, 1.0]),
            (usize::MAX, vec![0.0, 0.0, 1.0, 1.0]),
        ] {
            let c = spline(vec![cp(0.0, 0.0, NOW), cp(1.0, 0.0, NOW)], degree, knots);
            assert!(point_at_curve(Vec3::ZERO, &c, 0.5).is_err());
        }
        let mixed = spline(
            vec![cp(0.0, 0.0, NOW), cp(1.0, 0.0, 1.0)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        );
        assert!(point_at_curve(Vec3::ZERO, &mixed, 0.5).is_err());
        // A curve in a volume has no enclosure here (#13724 parts (b) and (c) leave it out).
        let in_volume: Curve = CrvInVolume::new(
            Line::from_points(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0), 3).into(),
            true,
            Volume::new(VolumeKind::Transform(Transform::IDENTITY)),
            3,
            0,
        )
        .unwrap()
        .into();
        assert!(matches!(
            point_at_curve(Vec3::ZERO, &in_volume, 0.5),
            Err(SolidError::Unsupported { .. })
        ));
    }

    fn hermite(p1: [f64; 3], d1: [f64; 3], p2: [f64; 3], d2: [f64; 3]) -> HermiteCurve {
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        HermiteCurve::new(v(p1), v(d1), v(p2), v(d2), 3)
    }

    fn contains(b: Box3, p: Point3) -> bool {
        [p.x, p.y, p.z]
            .into_iter()
            .zip(b)
            .all(|(x, i)| i.lo <= x && x <= i.hi)
    }

    /// x = t, y = t - t^2: the cubic Hermite with these end data (h10 - h11 for y,
    /// h01 + h10 + h11 = t for x). Its maximum y is 1/4 at t = 1/2, and the Bernstein
    /// coefficients of y over [0, 1] are 0, 1/3, 1/3, 0.
    fn parabola_hermite() -> HermiteCurve {
        hermite([0.0; 3], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, -1.0, 0.0])
    }

    #[test]
    fn hermite_enclosure_holds_dense_samples_and_the_interior_extreme() {
        let k = Kernel::default();
        let cases = [
            parabola_hermite(),
            // Tangents ten times the chord: the curve overshoots both ends.
            hermite(
                [0.0; 3],
                [10.0, 10.0, -3.0],
                [1.0, 0.0, 0.0],
                [10.0, -10.0, 7.0],
            ),
            // Closed: p1 == p2.
            hermite(
                [1.0, 2.0, 3.0],
                [4.0, 0.0, 1.0],
                [1.0, 2.0, 3.0],
                [-4.0, 1.0, 0.0],
            ),
            // Far from the origin, small and non-dyadic.
            hermite(
                [1.0e6 + 0.1, -2.0e6, 0.3],
                [1.0e-3, 0.7, 0.0],
                [1.0e6 + 0.2, -2.0e6 + 1.0, 0.3],
                [-0.3, 1.1, 1.0e-9],
            ),
            // Degenerate: a point.
            hermite([0.5; 3], [0.0; 3], [0.5; 3], [0.0; 3]),
        ];
        for h in cases {
            let c: Curve = h.into();
            for (lo, hi) in [
                (0.0, 1.0),
                (0.0, 0.5),
                (0.3, 0.7),
                (0.1, 0.1 + 1.0e-7),
                (0.4, 0.4),
            ] {
                let b = hermite_box(&h, Ivl::new(lo, hi)).unwrap();
                for j in 0..=400 {
                    let t = if j == 400 {
                        hi
                    } else {
                        lo + (hi - lo) * f64::from(j) / 400.0
                    };
                    let p = c.evaluate_point(&k, t).unwrap();
                    assert!(
                        contains(b, p),
                        "{h:?} on [{lo}, {hi}] at {t}: {p:?} not in {b:?}"
                    );
                }
            }
        }
        // The interior maximum, missed by both ends, is inside and the hull is tight.
        let b = hermite_box(&parabola_hermite(), Ivl::new(0.0, 1.0)).unwrap();
        let [x, y, z] = b;
        assert!(y.hi >= 0.25 && y.hi <= 1.0 / 3.0 + 1.0e-12, "{y:?}");
        assert!(y.lo <= 0.0 && y.lo > -1.0e-12, "{y:?}");
        assert!(x.lo <= 0.0 && x.hi >= 1.0 && x.hi < 1.0 + 1.0e-12, "{x:?}");
        assert!(z.lo <= 0.0 && z.hi >= 0.0 && z.hi < 1.0e-12, "{z:?}");
        // Past the natural interval: refused, not extrapolated.
        assert!(hermite_box(&parabola_hermite(), Ivl::new(0.5, 1.5)).is_err());
        assert!(hermite_box(&parabola_hermite(), Ivl::new(-0.1, 0.5)).is_err());
    }

    #[test]
    fn hermite_pair_bound_holds_the_interior_gap_and_proves_identity() {
        let curve = |h: HermiteCurve| -> Curve { h.into() };
        let same = curves(
            &curve(parabola_hermite()),
            [0.0, 1.0],
            &curve(parabola_hermite()),
            [0.0, 1.0],
        )
        .unwrap();
        assert_eq!(same, 0.0);
        // Against the straight chord y = 0 the gap is t - t^2, 1/4 at t = 1/2; the
        // ends agree exactly.
        let chord = hermite([0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let bound = curves(
            &curve(parabola_hermite()),
            [0.0, 1.0],
            &curve(chord),
            [0.0, 1.0],
        )
        .unwrap();
        assert!((0.25..=1.0 / 3.0 + 1.0e-12).contains(&bound), "{bound}");
        // A rigid lift by 1/2 along z: every coefficient difference is exact.
        let lifted = hermite(
            [0.0, 0.0, 0.5],
            [1.0, 1.0, 0.0],
            [1.0, 0.0, 0.5],
            [1.0, -1.0, 0.0],
        );
        let bound = curves(
            &curve(parabola_hermite()),
            [0.0, 1.0],
            &curve(lifted),
            [0.0, 1.0],
        )
        .unwrap();
        assert!((0.5..0.5 + 1.0e-12).contains(&bound), "{bound}");
        // Against the chord as a line, forward and with the line reversed under the
        // reversed correspondence (the same point pairs): the gap is again 1/4, and
        // a cubic for a line that is a Hermite (exact zero coefficients) gives zero.
        let line = |a: [f64; 3], b: [f64; 3]| -> Curve {
            Line::from_points(Vec3::new(a[0], a[1], a[2]), Vec3::new(b[0], b[1], b[2]), 3).into()
        };
        let parabola = curve(parabola_hermite());
        let forward = line([0.0; 3], [1.0, 0.0, 0.0]);
        let backward = line([1.0, 0.0, 0.0], [0.0; 3]);
        for (l, range) in [(&forward, [0.0, 1.0]), (&backward, [1.0, 0.0])] {
            let bound = curves(&parabola, [0.0, 1.0], l, range).unwrap();
            assert!((0.25..=1.0 / 3.0 + 1.0e-12).contains(&bound), "{bound}");
            let bound = curves(l, range, &parabola, [0.0, 1.0]).unwrap();
            assert!((0.25..=1.0 / 3.0 + 1.0e-12).contains(&bound), "{bound}");
            let bound = curves(&curve(chord), [0.0, 1.0], l, range).unwrap();
            // Closed form 0; the bound is only rounding. Each Bernstein coefficient
            // takes under 20 outward-rounded operations on magnitudes at most 3, each
            // widening an end by at most 2.3e-16 * 3 + 1e-300, so under 1.4e-14 per
            // coordinate and 2.4e-14 in norm.
            assert!(bound < 2.4e-14, "{bound}");
        }
        // The wrong correspondence pairs t with 1 - t on the chord: gap up to 1.
        let crossed = curves(&curve(chord), [0.0, 1.0], &forward, [1.0, 0.0]).unwrap();
        assert!(crossed >= 1.0, "{crossed}");
        // Point to curve over the whole curve: the far end is sqrt(2) from (0, 1, 0)
        // ... and the start 1 away.
        let far = curve_to_point(
            &curve(parabola_hermite()),
            &Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        assert!(far >= 2.0_f64.sqrt(), "{far}");
    }

    /// A line, a reversed Hermite and a nested composite of a B-spline, end to end.
    fn mixed_composite() -> (CompositeCurve, Vec<(Curve, bool)>) {
        let line: Curve = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3).into();
        // x = 2 - u, y = 3(u - u^2): reversed, it runs from (1, 0, 0) to (2, 0, 0).
        let h: Curve = hermite(
            [2.0, 0.0, 0.0],
            [-1.0, 3.0, 0.0],
            [1.0, 0.0, 0.0],
            [-1.0, -3.0, 0.0],
        )
        .into();
        let s = spline(
            vec![cp(2.0, 0.0, NOW), cp(2.5, -1.0, NOW), cp(3.0, 0.0, NOW)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let inner: Curve = CompositeCurve::with_curves(3, vec![s.clone()], false, None, None)
            .unwrap()
            .into();
        let c = CompositeCurve::with_curves(
            3,
            vec![line.clone(), h.clone(), inner],
            false,
            Some(&[true, false, true]),
            None,
        )
        .unwrap();
        (c, vec![(line, true), (h, false), (s, true)])
    }

    #[test]
    fn composite_enclosure_is_the_union_of_its_mapped_segments() {
        let k = Kernel::default();
        let (c, pieces) = mixed_composite();
        let natural = c.natural_interval();
        assert_eq!((natural.min(), natural.max()), (0.0, 3.0));
        // The composite's point at t: segment i = floor(t) at its own parameter,
        // reversed for the Hermite.
        let point = |t: f64| {
            let i = (t.floor() as usize).min(2);
            let (curve, same) = &pieces[i];
            let local = t - i as f64;
            let u = if *same { local } else { 1.0 - local };
            curve.evaluate_point(&k, u).unwrap()
        };
        let whole = composite_box(&c, Ivl::new(0.0, 3.0), 0).unwrap();
        let cells = 30;
        for i in 0..cells {
            let a = 3.0 * f64::from(i) / f64::from(cells);
            let b = 3.0 * f64::from(i + 1) / f64::from(cells);
            let cell = composite_box(&c, Ivl::new(a, b), 0).unwrap();
            for j in 0..=50 {
                let t = a + (b - a) * f64::from(j) / 50.0;
                let p = point(t);
                assert!(contains(cell, p), "t = {t}: {p:?} not in {cell:?}");
                assert!(contains(whole, p), "t = {t}");
            }
        }
        // Just after t = 1 the reversed Hermite is near its own end (1, 0, 0); read
        // forward it would be near (2, 0, 0).
        let near = composite_box(&c, Ivl::new(1.0, 1.05), 0).unwrap();
        assert!(near[0].lo <= 1.0 && near[0].hi < 1.1, "{near:?}");
        let late = composite_box(&c, Ivl::new(1.95, 2.0), 0).unwrap();
        assert!(late[0].lo > 1.9 && late[0].hi >= 2.0, "{late:?}");
        // Through the public bounds: the composite edge's far point.
        let far = curve_to_point(&c.clone().into(), &natural, Vec3::ZERO).unwrap();
        assert!(far >= 3.0, "{far}");
        // Outside the natural interval: refused.
        assert!(composite_box(&c, Ivl::new(2.5, 3.5), 0).is_err());
    }

    #[test]
    fn composite_recursion_is_refused_past_the_nesting_limit() {
        let (c, _) = mixed_composite();
        assert!(composite_box(&c, Ivl::new(0.0, 3.0), MAX_GEOMETRY_NESTING - 2).is_ok());
        // The nested composite is one level further down.
        assert!(matches!(
            composite_box(&c, Ivl::new(0.0, 3.0), MAX_GEOMETRY_NESTING - 1),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(composite_box(&c, Ivl::new(0.0, 0.5), MAX_GEOMETRY_NESTING - 1).is_ok());
        assert!(matches!(
            composite_box(&c, Ivl::new(0.0, 0.5), MAX_GEOMETRY_NESTING),
            Err(SolidError::InvalidInput { .. })
        ));
        let empty = CompositeCurve::with_curves(3, Vec::new(), false, None, None).unwrap();
        assert!(composite_box(&empty, Ivl::new(0.0, 0.0), 0).is_err());
    }

    /// A composite whose first segment starts at 2, with a reversed segment of length
    /// 1/2 and a forward Hermite: `[2, 5]` runs `(t - 2, 0)`, `[5, 5.5]` runs
    /// `(3, 2 (t - 5))`, `[5.5, 6.5]` runs `(3 + (t - 5.5), 1)`.
    fn offset_composite() -> CompositeCurve {
        let first = spline(
            vec![cp(0.0, 0.0, NOW), cp(3.0, 0.0, NOW)],
            1,
            vec![2.0, 2.0, 5.0, 5.0],
        );
        // (3, 1) at u = 1 to (3, 0) at u = 1.5; reversed, (3, 0) to (3, 1).
        let up = spline(
            vec![cp(3.0, 1.0, NOW), cp(3.0, 0.0, NOW)],
            1,
            vec![1.0, 1.0, 1.5, 1.5],
        );
        let last: Curve = hermite(
            [3.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [4.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
        )
        .into();
        CompositeCurve::with_curves(
            3,
            vec![first, up, last],
            false,
            Some(&[true, false, true]),
            None,
        )
        .unwrap()
    }

    #[test]
    fn composite_spans_start_at_the_first_minimum_and_reverse_within_their_length() {
        let k = Kernel::default();
        let c = offset_composite();
        let natural = c.natural_interval();
        assert_eq!((natural.min(), natural.max()), (2.0, 6.5));
        let exact = |t: f64| {
            if t <= 5.0 {
                Point3::new(t - 2.0, 0.0, 0.0)
            } else if t <= 5.5 {
                Point3::new(3.0, 2.0 * (t - 5.0), 0.0)
            } else {
                Point3::new(3.0 + (t - 5.5), 1.0, 0.0)
            }
        };
        for i in 0..=90 {
            let t = 2.0 + 4.5 * f64::from(i) / 90.0;
            let b = composite_box(&c, Ivl::new(t, t), 0).unwrap();
            let p = exact(t);
            assert!(contains(b, p), "t = {t}: {p:?} not in {b:?}");
            // Away from the joins the box is one point's rounding: a mapping that put
            // t elsewhere on the curve could not hold it.
            let interior = [2.0, 5.0, 5.5, 6.5].iter().all(|j| (t - j).abs() > 1e-3);
            if interior {
                assert!(b.iter().all(|x| x.hi - x.lo < 1e-12), "t = {t}: {b:?}");
            }
            // The kernel's own certified box maps t through its segment mapping
            // (`fixed_segment_target_interval`); it must meet this one on every axis.
            let reference = c
                .certified_bounding_box(&k, &Extent1d::from_min_max(t, t))
                .unwrap()
                .unwrap();
            for (x, (lo, hi)) in b.iter().zip([
                (reference.min.x, reference.max.x),
                (reference.min.y, reference.max.y),
                (reference.min.z, reference.max.z),
            ]) {
                assert!(
                    x.lo <= hi + 1e-12 && lo - 1e-12 <= x.hi,
                    "t = {t}: {b:?} {reference:?}"
                );
            }
        }
        // Read forward, the reversed segment would start at (3, 1).
        let after = composite_box(&c, Ivl::new(5.0, 5.1), 0).unwrap();
        assert!(after[1].lo <= 0.0 && after[1].hi < 0.2 + 1e-12, "{after:?}");
        // A parameter before the first segment's minimum is extrapolation.
        assert!(composite_box(&c, Ivl::new(1.5, 3.0), 0).is_err());
    }

    #[test]
    fn line_polynomials_match_the_line_on_every_parameterization() {
        use crate::curve::line::BoundedLineOptions;
        let k = Kernel::default();
        let point = Vec3::new(1.0, -2.0, 0.5);
        let vector = Vec3::new(3.0, 4.0, 0.0);
        let domain = Extent1d::from_min_max(2.0, 7.0);
        let bounded = |inside_out| {
            let opts = BoundedLineOptions {
                scale: 1.5,
                inside_out,
                ..BoundedLineOptions::default()
            };
            Line::bounded(point, vector, &domain, &opts)
        };
        let mut stepped = bounded(false);
        // The NURBS interval no longer equals the STEP interval.
        stepped
            .edit_parameterization(&Extent1d::from_min_max(-1.0, 4.0))
            .unwrap();
        let mut stepped_inside_out = bounded(true);
        stepped_inside_out
            .edit_parameterization(&Extent1d::from_min_max(-1.0, 4.0))
            .unwrap();
        let lines: Vec<Curve> = vec![
            Line::from_points(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0), 3).into(),
            bounded(false).into(),
            bounded(true).into(),
            stepped.into(),
            stepped_inside_out.into(),
            Line::infinite(point, vector, 3, false).into(),
            Line::infinite(point, vector, 3, true).into(),
        ];
        for line in &lines {
            let natural = line.natural_interval();
            let (lo, hi) = if natural.length() > 1e6 {
                (-3.0, 5.0)
            } else {
                (natural.min(), natural.max())
            };
            let w = hi - lo;
            for [f0, f1] in [[0.0, 1.0], [1.0, 0.0], [0.2, 0.7], [0.9, 0.3]] {
                let range = [lo + f0 * w, lo + f1 * w];
                let cubic = polynomial(line, range).unwrap().unwrap();
                let hull = bernstein_hull(&cubic).unwrap();
                let direct = line_box_of(line, range);
                let ends = [range[0], range[1]].map(|t| line.evaluate_point(&k, t).unwrap());
                for (i, x) in hull.iter().enumerate() {
                    // The same set as the line's own box, up to rounding.
                    let slack = 1e-12 * (1.0 + x.hi.abs().max(x.lo.abs()));
                    assert!((x.lo - direct[i].lo).abs() < slack, "{line:?} {range:?}");
                    assert!((x.hi - direct[i].hi).abs() < slack, "{line:?} {range:?}");
                }
                for j in 0..=40 {
                    let s = f64::from(j) / 40.0;
                    let t = range[0] + (range[1] - range[0]) * s;
                    let p = line.evaluate_point(&k, t).unwrap();
                    assert!(contains(hull, p), "{line:?} t = {t}");
                }
                // A Hermite through the same points at the same speed coincides with the
                // line under this correspondence: the pair bound is rounding only.
                let d = ends[1] - ends[0];
                let h: Curve = HermiteCurve::new(ends[0], d, ends[1], d, 3).into();
                let scale = 1.0 + ends[0].length().max(ends[1].length());
                let bound = curves(&h, [0.0, 1.0], line, range).unwrap();
                assert!(bound < 1e-12 * scale, "{line:?} {range:?}: {bound}");
                let bound = curves(line, range, &h, [0.0, 1.0]).unwrap();
                assert!(bound < 1e-12 * scale, "{line:?} {range:?}: {bound}");
            }
        }
    }

    fn line_box_of(curve: &Curve, range: [f64; 2]) -> Box3 {
        let CurveKind::Line(l) = curve.kind() else {
            panic!("not a line");
        };
        line_box(l, checked_range(range).unwrap()).unwrap()
    }

    #[test]
    fn reversed_hermite_pairs_cover_every_parameter() {
        let h: Curve = parabola_hermite().into();
        // The same parabola stored from its other end: y = t - t^2 is symmetric, x runs
        // from 1 to 0.
        let back: Curve = hermite(
            [1.0, 0.0, 0.0],
            [-1.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [-1.0, -1.0, 0.0],
        )
        .into();
        let same = curves(&h, [0.0, 1.0], &back, [1.0, 0.0]).unwrap();
        assert!(same < 1e-14, "{same}");
        let sub = curves(&h, [0.2, 0.6], &back, [0.8, 0.4]).unwrap();
        assert!(sub < 1e-14, "{sub}");
        // Read forward the two run in opposite directions: the ends are 1 apart.
        let crossed = curves(&h, [0.0, 1.0], &back, [0.0, 1.0]).unwrap();
        assert!(crossed >= 1.0, "{crossed}");
    }

    /// A 2D parameter curve (`z` and `w` unset) through `points`.
    fn uv_spline(points: &[(f64, f64)], degree: usize, knots: Vec<f64>) -> Curve {
        let points = points
            .iter()
            .map(|&(x, y)| CPoint {
                x,
                y,
                z: NOZ,
                w: NOW,
            })
            .collect();
        BSplineCurve::from_nurb(Nurbs::new(points, degree, knots).unwrap(), 2, true).into()
    }

    /// A rational biquadratic patch over [0, 1]^2 with an inner u knot at 0.4: curved in
    /// both directions, one weight above one.
    fn patch() -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let net = (0..4)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        let (x, y) = (f64::from(i) / 3.0, f64::from(j) / 2.0);
                        let z = 0.3 * f64::from((i + j) % 3) - 0.2 * f64::from(i * j);
                        let w = if i == 1 && j == 1 { 1.5 } else { 1.0 };
                        CPoint::new(x * w, y * w, z * w, w)
                    })
                    .collect()
            })
            .collect();
        let nurb = NurbSurface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The plane z = 0 with `(u, v) -> (2u, v)` on the analytic domain [0, 1]^2.
    fn flat() -> Surface {
        use crate::geom::extent2d::Extent2d;
        use crate::math::{Point2, Vec2};
        Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(2.0, 1.0),
            &Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0)),
        ))
    }

    /// `curve` at 201 parameters of `range` and its ends lies in its enclosure over
    /// `range`, and the box at each single parameter holds that point.
    fn holds_samples(k: &Kernel, curve: &Curve, range: [f64; 2]) {
        let b = curve_box(curve, checked_range(range).unwrap()).unwrap();
        for i in 0..=200 {
            let t = range[0] + (range[1] - range[0]) * f64::from(i) / 200.0;
            let p = curve.evaluate_point(k, t).unwrap();
            assert!(contains(b, p), "{t}: {p:?} outside {b:?}");
            let at = curve_box(curve, Ivl::from(t)).unwrap();
            assert!(contains(at, p), "{t}: {p:?} outside {at:?}");
        }
    }

    #[test]
    fn iso_and_on_surface_enclosures_hold_their_evaluations() {
        use crate::curve::crv_on_surf::CrvOnSurf;
        let k = Kernel::default();
        let quadratic = || {
            uv_spline(
                &[(0.1, 0.2), (0.5, 0.9), (0.9, 0.3)],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
        };
        let mut cases: Vec<Curve> = Vec::new();
        for (param, iso) in [
            (SurfParamType::U, 0.4),
            (SurfParamType::U, 0.0),
            (SurfParamType::V, 0.7),
            (SurfParamType::V, 1.0),
        ] {
            cases.push(
                IsoCurve::from_surface(&k, patch(), param, iso, true, false)
                    .unwrap()
                    .into(),
            );
            cases.push(
                IsoCurve::from_surface(&k, flat(), param, iso, true, false)
                    .unwrap()
                    .into(),
            );
        }
        // Along an edge (u = 0), across the inner knot, and reaching past the domain on
        // both ends: the B-spline extrapolates there, the plane clamps.
        let lines = [
            ((0.0, 0.0), (0.0, 1.0)),
            ((0.2, 0.9), (0.6, 0.1)),
            ((-0.3, 0.5), (1.2, 1.4)),
        ];
        for surface in [patch(), flat()] {
            cases.push(
                CrvOnSurf::new(&k, quadratic(), surface.clone(), None, 0)
                    .unwrap()
                    .into(),
            );
            for &((u0, v0), (u1, v1)) in &lines {
                let uv = uv_spline(&[(u0, v0), (u1, v1)], 1, vec![0.0, 0.0, 1.0, 1.0]);
                cases.push(
                    CrvOnSurf::new(&k, uv, surface.clone(), None, 0)
                        .unwrap()
                        .into(),
                );
            }
        }
        for c in &cases {
            for range in [[0.0, 1.0], [0.3, 0.35], [0.5, 0.5], [0.95, 1.0]] {
                holds_samples(&k, c, range);
            }
        }
    }

    #[test]
    fn a_tangent_field_lies_in_the_box_of_its_thales_spheres() {
        use crate::curve::tangent_field::{TangentDirType, TangentFieldCurve};
        let k = Kernel::default();
        let uv = uv_spline(
            &[(0.1, 0.2), (0.5, 0.9), (0.9, 0.3)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let (s, e) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.2, 1.0, 0.5));
        let field: Curve =
            TangentFieldCurve::new(&k, uv, patch(), TangentDirType::Interpolate, s, e, None)
                .unwrap()
                .into();
        for range in [[0.0, 1.0], [0.2, 0.3], [0.0, 1e-9], [1.0 - 1e-9, 1.0]] {
            holds_samples(&k, &field, range);
        }
        // Within 1e-8 of an end the field is that end's stored tangent, exactly.
        let start = curve_box(&field, Ivl::new(0.0, 1e-9)).unwrap();
        assert_eq!(start, point_box(s).unwrap());
        let end = curve_box(&field, Ivl::new(1.0 - 1e-9, 1.0)).unwrap();
        assert_eq!(end, point_box(e).unwrap());
    }

    #[test]
    fn on_surface_pairs_are_bounded_by_their_mean_value_form() {
        use crate::curve::crv_on_surf::CrvOnSurf;
        let k = Kernel::default();
        // On `flat`, the parameter line (0, 0.25) -> (0.5, 0.25) is the segment
        // (0, 0.25, 0) -> (1, 0.25, 0): exactly the line below, at every parameter.
        let uv = uv_spline(&[(0.0, 0.25), (0.5, 0.25)], 1, vec![0.0, 0.0, 1.0, 1.0]);
        let on: Curve = CrvOnSurf::new(&k, uv, flat(), None, 0).unwrap().into();
        let iso: Curve = IsoCurve::from_surface(&k, flat(), SurfParamType::V, 0.25, true, false)
            .unwrap()
            .into();
        let line = |z: f64| -> Curve {
            Line::from_points(Vec3::new(0.0, 0.25, z), Vec3::new(1.0, 0.25, z), 3).into()
        };
        let reversed: Curve =
            Line::from_points(Vec3::new(1.0, 0.25, 0.0), Vec3::new(0.0, 0.25, 0.0), 3).into();
        let span = |c: &Curve| [c.natural_interval().min(), c.natural_interval().max()];
        let (l0, back) = (span(&line(0.0)), span(&reversed));
        // Equal curves differ by rounding only: each midpoint box is a few ulps of 1 wide
        // (|x| <= 1) and the derivative term is the rounding of equal rates (a few ulps)
        // times a cell's half-width; 1e-14 is above both by two orders.
        let gap = curves(&on, [0.0, 1.0], &line(0.0), l0).unwrap();
        assert!(gap < 1e-14, "{gap}");
        let gap = curves(&iso, [0.0, 0.5], &line(0.0), l0).unwrap();
        assert!(gap < 1e-14, "{gap}");
        let gap = curves(&on, [0.0, 1.0], &reversed, [back[1], back[0]]).unwrap();
        assert!(gap < 1e-14, "{gap}");
        // Lifted by 1/2 the gap is exactly 1/2: the bound holds it and adds rounding only.
        let lifted = curves(&on, [0.0, 1.0], &line(0.5), l0).unwrap();
        assert!((0.5..0.5 + 1e-14).contains(&lifted), "{lifted}");
        // Read against the line run the other way, the ends are 1 apart.
        let crossed = curves(&on, [0.0, 1.0], &reversed, back).unwrap();
        assert!(crossed >= 1.0, "{crossed}");
    }

    /// A bilinear surface over `u_knots` (degree 1 in v over [0, 1]) whose rows step in
    /// z, so every u knot of multiplicity two is a jump.
    fn stepped(u_knots: Vec<f64>, degree: usize) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let rows = u32::try_from(u_knots.len() - degree - 1).unwrap();
        let net = (0..rows)
            .map(|i| {
                let x = f64::from(i) / f64::from(rows - 1);
                let z = if 2 * i < rows { 0.0 } else { 0.5 };
                vec![
                    CPoint::new(x, 0.0, z, NOW),
                    CPoint::new(x, 1.0, z + 0.1, NOW),
                ]
            })
            .collect();
        let nurb = NurbSurface::new(net, degree, 1, u_knots, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    #[test]
    fn unclamped_ends_are_held_or_refused() {
        let k = Kernel::default();
        // A quadratic parameter curve on unclamped knots.
        let uv = uv_spline(
            &[(0.1, 0.2), (0.5, 0.9), (0.9, 0.3), (0.6, 0.1)],
            2,
            vec![0.0, 0.1, 0.2, 0.5, 0.8, 0.9, 1.0],
        );
        // At U[2] the quadratic basis weights are 3/4 and 1/4 on P0,P1;
        // at U[4] they are 1/4 and 3/4 on P2,P3. Both natural ends are valid.
        let expected = [Vec3::new(0.2, 0.375, 0.0), Vec3::new(0.675, 0.15, 0.0)];
        for (t, expected) in [0.2, 0.8].into_iter().zip(expected) {
            let point = uv.evaluate_point(&k, t).unwrap();
            assert!((point - expected).length() < 1e-12, "{t}: {point:?}");
            let end = curve_box(&uv, Ivl::from(t)).unwrap();
            assert!(contains(end, point), "{t}: {point:?} outside {end:?}");
        }
        // The conservative endpoint enclosure still holds the stored end control point.
        let end = curve_box(&uv, Ivl::from(0.2)).unwrap();
        assert!(contains(end, Vec3::new(0.1, 0.2, 0.0)), "{end:?}");
        for range in [[0.21, 0.79], [0.3, 0.6]] {
            holds_samples(&k, &uv, range);
        }
        let on: Curve = CrvOnSurf::new(&k, uv, flat(), None, 0).unwrap().into();
        for range in [[0.21, 0.79], [0.3, 0.6]] {
            holds_samples(&k, &on, range);
        }
        // Its mean-value rate would be the end piece's: refused on an unclamped end.
        let uv = uv_spline(
            &[(0.1, 0.2), (0.5, 0.9), (0.9, 0.3), (0.6, 0.1)],
            2,
            vec![0.0, 0.1, 0.2, 0.5, 0.8, 0.9, 1.0],
        );
        assert!(curve_rate(&uv, Ivl::new(0.2, 0.5), 0).unwrap().is_none());
        assert!(curve_rate(&uv, Ivl::new(0.3, 0.6), 0).unwrap().is_some());
        // An iso curve reaching an unclamped surface end is refused; inside it is held.
        let surface = stepped(vec![0.0, 0.1, 0.2, 0.5, 0.8, 0.9, 1.0], 2);
        let iso: Curve = IsoCurve::from_surface(&k, surface, SurfParamType::V, 0.5, true, false)
            .unwrap()
            .into();
        assert!(curve_box(&iso, Ivl::new(0.2, 0.5)).is_err());
        assert!(curve_box(&iso, Ivl::new(0.6, 0.8)).is_err());
        holds_samples(&k, &iso, [0.3, 0.6]);
    }

    #[test]
    fn a_jump_at_a_range_end_holds_the_piece_after_it() {
        let k = Kernel::default();
        // The evaluation takes the piece right of a jump on it: z = 0.5 at u = 0.5,
        // while the left piece ends at z = 0.
        let surface = stepped(vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0], 1);
        let iso: Curve = IsoCurve::from_surface(&k, surface, SurfParamType::V, 0.5, true, false)
            .unwrap()
            .into();
        holds_samples(&k, &iso, [0.2, 0.5]);
        holds_samples(&k, &iso, [0.2, 0.45]);
        holds_samples(&k, &iso, [0.5, 0.8]);
        let uv = uv_spline(
            &[(0.1, 0.1), (0.3, 0.3), (0.7, 0.2), (0.9, 0.9)],
            1,
            vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
        );
        assert!(curve_rate(&uv, Ivl::new(0.2, 0.5), 0).unwrap().is_none());
        assert!(curve_rate(&uv, Ivl::new(0.2, 0.45), 0).unwrap().is_some());
    }

    #[test]
    fn a_short_tangent_field_holds_both_stored_tangents() {
        use crate::curve::tangent_field::{TangentDirType, TangentFieldCurve};
        let k = Kernel::default();
        // Shorter than its two end zones: `s` below 1e-8 + EFF_ZERO, `e` from there.
        let uv = uv_spline(&[(0.1, 0.2), (0.9, 0.3)], 1, vec![0.0, 0.0, 1e-8, 1e-8]);
        let (s, e) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.2, 1.0, 0.5));
        let field: Curve =
            TangentFieldCurve::new(&k, uv, patch(), TangentDirType::Interpolate, s, e, None)
                .unwrap()
                .into();
        let b = curve_box(&field, Ivl::new(0.5e-8, 1.5e-8)).unwrap();
        assert!(contains(b, s) && contains(b, e), "{b:?}");
        for t in [0.5e-8, 1e-8, 1.5e-8] {
            assert!(contains(b, field.evaluate_point(&k, t).unwrap()), "{t}");
        }
    }

    #[test]
    fn nested_surface_curves_are_not_split() {
        use core::cell::Cell;
        let calls = Cell::new(0_usize);
        let refuse = |_| {
            calls.set(calls.get() + 1);
            Ok(None)
        };
        assert!(split_surface_box(Ivl::new(0.0, 1.0), 0, refuse).is_err());
        // The first box splits depth-first down one side, SURFACE_SPLITS deep.
        assert_eq!(calls.get(), SURFACE_SPLITS + 1);
        calls.set(0);
        assert!(split_surface_box(Ivl::new(0.0, 1.0), 1, refuse).is_err());
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn surface_curve_nesting_is_refused_past_the_geometry_limit() {
        use crate::curve::crv_on_surf::CrvOnSurf;
        let k = Kernel::default();
        let uv = uv_spline(&[(0.1, 0.2), (0.9, 0.3)], 1, vec![0.0, 0.0, 1.0, 1.0]);
        let c: Curve = CrvOnSurf::new(&k, uv, flat(), None, 0).unwrap().into();
        let t = Ivl::new(0.0, 1.0);
        // One level below the limit still reaches the parameter curve; at it, refused.
        assert!(curve_box_at(&c, t, MAX_GEOMETRY_NESTING - 1).is_ok());
        assert!(curve_box_at(&c, t, MAX_GEOMETRY_NESTING).is_err());
        assert!(curve_rate(&c, t, MAX_GEOMETRY_NESTING).is_err());
    }
    #[test]
    fn tight_bounds_for_tiny_far_rational_subspans_and_spline_vs_line() {
        use crate::curve::line::Line;
        let origin_shift = Vec3::new(110.0, 117.0, 107.0);
        // Quarter-arc rational spline shifted far from origin, evaluated over a tiny sub-span.
        let r = 0.0005;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let p0 = origin_shift + Vec3::new(r, 0.0, 0.0);
        let p1 = origin_shift + Vec3::new(r, r, 0.0);
        let p2 = origin_shift + Vec3::new(0.0, r, 0.0);
        let arc = spline(
            vec![
                CPoint {
                    x: p0.x,
                    y: p0.y,
                    z: p0.z,
                    w: 1.0,
                },
                CPoint {
                    x: p1.x * w,
                    y: p1.y * w,
                    z: p1.z * w,
                    w,
                },
                CPoint {
                    x: p2.x,
                    y: p2.y,
                    z: p2.z,
                    w: 1.0,
                },
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let d = curve_to_point(&arc, &Extent1d::from_min_max(0.2, 0.4), p0).unwrap();
        // C(0.4) is about 3.05e-4 from p0. The previous enclosure reached about 7.07e-4.
        assert!(d < 5.0e-4, "expected tight arc-to-point bound, got {d}");
        assert!(
            d >= 3.0e-4,
            "bound must cover C(0.4), about 3.05e-4 from p0, got {d}"
        );
        // Spline over [3.0, 3.035] vs coincident line over [0.0, 1.0] far from origin.
        let q0 = origin_shift + Vec3::new(0.0, 0.0, 0.0);
        let q1 = origin_shift + Vec3::new(0.5, 0.25, 0.0);
        let seg = spline(
            vec![
                CPoint::from_point(q0),
                CPoint::from_point((q0 + q1) * 0.5),
                CPoint::from_point(q1),
            ],
            2,
            vec![3.0, 3.0, 3.0, 3.035, 3.035, 3.035],
        );
        let line: Curve = Line::from_points(q0, q1, 3).into();
        let gap = curves(&seg, [3.0, 3.035], &line, [0.0, 1.0]).unwrap();
        assert!(
            gap < 1.0e-9,
            "expected tight spline-vs-line bound, got {gap}"
        );
    }

    #[test]
    fn tiny_arc_far_from_origin_stays_tight_to_chord_midpoint() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::eval::vec::VecExt;
        let k = Kernel::default();
        let circle: Curve = Ellipse::new_circle(
            &k,
            Point3::new(125.0, 110.0, 125.0),
            Vec3::new(0.77, 0.0, -0.63).normalized().unwrap(),
            Vec3::new(-0.63, 0.0, -0.77).normalized().unwrap(),
            Extent1d::from_min_max(0.0, 360.0),
            25.0,
            &EllipseOptions::default(),
        )
        .unwrap()
        .into();
        let ivl = Extent1d::from_min_max(0.99953, 0.999543);
        let p0 = circle.evaluate_point(&k, ivl.min()).unwrap();
        let p1 = circle.evaluate_point(&k, ivl.max()).unwrap();
        let mid = Point3::new(
            0.5 * (p0.x + p1.x),
            0.5 * (p0.y + p1.y),
            0.5 * (p0.z + p1.z),
        );
        let chord = p0.distance(p1);
        let bound = curve_to_point(&circle, &ivl, mid).unwrap();
        assert!(
            bound.is_finite() && bound <= 0.75 * chord,
            "bound {bound:e} vs chord {chord:e}"
        );
        // the arc reaches both ends of the interval, so an enclosure covers the farther one; the
        // allowance is a few rounding steps of coordinates near 125 mm
        let reach = p0.distance(mid).max(p1.distance(mid));
        assert!(
            bound >= reach - 1e-12,
            "bound {bound:e} does not reach the arc's ends, {reach:e} from the chord's midpoint"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
