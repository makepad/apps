
    use super::{real, real_into};

    /// The exact text each value must keep: Part 21's form of the shortest round-tripping decimal
    /// (`{x:?}`), with a decimal point in the mantissa and the exponent written `E`. Pinned from
    /// the writer's behaviour before [`real_into`] replaced the allocating form, so the change
    /// cannot move a byte of a file.
    #[test]
    fn the_text_of_a_real_is_unchanged() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (-1.0, "-1.0"),
            (0.5, "0.5"),
            (0.1, "0.1"),
            (1.0 / 3.0, "0.3333333333333333"),
            (100.0, "100.0"),
            (1e15, "1000000000000000.0"),
            (1e16, "1.E16"),
            (1e17, "1.E17"),
            (1e-5, "1.E-5"),
            (1e-6, "1.E-6"),
            (1e-7, "1.E-7"),
            (1.5e-7, "1.5E-7"),
            (1.25e-7, "1.25E-7"),
            (-1e-7, "-1.E-7"),
            (2.5e20, "2.5E20"),
            (-2.5e20, "-2.5E20"),
            (3.0e100, "3.E100"),
            (1e308, "1.E308"),
            (f64::MAX, "1.7976931348623157E308"),
            (f64::MIN_POSITIVE, "2.2250738585072014E-308"),
            (5e-324, "5.E-324"),
            (f64::EPSILON, "2.220446049250313E-16"),
            (123456789012345678.0, "1.2345678901234568E17"),
            // Part 21 has no form for these: they are written as `0.`, counted by the writer.
            (f64::NAN, "0."),
            (f64::INFINITY, "0."),
            (f64::NEG_INFINITY, "0."),
        ];
        for &(x, want) in cases {
            assert_eq!(real(x), want, "real({:?})", x.to_bits());
            let mut into = String::new();
            real_into(x, &mut into);
            assert_eq!(into, want, "real_into({:?})", x.to_bits());
        }
    }

    /// Every finite `f64`'s shortest form fits the stack buffer, so the allocating fallback of
    /// [`real_into`] is never taken and the text stays exact for the whole domain.
    #[test]
    fn a_finite_reals_text_fits_the_stack_buffer() {
        let longest = [f64::MAX, f64::MIN, f64::MIN_POSITIVE, 5e-324, -f64::MAX, -1.7976931348623157e308, -0.30000000000000004, 9007199254740993.0];
        for x in longest {
            assert!(format!("{x:?}").len() < super::REAL_MAX, "{x:?} is longer than REAL_MAX");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
