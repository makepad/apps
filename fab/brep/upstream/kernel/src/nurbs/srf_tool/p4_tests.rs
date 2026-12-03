
    use super::*;
    use crate::error::SolidError;
    use crate::math::det;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_tool::p1::insert_knots;
    use crate::nurbs::srf_tool::p3::remove_all_knots;

    fn sample() -> Surface {
        let net: Vec<Vec<CPoint>> = (0..5)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let (x, y) = (f64::from(i), f64::from(j));
                        CPoint::new(x, y, det::sin(x * 0.7 - y * 0.3), NOW)
                    })
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        Surface::new(net, 3, 2, u, v).unwrap()
    }

    fn refined() -> Surface {
        let a = insert_knots(&sample(), &[0.2, 0.7, 0.7], Direction::U).unwrap();
        insert_knots(&a, &[0.25, 0.8], Direction::V).unwrap()
    }

    #[test]
    fn no_constraints_is_remove_all() {
        let a = refined();
        for d in [Direction::U, Direction::V, Direction::UV] {
            assert_eq!(
                remove_knots_constrained(&a, None, None, 1e-9, d).unwrap(),
                remove_all_knots(&a, 1e-9, d).unwrap()
            );
        }
    }

    #[test]
    fn kept_knots_survive() {
        let a = refined();
        let ku = [0.0, 0.0, 0.2, 0.7];
        let kv = [0.0, 0.8, 1.0];
        let r = remove_knots_constrained(&a, Some(&ku), Some(&kv), 1e-9, Direction::UV).unwrap();
        assert!(r.u_knots().contains(&0.2));
        assert!(r.u_knots().contains(&0.7));
        assert!(r.v_knots().contains(&0.8));
        assert!(!r.v_knots().contains(&0.25));
        // A list for a direction that is not removed is never read.
        let bad: [f64; 2] = [0.0, 0.0];
        assert!(remove_knots_constrained(&a, Some(&ku), Some(&bad), 1e-9, Direction::U).is_ok());
        assert!(matches!(
            remove_knots_constrained(&a, Some(&bad), None, 1e-9, Direction::U),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(remove_knots_constrained(&a, Some(&[]), None, 1e-9, Direction::UV).is_err());
    }

    #[test]
    fn compatible_uv() {
        let s = sample();
        let t = insert_knots(&s, &[0.6], Direction::U).unwrap();
        let mut v = vec![s, t];
        make_compatible_uv(&mut v).unwrap();
        assert_eq!(v[0].u_knots(), v[1].u_knots());
        assert!(make_compatible_uv(&mut []).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
