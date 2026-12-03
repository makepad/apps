
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= EFF_ZERO
    }

    /// `my_test_vector2d` (`tests/prog_test/src/smCurveTest.cpp:1758`), owned parts.
    #[test]
    fn upstream_my_test_vector2d() {
        let mut v2 = Vec2::new(0.5, 1.2);
        assert!(v2.is_initialized());
        v2.set_uninitialized();
        assert!(!v2.is_initialized());

        let mut v3 = Vec2::from([1.0, 2.0]);
        assert!(close(v3.length_squared(), 5.0));
        let mut v4 = Vec2::UNDEF;
        assert!(!v4.is_initialized());
        v4 = Vec2::new(3.0, 4.0);
        assert!(close(v4.length(), 5.0));
        let v5 = v4;
        v4 = -v4;
        let mut v6 = v5;
        v6 += v4;
        assert_eq!(v6, Vec2::ZERO);

        v3 = v3.unitize().unwrap();
        assert!(close(v3.length(), 1.0));
        assert!(close(v3.dot(v3), 1.0));

        let v8 = Vec2::new(5.0, 1.0);
        let v9 = Vec2::new(1.0, 4.0);
        assert!(close(v8.distance(v9), 5.0));
        assert!(close(v8.angle_between(v9).unwrap(), 1.1284221038181517));
        assert!(close(v9.ccw_angle_between(v8).unwrap(), 5.1547632033614343));
        assert!(close(v8.distance_squared(v4), 89.0));
        assert!(!v8.closer_than(1.0, v9));
        assert!(close(v8.max_dimension(), 5.0));

        let v10 = -v8;
        assert_eq!(v10 + v8, Vec2::ZERO);
        assert_eq!(v8 - v8, Vec2::ZERO);
        let mut v11 = v8 * 2.0;
        assert_eq!(v11, Vec2::new(10.0, 2.0));
        v11 *= 3.0;
        assert_eq!(v11, Vec2::new(30.0, 6.0));
        assert_eq!(v8 / 2.0, Vec2::new(2.5, 0.5));
        assert_eq!(2.0 * v8, v8 * 2.0);
        assert_eq!(v8.component(0).unwrap(), 5.0);
        *v11.component_mut(1).unwrap() = 6.0;
        assert_eq!(v11.y, 6.0);

        let r = v5.rotate(PI / 2.0);
        assert!(close(r.x, -4.0) && close(r.y, 3.0));
    }

    #[test]
    fn unitize_edge_cases() {
        assert!(matches!(
            Vec2::ZERO.unitize(),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(Vec2::new(1e-13, 0.0).unitize().is_err());
        // Nearly-unit vectors are returned bit for bit.
        let n = Vec2::new(0.6, 0.8);
        assert_eq!(n.unitize().unwrap(), n);
        assert_eq!(
            Vec2::new(0.0, -7.0).unitize().unwrap(),
            Vec2::new(0.0, -1.0)
        );
    }

    #[test]
    fn angles() {
        let x = Vec2::new(1.0, 0.0);
        let y = Vec2::new(0.0, 2.0);
        assert_eq!(x.angle_between(x).unwrap(), 0.0);
        assert_eq!(x.angle_between(-x).unwrap(), PI);
        assert!(close(x.angle_between(y).unwrap(), PI / 2.0));
        assert!(close(x.ccw_angle_between(y).unwrap(), PI / 2.0));
        assert!(close(y.ccw_angle_between(x).unwrap(), 1.5 * PI));
        assert_eq!(x.ccw_angle_between(x).unwrap(), 0.0);
        // Tiny negative cross product snaps to 0 or PI.
        assert_eq!(x.ccw_angle_between(Vec2::new(1.0, -1e-13)).unwrap(), 0.0);
        assert_eq!(x.ccw_angle_between(Vec2::new(-1.0, -1e-13)).unwrap(), PI);
        assert!(x.angle_between(Vec2::ZERO).is_err());
        assert!(Vec2::ZERO.ccw_angle_between(x).is_err());
    }

    #[test]
    fn division_guard_and_comparisons() {
        let v = Vec2::new(1.0, 2.0);
        assert_eq!(v / 1e-13, v);
        assert_eq!(v / 2.0, Vec2::new(0.5, 1.0));
        assert!((Vec2::ZERO / 0.0).x.is_nan());
        assert!(v.approx_eq(Vec2::new(1.0 + 1e-13, 2.0)));
        assert!(!v.approx_ne(Vec2::new(1.0 + 1e-13, 2.0)));
        assert!(v.approx_ne(Vec2::new(1.0 + 1e-10, 2.0)));
        let nan = Vec2::new(f64::NAN, 0.0);
        assert!(!v.approx_eq(nan) && !v.approx_ne(nan));
        assert!(v.closer_than(0.0, v));
        assert!(!v.closer_than(-1.0, v));
    }

    #[test]
    fn misc() {
        let mut v = Vec2::new(1.0, 2.0);
        assert_eq!(v.swap_xy(), Vec2::new(2.0, 1.0));
        assert!(v.component(2).is_err());
        assert!(v.component_mut(5).is_err());
        v -= Vec2::new(1.0, 1.0);
        assert_eq!(v, Vec2::new(0.0, 1.0));
        assert!(v.is_zero(1.5));
        assert!(!v.is_zero(EFF_ZERO));
        assert_eq!(Vec2::from_xy(Vec3::new(1.0, 2.0, 3.0)), Vec2::new(1.0, 2.0));
        assert_eq!(Vec2::new(-3.0, 3.0).max_dimension(), 3.0);
        assert_eq!(sm_sqrt(-1.0), 0.0);
        assert_eq!(sm_sqrt(-0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(sm_acos(1.5), 0.0);
        assert_eq!(sm_asin(-1.5), -PI / 2.0);
        assert!(Vec2::new(f64::NAN, 0.0).length().is_nan());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
