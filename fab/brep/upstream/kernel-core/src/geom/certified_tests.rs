
    use super::*;

    #[test]
    fn next_up_keeps_signed_zero_subnormals_and_extreme_values() {
        let tiny = f64::from_bits(1);
        for (value, expected) in [
            (0.0, tiny),
            (-0.0, tiny),
            (tiny, 2.0 * tiny),
            (-tiny, -0.0),
            (1.0, 1.0 + f64::EPSILON),
            (-1.0, -1.0 + f64::EPSILON / 2.0),
            (f64::MAX, f64::INFINITY),
            (f64::NEG_INFINITY, -f64::MAX),
            (f64::INFINITY, f64::INFINITY),
        ] {
            assert_eq!(next_up(value).to_bits(), expected.to_bits());
        }
        assert!(next_up(f64::NAN).is_nan());
    }

    #[test]
    fn next_down_keeps_signed_zero_subnormals_and_extreme_values() {
        let tiny = f64::from_bits(1);
        for (value, expected) in [
            (0.0, -tiny),
            (-0.0, -tiny),
            (tiny, 0.0),
            (-tiny, -2.0 * tiny),
            (1.0, 1.0 - f64::EPSILON / 2.0),
            (-1.0, -1.0 - f64::EPSILON),
            (
                f64::MIN_POSITIVE,
                f64::from_bits(f64::MIN_POSITIVE.to_bits() - 1),
            ),
            (-f64::MAX, f64::NEG_INFINITY),
            (f64::INFINITY, f64::MAX),
            (f64::NEG_INFINITY, f64::NEG_INFINITY),
        ] {
            assert_eq!(next_down(value).to_bits(), expected.to_bits());
        }
        // Explicit payloads prove that neither sign nor payload is canonicalized.
        for bits in [0x7ff8_0000_0000_0042, 0xfff8_0000_0000_0042] {
            assert_eq!(next_down(f64::from_bits(bits)).to_bits(), bits);
        }
    }

    /// A bound below half an ulp of the value: the rounded sum is the value, but the exact one
    /// may be above it, so it is not proved at most the value (it was `Yes`).
    #[test]
    fn a_sum_that_rounds_down_onto_the_tolerance_is_undecided() {
        let b = Bounded {
            value: 1.0,
            bound: 1e-17,
        };
        assert_eq!(b.at_most(1.0), Verdict::Undecided);
        assert_eq!(b.at_most(1.0 + f64::EPSILON), Verdict::Yes);
        assert_eq!(b.above(1.0 - f64::EPSILON), Verdict::Yes);
    }

    #[test]
    fn a_bound_decides_only_what_it_proves() {
        let x = Bounded {
            value: 1.0,
            bound: 0.1,
        };
        assert_eq!(x.at_most(1.2), Verdict::Yes);
        assert_eq!(x.at_most(0.8), Verdict::No);
        assert_eq!(x.at_most(1.05), Verdict::Undecided);
        assert_eq!(x.above(0.8), Verdict::Yes);
        assert_eq!(x.above(1.05), Verdict::Undecided);
        let nan = Bounded {
            value: f64::NAN,
            bound: 0.0,
        };
        assert_eq!(nan.at_most(1.0), Verdict::Undecided);
    }

    /// A negative or NaN bound bounds nothing: it was a proved `Yes` (value + bound below the
    /// tolerance) for a value far above it.
    #[test]
    fn a_negative_bound_decides_nothing() {
        for bound in [-5.0, f64::NAN] {
            let x = Bounded { value: 1.0, bound };
            assert_eq!(x.at_most(0.5), Verdict::Undecided);
            assert_eq!(x.above(0.5), Verdict::Undecided);
        }
    }

    /// Points 1e-170 apart: the squares underflow and the computed distance is 0, which a
    /// relative bound alone (0 here) took as exact, proving the distance not above 0. Points
    /// 1e-160 apart: a computed distance off by about 1e-4 relatively, within the bound.
    #[test]
    fn an_underflowing_distance_keeps_an_absolute_bound() {
        let d = distance(Point3::new(1e-170, 0.0, 0.0), Point3::ZERO);
        assert_eq!(d.value, 0.0);
        assert_eq!(d.above(0.0), Verdict::Undecided);
        let d = distance(Point3::new(1e-160, 1e-160, 0.0), Point3::ZERO);
        assert!((d.value - 2.0_f64.sqrt() * 1e-160).abs() <= d.bound);
        assert_eq!(d.above(0.0), Verdict::Yes);
        assert_eq!(
            distance(Point3::new(1.0, 0.0, 0.0), Point3::ZERO).above(0.5),
            Verdict::Yes
        );
    }

    #[test]
    fn verdicts_combine() {
        use Verdict::{No, Undecided, Yes};
        assert_eq!(Yes.and(Yes), Yes);
        assert_eq!(Yes.and(Undecided), Undecided);
        assert_eq!(Undecided.and(No), No);
    }

    #[test]
    fn the_distance_of_a_3_4_5_triangle_is_exact() {
        let d = distance(Point3::new(3.0, 4.0, 0.0), Point3::ZERO);
        assert_eq!(d.value, 5.0);
        assert!(d.bound > 0.0 && d.bound < 1e-14);
    }

    #[test]
    fn a_unit_vector_is_the_kernel_s_and_refuses_what_it_cannot_make() {
        assert_eq!(
            unit(Vec3::new(3.0, 4.0, 0.0)),
            Some(Vec3::new(0.6, 0.8, 0.0))
        );
        assert_eq!(
            unit(Vec3::new(3.0, 4.0, 0.0)),
            Vec3::new(3.0, 4.0, 0.0).unitize().ok()
        );
        assert_eq!(unit(Vec3::new(f64::NAN, 0.0, 1.0)), None);
        assert_eq!(unit(Vec3::new(f64::INFINITY, 0.0, 1.0)), None);
        assert_eq!(unit(Vec3::new(1e-13, 0.0, 0.0)), None);
    }

    #[test]
    fn overflowing_squared_length_is_not_certified_as_a_unit_vector() {
        for v in [
            Vec3::new(1e155, 0.0, 0.0),
            Vec3::new(1e154, 1e154, 1e154),
            Vec3::new(3e200, -4e200, 0.0),
            Vec3::new(f64::MAX, 0.0, 0.0),
        ] {
            assert!(v.length_squared().is_infinite());
            assert_eq!(unit(v), None);
        }
        // Large inputs that do not overflow keep the existing certified result.
        let v = Vec3::new(3e100, -4e100, 0.0);
        assert_eq!(unit(v), v.unitize().ok());
        let u = unit(v).unwrap();
        assert!((u.x - 0.6).abs() <= unit_error());
        assert!((u.y + 0.8).abs() <= unit_error());
    }

    #[test]
    fn unit_vectors_at_a_known_angle() {
        // 60 degrees: 1 - cos = 1/2, |sin| = sqrt(3)/2.
        let a = Vec3::X;
        let b = Vec3::new(0.5, 0.75_f64.sqrt(), 0.0);
        let d = one_minus_dot(a, b, 0.0, 0.0);
        assert!((d.value - 0.5).abs() <= d.bound);
        let c = cross_length(a, b, 0.0, 0.0);
        assert!((c.value - 0.75_f64.sqrt()).abs() <= c.bound);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
