
    use super::*;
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
        let square = SkinEnd::Square { weight: 1.5 };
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
        let square = [SkinEnd::Square { weight: 1.0 }, SkinEnd::Free];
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
        let t = |direction, weight| Some(EndTangent { direction, weight });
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
