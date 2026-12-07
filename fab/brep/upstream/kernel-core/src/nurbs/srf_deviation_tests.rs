
    use super::*;
    use crate::math::det;
    use crate::math::Vec3;
    use crate::nurbs::geom::Rectangle;
    use crate::nurbs::knots::{clamped_uniform, Side};

    /// A bicubic on a 5 x 4 net over [0, 1]², a gentle hill.
    fn hill() -> Surface {
        let net = (0..5)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let (x, y) = (f64::from(i) * 2.0, f64::from(j) * 3.0);
                        let z = f64::from((i * j) % 3) - 0.5 * f64::from(j);
                        CPoint::from_point(Vec3::new(x, y, z))
                    })
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            3,
            3,
            clamped_uniform(5, 3).unwrap(),
            clamped_uniform(4, 3).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn a_surface_is_no_distance_from_itself_or_its_refinements() {
        let s = hill();
        let d = certified_distance(&s, &s).unwrap();
        assert!(d < 1e-12, "{d}");
        let more = insert_knots(&s, &[0.3, 0.7], Direction::U).unwrap();
        let higher = elevate_degree(&s, 2, Direction::V).unwrap();
        for other in [&more, &higher] {
            let d = certified_distance(&s, other).unwrap();
            assert!(d < 1e-12, "{d}");
            let d = certified_distance(other, &s).unwrap();
            assert!(d < 1e-12, "{d}");
        }
    }

    #[test]
    fn a_moved_control_point_is_bounded_by_its_move_and_holds_every_sampled_gap() {
        let s = hill();
        let mut m = s.clone();
        m.cpt_mut(2, 1).unwrap().z += 1.0;
        let d = certified_distance(&s, &m).unwrap();
        assert!(d <= 1.0 + 1e-12, "{d}");
        for i in 0..=40 {
            for j in 0..=40 {
                let (u, v) = (f64::from(i) / 40.0, f64::from(j) / 40.0);
                let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
                let q = m.eval(u, v, Side::Left, Side::Left).unwrap();
                let gap2 =
                    det::powi(p.x - q.x, 2) + det::powi(p.y - q.y, 2) + det::powi(p.z - q.z, 2);
                assert!(gap2 <= d * d, "at ({u}, {v}): {gap2} past {d}²");
            }
        }
    }

    #[test]
    fn the_bound_follows_the_surfaces_size_not_their_place() {
        let mut far = hill();
        for i in 0..5 {
            for j in 0..4 {
                far.cpt_mut(i, j).unwrap().x += 1e9;
            }
        }
        let d = certified_distance(&far, &far).unwrap();
        assert!(d < 1e-9, "{d}");
    }

    #[test]
    fn surfaces_the_bound_does_not_take_are_refused() {
        let s = hill();
        let mut other = s.clone();
        other
            .reparam_to_interval(
                Rectangle {
                    ul: 0.0,
                    ur: 2.0,
                    vb: 0.0,
                    vt: 1.0,
                },
                Direction::U,
            )
            .unwrap();
        assert!(matches!(
            certified_distance(&s, &other),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut rational = s.clone();
        rational.non_rat_to_rat();
        assert!(matches!(
            certified_distance(&s, &rational),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut nan = s.clone();
        nan.cpt_mut(1, 1).unwrap().y = f64::NAN;
        assert!(matches!(
            certified_distance(&s, &nan),
            Err(SolidError::InvalidInput { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
