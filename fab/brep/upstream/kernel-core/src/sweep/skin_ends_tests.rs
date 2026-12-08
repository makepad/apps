
    use super::*;
    use crate::math::det;
    use crate::nurbs::knots::Side;
    use crate::nurbs::math::NOW;

    const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    /// A polyline `x -> (x + shift, 0, z)` over three spans, degree 1.
    fn line(z: f64, shift: f64) -> Curve {
        let pts = (0..4u8)
            .map(|j| CPoint::new(f64::from(j) + shift, 0.0, z, NOW))
            .collect();
        Curve::new(pts, 1, vec![0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0]).unwrap()
    }

    /// A quarter circle of radius `r` about the z axis at height `z`, rational quadratic.
    fn quarter(z: f64, r: f64) -> Curve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let pts = vec![
            CPoint::new(r, 0.0, z, 1.0),
            CPoint::new(r * w, r * w, z * w, w),
            CPoint::new(0.0, r, z, 1.0),
        ];
        Curve::new(pts, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
    }

    fn tangent(weight: f64) -> EndTangent {
        EndTangent {
            direction: UP,
            weight,
            order: 1,
            angle: 0.0,
        }
    }

    #[test]
    fn two_sections_are_the_hermite_rows() {
        // Sections 4 apart and 3 aside: every row's chord is 5. Both ends leave along z.
        let (w0, w1) = (0.9, 1.8);
        let mut cs = vec![line(0.0, 0.0), line(4.0, 3.0)];
        let s = skin_with_end_tangents(
            &mut cs,
            [Some(tangent(w0)), Some(tangent(w1))],
            3,
            0.0,
            Direction::U,
            None,
            None,
        )
        .unwrap();
        assert_eq!(s.degrees(), (3, 1));
        assert_eq!(s.u_knots(), [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        for (j, x) in [0.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
            let row: Vec<Vec3> = (0..4).map(|i| s.cpt(i, j).unwrap().to_euclid()).collect();
            // One Bezier span: P, P + D0 / 3, Q - D1 / 3, Q, with |D| = weight * chord.
            let want = [
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x, 0.0, w0 * 5.0 / 3.0),
                Vec3::new(x + 3.0, 0.0, 4.0 - w1 * 5.0 / 3.0),
                Vec3::new(x + 3.0, 0.0, 4.0),
            ];
            for (got, want) in row.iter().zip(want) {
                assert!((*got - want).length() < 1e-14, "{j}: {got:?} {want:?}");
            }
        }
    }

    #[test]
    fn weight_one_along_the_rows_is_the_straight_skin() {
        // Each row runs along z already: its Hermite cubic with the row's own speed at both
        // ends is the straight row, at thirds.
        let mut cs = vec![line(0.0, 0.0), line(6.0, 0.0)];
        let s = skin_with_end_tangents(
            &mut cs,
            [Some(tangent(1.0)), Some(tangent(1.0))],
            3,
            0.0,
            Direction::U,
            None,
            None,
        )
        .unwrap();
        for (j, x) in [0.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
            for (i, z) in [0.0, 2.0, 4.0, 6.0].into_iter().enumerate() {
                let p = s.cpt(i, j).unwrap().to_euclid();
                assert!((p - Vec3::new(x, 0.0, z)).length() < 1e-14);
            }
        }
    }

    #[test]
    fn each_point_takes_its_own_length() {
        // The second section is tilted: its rows' chords run from 2 to 8.
        let far = Curve::new(
            (0..4u8)
                .map(|j| CPoint::new(f64::from(j), 0.0, 2.0 + 2.0 * f64::from(j), NOW))
                .collect(),
            1,
            vec![0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0],
        )
        .unwrap();
        let mut cs = vec![line(0.0, 0.0), far];
        let ends = [Some(tangent(1.5)), None];
        let s = skin_with_end_tangents(&mut cs, ends, 3, 0.0, Direction::U, None, None).unwrap();
        // One end condition and two sections: three conditions, a quadratic.
        assert_eq!(s.degrees(), (2, 1));
        for (j, x) in [0.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
            let chord = 2.0 + 2.0 * x;
            let d = s.cpt(1, j).unwrap().to_euclid() - s.cpt(0, j).unwrap().to_euclid();
            // A quadratic Bezier's first leg is half its end derivative.
            assert!(
                (d - UP * (1.5 * chord / 2.0)).length() < 1e-14,
                "{j}: {d:?}"
            );
        }
    }

    #[test]
    fn rational_sections_leave_along_the_direction_everywhere() {
        let mut cs = vec![quarter(0.0, 2.0), quarter(3.0, 2.0), quarter(7.0, 3.0)];
        let ts = [0.0, 0.375, 1.0];
        let s = skin_with_end_tangents(
            &mut cs,
            [Some(tangent(0.7)), Some(tangent(1.2))],
            3,
            0.0,
            Direction::U,
            Some(&ts),
            None,
        )
        .unwrap();
        // Through every section.
        for (c, u) in cs.iter().zip(ts) {
            for v in [0.0, 0.3, 1.0] {
                let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
                let q = c.eval(v, Side::Left).unwrap();
                assert!((p - q).length() < 1e-12, "{u} {v}");
            }
        }
        // The first two rows carry the first section's weights, so the weight does not change
        // across the end and the derivative there is a blend of the rows' own, all along z.
        for j in 0..3 {
            let (a, b) = (s.cpt(0, j).unwrap(), s.cpt(1, j).unwrap());
            assert!((a.w - b.w).abs() < 1e-15);
            let d = b.to_euclid() - a.to_euclid();
            assert!(
                d.z > 0.0 && d.cross(UP).length() < 1e-14 * d.length(),
                "{d:?}"
            );
            let (a, b) = (s.cpt(4, j).unwrap(), s.cpt(3, j).unwrap());
            assert!((a.w - b.w).abs() < 1e-15);
            let d = a.to_euclid() - b.to_euclid();
            assert!(
                d.z > 0.0 && d.cross(UP).length() < 1e-14 * d.length(),
                "{d:?}"
            );
        }
    }

    fn square(weight: f64, order: usize) -> EndTangent {
        EndTangent {
            direction: UP,
            weight,
            order,
            angle: 0.0,
        }
    }

    #[test]
    fn hermite_knots_average_the_parameters_with_each_end_repeated() {
        // Two sections, two derivatives at each end, cubic: the parameters 0 0 0 1 1 1 give
        // the interior knots (0 + 0 + 1) / 3 and (0 + 1 + 1) / 3.
        let k = hermite_knots(&[0.0, 1.0], 3, 2, 2).unwrap();
        let third = 1.0 / 3.0;
        assert_eq!(
            k,
            [0.0, 0.0, 0.0, 0.0, third, 2.0 * third, 1.0, 1.0, 1.0, 1.0]
        );
        // Three sections, three derivatives at the start, quartic: 0 0 0 0 0.25 1, so the one
        // interior knot is (0 + 0 + 0 + 0.25) / 4.
        let k = hermite_knots(&[0.0, 0.25, 1.0], 4, 3, 0).unwrap();
        assert_eq!(k.len(), 6 + 4 + 1);
        assert_eq!(k.get(5), Some(&0.0625));
        // As many derivatives as the degree would put a knot on the end; parameters that do
        // not increase have no interpolant.
        assert!(hermite_knots(&[0.0, 1.0], 3, 3, 0).is_err());
        assert!(hermite_knots(&[0.0, 0.0], 3, 2, 0).is_err());
        assert!(hermite_knots(&[0.0, f64::NAN], 3, 2, 0).is_err());
        assert!(hermite_knots(&[0.0], 3, 2, 0).is_err());
    }

    /// The derivatives across the sections (`d^k S / du^k`, `k` up to 3) at `(u, v)`.
    fn across(s: &Surface, u: f64, v: f64, side: Side) -> Vec<Vec3> {
        let d = s.derivs(u, v, side, Side::Left, false, 3, 0).unwrap();
        d.iter().map(|row| row[0]).collect()
    }

    #[test]
    fn higher_orders_leave_on_the_prism() {
        // Quarter circles (rational) at z = 0, 3 and 7, the last one larger: the start fixes
        // two derivatives, the end three. Along the whole of both end sections the skin leaves
        // along z with no bend across the section (G2 with the prism, the extrusion of the
        // section along z), and at the end with no change of that bend either (G3).
        let mut cs = vec![quarter(0.0, 2.0), quarter(3.0, 2.0), quarter(7.0, 3.0)];
        let ts = [0.0, 0.375, 1.0];
        let s = skin_with_end_tangents(
            &mut cs,
            [Some(square(0.7, 2)), Some(square(1.2, 3))],
            3,
            0.0,
            Direction::U,
            Some(&ts),
            None,
        )
        .unwrap();
        assert_eq!(s.degrees().0, 4);
        for (c, u) in cs.iter().zip(ts) {
            for v in [0.0, 0.3, 0.71, 1.0] {
                let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
                let q = c.eval(v, Side::Left).unwrap();
                assert!((p - q).length() < 1e-12, "{u} {v}");
            }
        }
        for v in [0.0, 0.13, 0.5, 0.82, 1.0] {
            let [_, d1, d2, d3] = across(&s, 0.0, v, Side::Right)[..] else {
                panic!("four derivatives")
            };
            assert!(
                d1.z > 0.0 && d1.cross(UP).length() < 1e-12 * d1.length(),
                "{d1:?}"
            );
            assert!(d2.length() < 1e-9 * d1.length(), "start {v}: {d2:?}");
            // (the third is free at the start: two derivatives fixed)
            let _ = d3;
            let [_, d1, d2, d3] = across(&s, 1.0, v, Side::Left)[..] else {
                panic!("four derivatives")
            };
            assert!(
                d1.z > 0.0 && d1.cross(UP).length() < 1e-12 * d1.length(),
                "{d1:?}"
            );
            assert!(d2.length() < 1e-9 * d1.length(), "end {v}: {d2:?}");
            assert!(d3.length() < 1e-9 * d1.length(), "end {v}: {d3:?}");
        }
    }

    #[test]
    fn a_second_order_end_keeps_the_tangent_s_length() {
        // Two polylines 4 apart and 3 aside (every row's chord 5): the start fixes two
        // derivatives with weight 0.9, the end one with weight 1.8. The first derivative is
        // the weight times the row's speed (its chord over the parameter step 1) along z, at
        // both ends, as with a tangent alone; the second vanishes at the start only.
        let mut cs = vec![line(0.0, 0.0), line(4.0, 3.0)];
        let s = skin_with_end_tangents(
            &mut cs,
            [Some(square(0.9, 2)), Some(square(1.8, 1))],
            3,
            0.0,
            Direction::U,
            None,
            None,
        )
        .unwrap();
        assert_eq!(s.degrees(), (3, 1));
        for v in [0.0, 1.0 / 3.0, 0.5, 1.0] {
            let d = across(&s, 0.0, v, Side::Right);
            assert!((d[1] - UP * (0.9 * 5.0)).length() < 1e-12, "{:?}", d[1]);
            assert!(d[2].length() < 1e-12, "{:?}", d[2]);
            let d = across(&s, 1.0, v, Side::Left);
            assert!((d[1] - UP * (1.8 * 5.0)).length() < 1e-12, "{:?}", d[1]);
        }
    }

    #[test]
    fn an_order_outside_one_to_three_is_refused() {
        for order in [0, 4, usize::MAX] {
            let mut cs = vec![line(0.0, 0.0), line(4.0, 0.0)];
            let ends = [Some(square(1.0, order)), None];
            assert!(
                skin_with_end_tangents(&mut cs, ends, 3, 0.0, Direction::U, None, None).is_err(),
                "{order}"
            );
        }
        // Each order a square end asks for reaches the tangent as given.
        let z = |h: f64| Some((Point3::new(0.0, 0.0, h), UP));
        for order in 1..=SQUARE_MOST_ORDER {
            let end = SkinEnd::Square { weight: 1.0, order };
            let [a, _] = end_tangents_of(&[z(0.0), z(1.0)], [end, SkinEnd::Free], 1e-6).unwrap();
            assert_eq!(a.map(|t| t.order), Some(order));
        }
    }

    #[test]
    fn v_curves_skin_the_same_surface_with_u_and_v_swapped() {
        let build = |dir| {
            let mut cs = vec![line(0.0, 0.0), line(4.0, 3.0), line(9.0, 1.0)];
            let ends = [Some(tangent(1.1)), Some(tangent(0.6))];
            skin_with_end_tangents(&mut cs, ends, 3, 0.0, dir, None, None).unwrap()
        };
        let (a, b) = (build(Direction::U), build(Direction::V));
        for (u, v) in [(0.0, 0.0), (0.2, 0.9), (0.5, 0.5), (1.0, 0.1)] {
            let p = a.eval(u, v, Side::Left, Side::Left).unwrap();
            let q = b.eval(v, u, Side::Left, Side::Left).unwrap();
            assert!((p - q).length() < 1e-13, "{u} {v}");
        }
    }

    #[test]
    fn given_parameters_set_the_speed() {
        // The first step is a quarter of the parameter: the straight row's speed is 4 chords.
        let mut cs = vec![line(0.0, 0.0), line(2.0, 0.0), line(8.0, 0.0)];
        let ts = [0.0, 0.25, 1.0];
        let s = skin_with_end_tangents(
            &mut cs,
            [Some(tangent(1.0)), Some(tangent(1.0))],
            3,
            0.0,
            Direction::U,
            Some(&ts),
            None,
        )
        .unwrap();
        let knots = s.u_knots().to_vec();
        let p = 3.0;
        let first = knots[4] - knots[1];
        let d = s.cpt(1, 0).unwrap().to_euclid() - s.cpt(0, 0).unwrap().to_euclid();
        assert!(
            (d * (p / first) - UP * (2.0 / 0.25)).length() < 1e-12,
            "{d:?}"
        );
    }

    #[test]
    fn a_square_end_leaves_to_the_side_of_the_next_section() {
        let z = |h: f64, n: f64| Some((Point3::new(0.0, 0.0, h), Vec3::new(0.0, 0.0, n)));
        let square = SkinEnd::Square {
            weight: 1.5,
            order: 1,
        };
        // Normals either way round: both ends run on upwards.
        for (n0, n1) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            let planes = [z(0.0, n0), z(1.0, 1.0), z(5.0, n1)];
            let [a, b] = end_tangents_of(&planes, [square; 2], 1e-6).unwrap();
            assert_eq!(a, Some(tangent(1.5)));
            assert_eq!(b, Some(tangent(1.5)));
        }
        // Downwards, and one end only.
        let planes = [z(0.0, 1.0), z(-2.0, 1.0)];
        let [a, b] = end_tangents_of(&planes, [square, SkinEnd::Free], 1e-6).unwrap();
        assert_eq!(a.map(|t| t.direction), Some(-UP));
        assert_eq!(b, None);
        // Free ends ask nothing of the sections.
        let free = end_tangents_of(&[None, None], [SkinEnd::Free; 2], 1e-6).unwrap();
        assert_eq!(free, [None, None]);
    }

    #[test]
    fn a_square_end_with_no_side_to_leave_to_is_refused() {
        let at = |x: f64, h: f64| Some((Point3::new(x, 0.0, h), UP));
        let square = [
            SkinEnd::Square {
                weight: 1.0,
                order: 1,
            },
            SkinEnd::Free,
        ];
        // The neighbour's centre in the plane, within the tolerance of it, or nowhere.
        for h in [0.0, 5e-7, -5e-7, f64::NAN] {
            let planes = [at(0.0, 0.0), at(9.0, h)];
            assert!(end_tangents_of(&planes, square, 1e-6).is_err(), "{h}");
        }
        assert!(end_tangents_of(&[at(0.0, 0.0), at(9.0, 2e-6)], square, 1e-6).is_ok());
        // Not planar, or not two sections.
        assert!(end_tangents_of(&[None, at(0.0, 1.0)], square, 1e-6).is_err());
        assert!(end_tangents_of(&[at(0.0, 0.0), None], square, 1e-6).is_err());
        assert!(end_tangents_of(&[at(0.0, 0.0)], square, 1e-6).is_err());
        assert!(end_tangents_of(&[], square, 1e-6).is_err());
    }

    #[test]
    fn a_strip_point_that_overflows_is_refused() {
        // The derivative is finite, the moved point is not: sections near the lowest z, each
        // row 1e150 long along x over the parameter step 1e-155 (speed 1e305), weight 10
        // (a derivative of 1e306), and the start's strip moved that far below -1.79e308.
        let low = -1.79e308;
        let mut cs = vec![line(low, 0.0), line(low, 1e150)];
        let ts = [0.0, 1e-155];
        let ends = [
            Some(EndTangent {
                direction: UP,
                weight: 10.0,
                order: 1,
                angle: 0.0,
            }),
            None,
        ];
        let e = skin_with_end_tangents(&mut cs, ends, 3, 0.0, Direction::U, Some(&ts), None)
            .unwrap_err();
        assert!(
            matches!(e, SolidError::InvalidInput { reason, .. }
                if reason == "an end derivative that is not a finite number"),
            "{e:?}"
        );
    }

    #[test]
    fn hostile_end_conditions_are_refused() {
        let cs = || vec![line(0.0, 0.0), line(4.0, 0.0)];
        let run = |ends, dir, params: Option<&[f64]>| {
            skin_with_end_tangents(&mut cs(), ends, 3, 0.0, dir, params, None)
        };
        let t = |direction, weight| {
            Some(EndTangent {
                direction,
                weight,
                order: 1,
                angle: 0.0,
            })
        };
        assert!(run([None, None], Direction::U, None).is_err());
        assert!(run([Some(tangent(1.0)), None], Direction::UV, None).is_err());
        for weight in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(
                run([t(UP, weight), None], Direction::U, None).is_err(),
                "{weight}"
            );
        }
        // A finite weight whose derivative overflows.
        assert!(run([t(UP, f64::MAX), None], Direction::U, None).is_err());
        assert!(run([None, t(UP, f64::MAX)], Direction::U, None).is_err());
        for direction in [Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 1.0)] {
            assert!(run([None, t(direction, 1.0)], Direction::U, None).is_err());
        }
        assert!(run(
            [Some(tangent(1.0)), None],
            Direction::U,
            Some(&[0.0, 0.5, 1.0])
        )
        .is_err());
        assert!(run([Some(tangent(1.0)), None], Direction::U, Some(&[0.0, 0.0])).is_err());
        assert!(run(
            [Some(tangent(1.0)), None],
            Direction::U,
            Some(&[0.0, f64::NAN])
        )
        .is_err());
        let one = &mut [line(0.0, 0.0)];
        let ends = [Some(tangent(1.0)), None];
        assert!(skin_with_end_tangents(one, ends, 3, 0.0, Direction::U, None, None).is_err());
    }

    /// Today's skin through `cs` (no end condition, degree as the loft takes it).
    fn natural(cs: &[Curve]) -> Surface {
        let deg = (cs.len() - 1).min(3);
        let mut opt = crate::nurbs::srf_adv::p5::SkinBoundaryOptions {
            deg,
            dir: Direction::U,
            ..Default::default()
        };
        crate::nurbs::srf_adv::p5::create_skin_srf_boundary_continuity(&mut cs.to_vec(), &mut opt)
            .unwrap()
    }

    /// Both ends at angle 0 and strength 1 give today's skin: it lies in the space of the
    /// conditioned one (cubic on the knots of `knot_vector_end_derivs` at today's parameters)
    /// and meets the same conditions. Today's skin is the production one
    /// (`BSplineSurface::create_skinned_surface`, as the loft builds it) and the conditioned one
    /// its production wrapper. Rational sections at uneven heights, 2, 3 and 5 of them (today's
    /// skin of degree 1, 2 and 3).
    #[test]
    fn default_leaves_give_todays_skin() {
        use crate::nurbs::b_spline_surface_n_lib::p2::SkinnedSurfaceOptions;
        let all = [(0.0, 2.0), (3.0, 2.5), (5.0, 1.5), (9.0, 3.0), (10.0, 2.0)];
        let k = Kernel::default();
        for count in [2, 3, 5] {
            let cs: Vec<BSplineCurve> = all[..count]
                .iter()
                .map(|&(z, r)| BSplineCurve::from_gw_nurb(3, &quarter(z, r)))
                .collect();
            let today = BSplineSurface::create_skinned_surface(
                &k,
                &cs,
                SkinnedSurfaceOptions {
                    approx_tol: 0.0,
                    degree: 3,
                    deriv_surfs: Some([None, None]),
                    ..Default::default()
                },
            )
            .unwrap();
            let (s, _) =
                skinned_surface_leaving(&cs, &today, [Leave::default(); 2], 0.0, None, false)
                    .unwrap();
            let (s, today) = (s.gw_nurb().unwrap(), today.gw_nurb().unwrap());
            assert_eq!(s.degrees().0, 3);
            for i in 0..=10 {
                for j in 0..=10 {
                    let (u, v) = (f64::from(i) / 10.0, f64::from(j) / 10.0);
                    let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
                    let q = today.eval(u, v, Side::Left, Side::Left).unwrap();
                    assert!((p - q).length() < 1e-9, "{count} sections at {u} {v}");
                }
            }
        }
    }

    /// A 100 x 100 square (z = 0, a closed polyline from (50, -50) counter-clockwise) lofted
    /// to a circle of radius 30 (z = 80, four rational quarters from -45 degrees), the square
    /// end at 30 degrees. At the middle of a side the skin leaves turned by exactly 30 degrees
    /// about the side from today's ruled skin, outward; at a corner the two walls share one
    /// derivative across the section, and each wall's tangent plane is turned by 30 degrees
    /// about its own side (the corner rule).
    #[test]
    fn an_angle_turns_a_square_end_about_its_sides() {
        let square = Curve::new(
            [
                (50.0, -50.0),
                (50.0, 50.0),
                (-50.0, 50.0),
                (-50.0, -50.0),
                (50.0, -50.0),
            ]
            .iter()
            .map(|&(x, y)| CPoint::new(x, y, 0.0, NOW))
            .collect(),
            1,
            vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0],
        )
        .unwrap();
        let (r, c, h) = (30.0, std::f64::consts::FRAC_1_SQRT_2, 80.0);
        let rim = |x: f64, y: f64| CPoint::new(r * x, r * y, h, 1.0);
        let apex = |x: f64, y: f64| CPoint::new(r * x, r * y, h * c, c);
        let circle = Curve::new(
            vec![
                rim(c, -c),
                apex(1.0, 0.0),
                rim(c, c),
                apex(0.0, 1.0),
                rim(-c, c),
                apex(-1.0, 0.0),
                rim(-c, -c),
                apex(0.0, -1.0),
                rim(c, -c),
            ],
            2,
            vec![
                0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
            ],
        )
        .unwrap();
        let cs = vec![square, circle];
        let today = natural(&cs);
        let turn = 30f64.to_radians();
        let leaves = [
            Leave {
                angle: turn,
                strength: 1.0,
            },
            Leave::default(),
        ];
        let s = skin_leaving(&mut cs.clone(), &today, leaves, 0.0, None, None).unwrap();
        let across = |surface: &Surface, v: f64, side: Side| {
            surface
                .derivs(0.0, v, Side::Left, side, false, 1, 1)
                .unwrap()[1][0]
        };
        // The leaving direction's angle about a side, from the plane's normal (up, into the
        // loft) towards the side's outward normal.
        let tilt = |d: Vec3, out: Vec3| det::atan2(d.dot(out), d.dot(UP));
        let east = Vec3::new(1.0, 0.0, 0.0);
        let north = Vec3::new(0.0, 1.0, 0.0);
        // The middle of the side x = 50.
        let (now, was) = (
            across(&s, 0.125, Side::Left),
            across(&today, 0.125, Side::Left),
        );
        assert!(
            (tilt(now, east) - tilt(was, east) - turn).abs() < 1e-9,
            "{now:?} {was:?}"
        );
        // The corner (50, 50), between the side x = 50 and the side y = 50.
        let (left, right) = (across(&s, 0.25, Side::Left), across(&s, 0.25, Side::Right));
        assert!(
            (left - right).length() < 1e-9 * left.length(),
            "{left:?} {right:?}"
        );
        let was = across(&today, 0.25, Side::Left);
        for out in [east, north] {
            assert!(
                (tilt(left, out) - tilt(was, out) - turn).abs() < 1e-9,
                "{out:?}: {left:?} {was:?}"
            );
        }
    }

    /// The mirror of [`an_angle_turns_a_square_end_about_its_sides`] at the last section: a
    /// circle of radius 30 (z = 0) lofted to the 100 x 100 square (z = 80), the square end at
    /// 30 degrees and strength 1.5. At the middle of the side x = 50 the skin leaves the square
    /// into the loft (down) turned by exactly 30 degrees outward from today's, and the part of
    /// that derivative square to the side is 1.5 times today's: the angle's sign and the
    /// strength act at the last section as at the first.
    #[test]
    fn a_leave_at_the_last_section_acts_as_at_the_first() {
        let (r, c) = (30.0, std::f64::consts::FRAC_1_SQRT_2);
        let rim = |x: f64, y: f64| CPoint::new(r * x, r * y, 0.0, 1.0);
        let apex = |x: f64, y: f64| CPoint::new(r * x, r * y, 0.0, c);
        let circle = Curve::new(
            vec![
                rim(c, -c),
                apex(1.0, 0.0),
                rim(c, c),
                apex(0.0, 1.0),
                rim(-c, c),
                apex(-1.0, 0.0),
                rim(-c, -c),
                apex(0.0, -1.0),
                rim(c, -c),
            ],
            2,
            vec![
                0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
            ],
        )
        .unwrap();
        let square = Curve::new(
            [
                (50.0, -50.0),
                (50.0, 50.0),
                (-50.0, 50.0),
                (-50.0, -50.0),
                (50.0, -50.0),
            ]
            .iter()
            .map(|&(x, y)| CPoint::new(x, y, 80.0, NOW))
            .collect(),
            1,
            vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0],
        )
        .unwrap();
        let cs = vec![circle, square];
        let today = natural(&cs);
        let turn = 30f64.to_radians();
        let leaves = [
            Leave::default(),
            Leave {
                angle: turn,
                strength: 1.5,
            },
        ];
        let s = skin_leaving(&mut cs.clone(), &today, leaves, 0.0, None, None).unwrap();
        // Into the loft at the last section: down, against the derivative across.
        let into = |surface: &Surface| {
            -surface
                .derivs(1.0, 0.125, Side::Right, Side::Left, false, 1, 1)
                .unwrap()[1][0]
        };
        let (now, was) = (into(&s), into(&today));
        let (down, east) = (-UP, Vec3::new(1.0, 0.0, 0.0));
        let tilt = |d: Vec3| det::atan2(d.dot(east), d.dot(down));
        assert!(
            (tilt(now) - tilt(was) - turn).abs() < 1e-9,
            "{now:?} {was:?}"
        );
        // Square to the side (the side runs along y).
        let across = |d: Vec3| Vec3::new(d.x, 0.0, d.z).length();
        assert!(
            (across(now) - 1.5 * across(was)).abs() < 1e-9 * across(was),
            "{now:?} {was:?}"
        );
    }

    /// The winding an end's outward normal is taken from depends on the section, not on how its
    /// parameter runs: a straight-sided loop through (0, 0), (4, 0), (4, 4), (2, 1), (0, 4)
    /// sweeps twice the area 20 about +z whether its control points weigh 1 each or 0.002, 50,
    /// 0.002, 0.002, 50, 0.002 (a rational degree 1 curve, the same polygon run at very uneven
    /// speeds, where eight Gauss points a span miss most of each side).
    #[test]
    fn the_winding_of_a_section_does_not_follow_its_weights() {
        let corners = [
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 4.0),
            (2.0, 1.0),
            (0.0, 4.0),
            (0.0, 0.0),
        ];
        let loop_of = |weights: [f64; 6]| {
            let pts = corners
                .iter()
                .zip(weights)
                .map(|(&(x, y), w)| CPoint::new(x * w, y * w, 0.0, w))
                .collect();
            Curve::new(pts, 1, vec![0.0, 0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.0]).unwrap()
        };
        for weights in [[1.0; 6], [0.002, 50.0, 0.002, 0.002, 50.0, 0.002]] {
            let area = winding(&loop_of(weights), UP).unwrap();
            assert!((area - 20.0).abs() < 1e-9, "{weights:?}: {area}");
        }
    }

    /// A full circle of radius `r` about `(cx, 0, z)`, counter-clockwise about z: four rational
    /// quadratic quarters.
    fn circle(cx: f64, z: f64, r: f64) -> Curve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let corner = [
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
            (-1.0, 1.0),
            (-1.0, 0.0),
            (-1.0, -1.0),
            (0.0, -1.0),
            (1.0, -1.0),
            (1.0, 0.0),
        ];
        let pts = corner
            .iter()
            .enumerate()
            .map(|(j, (x, y))| {
                let wj = if j % 2 == 1 { w } else { 1.0 };
                CPoint::new((cx + r * x) * wj, r * y * wj, z * wj, wj)
            })
            .collect();
        let k = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        Curve::new(pts, 2, k).unwrap()
    }

    /// A square of side `2 h` about the z axis at height `z`, counter-clockwise about z, degree 1.
    fn square_loop(z: f64, h: f64) -> Curve {
        let pts = [(-h, -h), (h, -h), (h, h), (-h, h), (-h, -h)]
            .iter()
            .map(|(x, y)| CPoint::new(*x, *y, z, NOW))
            .collect();
        Curve::new(pts, 1, vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0]).unwrap()
    }

    fn drafted(angle_deg: f64, order: usize) -> EndTangent {
        EndTangent {
            direction: UP,
            weight: 1.0,
            order,
            angle: angle_deg.to_radians(),
        }
    }

    #[test]
    fn a_drafted_end_leaves_along_the_cone_of_its_circle() {
        // A circle of radius 10 lofted to one of radius 5 off to the side, 20 above: drafted
        // 5 degrees in at the start (the cone that narrows going up), 8 out at the end (into
        // the last section, so towards the centre on the way out of the skin). All along both
        // ends the skin leaves along the cone's ruling through each point, at every order;
        // past the first derivative, the asked ones vanish (the rulings are straight).
        for (o0, o1) in [(1, 1), (2, 3), (3, 2)] {
            let mut cs = vec![circle(0.0, 0.0, 10.0), circle(2.0, 20.0, 5.0)];
            let s = skin_with_end_tangents(
                &mut cs,
                [Some(drafted(-5.0, o0)), Some(drafted(8.0, o1))],
                3,
                0.0,
                Direction::U,
                None,
                None,
            )
            .unwrap();
            for (u, side, centre, radius, angle, sign, order) in [
                (
                    0.0,
                    Side::Right,
                    Vec3::new(0.0, 0.0, 0.0),
                    10.0,
                    -5.0_f64,
                    1.0,
                    o0,
                ),
                (
                    1.0,
                    Side::Left,
                    Vec3::new(2.0, 0.0, 20.0),
                    5.0,
                    8.0,
                    -1.0,
                    o1,
                ),
            ] {
                let (sin, cos) = det::sin_cos(angle.to_radians());
                for v in [0.0, 0.07, 0.19, 0.25, 0.33, 0.5, 0.61, 0.875, 0.99] {
                    let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
                    assert!(((p - centre).length() - radius).abs() < 1e-9, "{u} {v}");
                    // The cone's ruling the skin runs along across the section (up the
                    // sections): in going up at the start; at the end, out going down into
                    // the skin, so in going up past the last section.
                    let m = (p - centre) * (1.0 / radius);
                    let ruling = UP * cos + m * (sin * sign);
                    let d = across(&s, u, v, side);
                    let [_, d1, d2, d3] = d[..] else {
                        panic!("four derivatives")
                    };
                    assert!(d1.dot(ruling) > 0.0, "{u} {v}: {d1:?}");
                    assert!(
                        d1.cross(ruling).length() < 1e-9 * d1.length(),
                        "{u} {v} {order}: {d1:?} vs {ruling:?}"
                    );
                    if order >= 2 {
                        assert!(d2.length() < 1e-9 * d1.length(), "{u} {v}: {d2:?}");
                    }
                    if order >= 3 {
                        assert!(d3.length() < 1e-9 * d1.length(), "{u} {v}: {d3:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_drafted_end_leaves_along_the_drafted_planes_of_its_lines() {
        // A square of side 20 lofted to one of side 8, 10 above, drafted 10 degrees out at the
        // start with two derivatives fixed: along each side the skin leaves in that side's
        // drafted plane, and at each corner along the line the two planes share.
        let mut cs = vec![square_loop(0.0, 10.0), square_loop(10.0, 4.0)];
        let s = skin_with_end_tangents(
            &mut cs,
            [Some(drafted(10.0, 2)), None],
            3,
            0.0,
            Direction::U,
            None,
            None,
        )
        .unwrap();
        let (sin, cos) = det::sin_cos(10.0_f64.to_radians());
        let sides = [
            (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, -1.0, 0.0)),
            (Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
            (Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            (Vec3::new(0.0, -1.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)),
        ];
        let plane = |i: usize| {
            let (t, m) = sides[i % 4];
            t.cross(UP * cos + m * sin).unitize().unwrap()
        };
        for (i, _) in sides.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let v0 = 0.25 * i as f64;
            for f in [0.0, 0.1, 0.5, 0.77, 1.0] {
                let v = v0 + 0.25 * f;
                let [_, d1, d2, _] = across(&s, 0.0, v.min(1.0), Side::Right)[..] else {
                    panic!("four derivatives")
                };
                assert!(d1.z > 0.0, "{v}: {d1:?}");
                assert!(
                    d1.dot(plane(i)).abs() < 1e-9 * d1.length(),
                    "side {i} at {v}: {d1:?}"
                );
                if f == 0.0 {
                    // (the corner before this side: in the plane before it too)
                    assert!(
                        d1.dot(plane(i + 3)).abs() < 1e-9 * d1.length(),
                        "corner {i}: {d1:?}"
                    );
                }
                assert!(d2.length() < 1e-9 * d1.length(), "{v}: {d2:?}");
            }
        }
    }

    #[test]
    fn a_drafted_end_is_refused_where_it_is_not_exact() {
        // An open section, a spline piece that is no circle, and a corner on a circle arc.
        let ends = [Some(drafted(5.0, 1)), None];
        let mut open = vec![line(0.0, 0.0), line(4.0, 3.0)];
        assert!(skin_with_end_tangents(&mut open, ends, 3, 0.0, Direction::U, None, None).is_err());
        let wobbly = |z: f64| {
            let pts = [
                (0.0, 0.0),
                (4.0, -1.0),
                (8.0, 3.0),
                (2.0, 6.0),
                (-3.0, 2.0),
                (0.0, 0.0),
            ]
            .iter()
            .map(|(x, y)| CPoint::new(*x, *y, z, NOW))
            .collect();
            Curve::new(
                pts,
                3,
                vec![0.0, 0.0, 0.0, 0.0, 0.4, 0.6, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap()
        };
        let mut spline = vec![wobbly(0.0), wobbly(5.0)];
        assert!(
            skin_with_end_tangents(&mut spline, ends, 3, 0.0, Direction::U, None, None).is_err()
        );
        // Half a circle closed by its diameter: corners where the arc meets the line.
        let half = |z: f64| {
            let w = std::f64::consts::FRAC_1_SQRT_2;
            let pts = vec![
                CPoint::new(5.0, 0.0, z, 1.0),
                CPoint::new(5.0 * w, 5.0 * w, z * w, w),
                CPoint::new(0.0, 5.0, z, 1.0),
                CPoint::new(-5.0 * w, 5.0 * w, z * w, w),
                CPoint::new(-5.0, 0.0, z, 1.0),
                CPoint::new(0.0, 0.0, z, 1.0),
                CPoint::new(5.0, 0.0, z, 1.0),
            ];
            Curve::new(
                pts,
                2,
                vec![0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 1.0, 1.0, 1.0],
            )
            .unwrap()
        };
        let mut d = vec![half(0.0), half(5.0)];
        let e = skin_with_end_tangents(&mut d, ends, 3, 0.0, Direction::U, None, None).unwrap_err();
        assert!(e.to_string().contains("corner"), "{e}");
        // The same half disc square to its plane is lofted.
        let mut d = vec![half(0.0), half(5.0)];
        assert!(skin_with_end_tangents(
            &mut d,
            [Some(drafted(0.0, 1)), None],
            3,
            0.0,
            Direction::U,
            None,
            None
        )
        .is_ok());
        // A draft past 85 degrees, or not a number, is refused.
        for a in [86.0, f64::NAN] {
            let mut cs = vec![circle(0.0, 0.0, 10.0), circle(0.0, 20.0, 5.0)];
            assert!(skin_with_end_tangents(
                &mut cs,
                [Some(drafted(a, 1)), None],
                3,
                0.0,
                Direction::U,
                None,
                None
            )
            .is_err());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
