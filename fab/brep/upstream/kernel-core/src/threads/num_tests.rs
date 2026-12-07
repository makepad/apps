
    use super::*;

    fn d(s: &str) -> Decimal {
        Decimal::parse(s).unwrap()
    }

    #[test]
    fn py_round_takes_the_exact_binary_value() {
        // 2.675 is 2.67499999999999982236431605997495353221893310546875 in binary: Python gives 2.67.
        assert_eq!(py_round(2.675, 2), Some(2.67));
        // 0.125 and 0.375 are exact halves: the tie goes to the even digit.
        assert_eq!(py_round(0.125, 2), Some(0.12));
        assert_eq!(py_round(0.375, 2), Some(0.38));
        assert_eq!(py_round(2.5, 0), Some(2.0));
        assert_eq!(py_round(-0.125, 2), Some(-0.12));
        // 25.4 x 0.073 is 1.8541999999999998 in floating point; four places give 1.8542.
        assert_eq!(py_round(0.073 * 25.4, 4), Some(1.8542));
        assert_eq!(py_round(1e300, 4), Some(1e300));
        assert_eq!(py_round(f64::NAN, 4), None);
        assert_eq!(py_round(f64::INFINITY, 4), None);
        assert_eq!(py_round(1.0, 99), None);
        assert_eq!(py_round(5e-324, 4), Some(0.0));
    }

    #[test]
    fn py_round_int_is_half_even() {
        assert_eq!(py_round_int(0.5), Some(0));
        assert_eq!(py_round_int(1.5), Some(2));
        assert_eq!(py_round_int(-2.5), Some(-2));
        assert_eq!(py_round_int(2.4999999999999996), Some(2));
        assert_eq!(py_round_int(f64::NAN), None);
        assert_eq!(py_round_int(1e30), None);
    }

    #[test]
    fn exact_makes_a_half_a_half() {
        // 0.3 * 0.0055 is 0.0016499999999999998 as a float; at twelve places it is the decimal 0.00165.
        let x = Decimal::exact(0.3 * 0.0055, 12).unwrap();
        assert_eq!(x, d("0.00165"));
        assert_eq!(x.quantize(4, Rounding::HalfEven).unwrap(), d("0.0016"));
        assert_eq!(x.quantize(4, Rounding::HalfUp).unwrap(), d("0.0017"));
        // 0.004850 is a tie at four places: even gives 0.0048.
        assert_eq!(
            d("0.004850").quantize(4, Rounding::HalfEven).unwrap(),
            d("0.0048")
        );
        assert_eq!(
            d("0.004950").quantize(4, Rounding::HalfEven).unwrap(),
            d("0.0050")
        );
        assert_eq!(
            d("-0.00485").quantize(4, Rounding::HalfEven).unwrap(),
            d("-0.0048")
        );
        assert_eq!(
            d("-0.00485").quantize(4, Rounding::HalfUp).unwrap(),
            d("-0.0049")
        );
    }

    #[test]
    fn quantize_modes() {
        let x = d("1.23451");
        assert_eq!(x.quantize(4, Rounding::Ceiling).unwrap(), d("1.2346"));
        assert_eq!(x.quantize(4, Rounding::Floor).unwrap(), d("1.2345"));
        assert_eq!(
            d("-1.23451").quantize(4, Rounding::Ceiling).unwrap(),
            d("-1.2345")
        );
        assert_eq!(
            d("-1.23451").quantize(4, Rounding::Floor).unwrap(),
            d("-1.2346")
        );
        assert_eq!(
            d("-1.23459").quantize(4, Rounding::Down).unwrap(),
            d("-1.2345")
        );
        assert_eq!(d("1.23441").quantize(4, Rounding::Up).unwrap(), d("1.2345"));
        // Quantizing up adds zeros and keeps the value.
        let y = d("0.3").quantize(4, Rounding::HalfEven).unwrap();
        assert_eq!((y.coefficient(), y.scale()), (3000, 4));
        assert_eq!(y.to_string(), "0.3000");
    }

    #[test]
    fn decimal_arithmetic_is_exact_and_checked() {
        assert_eq!(d("0.1").checked_add(d("0.2")).unwrap(), d("0.3"));
        assert_eq!(
            d("1.95").checked_mul(d("0.004850")).unwrap(),
            d("0.0094575")
        );
        assert_eq!(
            d("0.6234").checked_sub(d("0.0016")).unwrap().to_f64(),
            Some(0.6218)
        );
        let big = Decimal::new(i128::MAX, 0).unwrap();
        assert_eq!(big.checked_add(d("1")), None);
        assert_eq!(big.checked_mul(d("2")), None);
        assert_eq!(Decimal::new(1, 99), None);
        assert_eq!(Decimal::parse("1e5"), None);
        assert_eq!(Decimal::parse(""), None);
        assert_eq!(Decimal::parse("-"), None);
        assert_eq!(Decimal::parse("."), None);
        assert_eq!(Decimal::parse("1.2.3"), None);
        assert_eq!(
            Decimal::parse("99999999999999999999999999999999999999999"),
            None
        );
        assert_eq!(Decimal::from_f64_repr(f64::NAN), None);
        assert_eq!(Decimal::from_f64_repr(1e300), None);
        assert_eq!(Decimal::from_f64_repr(0.1).unwrap(), d("0.1"));
        // Python's 28 digits: Decimal('1E25').quantize(Decimal('0.001')) raises InvalidOperation (29 digits), and a
        // product of 29 digits would be rounded.
        assert_eq!(
            d("10000000000000000000000000").quantize(3, Rounding::HalfEven),
            None
        );
        assert!(d("1000000000000000000000000")
            .quantize(3, Rounding::HalfEven)
            .is_some());
        assert_eq!(half_even(1e26, 3), None);
        assert_eq!(d("99999999999999").checked_mul(d("999999999999999")), None);
        assert!(d("9999999999999")
            .checked_mul(d("999999999999999"))
            .is_some());
        assert_eq!(d("0.30"), d("0.3"));
        assert!(d("-1") < d("0.001"));
    }

    #[test]
    fn half_up_is_the_numlib_expression() {
        assert_eq!(r4(0.12345), Some(0.1235));
        assert_eq!(r4(0.21875), Some(0.2188));
        // 1e-9 is added after scaling: a value 1e-9 of a unit below the half does not reach it
        assert_eq!(r4(0.123449999), Some(0.1234));
        // the float 0.3 * 0.0055 times 10000 is 16.499999999999996; the added 1e-9 takes it up
        assert_eq!(r4(0.3 * 0.0055), Some(0.0017));
        assert_eq!(r4(0.12344), Some(0.1234));
        assert_eq!(half_up(f64::NAN, 4), None);
        assert_eq!(half_up(1.0, 40), None);
        assert_eq!(half_up(1e300, 22), None);
    }

    #[test]
    fn half_even_is_the_numlib_expression() {
        assert_eq!(half_even(0.21875, 4), Some(0.2188));
        assert_eq!(half_even(0.23125, 4), Some(0.2312));
        assert_eq!(half_even(f64::INFINITY, 4), None);
    }

    #[test]
    fn as_printed_and_two_figures() {
        assert_eq!(as_printed(5.0 / 32.0), Some(0.1562));
        assert_eq!(as_printed(3.0 / 32.0), Some(0.0938));
        assert_eq!(two_figures(0.0345), Some(0.035));
        assert_eq!(two_figures(6.0), Some(6.0));
        assert_eq!(two_figures(1234.0), Some(1200.0));
        assert_eq!(two_figures(0.0), None);
        assert_eq!(two_figures(-1.0), None);
        assert_eq!(two_figures(f64::NAN), None);
        // Python raises OverflowError: 10 ** 325 is too large for a float.
        assert_eq!(two_figures(1e-320), None);
        assert_eq!(two_figures(5e-324), None);
        // Python gives inf.
        assert_eq!(two_figures(f64::MAX), None);
        // Each value as python -I gives numlib.two_figures' expression for it.
        for (x, want) in [
            (1000.0, 1000.0),
            (0.001, 0.001),
            (100.0, 100.0),
            (999.9999999999999, 1000.0),
            (0.0009999999999999998, 0.001),
            (1e-5, 1e-5),
            (0.000125, 0.00013),
            (1e-25, 1e-25),
            (3.45e-30, 3.5e-30),
            (1e300, 1e300),
        ] {
            assert_eq!(two_figures(x), Some(want), "{x}");
        }
    }

    #[test]
    fn the_sign_of_zero_is_pythons() {
        // int(-1.5 + 0.5 + 1e-9) / 1 is 0 / 1, which is +0.0 in Python.
        let z = half_up(-1.5, 0).unwrap();
        assert!(z == 0.0 && z.is_sign_positive());
        let z = half_up(-0.125, 1).unwrap();
        assert!(z == 0.0 && z.is_sign_positive());
        assert_eq!(half_up(-1.56, 1), Some(-1.5));
        // Decimal('-0.5').quantize(Decimal(1), rounding=ROUND_HALF_EVEN) is Decimal('-0'): float -0.0.
        for (x, n) in [(-0.5, 0), (-0.125, 0), (-0.0, 2), (-1e-5, 2)] {
            let z = half_even(x, n).unwrap();
            assert!(z == 0.0 && z.is_sign_negative(), "{x} {n}");
        }
        let z = py_round(-0.4, 0).unwrap();
        assert!(z == 0.0 && z.is_sign_negative());
        let nz = d("-0.0");
        assert!(nz.is_sign_negative() && nz == Decimal::ZERO);
        assert_eq!(nz.to_string(), "-0.0");
        assert!(nz.to_f64().unwrap().is_sign_negative());
        assert_eq!(
            d("-0.00001")
                .quantize(2, Rounding::HalfEven)
                .unwrap()
                .to_string(),
            "-0.00"
        );
        assert_eq!(
            d("-0.004")
                .quantize(2, Rounding::Ceiling)
                .unwrap()
                .to_string(),
            "-0.00"
        );
        assert!(Decimal::exact(-0.0, 12).unwrap().is_sign_negative());
        assert!(Decimal::from_f64_repr(-0.0).unwrap().is_sign_negative());
        // Python: -0 + 0 is 0, -0 + -0 is -0, 1 - 1 is 0, -0 - 0 is -0, -1 * 0 is -0, -1 * -0 is 0.
        assert!(!nz.checked_add(d("0")).unwrap().is_sign_negative());
        assert!(nz.checked_add(d("-0")).unwrap().is_sign_negative());
        assert!(!d("1").checked_sub(d("1")).unwrap().is_sign_negative());
        assert!(nz.checked_sub(d("0")).unwrap().is_sign_negative());
        assert!(d("-1").checked_mul(d("0")).unwrap().is_sign_negative());
        assert!(!d("-1").checked_mul(d("-0")).unwrap().is_sign_negative());
    }

    #[test]
    fn decimals_compare_exactly_near_the_limits() {
        let max = Decimal::new(i128::MAX, 0).unwrap();
        let max_less_one = Decimal::new(i128::MAX - 1, 0).unwrap();
        let min = Decimal::new(i128::MIN, 0).unwrap();
        let small_big = Decimal::new(i128::MAX, 36).unwrap(); // 170.14...
        let small_big_negative = Decimal::new(i128::MIN + 1, 36).unwrap(); // -170.14...
        let tiny = Decimal::new(1, 36).unwrap();
        assert!(max > max_less_one);
        assert_ne!(max, max_less_one);
        assert!(Decimal::new(171, 0).unwrap() > small_big);
        assert!(Decimal::new(170, 0).unwrap() < small_big);
        assert!(Decimal::new(-171, 0).unwrap() < small_big_negative);
        assert!(Decimal::new(-170, 0).unwrap() > small_big_negative);
        assert!(max > small_big && min < small_big_negative);
        assert!(max > tiny && tiny > Decimal::ZERO);
        // Different values never compare equal, and the order is transitive.
        let xs = [
            max,
            max_less_one,
            min,
            small_big,
            small_big_negative,
            tiny,
            Decimal::ZERO,
            d("170"),
            d("-171"),
        ];
        for a in xs {
            for b in xs {
                if a == b {
                    assert_eq!(a.to_string(), b.to_string());
                }
                for c in xs {
                    if a < b && b < c {
                        assert!(a < c);
                    }
                }
            }
        }
    }

    #[test]
    fn mm_as_written_rounds_the_product() {
        assert_eq!(mm_as_written(0.6234), Some(15.8344));
        assert_eq!(mm_as_written(0.073), Some(1.8542));
        assert_eq!(mm_as_written(f64::NAN), None);
    }

    // Moved here with `r40_step`, `r40_value` and `r40_printed` from the metric family (`r40_steps_round_by_ratio`)
    // and with the R40 rounding of the trapezoidal family.
    #[test]
    fn r40_steps_round_by_ratio() {
        assert_eq!(r40_value(80), Some(100.0));
        assert_eq!(r40_value(0), Some(1.0));
        assert_eq!(r40_printed(80 - 40 + 15), Some(24.0)); // 23.6 printed as 24
        assert_eq!(r40_printed(80 + 15), Some(236.0));
        // 102.96 is the boundary between 100 and 106.
        assert_eq!(r40_step(102.95, R40Tie::Larger), Some(80));
        assert_eq!(r40_step(102.97, R40Tie::Larger), Some(81));
        assert_eq!(r40_step(100.0, R40Tie::Larger), Some(80));
        assert_eq!(r40_step(97.5, R40Tie::Larger), Some(80)); // sqrt(95 * 100) = 97.47
        assert_eq!(r40_step(97.4, R40Tie::Larger), Some(79));
        assert_eq!(r40_step(f64::NAN, R40Tie::Larger), None);
        assert_eq!(r40_step(0.0, R40Tie::Larger), None);
        // 1.03 squared is 1.0609, above 1 x 1.06: the larger; 1.029 the smaller.
        assert_eq!(r40_step(1.03, R40Tie::Smaller), Some(1));
        assert_eq!(r40_step(1.029, R40Tie::Smaller), Some(0));
        assert_eq!(r40_step(116.0, R40Tie::Smaller), Some(83));
        assert_eq!(r40_step(-1.0, R40Tie::Smaller), None);
        assert_eq!(r40_step(f64::INFINITY, R40Tie::Smaller), None);
        assert_eq!(r40_step(f64::MAX, R40Tie::Larger), None);
        // The series 1, 1.06, ... 9500 of `rule_iso2903.SERIES` is the floats nearest to the decimals.
        for i in 0..200 {
            let hundredths = u64::from(*R40.get(i % 40).unwrap()) * 10u64.pow((i / 40) as u32);
            assert_eq!(r40_value(i as i32), Some(hundredths as f64 / 100.0), "{i}");
        }
    }

    // Moved here with `quotient_half_even` from the UNJ family.
    #[test]
    fn quotient_rounds_exactly() {
        let q = |a: &str, b: &str, p| d(a).quotient_half_even(d(b), p);
        assert_eq!(q("0.18042", "12", 5), Decimal::parse("0.01504")); // the tie 0.015035 goes to even
        assert_eq!(q("0.649519", "4.5", 6), Decimal::parse("0.144338"));
        assert_eq!(q("1", "0", 4), None);
        assert_eq!(q("-1", "3", 4), None);
        // Python's 28 digits: (Decimal(10**28) / Decimal(1)).quantize(Decimal(1)) raises InvalidOperation, as
        // Decimal(1) / Decimal(3) quantized to 30 places does; 28 digits are a quotient.
        assert_eq!(q("10000000000000000000000000000", "1", 0), None);
        assert_eq!(q("1", "3", 30), None);
        assert_eq!(
            q("9999999999999999999999999999", "1", 0),
            Decimal::parse("9999999999999999999999999999")
        );
    }

    #[test]
    fn decimal_exponent_is_read_from_the_text() {
        assert_eq!(decimal_exponent(1.0), Some(0));
        assert_eq!(decimal_exponent(999.9999999999999), Some(2));
        assert_eq!(decimal_exponent(1000.0), Some(3));
        assert_eq!(decimal_exponent(0.0046), Some(-3));
        assert_eq!(decimal_exponent(5e-324), Some(-324));
        assert_eq!(decimal_exponent(f64::NAN), None);
        assert_eq!(decimal_exponent(f64::NEG_INFINITY), None);
    }

    #[test]
    fn half_up_repr_and_hundredths() {
        assert_eq!(half_up_repr(81.5, 0), Some(82.0));
        assert_eq!(half_up_repr(0.125, 2), Some(0.13));
        assert_eq!(half_up_repr(-0.125, 2), Some(-0.13));
        assert_eq!(half_up_repr(f64::NAN, 2), None);
        assert_eq!(half_up_repr(1e300, 2), None);
        assert_eq!(hundredths(1.25), Some(125));
        assert_eq!(hundredths(0.7), Some(70));
        assert_eq!(hundredths(1.255), None);
        assert_eq!(hundredths(0.0), None);
        assert_eq!(hundredths(-1.0), None);
        assert_eq!(hundredths(1e7), None);
        assert_eq!(hundredths(f64::NAN), None);
    }

    #[test]
    fn inch_sizes_as_text() {
        assert_eq!(inch_fraction_label(11250, " ").as_deref(), Some("1 1/8"));
        assert_eq!(inch_fraction_label(11250, "-").as_deref(), Some("1-1/8"));
        assert_eq!(inch_fraction_label(2500, "-").as_deref(), Some("1/4"));
        assert_eq!(inch_fraction_label(50000, " ").as_deref(), Some("5"));
        assert_eq!(inch_fraction_label(3900, " "), None);
        assert_eq!(inch_decimal_label(35900, 3), "3.590");
        assert_eq!(inch_decimal_label(35900, 4), "3.5900");
        assert_eq!(inch_decimal_label(5313, 3), "0.5313");
        assert_eq!(parse_fraction("1 1/8", 10000), Some(11250));
        assert_eq!(parse_fraction("1-1/8", 10000), Some(11250));
        assert_eq!(parse_fraction("2 1/2", 4), Some(10));
        assert_eq!(parse_fraction("1/3", 10000), None);
        assert_eq!(parse_fraction("5/4", 4), None);
        assert_eq!(parse_fraction("0/4", 4), None);
        assert_eq!(parse_fraction("1/0", 4), None);
        assert_eq!(parse_fraction("4294967295 1/2", 10000), None);
        assert_eq!(parse_fraction("12", 4), None);
        assert_eq!(parse_fraction("1/2", 0), None);
        // A fraction in higher terms reads as its value, though its numerator times the scale leaves a u32.
        assert_eq!(parse_fraction("1250000/5000000", 10000), Some(2500));
        assert_eq!(parse_fraction("1 1250000/5000000", 10000), Some(12500));
        assert_eq!(
            parse_fraction("4294967294/4294967295", u32::MAX),
            Some(4294967294)
        );
        assert_eq!(parse_fraction("1250001/5000000", 10000), None);
    }

    // `numlib.fraction_name`, moved here from the tap drill family.
    #[test]
    fn fraction_names() {
        assert_eq!(fraction_name(0.2656).as_deref(), Some("17/64"));
        assert_eq!(fraction_name(1.7812).as_deref(), Some("1-25/32"));
        assert_eq!(fraction_name(2.0).as_deref(), Some("2"));
        assert_eq!(fraction_name(0.201), None);
        assert_eq!(fraction_name(0.0), None);
        assert_eq!(fraction_name(-0.25), None);
        assert_eq!(fraction_name(f64::NAN), None);
        assert_eq!(fraction_name(1e300), None);
    }

    // Every helper moved here from a family is total: hostile numbers and text give `None` or a finite answer.
    #[test]
    fn shared_helpers_take_hostile_input() {
        let numbers = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -0.0,
            -1.0,
            f64::MIN_POSITIVE,
            5e-324,
            1e-300,
            0.5,
            1.0,
            9_007_199_254_740_993.0,
            1e300,
            f64::MAX,
            f64::MIN,
        ];
        for x in numbers {
            let _ = decimal_exponent(x);
            assert!(half_up_repr(x, 4).is_none_or(f64::is_finite));
            assert!(half_up_repr(x, u32::MAX).is_none());
            let _ = hundredths(x);
            for tie in [R40Tie::Larger, R40Tie::Smaller] {
                if let Some(k) = r40_step(x, tie) {
                    assert!(r40_value(k).is_some_and(f64::is_finite), "{x:e}");
                }
            }
            let _ = fraction_name(x);
            let _ = Ratio::from_f64_repr(x);
            if let Some(dd) = Decimal::from_f64_repr(x) {
                let _ = dd.quotient_half_even(dd, 4);
                let _ = dd.quotient_half_even(dd, u32::MAX);
            }
        }
        for k in [i32::MIN, -100_000, -1, 0, 1, 80, 100_000, i32::MAX] {
            assert!(r40_value(k).is_none_or(f64::is_finite));
            assert!(r40_printed(k).is_none_or(f64::is_finite));
        }
        for u in [0, 1, 625, 9999, 10000, u32::MAX - 1, u32::MAX] {
            let _ = inch_fraction_label(u, " ");
            let _ = inch_decimal_label(u, 3);
            let _ = inch_decimal_label(u, u32::MAX);
        }
        for text in [
            "",
            " ",
            "/",
            "1/",
            "/2",
            "1//2",
            "-1/2",
            "1 -1/2",
            "0/0",
            "\u{0}",
            "4294967295/4294967296",
            "\u{1F600}/2",
        ] {
            for scale in [0, 1, 4, 10000, u32::MAX] {
                let _ = parse_fraction(text, scale);
            }
            let _ = Ratio::parse(text);
        }
    }

    #[test]
    fn format_g_is_pythons() {
        for (x, want) in [
            (0.09375, "0.09375"),
            (0.0625, "0.0625"),
            (1.0, "1"),
            (12.0, "12"),
            (0.25, "0.25"),
            (2.5, "2.5"),
            (1.234567, "1.23457"),
            (1.234565, "1.23456"), // a tie in decimal, but the binary value lies below the half
            (0.125, "0.125"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (123456.0, "123456"),
            (1234567.0, "1.23457e+06"),
            (999999.5, "1e+06"),
            (-0.5, "-0.5"),
            (0.0, "0"),
        ] {
            assert_eq!(format_g(x).as_deref(), Some(want), "{x}");
        }
        assert_eq!(format_g(2.5000005).as_deref(), Some("2.5"));
        assert_eq!(format_g(f64::NAN), None);
        assert_eq!(format_g(1e20), None);
        assert_eq!(format_g(1e-20), None);
    }

    /// Every power of ten of `half_up`'s table: 0.6 units of the last place rounds up to one unit, at every place
    /// from 0 to 22, so a wrong power at any place moves the result; 23 places is refused.
    #[test]
    fn half_up_at_every_place() {
        for n in 0..=22u32 {
            let x: f64 = format!("6e-{}", n + 1).parse().unwrap();
            let one: f64 = format!("1e-{n}").parse().unwrap();
            assert_eq!(half_up(x, n), Some(one), "{n}");
            assert_eq!(half_up(0.4 * one, n), Some(0.0), "{n}");
        }
        assert_eq!(half_up(1.0, 23), None);
    }

    /// The edges of the exact rounding: a whole number comes back unchanged; a value so small that its binary
    /// exponent is -127 or below is still rounded on its exact value, though its divisor is 2^127 or more: at 22
    /// places 5.1e-23 (a numerator of about 2^126.03 over 2^127) rounds to 1e-22, and 3e-23 (2^125.3 over 2^127) and
    /// 2.6e-23 (2^126.06 over 2^128) round to zero. Every value here is what Python's `round` gives.
    #[test]
    fn py_round_at_its_edges() {
        assert_eq!(py_round(4503599627370497.0, 2), Some(4503599627370497.0));
        assert_eq!(py_round(1e22, 22), Some(1e22));
        assert_eq!(py_round(3e-23, 22), Some(0.0));
        assert_eq!(py_round(-3e-23, 22), Some(-0.0));
        assert_eq!(py_round(6e-23, 22), Some(1e-22));
        assert_eq!(py_round(1e-30, 22), Some(0.0));
        assert_eq!(py_round(1.5e-22, 22), Some(1e-22)); // its binary value lies below the half, as Python gives
        assert_eq!(py_round_int(3e-23), Some(0));
        assert_eq!(py_round(5.1e-23, 22), Some(1e-22));
        assert_eq!(py_round(-5.1e-23, 22), Some(-1e-22));
        assert_eq!(py_round(2.6e-23, 22), Some(0.0));
        assert_eq!(py_round(-2.6e-23, 22), Some(-0.0));
    }

    /// A size label in ten-thousandths: the whole inches are ten thousand ten-thousandths.
    #[test]
    fn inch_decimal_labels() {
        assert_eq!(inch_decimal_label(10000, 4), "1.0000");
        assert_eq!(inch_decimal_label(9999, 4), "0.9999");
        assert_eq!(inch_decimal_label(35900, 3), "3.590");
        assert_eq!(inch_decimal_label(35900, 4), "3.5900");
        assert_eq!(inch_decimal_label(5313, 3), "0.5313");
        assert_eq!(inch_decimal_label(240_000, 3), "24.000");
    }

    /// The shortest text of a float as Python's `repr` writes it: of two shortest texts as near to the float, the
    /// one whose last digit is even, so the decimal and the fraction of a stored number are Python's. Each float
    /// here lies halfway between two shortest texts that both read back as it. The even one is nearer to zero for
    /// the first four, where Rust's `Display` writes the other (`101065508335255.13`), and farther for the others.
    #[test]
    fn repr_ties_go_to_the_even_digit() {
        for (x, want) in [
            (101065508335255.125, "101065508335255.12"),
            (-101065508335255.125, "-101065508335255.12"),
            (16348450985886.0625, "16348450985886.062"),
            (1063402172872233.25, "1063402172872233.2"),
            (16348450985886.1875, "16348450985886.188"),
            (1063402172872233.75, "1063402172872233.8"),
        ] {
            let got = Decimal::from_f64_repr(x).unwrap();
            assert_eq!(got.to_string(), want, "{x}");
            assert_eq!(Ratio::from_f64_repr(x), Ratio::parse(want), "{x}");
        }
        assert_eq!(
            Ratio::from_f64_repr(101065508335255.125),
            Ratio::new(2526637708381378, 25)
        );
        // No tie: the one nearest text, whatever its last digit.
        assert_eq!(Decimal::from_f64_repr(0.3).unwrap().to_string(), "0.3");
        assert_eq!(Decimal::from_f64_repr(2.675).unwrap().to_string(), "2.675");
        assert_eq!(Ratio::from_f64_repr(2.675), Ratio::new(107, 40));
    }

    /// The text of every decimal reads back as it, the coefficients `i128::MIN` and `i128::MAX` at the smallest and
    /// the largest scale included; a coefficient beyond either end is refused.
    #[test]
    fn decimal_text_reads_back_at_the_limits() {
        for c in [i128::MIN, i128::MIN + 1, -1, 0, 1, i128::MAX] {
            for scale in [0, MAX_SCALE] {
                let x = Decimal::new(c, scale).unwrap();
                let back = Decimal::parse(&x.to_string()).unwrap();
                assert_eq!((back.coefficient(), back.scale()), (c, scale), "{x}");
                assert_eq!(back.is_sign_negative(), x.is_sign_negative(), "{x}");
            }
        }
        assert_eq!(
            Decimal::parse("-170141183460469231731687303715884105729"),
            None
        );
        assert_eq!(
            Decimal::parse("170141183460469231731687303715884105728"),
            None
        );
        assert_eq!(
            Decimal::parse("-170.141183460469231731687303715884105729"),
            None
        );
    }

    /// Far from 1 the products of neighbouring R40 numbers leave the range of a float (1.06e200 x 1.12e200 is
    /// infinite, 1.06e-200 x 1.12e-200 is zero); the step is still the step of the same digits near 1, so many
    /// decades on, up to the ends of the range.
    #[test]
    fn r40_steps_far_from_one() {
        for tie in [R40Tie::Larger, R40Tie::Smaller] {
            assert_eq!(r40_step(1.11, tie), Some(2));
            assert_eq!(r40_step(1.06e200, tie), Some(8001));
            assert_eq!(r40_step(1.11e200, tie), Some(8002));
            assert_eq!(r40_step(1.06e-200, tie), Some(-7999));
            assert_eq!(r40_step(1.11e-200, tie), Some(-7998));
            assert_eq!(r40_step(9.9e307, tie), Some(12320));
            assert_eq!(r40_step(1.03e-307, tie), Some(-12279));
            assert_eq!(r40_step(1e-307, tie), Some(-12280));
            assert_eq!(r40_step(1e308, tie), None);
            assert_eq!(r40_step(9.99e-308, tie), None);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
