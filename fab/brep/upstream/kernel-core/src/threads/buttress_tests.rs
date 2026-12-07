
    use super::*;
    use crate::math::det;

    /// RULES.md `series_buttress_inch`: the R20 numbers from 0.5 to 25 in, each rounded to the nearest multiple of
    /// a step that is 1/16 in below 3/4 in and doubles at 3/4 in and at every doubling after, ties rounded down
    /// (`rule_series.butt_diameters`). Worked in units of 1/16000 in, exactly.
    #[test]
    fn r20_rule_gives_the_preferred_diameters() {
        const R20: [u64; 20] = [
            100, 112, 125, 140, 160, 180, 200, 224, 250, 280, 315, 355, 400, 450, 500, 560, 630,
            710, 800, 900,
        ];
        let mut out: Vec<u64> = Vec::new();
        for k in 0..3u32 {
            for r in R20 {
                let x = r * 10u64.pow(k) * 16; // r/100 * 10^(k-1) in, in 1/16000 in
                if !(8000..=400_000).contains(&x) {
                    continue;
                }
                let (mut step, mut t) = (1000u64, 12000u64);
                while x >= t {
                    step *= 2;
                    t *= 2;
                }
                let lo = x / step * step;
                let v = if x - lo <= lo + step - x {
                    lo
                } else {
                    lo + step
                };
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
        out.sort_unstable();
        let want: Vec<u64> = PREFERRED_DIAMETERS_SIXTEENTHS
            .iter()
            .map(|&s| u64::from(s) * 1000)
            .collect();
        assert_eq!(out, want);
    }

    /// RULES.md `series_buttress_inch`: the R10 numbers from 1 to 20, rounded down to a whole number from 3 up and
    /// to a quarter below 3.
    #[test]
    fn r10_rule_gives_the_preferred_pitches() {
        const R10: [u32; 10] = [100, 125, 160, 200, 250, 315, 400, 500, 630, 800];
        let mut out = Vec::new();
        for k in 0..2u32 {
            for r in R10 {
                let v = r * 10u32.pow(k); // hundredths of threads per inch
                if !(100..=2000).contains(&v) {
                    continue;
                }
                let q = if v >= 300 { v / 100 * 4 } else { v / 25 };
                out.push(u16::try_from(q).unwrap());
            }
        }
        out.sort_unstable_by(|a, b| b.cmp(a));
        out.dedup();
        assert_eq!(out, TPI_QUARTERS);
    }

    #[test]
    fn suggested_pitches_are_the_class_2_cells() {
        assert_eq!(SUGGESTED_PITCHES, PRINTED_CELLS[Class::C2.index()]);
        // every class prints only cells the class 2 table prints (`h28_power.main` asserts the same)
        for c in Class::ALL {
            for i in 0..9 {
                for t in Tpi::ALL {
                    if is_printed(c, i, t) {
                        assert!(is_printed(Class::C2, i, t));
                    }
                }
            }
        }
    }

    /// Each diameter increment is 0.002 times the cube root of its range's mean diameter, and each pitch increment
    /// 0.0173 sqrt(p), to half a unit (0.51 for the pitch) as `h28_power.main` checks.
    #[test]
    fn increments_are_the_formula() {
        for i in 0..9 {
            let v = diameter_increment(i).unwrap();
            let lo = f64::from(RANGE_BOUNDS_SIXTEENTHS[i]) / 16.0;
            let hi = f64::from(RANGE_BOUNDS_SIXTEENTHS[i + 1]) / 16.0;
            let x = 0.002 * det::cbrt((lo + hi) / 2.0) * 1e5;
            assert!((x - f64::from(v)).abs() <= 0.5, "range {i}: {x}");
        }
        assert_eq!(diameter_increment(9), None);
        for t in Tpi::ALL {
            let v = pitch_increment(t).unwrap();
            let x = 0.0173 * (1.0 / t.value()).sqrt() * 1e5;
            assert!((x - f64::from(v)).abs() <= 0.51, "{t}: {x}");
        }
    }

    /// The kept cells are one unit from the formula; the misprint is the class 2 value of its cell.
    #[test]
    fn named_cells() {
        for k in KEPT_AS_PRINTED {
            let f = k.formula_units().unwrap();
            assert_eq!(f.abs_diff(u32::from(k.printed_units)), 1, "{}", k.why);
            assert!(is_printed(
                k.class,
                usize::from(k.range),
                Tpi::from_quarters(k.tpi_quarters).unwrap()
            ));
            assert_eq!(format!("{:.4}", k.printed_in()), k.printed);
        }
        let m = MISPRINTS_NOT_FOLLOWED[0];
        let t = Tpi::from_quarters(m.tpi_quarters).unwrap();
        assert_eq!(
            formula_units(0, t, Class::C2),
            Some(u32::from(m.printed_units))
        );
        assert_eq!(m.formula_units(), Some(100));
    }

    #[test]
    fn labels() {
        assert_eq!(inch_fraction_label(11250, "-").unwrap(), "1-1/8");
        assert_eq!(inch_decimal_label(20800, 3), "2.080");
        assert_eq!(Tpi::from_quarters(5).unwrap().label(), "1.25");
        assert_eq!(oracle::tpi_g(Tpi::from_quarters(10).unwrap()), "2.5");
        assert_eq!(parse_tpi("2 1/2"), Some(10));
        assert_eq!(parse_tpi("1.25"), Some(5));
        assert_eq!(parse_tpi("1.3"), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
