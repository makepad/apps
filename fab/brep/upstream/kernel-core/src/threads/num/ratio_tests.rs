
    use super::*;

    #[test]
    fn reads_and_rounds_as_the_rules_do() {
        assert_eq!(Ratio::parse("1 1/4"), Ratio::new(5, 4));
        assert_eq!(Ratio::parse("0.640327"), Ratio::new(640_327, 1_000_000));
        assert_eq!(Ratio::parse("3/8"), Ratio::new(3, 8));
        assert_eq!(Ratio::parse("1/0"), None);
        assert_eq!(Ratio::parse("1 -1/2"), None);
        // 3.340625 to five places: the tie goes to the even digit (E0 of the 3 in NPT size).
        let e0 = Ratio::parse("3.340625").unwrap();
        assert_eq!(e0.round(5, Tie::Even), Ratio::parse("3.34062"));
        assert_eq!(e0.round(5, Tie::Up), Ratio::parse("3.34063"));
        assert_eq!(
            Ratio::parse("-0.5").unwrap().round(0, Tie::Up),
            Ratio::new(-1, 1)
        );
        assert_eq!(
            Ratio::parse("-2.5").unwrap().round(0, Tie::Even),
            Ratio::new(-2, 1)
        );
        assert_eq!(Ratio::parse("0.0071").unwrap().to_f64(), Some(0.0071));
        assert_eq!(Ratio::from_f64_repr(0.1), Ratio::new(1, 10));
        assert!(Ratio::new(i128::MAX, 1)
            .unwrap()
            .checked_add(Ratio::int(1))
            .is_none());
        assert!(Ratio::new(i128::MIN, -1).is_none());
        let x = (q(1, 3) + q(1, 6)).get().unwrap();
        assert_eq!(x, Ratio::new(1, 2).unwrap());
        assert!((q(1, 1) / q(0, 1)).get().is_none());
    }

    /// The edges of reading text: a whole number and a fraction must both be at least zero (a zero whole number
    /// or fraction adds nothing), the whole number is written in digits, and a decimal may have up to 30 digits.
    #[test]
    fn parse_at_its_edges() {
        assert_eq!(Ratio::parse("0 1/2"), Ratio::new(1, 2));
        assert_eq!(Ratio::parse("1 0/4"), Ratio::new(1, 1));
        assert_eq!(Ratio::parse("-1 1/2"), None);
        assert_eq!(Ratio::parse("1 -1/2"), None);
        assert_eq!(Ratio::parse("1 2"), None);
        assert_eq!(Ratio::parse("1/2 1/4"), None);
        assert_eq!(Ratio::parse("1.5 1/4"), None);
        assert_eq!(Ratio::parse("1. 1/4"), None);
        assert_eq!(Ratio::parse("12 3/4"), Ratio::new(51, 4));
        let thirty = "123456789012345678901234567890";
        assert_eq!(
            Ratio::parse(thirty),
            Ratio::new(123_456_789_012_345_678_901_234_567_890, 1)
        );
        assert_eq!(Ratio::parse(&format!("{thirty}1")), None);
        assert_eq!(
            Ratio::parse("12345678901234567890.1234567890"),
            Ratio::new(123_456_789_012_345_678_901_234_567_890, 10_000_000_000)
        );
        assert_eq!(Ratio::parse("12345678901234567890.12345678901"), None);
    }

    /// The edges of the value: zero is 0/1 and not below zero, a float is given up to 2^53 in numerator and
    /// denominator and refused beyond, and a tie upward rounds a positive half away from zero.
    #[test]
    fn value_at_its_edges() {
        assert_eq!(Ratio::ZERO, Ratio::new(0, 7).unwrap());
        assert_eq!((Ratio::ZERO.numerator(), Ratio::ZERO.denominator()), (0, 1));
        assert!(
            !Ratio::ZERO.is_negative()
                && !Ratio::int(1).is_negative()
                && Ratio::int(-1).is_negative()
        );
        let limit: i128 = 1 << 53;
        assert_eq!(
            Ratio::new(limit, 1).unwrap().to_f64(),
            Some(9_007_199_254_740_992.0)
        );
        assert_eq!(
            Ratio::new(-limit, 1).unwrap().to_f64(),
            Some(-9_007_199_254_740_992.0)
        );
        assert_eq!(
            Ratio::new(1, limit).unwrap().to_f64(),
            Some(1.0 / 9_007_199_254_740_992.0)
        );
        assert_eq!(Ratio::new(limit + 1, 1).unwrap().to_f64(), None);
        assert_eq!(Ratio::new(-limit - 1, 1).unwrap().to_f64(), None);
        assert_eq!(Ratio::new(1, limit + 1).unwrap().to_f64(), None);
        assert_eq!(
            Ratio::parse("0.5").unwrap().round(0, Tie::Up),
            Ratio::new(1, 1)
        );
        assert_eq!(
            Ratio::parse("0.25").unwrap().round(1, Tie::Up),
            Ratio::new(3, 10)
        );
        assert_eq!(
            Ratio::parse("0.25").unwrap().round(1, Tie::Even),
            Ratio::new(1, 5)
        );
    }

    /// A fraction is reduced on the magnitudes of its parts, so `i128::MIN` reduces as any other value does; a
    /// reduced part that leaves `i128` is refused (1/`i128::MIN` would need the denominator 2^127).
    #[test]
    fn reduces_at_the_minimum() {
        let parts = |r: Option<Ratio>| r.map(|r| (r.numerator(), r.denominator()));
        assert_eq!(Ratio::new(0, i128::MIN), Some(Ratio::ZERO));
        assert_eq!(Ratio::new(i128::MIN, i128::MIN), Some(Ratio::int(1)));
        assert_eq!(parts(Ratio::new(i128::MIN, 1)), Some((i128::MIN, 1)));
        assert_eq!(parts(Ratio::new(i128::MIN, 4)), Some((i128::MIN / 4, 1)));
        assert_eq!(parts(Ratio::new(2, i128::MIN)), Some((-1, 1 << 126)));
        assert_eq!(parts(Ratio::new(-6, -4)), Some((3, 2)));
        assert_eq!(parts(Ratio::new(6, -4)), Some((-3, 2)));
        assert_eq!(parts(Ratio::new(0, -5)), Some((0, 1)));
        assert_eq!(Ratio::new(1, i128::MIN), None);
        assert_eq!(Ratio::new(i128::MIN, -1), None);
        assert_eq!(Ratio::new(i128::MIN, 0), None);
    }

    /// Where the cross products leave `i128`, two values still compare exactly, so the order agrees with `==`:
    /// for n = 10^20, (n + 1)/n is above (n + 2)/(n + 1), though both are 1.0 as floats.
    #[test]
    fn compares_exactly_beyond_the_cross_products() {
        let n = 10i128.pow(20);
        let a = Ratio::new(n + 1, n).unwrap();
        let b = Ratio::new(n + 2, n + 1).unwrap();
        assert!(a.numerator().checked_mul(b.denominator()).is_none());
        assert_ne!(a, b);
        assert_eq!(a.cmp(&b), Ordering::Greater);
        assert_eq!(b.cmp(&a), Ordering::Less);
        assert_eq!(a.cmp(&a), Ordering::Equal);
        let minus = |r: Ratio| Ratio::new(-r.numerator(), r.denominator()).unwrap();
        assert!(minus(a) < minus(b) && minus(a) < b && minus(b) < a);
        let set = std::collections::BTreeSet::from([a, b, minus(a), minus(b)]);
        assert_eq!(set.len(), 4);
        // At the ends of i128: MAX/(MAX - 1) is below (MAX - 1)/(MAX - 2), MIN/3 below (MIN + 1)/3.
        let m = i128::MAX;
        let xs = [
            a,
            b,
            minus(a),
            minus(b),
            Ratio::new(m, m - 1).unwrap(),
            Ratio::new(m - 1, m - 2).unwrap(),
            Ratio::new(i128::MIN, 3).unwrap(),
            Ratio::new(i128::MIN + 1, 3).unwrap(),
            Ratio::new(i128::MIN, 1).unwrap(),
            Ratio::new(m, 1).unwrap(),
            Ratio::new(1, m).unwrap(),
            Ratio::ZERO,
        ];
        assert!(xs[4] < xs[5] && xs[6] < xs[7]);
        // Every pair agrees with `==` both ways round, and the order is transitive.
        for x in xs {
            for y in xs {
                assert_eq!(x.cmp(&y) == Ordering::Equal, x == y, "{x} {y}");
                assert_eq!(x.cmp(&y), y.cmp(&x).reverse(), "{x} {y}");
                for z in xs {
                    if x < y && y < z {
                        assert!(x < z, "{x} {y} {z}");
                    }
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
