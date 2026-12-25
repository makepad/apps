
    use super::*;
    use crate::geom::vector3d::Vec3;

    /// The fillet's rational patch of #17356 (its base surface, in world coordinates): a line from
    /// M along +x crosses it twice, at t 43.03 and 54.118; both roots must come back.
    #[test]
    fn line_crossing_a_rational_patch_twice_gets_both_roots() {
        use crate::nurbs::math::CPoint;
        let k = Kernel::default();
        let pw: Vec<Vec<CPoint>> = vec![
            vec![
                CPoint {
                    x: -11.24302824013088,
                    y: -48.32938874083239,
                    z: 99.99999999999999,
                    w: 1.0,
                },
                CPoint {
                    x: -7.038022322008203,
                    y: -33.09317890610005,
                    z: 70.71067811865476,
                    w: std::f64::consts::FRAC_1_SQRT_2,
                },
                CPoint {
                    x: -9.953266620068586,
                    y: -46.800822431045916,
                    z: 98.0,
                    w: 1.0,
                },
            ],
            vec![
                CPoint {
                    x: -0.4328218299403017,
                    y: -51.18014615854607,
                    z: 89.1542142332857,
                    w: 0.8915421423328571,
                },
                CPoint {
                    x: 0.017472338200014002,
                    y: -34.81311766152826,
                    z: 63.04154945571454,
                    w: 0.6304154945571454,
                },
                CPoint {
                    x: 0.024709617648828525,
                    y: -49.233183145423595,
                    z: 87.37112994862,
                    w: 0.8915421423328571,
                },
            ],
            vec![
                CPoint {
                    x: 13.188958041108734,
                    y: -54.07084452370621,
                    z: 99.99999999999996,
                    w: 1.0,
                },
                CPoint {
                    x: 8.990872307607335,
                    y: -36.85992912873532,
                    z: 70.71067811865474,
                    w: std::f64::consts::FRAC_1_SQRT_2,
                },
                CPoint {
                    x: 12.715013554982978,
                    y: -52.12781168196859,
                    z: 97.99999999999997,
                    w: 1.0,
                },
            ],
            vec![
                CPoint {
                    x: 23.94984564415679,
                    y: -45.23272697027765,
                    z: 89.15421423328566,
                    w: 0.8915421423328571,
                },
                CPoint {
                    x: 16.014010778930786,
                    y: -30.911242701811666,
                    z: 63.0415494557145,
                    w: 0.6304154945571454,
                },
                CPoint {
                    x: 22.64723123155285,
                    y: -43.71509865870842,
                    z: 87.37112994861995,
                    w: 0.8915421423328571,
                },
            ],
            vec![
                CPoint {
                    x: 32.23332295116151,
                    y: -37.72463905191165,
                    z: 99.99999999999991,
                    w: 1.0,
                },
                CPoint {
                    x: 21.485153980709832,
                    y: -26.135806984698732,
                    z: 70.71067811865471,
                    w: std::f64::consts::FRAC_1_SQRT_2,
                },
                CPoint {
                    x: 30.38459614919413,
                    y: -36.96161270132641,
                    z: 97.99999999999993,
                    w: 1.0,
                },
            ],
        ];
        let u = [
            0.26715715734254886,
            0.26715715734254886,
            0.26715715734254886,
            0.5,
            0.5,
            0.7328428426574513,
            0.7328428426574513,
            0.7328428426574513,
        ];
        let v = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let s = Surface::from(BSplineSurface::from_data(4, 2, 2, 2, 7, 5, &pw, &u, &v).unwrap());
        let uv = s.natural_uv_domain_with_nurb(&k).unwrap();
        let m = Point3::new(-41.95180172423388, -52.769215120747496, 99.32524009643143);
        let roots = s
            .base_global_line_intersect::<NoObject>(
                &k,
                NoObject,
                &uv,
                m,
                Vec3::new(1.0, 0.0, 0.0),
                None,
                false,
                1e-7,
            )
            .unwrap();
        let mut ts: Vec<f64> = roots
            .as_slice()
            .iter()
            .map(|sol| sol.start.param(0).unwrap())
            .collect();
        ts.sort_by(f64::total_cmp);
        assert_eq!(ts.len(), 2, "both roots: {ts:?}");
        assert!(
            (ts[0] - 43.0325171).abs() < 1e-6 && (ts[1] - 54.118237439).abs() < 1e-6,
            "{ts:?}"
        );
    }

    fn bilinear() -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(2.0, 3.0, 1.0),
            )
            .unwrap(),
        )
    }

    /// A triangle (the edge u = 0 collapsed to its corner) a billion units from the
    /// origin, `o + (2u, 3uv, uv)`, and a test point 1 above its plane over the point
    /// at (0.1, 0.2).
    fn far_pole_triangle() -> (Surface, Point3) {
        let o = Vec3::new(1e9, -2e9, 3e9);
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                o,
                o + Vec3::new(2.0, 0.0, 0.0),
                o,
                o + Vec3::new(2.0, 3.0, 1.0),
            )
            .unwrap(),
        );
        // (the plane's unit normal: (2, 0, 0) x (2, 3, 1) = (0, -2, 6))
        let n = Vec3::new(0.0, -1.0, 3.0) / 10.0_f64.sqrt();
        (s, o + Vec3::new(0.2, 0.06, 0.02) + n)
    }

    /// A line solve's point solution `[t, u, v]` at distance `value`.
    fn line_point(value: f64, tuv: [f64; 3], contact: Contact) -> Solution<NoObject> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::SingleValue;
        s.num_variables = 3;
        s.start.solution_value = value;
        s.start.parameters[..3].copy_from_slice(&tuv);
        s.contact = contact;
        s
    }

    /// The line solve's removal of repeated solutions keeps the closer of two, with
    /// the merged contact of both; a solution it does not merge keeps its own.
    #[test]
    fn a_repeated_line_solution_merges_its_contact_into_the_kept_one() {
        for (a, b, want) in [
            (Contact::Crossing, Contact::Touching, Contact::Undecided),
            (Contact::Touching, Contact::Touching, Contact::Touching),
            (Contact::Unclassified, Contact::Crossing, Contact::Undecided),
            (
                Contact::Unclassified,
                Contact::Unclassified,
                Contact::Unclassified,
            ),
            (Contact::Crossing, Contact::Undecided, Contact::Undecided),
        ] {
            let mut sols = SolutionArray::new();
            sols.add(&line_point(2e-9, [0.5, 0.2, 0.3], a));
            sols.add(&line_point(1e-9, [0.5 + 1e-6, 0.2, 0.3 - 1e-6], b));
            sols.add(&line_point(1e-9, [0.7, 0.2, 0.3], Contact::Crossing));
            remove_repeated_solutions(&mut sols, &[1e-4; 3]).unwrap();
            let got: Vec<_> = sols
                .as_slice()
                .iter()
                .map(|s| (s.start.parameters[0], s.start.solution_value, s.contact))
                .collect();
            assert_eq!(
                got,
                [(0.5 + 1e-6, 1e-9, want), (0.7, 1e-9, Contact::Crossing)],
                "{a:?} {b:?}"
            );
        }
        // two crossings are one contact where one lies in the other's unique box: merged as
        // before, the one kept a crossing with its box; with unique boxes apart, or one with
        // none, the one kept is undecided and keeps no box (it carries no root)
        for (second, want) in [
            (Some([[0.21, 0.3], [0.2, 0.4]]), Contact::Undecided),
            (None, Contact::Undecided),
            (Some([[0.1, 0.3], [0.2, 0.4]]), Contact::Crossing),
        ] {
            let mut sols = SolutionArray::new();
            let mut a = line_point(2e-9, [0.5, 0.2, 0.3], Contact::Crossing);
            a.unique = Some([[0.1, 0.2], [0.2, 0.4]]);
            let mut b = line_point(1e-9, [0.5 + 1e-6, 0.2 + 1e-6, 0.3], Contact::Crossing);
            b.unique = second;
            sols.add(&a);
            sols.add(&b);
            remove_repeated_solutions(&mut sols, &[1e-4; 3]).unwrap();
            assert_eq!(sols.len(), 1, "{second:?}");
            assert_eq!(sols.as_slice()[0].contact, want, "{second:?}");
            let boxed = if want == Contact::Crossing {
                second
            } else {
                None
            };
            assert_eq!(sols.as_slice()[0].unique, boxed, "{second:?}");
        }
        // a point of a seam pair (a shared contact id) merged with a third point: the one
        // kept loses the id and is undecided, even where one lies in the other's unique box
        // (it is not shown the seam point any more); its twin keeps its crossing and the id,
        // counted once
        let id = core::num::NonZeroU32::new(1).map(crate::geom::solution_array::ContactId);
        let mut sols = SolutionArray::new();
        let mut p = line_point(2e-9, [0.5, 0.2, 0.3], Contact::Crossing);
        p.shared_contact = id;
        let mut r = line_point(1e-9, [0.5 + 1e-6, 0.2 + 1e-6, 0.3], Contact::Crossing);
        r.unique = Some([[0.1, 0.3], [0.2, 0.4]]);
        let mut q = line_point(1e-9, [0.5, 0.9, 0.3], Contact::Crossing);
        q.shared_contact = id;
        for s in [p, r, q] {
            sols.add(&s);
        }
        remove_repeated_solutions(&mut sols, &[1e-4; 3]).unwrap();
        let got: Vec<_> = sols
            .as_slice()
            .iter()
            .map(|s| (s.contact, s.shared_contact))
            .collect();
        assert_eq!(got, [(Contact::Undecided, None), (Contact::Crossing, id)]);
    }

    /// The join across a coincident stretch: a range built from two points, or extended by
    /// a range, is unclassified when both were and undecided once either was typed; a point
    /// too close for a range is absorbed, and the point kept takes the merged contact of
    /// both (a range absorbing it, their absorbed contact).
    #[test]
    fn a_range_joined_from_points_is_unclassified() {
        let unit = Extent1d::from_min_max(0.0, 1.0);
        for (contact, want) in [
            (Contact::Crossing, Contact::Undecided),
            (Contact::Unclassified, Contact::Unclassified),
        ] {
            let last = line_point(0.0, [0.2, 0.1, 0.1], contact);
            let curr = line_point(0.0, [0.6, 0.5, 0.1], contact);
            let joined = join_across_coincidence(last, &curr, Some(&unit)).unwrap();
            assert_eq!(joined.solution_type, SolutionType::RangeOfValues);
            assert_eq!(
                (joined.start.parameters[0], joined.end.parameters[0]),
                (0.2, 0.6)
            );
            assert_eq!(joined.contact, want);

            // (a range extended by another range is a stretch too)
            let mut extended = curr;
            extended.solution_type = SolutionType::RangeOfValues;
            extended.end.parameters[0] = 0.9;
            let joined = join_across_coincidence(last, &extended, Some(&unit)).unwrap();
            assert_eq!((joined.end.parameters[0], joined.contact), (0.9, want));
        }

        // a point closer than the shortest range: the point kept stands for both
        for (a, b, want) in [
            (Contact::Crossing, Contact::Touching, Contact::Undecided),
            (Contact::Unclassified, Contact::Touching, Contact::Undecided),
            (Contact::Touching, Contact::Touching, Contact::Touching),
        ] {
            let last = line_point(0.0, [0.2, 0.1, 0.1], a);
            let near = line_point(0.0, [0.2 + EFF_ZERO, 0.1, 0.1], b);
            let kept = join_across_coincidence(last, &near, Some(&unit)).unwrap();
            assert_eq!(kept.solution_type, SolutionType::SingleValue);
            assert_eq!(kept.contact, want, "{a:?} {b:?}");
            // the same with a unique box on either point: the point kept is no crossing, so
            // it keeps no box
            for (boxed_last, boxed_near) in [(true, false), (false, true), (true, true)] {
                let mut last = last;
                let mut near = near;
                if boxed_last {
                    last.unique = Some([[0.15, 0.25], [0.05, 0.15]]);
                }
                if boxed_near {
                    near.unique = Some([[0.15, 0.25], [0.05, 0.15]]);
                }
                let kept = join_across_coincidence(last, &near, Some(&unit)).unwrap();
                assert_eq!((kept.contact, kept.unique), (want, None), "{a:?} {b:?}");
            }
        }
        // a limit root mark on either input is kept by the range two points make (the second
        // past the shortest range), by a range extended by a range, and by a point that
        // absorbs another; none on either leaves none
        let range_from = |mut s: Solution<NoObject>, end: f64| {
            s.solution_type = SolutionType::RangeOfValues;
            s.end.parameters[0] = end;
            s
        };
        for (on_last, on_curr) in [(false, true), (true, false), (true, true), (false, false)] {
            let mut last = line_point(0.0, [0.2, 0.1, 0.1], Contact::Crossing);
            last.limit_root = on_last;
            let mut far = line_point(0.0, [0.6, 0.5, 0.1], Contact::Crossing);
            far.limit_root = on_curr;
            let mut near = line_point(0.0, [0.2 + EFF_ZERO, 0.1, 0.1], Contact::Crossing);
            near.limit_root = on_curr;
            let want = on_last || on_curr;
            for curr in [far, range_from(far, 0.9), near] {
                let joined = join_across_coincidence(last, &curr, Some(&unit)).unwrap();
                assert_eq!(joined.limit_root, want, "{on_last} {on_curr} {curr:?}");
            }
            let joined = join_across_coincidence(range_from(last, 0.3), &far, Some(&unit)).unwrap();
            assert_eq!(joined.solution_type, SolutionType::RangeOfValues);
            assert_eq!(joined.limit_root, want);
        }

        // a shared contact id is lost by a range and by a point that absorbs another
        let id = core::num::NonZeroU32::new(1).map(crate::geom::solution_array::ContactId);
        let mut last = line_point(0.0, [0.2, 0.1, 0.1], Contact::Crossing);
        last.shared_contact = id;
        let far = line_point(0.0, [0.6, 0.5, 0.1], Contact::Crossing);
        let near = line_point(0.0, [0.2 + EFF_ZERO, 0.1, 0.1], Contact::Crossing);
        for curr in [far, near] {
            let joined = join_across_coincidence(last, &curr, Some(&unit)).unwrap();
            assert_eq!(joined.shared_contact, None);
        }
    }

    /// WR-57 (#17856): a guess that is the closest point, on a net far from the
    /// origin, is its own answer, never refused as farther than itself. The search
    /// drops onto the guess's iso curve, so the answer and the guess are the same
    /// point evaluated twice, apart by the evaluations' rounding (ulps of `4.8e-7`
    /// at `3e9`), far above the ulps of their distance (`2.2e-16` at 1): here the
    /// answer's computed distance exceeds the guess's by about 2.4e9 of those ulps, so
    /// an allowance in ulps of the distance (16 before #17856 r1) refuses it, and only a
    /// bound scaled by the net's magnitude tells it from a farther point.
    #[test]
    fn invert_near_singularity_keeps_the_guess_own_point_on_a_far_net() {
        let k = Kernel::default();
        let (s, test) = far_pole_triangle();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let guess = Point2::new(0.1, 0.2);
        let e = point_rounding(&k, &s, guess).unwrap().unwrap();
        // (the bound grows with the net, not with the point's distance)
        assert!(e > 1e-8 && e < 1e-4, "{e:e}");
        let inv = s
            .invert_point_near_singularity(&k, test, &dom, guess, 1e-9)
            .expect("the guess's own point is not farther than itself");
        let at_guess = s.evaluate_point(&k, guess).unwrap();
        let found = s.evaluate_point(&k, inv.uv).unwrap();
        // (a few ulps of the coordinates, 4.8e-7 each at 3e9)
        assert!(found.distance(at_guess) <= 1e-5, "{inv:?}");
        let (f, g) = (found.distance(test), at_guess.distance(test));
        assert!(f > g + 16.0 * f64::EPSILON * g, "{f} {g}");
        assert!(f - g < e, "{f} {g} {e:e}");
        assert_eq!(inv.reason, TerminationReason::FoundAnswerConverged);
    }

    /// WR-57 (#17856 r2): goldens `surface_p8` gen0158's inversion. The degree (2, 1)
    /// surface's boundary `u = u_min` is collapsed (its control row is one point), but
    /// the guess `(0.4125, 0.9012)` lies far from it; the drop at the search's
    /// degenerate parameter lands at `u = 0.1249`, 9.1456 from the test point, against
    /// the guess's 2.2566. That answer is proven farther than the guess, so it is
    /// refused (`SM_ERR`); upstream (and this test with the refusal removed) answers it.
    #[test]
    fn invert_near_singularity_refuses_a_drop_farther_than_its_guess() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let k = Kernel::default();
        let rows: [[[f64; 3]; 2]; 6] = [
            [
                [-35.483050698468425, 17.741525349234212, 7.818788891325907],
                [-35.483050698468425, 17.741525349234212, 7.818788891325907],
            ],
            [
                [32.507621345817455, -4.046571938157584, 17.969583229361014],
                [35.81919849788494, 36.638534977766746, -4.400698408821642],
            ],
            [
                [65.75281164802853, -0.6945300360676128, 20.89004839445563],
                [77.05678784270278, 28.750838858371857, -3.0921440790612267],
            ],
            [
                [106.41857367023484, 5.906525165692014, 19.556106044942442],
                [101.46836131428677, 35.546300480416825, -11.126939017671038],
            ],
            [
                [141.24074159750157, 4.0381312349654355, 16.113810566398357],
                [136.96967186601904, 37.93876060737041, -2.5870594151057227],
            ],
            [
                [172.53549211004483, -4.669618867331914, -19.96803802632554],
                [184.19656544797408, 37.01336146994187, -0.15366479946000275],
            ],
        ];
        let net = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let (u0, u1) = (-1.130128346952732, 1.8419707993298213);
        let u = vec![
            u0,
            u0,
            u0,
            -0.05690903781019041,
            0.3585174179267241,
            1.3801017560592084,
            u1,
            u1,
            u1,
        ];
        let nl = NlSurface::new(net, 2, 1, u, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let mut b = BSplineSurface::from_nurb(nl, false);
        b.set_b_spline_surface_form(BSplineSurfaceForm::from_code(11).unwrap());
        let s = Surface::from(b);
        let dom = Extent2d::from_bounds(u0, 0.0, u1, 1.0);
        let test = Point3::new(83.53257797923465, 27.43436202346898, -2.523781785556575);
        let guess = Point2::new(0.4125072351599867, 0.901196840920948);
        let at_guess = s.evaluate_point(&k, guess).unwrap().distance(test);
        assert!((at_guess - 2.2566).abs() < 1e-3, "{at_guess}");
        let r = s.invert_point_near_singularity(&k, test, &dom, guess, 1e-6);
        let e = r.expect_err("an answer farther than the guess is refused");
        assert!(
            e.to_string()
                .contains("farther from the test point than the guess"),
            "{e}"
        );
    }

    /// WR-57 (#17856 r2, goldens `surface_point_solve_p3` `matrix_0105`'s rule): a
    /// maximize stepping into a pole keeps its guess where every drop is proven nearer
    /// the test point than the guess, and reports it unable to converge. The triangle
    /// `(2u, 3uv, uv)` collapses `u = 0` to the origin; the guess `(1e-3, 0.5)` is
    /// `1.27` from the test point, `0.1` above the triangle's point at `(0.5, 0.5)`,
    /// and the one drop (onto the iso curve `v = 0.5`, the tangent leaving the pole
    /// toward the point) is about `0.1` away. A closest-point inversion answers that
    /// drop, converged; the maximize keeps the guess (it fails with that rule removed,
    /// answering the drop), and neither is shown to be a maximum.
    #[test]
    fn invert_near_singularity_maximize_keeps_a_guess_farther_than_its_drops() {
        let k = Kernel::default();
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 3.0, 1.0),
            )
            .unwrap(),
        );
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let n = Vec3::new(0.0, -1.0, 3.0) / 10.0_f64.sqrt();
        let test = s.evaluate_point(&k, Point2::new(0.5, 0.5)).unwrap() + n * 0.1;
        let guess = Point2::new(1e-3, 0.5);
        let at_guess = s.evaluate_point(&k, guess).unwrap().distance(test);
        assert!(at_guess > 1.2, "{at_guess}");

        let nearest = s
            .invert_point_near_singularity(&k, test, &dom, guess, 1e-9)
            .unwrap();
        let drop = s.evaluate_point(&k, nearest.uv).unwrap().distance(test);
        assert!(drop < 0.11, "{nearest:?} {drop}");
        assert_eq!(nearest.reason, TerminationReason::FoundAnswerConverged);

        let farthest = s
            .invert_point_near_singularity_for(&k, test, &dom, guess, 1e-9, true)
            .unwrap();
        assert_eq!(farthest.uv, guess, "{farthest:?}");
        assert_eq!(farthest.reason, TerminationReason::UnableToConverge);
    }

    /// WR-57 (#17856): a distance that is not a number is never compared; the
    /// inversion refuses it.
    #[test]
    fn invert_near_singularity_refuses_a_distance_that_is_not_a_number() {
        let k = Kernel::default();
        let (s, _) = far_pole_triangle();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let test = Point3::new(f64::NAN, 0.0, 0.0);
        let r = s.invert_point_near_singularity(&k, test, &dom, Point2::new(0.1, 0.2), 1e-9);
        assert!(r.is_err(), "{r:?}");
    }

    /// The point rounding is bounded only for a net's own evaluation, and grows past
    /// the knots by the basis's extrapolation: `(1 + 2 * 0.5)^1` per linear direction.
    #[test]
    fn point_rounding_scales_with_the_net_and_its_extrapolation() {
        let k = Kernel::default();
        let (s, _) = far_pole_triangle();
        let inside = point_rounding(&k, &s, Point2::new(0.5, 0.5))
            .unwrap()
            .unwrap();
        let past = point_rounding(&k, &s, Point2::new(1.5, 0.5))
            .unwrap()
            .unwrap();
        assert!(
            past > 1.9 * inside && past < 2.1 * inside,
            "{inside:e} {past:e}"
        );
        let small = point_rounding(&k, &bilinear(), Point2::new(0.5, 0.5))
            .unwrap()
            .unwrap();
        assert!(inside > 1e8 * small, "{inside:e} {small:e}");
        assert_eq!(
            point_rounding(&k, &s, Point2::new(f64::NAN, 0.5)).unwrap(),
            None
        );
    }

    #[test]
    fn same_surface_is_coincident() {
        let k = Kernel::default();
        let s = bilinear();
        let c = s.base_coincidence_check(&k, &s, 1e-6, true).unwrap();
        assert!(c.are_coincident);
        assert_eq!(c.max_distance, 0.0);
    }

    #[test]
    fn disjoint_boxes_are_not_coincident() {
        let k = Kernel::default();
        let a = bilinear();
        let b = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(10.0, 10.0, 10.0),
                Vec3::new(12.0, 10.0, 10.0),
                Vec3::new(10.0, 13.0, 10.0),
                Vec3::new(12.0, 13.0, 11.0),
            )
            .unwrap(),
        );
        let c = a.base_coincidence_check(&k, &b, 1e-6, true).unwrap();
        assert!(!c.are_coincident);
        assert_eq!(c.max_distance, BIG_DOUBLE);
    }

    /// #19957: the end faces of a thickened twisted strip and of its copy turned a quarter
    /// turn about z. Bilinear patches are exact saddles: the strip along x is z = -xy/100
    /// (|x| <= 50, |y| <= 1), the turned one along y is z = xy/100 (|x| <= 1, |y| <= 50).
    /// They meet along the axes only, where they cross, and part by 2|xy|/100, 0.02 at the
    /// corners of their common square. Their boundaries do not meet within the tolerance
    /// (at (1, -1) they are 0.02 apart), so the overlap check drops the middle of each onto
    /// the other: the middle of the second is the origin, on the first, with the same
    /// normal z. Both have zero normal curvature along x and along y, the first surface's
    /// parameter directions; along the diagonal theirs are -1/100 and 1/100 (z = c x y has
    /// curvature c there), so their shapes differ and they are not coincident.
    fn quarter_turned_saddles() -> (Surface, Surface) {
        let saddle = |c: [[f64; 3]; 4]| {
            let [p00, p10, p01, p11] = c.map(|[x, y, z]| Vec3::new(x, y, z));
            Surface::from(BSplineSurface::create_bilinear_surface(p00, p10, p01, p11).unwrap())
        };
        let along_x = saddle([
            [-50.0, -1.0, -0.5],
            [50.0, -1.0, 0.5],
            [-50.0, 1.0, 0.5],
            [50.0, 1.0, -0.5],
        ]);
        let along_y = saddle([
            [-1.0, -50.0, 0.5],
            [1.0, -50.0, -0.5],
            [-1.0, 50.0, -0.5],
            [1.0, 50.0, 0.5],
        ]);
        (along_x, along_y)
    }

    #[test]
    fn saddles_that_cross_at_a_point_are_not_coincident() {
        let k = Kernel::default();
        let (a, b) = quarter_turned_saddles();
        for (s, o) in [(&a, &b), (&b, &a)] {
            let c = s.base_coincidence_check(&k, o, 1e-5, false).unwrap();
            assert!(!c.are_coincident);
        }
    }

    #[test]
    fn a_cylinder_and_torus_with_matching_second_order_contact_are_distinct() {
        use crate::surface::cone::Cone;
        use crate::surface::torus::{Torus, TorusOptions};

        let k = Kernel::default();
        let mut cylinder = Cone::new_cylinder_bounded(
            Vec3::new(0.0, 0.0, 200.0),
            Vec3::Y,
            Vec3::Z,
            30.0,
            0.0,
            360.0,
            300.0,
            false,
            false,
            true,
        );
        cylinder.make_nurb(&k).unwrap();
        let cylinder = Surface::from(cylinder);
        let mut torus = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::Z,
            Vec3::X,
            Extent2d::from_bounds(0.0, 90.0, 360.0, 450.0),
            200.0,
            30.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        let torus = Surface::from(torus);

        // At (0, 30, 200) both curvatures agree. The cylinder's straight ruling
        // y = 30, z = 200 meets the torus only at x = 0.
        for (a, b) in [(&cylinder, &torus), (&torus, &cylinder)] {
            let result = a.base_coincidence_check(&k, b, 1e-5, false).unwrap();
            assert!(!result.are_coincident, "{result:?}");
        }
    }

    #[test]
    fn linked_tori_with_matching_second_order_contact_are_distinct() {
        use crate::surface::torus::{Torus, TorusOptions};

        let k = Kernel::default();
        let mut torus_a = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            30.0,
            15.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus_a.make_nurb(&k).unwrap();
        let torus_a = Surface::from(torus_a);

        // Second torus about Y through (30, 0, 0): at (15, 0, 0) both surfaces share the
        // tangent plane and principal curvatures (-1/15 in XY, +1/15 in XZ) with opposite
        // normals, yet their axes are perpendicular.
        let mut torus_b = Torus::new(
            &k,
            Vec3::new(30.0, 0.0, 0.0),
            Vec3::X,
            -Vec3::Z,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            30.0,
            15.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus_b.make_nurb(&k).unwrap();
        let torus_b = Surface::from(torus_b);

        for (a, b) in [(&torus_a, &torus_b), (&torus_b, &torus_a)] {
            let result = a.base_coincidence_check(&k, b, 1e-5, false).unwrap();
            assert!(!result.are_coincident, "{result:?}");
        }

        // Control: an overlapping patch on the same torus still reports coincidence.
        let mut patch = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(45.0, 30.0, 180.0, 210.0),
            30.0,
            15.0,
            TorusOptions::default(),
        )
        .unwrap();
        patch.make_nurb(&k).unwrap();
        let patch = Surface::from(patch);
        for (a, b) in [(&torus_a, &patch), (&patch, &torus_a)] {
            let result = a.base_coincidence_check(&k, b, 1e-5, false).unwrap();
            assert!(result.are_coincident, "{result:?}");
        }
    }

    /// The control of the case above: the same saddle with its parameters swapped (the
    /// corners given in the other order) is one surface with the first, and the overlap
    /// check, which compares the shapes in the first surface's directions, still finds it.
    #[test]
    fn a_saddle_is_coincident_with_itself_reparameterised() {
        let k = Kernel::default();
        let (a, _) = quarter_turned_saddles();
        let swapped = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(-50.0, -1.0, -0.5),
                Vec3::new(-50.0, 1.0, 0.5),
                Vec3::new(50.0, -1.0, 0.5),
                Vec3::new(50.0, 1.0, -0.5),
            )
            .unwrap(),
        );
        for (s, o) in [(&a, &swapped), (&swapped, &a)] {
            let c = s.base_coincidence_check(&k, o, 1e-5, false).unwrap();
            assert!(c.are_coincident);
        }
    }

    #[test]
    fn bilinear_surface_has_no_interior_knots() {
        let k = Kernel::default();
        let s = bilinear();
        let (u, v) = s
            .find_knots_by_max_continuity(&k, ContinuityType::G1, false)
            .unwrap();
        assert!(u.is_empty() && v.is_empty());
    }

    /// A line lying in a flat B-spline is totally coincident with it: its solutions become
    /// the coincident range, and the side record the certified pass made before that
    /// survives the rebuild as a pass that ran (never `NotRun`, which says no pass ran),
    /// undecided over the whole line, since what the pass typed was typed against the
    /// points the range replaced.
    #[test]
    fn a_total_coincidence_keeps_a_pass_that_ran() {
        let k = Kernel::default();
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(2.0, 3.0, 0.0),
            )
            .unwrap(),
        );
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let sols = s
            .base_global_line_intersect::<NoObject>(
                &k,
                NoObject,
                &domain,
                Vec3::new(0.5, 1.0, 0.0),
                Vec3::new(1.0, 0.5, 0.0),
                Some(&Extent1d::from_min_max(0.0, 1.0)),
                false,
                1e-6,
            )
            .unwrap();
        assert!(
            sols.as_slice()
                .iter()
                .any(|x| x.solution_type == SolutionType::RangeOfValues),
            "{:?}",
            sols.as_slice()
        );
        assert_eq!(
            sols.side_record(),
            &SideRecord::Undecided(vec![[f64::NEG_INFINITY, f64::INFINITY]])
        );
    }

    #[test]
    fn zero_line_vector_is_rejected() {
        let k = Kernel::default();
        let s = bilinear();
        let r = s.base_global_line_intersect::<NoObject>(
            &k,
            NoObject,
            &s.natural_uv_domain_if_built(),
            Vec3::ZERO,
            Vec3::ZERO,
            None,
            false,
            1e-6,
        );
        // `SER(SM_ERR_INVALID_INPUT)`, the exact status
        assert_eq!(
            r.err().and_then(|e| e.sm_status()),
            Some(crate::error::SM_ERR_INVALID_INPUT)
        );
        assert!(s
            .local_line_intersect(
                &k,
                &s.natural_uv_domain_if_built(),
                Vec3::ZERO,
                Vec3::ZERO,
                &Extent1d::from_min_max(0.0, 1.0),
                1e-6,
                1e-9,
                Point2::new(0.5, 0.5),
            )
            .is_err());
    }

    struct RejectCachePreparation {
        calls: usize,
    }

    impl SurfaceSolveContext<NoObject> for RejectCachePreparation {
        fn build_surface_cache(
            &mut self,
            _k: &Kernel,
            _surface: &Surface,
            _handle: Option<NoObject>,
        ) -> Result<SurfaceCache<NoObject>> {
            self.calls += 1;
            Err(SolidError::invalid_input(
                OP_LINE,
                "unexpected eager cache preparation",
            ))
        }

        fn face_queries(
            &self,
        ) -> Option<&dyn crate::surface::surface_cache::face_context::FaceQueries<NoObject>>
        {
            None
        }
    }

    #[test]
    fn caller_context_does_not_prepare_an_analytic_fast_path() {
        let k = Kernel::default();
        let mut plane = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::Z,
        ));
        // Real ownership with no available trims: analytic work must not request
        // mutable topology merely because an owner is present.
        plane.set_owner(Some(crate::geom::object::ObjectRef {
            type_code: crate::topology::face::p2::TYPE,
            key: crate::geom::attribute::ObjectKey(50_000),
        }));
        plane.set_owner_zone_tol_3d(Some(1e-5));
        let mut context = RejectCachePreparation { calls: 0 };
        let domain = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let hit = plane
            .global_line_intersect_with_context(
                &k,
                Some(NoObject),
                None,
                &mut context,
                &domain,
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::Z,
                None,
                false,
                1e-6,
            )
            .unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(context.calls, 0);

        let curve = Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::new(0.0, 0.0, -1.0), Vec3::Z).unwrap(),
        );
        let hit = plane
            .global_curve_intersect_with_context(
                &k,
                [Some(NoObject), Some(NoObject)],
                None,
                &mut context,
                &domain,
                &curve,
                &curve.natural_interval(),
                1e-6,
            )
            .unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(context.calls, 0);
    }

    #[test]
    fn invalid_line_is_rejected_before_context_preparation() {
        let k = Kernel::default();
        let surface = bilinear();
        let mut context = RejectCachePreparation { calls: 0 };
        assert!(surface
            .global_line_intersect_with_context(
                &k,
                Some(NoObject),
                None,
                &mut context,
                &surface.natural_uv_domain_if_built(),
                Vec3::ZERO,
                Vec3::ZERO,
                None,
                false,
                1e-6,
            )
            .is_err());
        assert_eq!(context.calls, 0);
    }

    #[test]
    fn degenerate_curve_propagates_malformed_cache_context() {
        let k = Kernel::default();
        let mut plane = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::Z,
        ));
        plane.set_owner(Some(crate::geom::object::ObjectRef {
            type_code: crate::topology::face::p2::TYPE,
            key: crate::geom::attribute::ObjectKey(50_002),
        }));
        plane.set_owner_zone_tol_3d(Some(1e-5));
        let curve = Curve::from(BSplineCurve::create_degenerate_curve(3, Vec3::ZERO).unwrap());
        let mut context = RejectCachePreparation { calls: 0 };
        let result = plane.global_curve_intersect_with_context(
            &k,
            [Some(NoObject), Some(NoObject)],
            None,
            &mut context,
            &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
            &curve,
            &curve.natural_interval(),
            1e-6,
        );
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
        assert_eq!(context.calls, 1);
    }

    #[derive(Debug)]
    struct NumericalTrimContext {
        builds: usize,
        tests: core::cell::Cell<usize>,
        inside: bool,
    }

    impl crate::surface::surface_cache::face_context::FaceQueries<NoObject> for NumericalTrimContext {
        fn face_zone_tol_3d(&self, _face: NoObject) -> Result<f64> {
            Ok(1e-5)
        }

        fn face_has_loopuses(&self, _face: NoObject) -> Result<bool> {
            Ok(true)
        }

        fn face_point_classify(
            &self,
            _k: &Kernel,
            _face: NoObject,
            _uv: Point2,
            _tol: f64,
        ) -> Result<(i32, Option<NoObject>)> {
            self.tests.set(self.tests.get() + 1);
            Ok(if self.inside {
                (102, Some(NoObject))
            } else {
                (100, None)
            })
        }

        fn face_point_classify_fast_drop(
            &self,
            k: &Kernel,
            face: NoObject,
            uv: Point2,
            tol: f64,
        ) -> Result<(i32, Option<NoObject>)> {
            self.face_point_classify(k, face, uv, tol)
        }
    }

    impl SurfaceSolveContext<NoObject> for NumericalTrimContext {
        fn build_surface_cache(
            &mut self,
            k: &Kernel,
            surface: &Surface,
            handle: Option<NoObject>,
        ) -> Result<SurfaceCache<NoObject>> {
            use crate::surface::surface_cache::p1::FaceContainment;
            use crate::surface::surface_cache::SurfaceCacheOptions;
            use crate::surface::trim_srf_cache::TrimSrfCache;
            self.builds += 1;
            let mut cache = TrimSrfCache::new(
                surface.clone_for_evaluation()?,
                SurfaceCacheOptions::default(),
            );
            cache.base_mut().set_surface_handle(handle);
            cache.bind_face(surface.face()?.unwrap(), NoObject, 1e-5)?;
            // This focused adapter isolates solver acceptance. Real topology and
            // containment are independently compared in native_face fixtures.
            cache.base_mut().build_tree(k, false)?;
            cache.base_mut().have_t_surface_cache = true;
            cache.base_mut().face_containment_done = FaceContainment::Done;
            Ok(cache.into_base())
        }

        fn face_queries(
            &self,
        ) -> Option<&dyn crate::surface::surface_cache::face_context::FaceQueries<NoObject>>
        {
            Some(self)
        }
    }

    #[test]
    fn numerical_trim_queries_survive_caller_and_held_cache_reuse() {
        let k = Kernel::default();
        let mut surface = bilinear();
        surface.set_owner(Some(crate::geom::object::ObjectRef {
            type_code: crate::topology::face::p2::TYPE,
            key: crate::geom::attribute::ObjectKey(50_001),
        }));
        surface.set_owner_zone_tol_3d(Some(1e-5));
        let domain = surface.natural_uv_domain_if_built();
        let mut context = NumericalTrimContext {
            builds: 0,
            tests: core::cell::Cell::new(0),
            inside: true,
        };
        let mut held = None;
        let hit = surface
            .global_line_intersect_held_with_context(
                &k,
                NoObject,
                &mut held,
                &mut context,
                &domain,
                Vec3::new(1.0, 1.5, -2.0),
                Vec3::Z,
                None,
                false,
                1e-6,
            )
            .unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(context.builds, 1);
        assert!(context.tests.get() > 0);
        context.inside = false;
        let tested = context.tests.get();
        let hit = surface
            .global_line_intersect_held_with_context(
                &k,
                NoObject,
                &mut held,
                &mut context,
                &domain,
                Vec3::new(1.0, 1.5, -2.0),
                Vec3::Z,
                None,
                false,
                1e-6,
            )
            .unwrap();
        assert!(hit.is_empty());
        assert_eq!(context.builds, 1);
        assert!(context.tests.get() > tested);
        let cache = held.as_mut().unwrap().as_mut().unwrap();
        context.inside = true;
        let hit = surface
            .global_line_intersect_with_context(
                &k,
                Some(NoObject),
                Some(cache),
                &mut context,
                &domain,
                Vec3::new(1.0, 1.5, -2.0),
                Vec3::Z,
                None,
                false,
                1e-6,
            )
            .unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(context.builds, 1);
    }

    #[test]
    fn local_line_intersect_hits_a_plane_like_patch() {
        let k = &Kernel::default();
        let s = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(2.0, 3.0, 0.0),
            )
            .unwrap(),
        );
        let hit = s
            .local_line_intersect(
                k,
                &s.natural_uv_domain_if_built(),
                Vec3::new(1.0, 1.5, -2.0),
                Vec3::new(0.0, 0.0, 1.0),
                &Extent1d::from_min_max(-10.0, 10.0),
                1e-6,
                1e-9,
                Point2::new(0.4, 0.4),
            )
            .unwrap();
        assert!(hit.found);
        assert!((hit.t - 2.0).abs() < 1e-9);
        assert!((hit.uv.x - 0.5).abs() < 1e-9 && (hit.uv.y - 0.5).abs() < 1e-9);
    }

    #[test]
    /// A "surface" that is a line segment (rows of equal control points): the
    /// `Evaluate` failures of the overlap check are ignored, as upstream does.
    fn degenerate_line_surface_coincidence_check_does_not_fail() {
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let rows: [&[[f64; 3]]; 2] = [
            &[
                [-44.681590021410166, 67.02238503211525, 18.146048194526948],
                [-44.681590021410166, 67.02238503211525, 18.146048194526948],
                [-44.681590021410166, 67.02238503211525, 18.146048194526948],
                [-44.681590021410166, 67.02238503211525, 18.146048194526948],
            ],
            &[
                [89.36318004282033, 67.02238503211525, 0.0],
                [89.36318004282033, 67.02238503211525, 0.0],
                [89.36318004282033, 67.02238503211525, 0.0],
                [89.36318004282033, 67.02238503211525, 0.0],
            ],
        ];
        let net = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| CPoint::new(c[0], c[1], c[2], NOW))
                    .collect()
            })
            .collect();
        let nl = NlSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.2902846541158647, 0.5446927402597225, 1.0, 1.0],
        )
        .unwrap();
        let s = Surface::from(BSplineSurface::from_nurb(nl, false));
        let k = Kernel::default();
        let r = s.base_coincidence_check(&k, &s.clone(), 1e-6, false);
        // (the point solve behind the drop is unported: surface.surface_point_solve_p3)
        assert!(
            r.is_ok() || matches!(&r, Err(e) if e.is_unported()),
            "{r:?}"
        );
    }

    /// Opaque solution handles, as a B-rep's: they cannot reach their geometry.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Opaque {
        Curve,
        Surface,
    }

    impl SolutionObject for Opaque {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            match self {
                Self::Curve => crate::geom::solution_array::ObjectKind::Curve,
                Self::Surface => crate::geom::solution_array::ObjectKind::Surface,
            }
        }
    }

    #[test]
    fn tree_intersection_compares_solutions_of_opaque_handles() {
        // A cubic dipping through the bilinear patch crosses it twice: the tree solve
        // compares the two solutions (IdenticalSolutions), whose parameter domains come
        // from the solve's curve and surface, not from the handles.
        let k = Kernel::default();
        let s = bilinear();
        let pts =
            [(0.5, 1.0), (0.8, -1.0), (1.2, -1.0), (1.5, 1.0)].map(|(x, z)| Vec3::new(x, 1.5, z));
        let c = Curve::from(crate::primitive::api_curves::create_curve(&pts).unwrap());
        let sols = s
            .global_curve_intersect(
                &k,
                [Opaque::Curve, Opaque::Surface],
                &s.natural_uv_domain_if_built(),
                &c,
                &c.natural_interval(),
                1e-6,
            )
            .unwrap();
        assert_eq!(sols.as_slice().len(), 2);
        for sol in sols.as_slice() {
            let t = sol.start.param(0).unwrap();
            let uv = Point2::new(sol.start.param(1).unwrap(), sol.start.param(2).unwrap());
            let on_curve = c.evaluate_point(&k, t).unwrap();
            let on_surface = s.evaluate_point(&k, uv).unwrap();
            assert!(
                on_curve.closer_than(1e-6, on_surface),
                "{on_curve:?} {on_surface:?}"
            );
        }
    }

    /// Two non-coincident bilinear patches with overlapping bounding boxes so
    /// `base_coincidence_check(..., false)` reaches `boundary_curves` and populates
    /// both surfaces' boundary memos (exact coincident B-spline pairs return earlier
    /// without building boundary curves).
    fn overlapping_pair() -> (Surface, Surface) {
        let a = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(2.0, 3.0, 0.0),
            )
            .unwrap(),
        );
        let b = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(1.0, 0.0, -0.5),
                Vec3::new(3.0, 0.0, 0.5),
                Vec3::new(1.0, 3.0, -0.5),
                Vec3::new(3.0, 3.0, 0.5),
            )
            .unwrap(),
        );
        (a, b)
    }

    #[test]
    fn boundary_memo_hit_is_the_fresh_build() {
        let on = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let (a, b) = overlapping_pair();
        let want = format!(
            "{:?}",
            a.base_coincidence_check(&off, &b, 1e-6, false).unwrap()
        );
        assert!(a.boundary_memo().0.get().is_none());
        let (mut a, b) = overlapping_pair();
        let first = format!(
            "{:?}",
            a.base_coincidence_check(&on, &b, 1e-6, false).unwrap()
        );
        assert!(a.boundary_memo().0.get().is_some());
        assert!(b.boundary_memo().0.get().is_some());
        let second = format!(
            "{:?}",
            a.base_coincidence_check(&on, &b, 1e-6, false).unwrap()
        );
        assert_eq!(first, want);
        assert_eq!(second, want);
        // a copy starts empty, an edit empties the memo
        assert!(a.clone().boundary_memo().0.get().is_none());
        let _ = a.kind_mut();
        assert!(a.boundary_memo().0.get().is_none());
        // other tolerances miss and build again, with the same result
        let mut loose = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        loose.tolerances.zone_tol_3d *= 10.0;
        let (a2, b2) = overlapping_pair();
        let _ = a2.base_coincidence_check(&on, &b2, 1e-6, false).unwrap();
        let fresh = format!(
            "{:?}",
            overlapping_pair()
                .0
                .base_coincidence_check(&loose, &b2, 1e-6, false)
                .unwrap()
        );
        let missed = format!(
            "{:?}",
            a2.base_coincidence_check(&loose, &b2, 1e-6, false).unwrap()
        );
        assert_eq!(missed, fresh);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
