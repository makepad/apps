
    #[test]
    fn the_plain_value_vector_round_trips_bit_for_bit() {
        for v in [
            Vec3::new(1.0, -2.5, 3e-300),
            Vec3::new(-0.0, f64::INFINITY, f64::NAN),
            Vec3::UNDEF,
        ] {
            let plain: cad_values::Vec3 = v.into();
            let back = Vec3::from(plain);
            for (a, b) in [
                (v.x, back.x),
                (v.y, back.y),
                (v.z, back.z),
                (v.x, plain.x),
                (v.y, plain.y),
                (v.z, plain.z),
            ] {
                assert_eq!(a.to_bits(), b.to_bits());
            }
        }
    }

    #[test]
    fn signed_unit_angles_keep_orientation_and_choose_positive_half_turns() {
        for (normal, start, quarter) in [
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::X, Vec3::Y, Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (Vec3::new(0.0, 0.6, 0.8), Vec3::X, Vec3::new(0.0, 0.8, -0.6)),
        ] {
            assert_eq!(normal.signed_unit_angle(start, start).unwrap(), 0.0);
            assert!((normal.signed_unit_angle(start, quarter).unwrap() - PI / 2.0).abs() < 1e-15);
            assert!((normal.signed_unit_angle(quarter, start).unwrap() + PI / 2.0).abs() < 1e-15);
            assert_eq!(normal.signed_unit_angle(start, -start).unwrap(), PI);
        }
        for tiny in [-5e-13, -0.0, 0.0, 5e-13] {
            assert_eq!(
                Vec3::Z
                    .signed_unit_angle(Vec3::X, Vec3::new(-1.0, tiny, 0.0))
                    .unwrap(),
                PI
            );
        }
        for tiny in [-2e-12_f64, 2e-12] {
            assert_eq!(
                Vec3::Z
                    .signed_unit_angle(Vec3::X, Vec3::new(-1.0, tiny, 0.0))
                    .unwrap(),
                det::atan2(tiny, -1.0)
            );
        }
    }

    #[test]
    fn signed_unit_angles_refuse_invalid_frames_without_normalising_them() {
        for invalid in [
            Vec3::ZERO,
            Vec3::X * 2.0,
            Vec3::new(f64::NAN, 0.0, 0.0),
            Vec3::new(0.0, f64::INFINITY, 0.0),
            Vec3::new(1e300, 1e300, 0.0),
        ] {
            assert!(invalid.signed_unit_angle(Vec3::X, Vec3::Y).is_err());
            assert!(Vec3::Z.signed_unit_angle(invalid, Vec3::Y).is_err());
            assert!(Vec3::Z.signed_unit_angle(Vec3::X, invalid).is_err());
        }
        assert!(Vec3::Z.signed_unit_angle(Vec3::Z, Vec3::X).is_err());
        assert!(Vec3::Z.signed_unit_angle(Vec3::X, Vec3::Z).is_err());
    }

    #[test]
    fn distance_along_is_signed_and_ignores_the_sideways_offset() {
        let (o, d) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 1.0, 0.0));
        assert!((Vec3::new(9.0, 6.0, -4.0).distance_along(o, d) - 4.0).abs() < 1e-12);
        assert!((Vec3::new(1.0, -1.0, 3.0).distance_along(o, d) + 3.0).abs() < 1e-12);
        assert_eq!(o.distance_along(o, d), 0.0);
    }

    use super::*;

    #[test]
    fn direction_cosine_checks_lengths_and_normalizes() {
        let x = Vec3::new(2.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 3.0, 0.0);
        let min = 1e-9;
        assert_eq!(x.direction_cosine(y, min), Some(0.0));
        assert_eq!(x.direction_cosine(-x, min), Some(-1.0));
        assert_eq!(x.direction_cosine(x, min), Some(1.0));
        assert_eq!(x.direction_cosine(Vec3::new(min, 0.0, 0.0), min), None);
        assert_eq!(Vec3::new(0.0, 0.0, 0.0).direction_cosine(x, min), None);
        assert_eq!(Vec3::new(f64::NAN, 0.0, 0.0).direction_cosine(x, min), None);
        assert_eq!(x.direction_cosine(y, f64::NAN), None);
        assert_eq!(x.direction_cosine(y, -1.0), None);
    }

    /// A side with normal X, turned about Z to square with a line.
    #[test]
    fn square_turn_folds_to_the_nearer() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let turn = |l: [f64; 3]| z.square_turn(x, Vec3::from(l)).unwrap();
        assert!(turn([0.0, 1.0, 0.0]).abs() < 1e-12);
        assert!((turn([1.0, 1.0, 5.0]) + PI / 4.0).abs() < 1e-12);
        assert!((turn([1.0, 0.0, 0.0]) - PI / 2.0).abs() < 1e-12);
        assert!(z.square_turn(x, z).is_err());
        assert!(z.square_turn(x, Vec3::new(f64::NAN, 0.0, 0.0)).is_err());
        // Huge and tiny finite vectors: the same turn, never NaN.
        assert!((turn([1e200, 1e200, 0.0]) + PI / 4.0).abs() < 1e-12);
        assert!(
            (z.square_turn(x * 1e300, Vec3::new(1e-300, 1e-300, 0.0))
                .unwrap()
                + PI / 4.0)
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn a_direction_takes_the_sense_of_another_and_none_without_length() {
        let y = Vec3::new(0.1, 1.0, 0.0);
        assert_eq!(
            Vec3::new(0.0, -2.0, 0.0).with_sense_of(y),
            Some(Vec3::new(0.0, 2.0, 0.0))
        );
        assert_eq!(
            Vec3::new(0.0, 2.0, 0.0).with_sense_of(y),
            Some(Vec3::new(0.0, 2.0, 0.0))
        );
        // Not along one line at all: the sense of the nearer half.
        assert_eq!(
            Vec3::new(1.0, -1.0, 0.0).with_sense_of(Vec3::new(0.0, 1.0, 0.0)),
            Some(Vec3::new(-1.0, 1.0, 0.0))
        );
        assert_eq!(Vec3::new(0.0, 0.0, 0.0).with_sense_of(y), None);
        assert_eq!(y.with_sense_of(Vec3::new(0.0, 0.0, 0.0)), None);
        assert_eq!(Vec3::new(f64::NAN, 1.0, 0.0).with_sense_of(y), None);
        // Squared lengths that overflow keep their sense (#21447 review).
        assert_eq!(
            Vec3::new(1e200, 0.0, 0.0).with_sense_of(Vec3::new(-1.0, 0.0, 0.0)),
            Some(Vec3::new(-1e200, 0.0, 0.0))
        );
        assert_eq!(
            Vec3::new(0.0, 1e200, 0.0).with_sense_of(Vec3::new(0.0, 1e300, 0.0)),
            Some(Vec3::new(0.0, 1e200, 0.0))
        );
        // Tiny but above the zero-length tolerance: still compared.
        assert_eq!(
            Vec3::new(0.0, -1e-9, 0.0).with_sense_of(y),
            Some(Vec3::new(0.0, 1e-9, 0.0))
        );
    }

    /// Fuzz regression: when `|v|^2` overflows, the unit vector underflows to
    /// zero and upstream fails after writing the x and z out-params.
    #[test]
    fn ortho_vectors_on_overflow() {
        let v = Vec3::new(1.0, -1.0, -1e300);
        assert!(v.make_unit_ortho_vectors(None).is_err());
        let [x, y, z] = v.unit_ortho_vectors_on_failure();
        let x = x.unwrap();
        assert_eq!(x.length_squared(), 0.0);
        assert!(y.is_none());
        assert_eq!(z, Some(x.cross(Vec3::new(0.0, 0.0, 1.0))));
        assert_eq!(
            Vec3::ZERO.unit_ortho_vectors_on_failure(),
            [Some(Vec3::Z), None, None]
        );
    }
    use crate::math::EFF_ZERO_DEG;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= EFF_ZERO
    }

    fn close3(v: Vec3, x: f64, y: f64, z: f64) -> bool {
        close(v.x, x) && close(v.y, y) && close(v.z, z)
    }

    /// `my_test_vector3d` (`tests/prog_test/src/smCurveTest.cpp:1907`), owned parts.
    #[test]
    fn upstream_my_test_vector3d() {
        let mut v2 = Vec3::new(0.5, 1.2, 2.2);
        assert!(v2.is_initialized());
        v2.set_uninitialized();
        assert!(!v2.is_initialized());

        let mut v3 = Vec3::from([1.0, 2.0, 2.0]);
        assert!(close(v3.length_squared(), 9.0));
        let mut v4 = Vec3::UNDEF;
        assert!(!v4.is_initialized());
        v4 = Vec3::new(3.0, 4.0, 0.0);
        assert!(close(v4.length(), 5.0));
        let mut v5 = v4;
        v4 = -v4;
        let mut v6 = v5;
        v6 += v4;
        assert!(close3(v6, 0.0, 0.0, 0.0));
        v6 -= v4;
        assert!(close3(v6, 3.0, 4.0, 0.0));

        v3 = v3.unitize().unwrap();
        assert!(close(v3.length(), 1.0));
        assert!(close(v3.dot(v3), 1.0));

        let v8 = Vec3::new(5.0, 1.0, 2.0);
        let v9 = Vec3::new(1.0, 3.0, 6.0);
        assert!(close(v8.distance(v9), 6.0));
        assert!(close(v8.angle_between(v9).unwrap(), 1.0022805307621478));
        v5 = Vec3::new(0.0, 0.0, 1.0);
        assert!(close(
            v5.ccw_angle_between(v8, v9).unwrap(),
            1.0516502125483738
        ));
        assert!(close(v8.distance_squared(v4), 93.0));
        assert!(!v8.closer_than(1.0, v9));
        assert!(close(v8.min_dimension(), 1.0));
        assert!(close(v8.max_dimension(), 5.0));

        let v10 = Vec3::new(-5.0, -1.0, -2.0);
        assert_eq!(v10 + v8, Vec3::ZERO);
        assert_eq!(v8 - v8, Vec3::ZERO);
        let mut v11 = v8 * 2.0;
        assert!(close3(v11, 10.0, 2.0, 4.0));
        v11 *= 3.0;
        assert!(close3(v11, 30.0, 6.0, 12.0));
        assert!(close3(v8 / 2.0, 2.5, 0.5, 1.0));
        v11 /= 2.0;
        assert!(close3(v11, 15.0, 3.0, 6.0));
        assert!(close3(v8.multiply(v9), 5.0, 3.0, 12.0));
        assert_eq!(v8.component(0), 5.0);
        *v11.component_mut(1).unwrap() = 7.0;
        assert_eq!(v11.y, 7.0);

        let mut tmp0 = Vec3::new(0.0, 0.0, 1.0);
        let mut tmp1 = Vec3::new(0.0, 1.0, 0.0);
        let mut v21 = Vec3::between(tmp0, tmp1);
        assert!(close3(v21, 0.0, 1.0, -1.0));
        let mut v22 = Vec3::from(Vec2::new(1.0, 0.0));
        assert!(close3(v22, 1.0, 0.0, 0.0));
        assert!(!v21.is_undef());

        tmp0 = Vec3::new(1.0, 1.0, 1.0);
        tmp1 = Vec3::new(3.0, 3.0, 3.0);
        assert!(tmp0.is_colinear_with(tmp1, Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)));
        assert!(tmp0.is_parallel_to(tmp1, 0.000001));
        tmp1 = Vec3::new(-3.0, 2.0, 1.0);
        assert!(tmp0.is_perpendicular_to(tmp1, 0.000001));
        v21 = Vec3::new(0.0, 2.0, 1.0);
        assert!(tmp0.is_inside_sector(tmp1, v21, v22));
        assert!(close(tmp0.triple_product(v21, v22), -1.0));

        tmp0 = Vec3::new(0.0, 1.0, 0.0);
        tmp1 = Vec3::new(0.0, 2.0, 1.0);
        let [x, y, z] = tmp0.make_unit_ortho_vectors(Some(tmp1)).unwrap();
        assert!(close3(x, 0.0, 1.0, 0.0));
        assert!(close3(y, 0.0, 0.0, 1.0));
        assert!(close3(z, 1.0, 0.0, 0.0));
        v22 = y;

        tmp1 = tmp1.unitize_or_z();
        assert!(close3(tmp0.project_to_plane(tmp1), 0.0, 0.2, -0.4));
        assert!(close3(
            tmp0.project_point_to_plane(v22, tmp1),
            0.0,
            0.6,
            -0.2
        ));

        let half_pi = core::f64::consts::FRAC_PI_2;
        tmp1 = Vec3::new(0.0, 0.0, 1.0);
        assert!(close3(
            tmp0.rotate_vec_about_axis(tmp1, half_pi),
            -1.0,
            0.0,
            0.0
        ));
        assert!(close3(tmp0.normal_in_plane(tmp1), 0.0, 0.0, 1.0));
        assert!(close3(tmp0.unitized_derivative(tmp1), 0.0, 0.0, 1.0));

        let tmp2 = Vec3::ZERO;
        let [d1, d2] = tmp0.unitized_derivative2(tmp1, tmp2).unwrap();
        assert!(close3(d1, 0.0, 0.0, 1.0));
        assert!(close3(d2, 0.0, -1.0, 0.0));
        let [d1, d2, d3] = tmp0.unitized_derivative3(tmp1, tmp2, Vec3::ZERO).unwrap();
        assert!(close3(d1, 0.0, 0.0, 1.0));
        assert!(close3(d2, 0.0, -1.0, 0.0));
        assert!(close3(d3, 0.0, 0.0, -3.0));

        let dc = tmp0.derivative_of_cross_product(tmp1, Vec3::new(-1.0, 0.0, 0.0), Vec3::ZERO);
        assert!(close3(dc, 0.0, 1.0, 0.0));

        let sol = Vec3::new(0.0, 3.0, 6.0)
            .solve_two_linear_equations(Vec3::new(5.0, 2.0, 9.0))
            .unwrap();
        assert!(close(sol.x, 1.0) && close(sol.y, 2.0));

        let mut a = Vec3::new(2.0, 3.0, 1.0);
        let mut b = Vec3::new(4.0, 1.0, 5.0);
        core::mem::swap(&mut a, &mut b);
        assert!(close3(a.cross(b), -14.0, 6.0, 10.0));

        assert!(Vec3::new(3.0, 6.0, 5.0).approx_eq(Vec3::new(3.0, 6.0, 5.0)));
        assert!(!Vec3::new(3.0, 6.0, 5.0).approx_eq(Vec3::new(3.0, 7.0, 5.0)));
    }

    #[test]
    fn unitize_edge_cases() {
        assert!(matches!(
            Vec3::ZERO.unitize(),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(Vec3::new(1e-13, 0.0, 0.0).unitize_or_z(), Vec3::Z);
        let n = Vec3::new(0.6, 0.0, 0.8);
        assert_eq!(n.unitize().unwrap(), n);
        assert_eq!(
            Vec3::new(3.0, 0.0, 4.0).unitize().unwrap(),
            Vec3::new(0.6, 0.0, 0.8)
        );
    }

    #[test]
    fn length_and_unit_holds_at_any_finite_length() {
        // (3, 0, 4) scaled so its squared length underflows or overflows
        let unit = Vec3::new(0.6, 0.0, 0.8);
        for s in [1.0, 1e-200, 1e200, 1e-300, 1e300] {
            let (length, u) = Vec3::new(3.0 * s, 0.0, 4.0 * s).length_and_unit().unwrap();
            assert!((length / s - 5.0).abs() < 1e-12, "{s:e}: {length:e}");
            assert!((u - unit).length() < 1e-15, "{s:e}: {u:?}");
        }
        let (length, u) = Vec3::new(f64::MAX, f64::MAX, 0.0)
            .length_and_unit()
            .unwrap();
        assert_eq!(length, f64::INFINITY);
        let half = core::f64::consts::FRAC_1_SQRT_2;
        assert!((u - Vec3::new(half, half, 0.0)).length() < 1e-15, "{u:?}");
        for v in [
            Vec3::ZERO,
            Vec3::new(-0.0, 0.0, -0.0),
            Vec3::new(f64::NAN, 0.0, 1.0),
            Vec3::new(0.0, f64::NEG_INFINITY, 1.0),
        ] {
            assert_eq!(v.length_and_unit(), None, "{v:?}");
        }
    }

    #[test]
    fn a_canonical_axis_direction_is_one_orientation_at_any_scale() {
        let half = core::f64::consts::FRAC_1_SQRT_2;
        // unit vectors: the largest component turns positive, the first of equal ones decides
        for (v, expected) in [
            (Vec3::new(0.0, -1.0, 0.0), Vec3::Y),
            (Vec3::new(0.0, 0.0, 1.0), Vec3::Z),
            (Vec3::new(half, -half, 0.0), Vec3::new(half, -half, 0.0)),
            (Vec3::new(-half, half, 0.0), Vec3::new(half, -half, 0.0)),
        ] {
            assert_eq!(v.canonical_axis_direction(), expected, "{v:?}");
        }
        // X within a relative 1e-12 of the larger Y still ties first, whichever way the axis points
        let (x, y) = (half, half * (1.0 + 1e-12));
        for v in [Vec3::new(-x, y, 0.0), Vec3::new(x, -y, 0.0)] {
            assert_eq!(v.canonical_axis_direction(), Vec3::new(x, -y, 0.0), "{v:?}");
        }
        // below 1e-9 a zero component never decides; the length is kept
        for (y, z) in [(1e-10, 0.0), (0.0, 1e-200), (0.0, 5e-324)] {
            for sign in [1.0, -1.0] {
                let v = Vec3::new(0.0, sign * y, sign * z);
                assert_eq!(v.canonical_axis_direction(), Vec3::new(0.0, y, z), "{v:?}");
            }
        }
        assert_eq!(Vec3::ZERO.canonical_axis_direction(), Vec3::ZERO);
    }

    /// An axis comes out unit and pointing its largest component positive, whichever way it
    /// was given; a vector too short or not finite has no direction.
    #[test]
    fn a_unit_axis_direction_is_unit_and_oriented() {
        let unit = |x, y, z| Vec3::new(x, y, z).unit_axis_direction(1e-9);
        assert_eq!(unit(0.0, -2.0, 0.0), Some(Vec3::Y));
        assert_eq!(unit(0.0, 0.0, 4.0), Some(Vec3::Z));
        assert_eq!(unit(-3.0, 4.0, 0.0), Some(Vec3::new(-0.6, 0.8, 0.0)));
        assert_eq!(unit(0.0, 0.0, 0.0), None);
        assert_eq!(unit(1e-10, 0.0, 0.0), None);
        assert_eq!(unit(f64::NAN, 1.0, 0.0), None);
        assert_eq!(unit(f64::INFINITY, 0.0, 0.0), None);
    }

    #[test]
    fn degenerate_paths() {
        // Zero-length self: derivatives pass through.
        let d = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(Vec3::ZERO.unitized_derivative(d), d);
        assert_eq!(Vec3::ZERO.unitized_derivative2(d, -d), Err([d, -d]));
        assert_eq!(Vec3::ZERO.unitized_derivative3(d, d, d), Err([d, d, d]));
        // Zero vectors are neither parallel nor perpendicular.
        assert_eq!(Vec3::ZERO.parallel_sense(Vec3::X, 1.0), (false, None));
        assert!(!Vec3::X.is_perpendicular_to(Vec3::ZERO, 1.0));
        assert_eq!(
            Vec3::X.parallel_sense(-Vec3::X, EFF_ZERO_DEG),
            (true, Some(true))
        );
        assert!(Vec3::X.angle_between(Vec3::ZERO).is_err());
        // Parallel to the projection axis gives 0.
        assert_eq!(Vec3::Z.ccw_angle_between(Vec3::Z, Vec3::X).unwrap(), 0.0);
        assert!(close(
            Vec3::Z.ccw_angle_between(Vec3::Y, Vec3::X).unwrap(),
            -PI / 2.0
        ));
        assert!(Vec3::ZERO.make_unit_ortho_vectors(None).is_err());
        let [x, y, z] = Vec3::new(0.0, 5.0, 0.0)
            .make_unit_ortho_vectors(None)
            .unwrap();
        assert_eq!((x, y, z), (Vec3::Y, Vec3::Z, Vec3::X));
        assert!(Vec3::new(1.0, 2.0, 3.0)
            .solve_two_linear_equations(Vec3::new(2.0, 4.0, 6.0))
            .is_err());
        // Rotation about the vector itself is the identity.
        assert_eq!(Vec3::Z.rotate_vec_about_axis(Vec3::Z, 1.0), Vec3::Z);
        assert!(Vec3::X.is_colinear_with(Vec3::Y, Vec3::X, Vec3::X));
    }

    #[test]
    fn operators_and_predicates() {
        let mut v = Vec3::new(1.0, 2.0, 3.0);
        v /= 1e-13;
        assert_eq!(v, Vec3::new(1.0, 2.0, 3.0));
        let mut z = Vec3::ZERO;
        z /= 0.0;
        assert_eq!(z, Vec3::ZERO);
        assert!((Vec3::ZERO / 0.0).x.is_nan());
        assert_eq!(v.component(3), 0.0);
        assert!(v.component_mut(3).is_err());
        assert!(Vec3::UNDEF.approx_eq(Vec3::UNDEF));
        assert!(!Vec3::UNDEF.approx_eq(v));
        assert!(Vec3::new(f64::NAN, 0.0, 0.0).is_undef());
        assert!(Vec3::new(1e19, 0.0, 0.0).is_undef());
        assert!(!Vec3::new(1e17, 0.0, 0.0).is_undef());
        assert!(Vec3::new(0.0, 0.0, NOZ).is_2d());
        assert_eq!(
            Vec3::from_nl([2.0, 4.0, NOZ, 2.0]),
            Vec3::new(1.0, 2.0, 0.0)
        );
        assert_eq!(
            Vec3::from_nl([2.0, 4.0, 6.0, NOW]),
            Vec3::new(2.0, 4.0, 6.0)
        );
        assert_eq!(sqrt(-1.0), 0.0);
        assert_eq!(cbrt(27.0), 3.0);
        assert_eq!(acos(1.5), 0.0);
        assert_eq!(acos(-1.5), PI);
        assert_eq!(asin(-1.5), -PI / 2.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
