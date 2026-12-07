//! The Whitworth family (BSW, BSF, BA) against the database: every row of `all/limits-whitworth.csv`, the BSW,
//! BSF and BA rows of `catalogue/threads.csv`, the crest table and the predictions beyond the tables as
//! cross-checks, the ties, the misprint and the kept BA cell by name, and hostile input to every public function.

use super::common::{
    failure, HOSTILE_F64, HOSTILE_TEXT,
    HOSTILE_U64,
};
use crate::threads::whitworth::{
    self, oracle, Class, Fit, Series, Thread, Unit, BA_KEPT_AS_STORED, BSF_SIZES, BSW_SIZES,
    
};
use crate::threads::{Provenance, Side, ThreadFailure};















/// The only ties of the tables: the size to four places of 7/32 BSF (0.21875 gives 0.2188) and 9/32 BSF
/// (0.28125 gives 0.2812), one each way, so the even digit is pinned. 3/32 BSW (beyond the tables) gives 0.0938.
#[test]
fn ties_go_to_the_even_digit() {
    for (des, d4) in [
        ("7/32 BSF", 0.2188),
        ("9/32 BSF", 0.2812),
        ("3/32 BSW", 0.0938),
    ] {
        let t = Thread::from_designation(des).unwrap();
        assert_eq!(t.basic().unwrap().major, d4, "{des}");
        let nut = t
            .limits_by_rule(Class::new(Fit::Medium, Side::Internal))
            .unwrap();
        assert_eq!(nut.limits.major_min, Some(d4));
    }
    assert_eq!(whitworth::basic(0.21875, 28.0).unwrap().major, 0.2188);
}



/// 23 BA keeps the stored pitch 0.09 mm where the rule gives 0.089; its other cells follow from it. Every other BA
/// number follows the rule.
#[test]
fn ba_kept_cell() {
    assert_eq!(BA_KEPT_AS_STORED.len(), 1);
    let t = Thread::from_designation("23BA").unwrap();
    let b = t.basic().unwrap();
    assert_eq!(
        (b.major, b.pitch, b.pitch_diameter, b.minor, b.depth),
        (0.33, 0.09, 0.276, 0.222, 0.054)
    );
    assert_eq!(b.kept_as_stored.map(|k| k.rule), Some("0.089"));
    assert_eq!(whitworth::ba_rule_pitch(23).unwrap(), 0.089);
    for t in Series::Ba.threads() {
        let n = t.ba_number().unwrap();
        let b = t.basic().unwrap();
        assert_eq!(b.unit, Unit::Millimetre);
        assert_eq!(b.kept_as_stored.is_some(), n == 23);
        if n != 23 {
            assert_eq!(b.pitch, whitworth::ba_rule_pitch(n).unwrap());
        }
        assert!(t.classes().is_empty());
        assert!(t.limits_by_rule(Class::ALL[0]).is_err());
        assert_eq!(whitworth::find_ba(b.major, b.pitch).unwrap(), t);
    }
    let zero = Thread::ba(0).unwrap().basic().unwrap();
    assert_eq!(
        (zero.major, zero.pitch, zero.pitch_diameter, zero.minor),
        (6.0, 1.0, 5.4, 4.8)
    );
}

/// The rule's tolerances against the 66 values of table 149 that `h28_whitworth.COARSE_TOLERANCES` holds as read
/// by eye (loose and free, medium, close; ten-thousandths), and the 57 of table 150 that `rule_whitworth`
/// holds (`FINE_TOL_READ`). These are page readings, typed here only as a test.
#[test]
fn printed_tolerances() {
    const COARSE: &str = "43 29 19 | 52 35 23 | 58 39 26 | 63 42 28 | 68 45 30 | 73 48 32 | 77 52 34 | 80 53 36 | 84 56 37 | 86 58 38 | 90 60 40 | 96 64 43 | 102 68 45 | 107 72 48 \
                          | 111 74 49 | 120 80 53 | 129 86 57 | 137 91 61 | 144 96 64 | 149 100 66 | 157 104 70 | 161 108 72";
    const FINE: &str = "50 33 22 | 53 36 24 | 56 37 25 | 58 39 26 | 62 41 27 | 66 44 29 | 70 47 31 | 74 50 33 | 77 52 34 | 81 54 36 | 84 56 37 \
                        | 88 59 39 | 90 60 40 | 93 62 42 | 99 66 44 | 104 69 46 | 108 72 48 | 113 75 50 | 116 77 52";
    let mut n = 0;
    for (series, text) in [(Series::Bsw, COARSE), (Series::Bsf, FINE)] {
        let threads: Vec<Thread> = series
            .threads()
            .into_iter()
            .filter(|t| t.in_handbook_tables())
            .collect();
        let read: Vec<&str> = text.split('|').collect();
        assert_eq!(threads.len(), read.len());
        for (t, row) in threads.iter().zip(read) {
            let v: Vec<f64> = row
                .split_whitespace()
                .map(|x| x.parse::<f64>().unwrap() / 10000.0)
                .collect();
            for (fit, want) in [(Fit::Free, v[0]), (Fit::Medium, v[1]), (Fit::Close, v[2])] {
                let tol =
                    whitworth::pitch_tolerance(t.diameter_in().unwrap(), t.tpi().unwrap(), fit)
                        .unwrap();
                assert!((tol - want).abs() < 1e-9, "{t} {fit}: {tol} against {want}");
                n += 1;
            }
            assert_eq!(
                t.limits(Class::new(Fit::Loose, Side::Internal))
                    .unwrap()
                    .pitch_tolerance,
                v[0] / 1.0
            );
        }
    }
    assert_eq!(n, 123);
}

/// Class 1 screw maximum pitch diameters of tables 149 and 150 (column 6), as `rule_whitworth.CLASS1_READ` holds
/// them; 40 of 41 are the rule's, the 41st is the misprint.
#[test]
fn printed_class_1_screw_pitch_max() {
    const BSW: [u32; 22] = [
        1083, 1596, 2166, 2753, 3332, 3898, 4442, 5067, 5642, 6267, 6832, 8008, 9165, 10295, 11545,
        13886, 16162, 18514, 20818, 23328, 25589, 28089,
    ];
    const BSF: [u32; 19] = [
        1666, 1949, 2243, 2555, 2821, 3416, 4003, 4582, 5207, 5773, 6398, 6942, 7567, 8142, 9332,
        10508, 11758, 12915, 14165,
    ];
    let mut differ = Vec::new();
    for (series, read) in [(Series::Bsw, &BSW[..]), (Series::Bsf, &BSF[..])] {
        let threads: Vec<Thread> = series
            .threads()
            .into_iter()
            .filter(|t| t.in_handbook_tables())
            .collect();
        assert_eq!(threads.len(), read.len());
        for (t, &v) in threads.iter().zip(read) {
            let l = t.limits(Class::new(Fit::Loose, Side::External)).unwrap();
            if l.limits.pitch_max != Some(f64::from(v) / 10000.0) {
                differ.push(t.designation());
                assert!(l.misprint_not_followed.is_some());
            }
        }
    }
    assert_eq!(differ, vec!["2-1/4 BSW".to_string()]);
}

#[test]
fn series_and_names() {
    assert_eq!(BSW_SIZES.len(), 36);
    assert_eq!(BSF_SIZES.len(), 30);
    assert_eq!(whitworth::all_threads().len(), 92);
    assert_eq!(oracle::limits_file_threads().len(), 41);
    for s in Series::ALL {
        assert_eq!(Series::from_name(s.name()), Some(s));
        assert_eq!(Series::from_name(s.title()), Some(s));
    }
    for c in Class::ALL {
        // The name is the fit's, as the limits file's column `class` writes it; the side is asked for apart.
        assert_eq!(c.name(), c.fit().name());
        assert_eq!(Class::from_name_and_side(c.name(), c.side()), Some(c));
        assert_eq!(c.to_string(), format!("{} {}", c.name(), c.side()));
        assert_eq!(Class::from_name(&c.to_string()), Some(c));
    }
    for f in Fit::ALL {
        assert_eq!(Fit::from_name(f.name()), Some(f));
        assert_eq!(Fit::from_name(&format!("class {}", f.number())), Some(f));
    }
    assert_eq!(
        Class::from_name("1-1/2 nut"),
        Some(Class::new(Fit::Free, Side::Internal))
    );
    for t in whitworth::all_threads() {
        assert_eq!(Thread::from_designation(&t.designation()).unwrap(), t);
        assert_eq!(t.to_string(), t.designation());
        if let (Some(d), Some(n)) = (t.diameter_in(), t.tpi()) {
            assert_eq!(whitworth::find(d, n).unwrap(), t);
            let spaced = t.designation().replace('-', " ");
            assert_eq!(Thread::from_designation(&spaced).unwrap(), t);
            let with_tpi = format!("{}-{} {}", t.nominal(), n, t.series());
            assert_eq!(
                Thread::from_designation(&with_tpi).unwrap(),
                t,
                "{with_tpi}"
            );
            assert_eq!(
                Thread::inch(t.series(), t.thirty_seconds().unwrap()),
                Some(t)
            );
        }
    }
    assert_eq!(
        Thread::from_designation("1 1/8in bsw")
            .unwrap()
            .designation(),
        "1-1/8 BSW"
    );
    assert_eq!(
        Thread::from_designation("BA 2").unwrap().designation(),
        "2BA"
    );
    assert_eq!(Thread::from_designation("2 BA").unwrap().nominal(), "2");
    assert!(Thread::from_designation("1/4-26 BSW").is_err());
    assert!(Thread::from_designation("5/32 BSW").is_err());
    assert!(Thread::from_designation("26BA").is_err());
    assert!(whitworth::find(0.25, 19.0).is_err());
    assert_eq!(
        whitworth::find(0.2188, 28.0).unwrap().designation(),
        "7/32 BSF"
    );
}

/// A thread of a table size by the free function is the table's (with its misprint named); any other size is the
/// rule beyond the tables, never as if printed.
#[test]
fn the_free_function_says_where_its_limits_stand() {
    let c = Class::new(Fit::Loose, Side::External);
    let table = whitworth::limits_by_rule(2.25, 4.0, c).unwrap();
    assert_eq!(table.provenance, Provenance::HandbookTable);
    assert!(table.misprint_not_followed.is_some());
    let other = whitworth::limits_by_rule(2.25, 5.0, c).unwrap();
    assert_eq!(other.provenance, Provenance::HandbookConstruction);
    let big = Thread::from_designation("6 BSW")
        .unwrap()
        .limits_by_rule(c)
        .unwrap();
    assert_eq!(big.provenance, Provenance::HandbookConstruction);
    assert!(whitworth::limits_by_rule(0.1, 4.0, c).is_err());
    assert!(matches!(
        failure(&whitworth::limits_by_rule(1.0, 7.3, c)),
        Some(ThreadFailure::Invalid { .. })
    ));
    assert!(matches!(
        failure(&whitworth::limits_by_rule(f64::NAN, 7.0, c)),
        Some(ThreadFailure::NotFinite { .. })
    ));
    assert!(matches!(
        failure(&whitworth::limits_by_rule(1.0, 0.0, c)),
        Some(ThreadFailure::OutOfRange { .. })
    ));
}

/// Hostile numbers to every public function: an error or a finite answer, never a panic.
#[test]
fn hostile_input_never_panics() {
    let mut answered = 0;
    for &d in &HOSTILE_F64 {
        for &n in &HOSTILE_F64 {
            let _ = whitworth::find(d, n);
            let _ = whitworth::find_ba(d, n);
            if let Ok(b) = whitworth::basic(d, n) {
                assert!(b.pitch_diameter.is_finite() && b.minor > 0.0);
            }
            if let Ok(c) = whitworth::american_truncated_crests(d, n) {
                assert!(c.nut_minor_max.is_finite());
            }
            for f in Fit::ALL {
                if let Ok(t) = whitworth::pitch_tolerance(d, n, f) {
                    assert!(t.is_finite());
                }
            }
            for c in Class::ALL {
                match whitworth::limits_by_rule(d, n, c) {
                    Ok(l) => {
                        answered += 1;
                        for (_, v) in l.limits.named() {
                            assert!(v.is_none_or(f64::is_finite));
                        }
                        let _ = l.limits.to_mm_as_written();
                    }
                    Err(e) => assert!(!e.to_string().is_empty()),
                }
            }
        }
    }
    assert!(answered > 0);
}

/// A sweep of ordinary and odd diameters and pitches through every class.
#[test]
fn sweep_never_panics() {
    let mut d = 0.01;
    let mut answered = 0;
    while d < 1000.0 {
        for n in [
            0.125, 1.0, 2.875, 3.25, 4.0, 4.5, 26.0, 40.0, 60.0, 200.0, 999.875, 1000.0,
        ] {
            for c in Class::ALL {
                if let Ok(l) = whitworth::limits_by_rule(d, n, c) {
                    answered += 1;
                    assert!(l.pitch_tolerance > 0.0);
                    let p = l.limits;
                    assert!(p.pitch_max >= p.pitch_min);
                }
            }
        }
        d *= 1.37;
    }
    assert!(answered > 0);
}

#[test]
fn hostile_text_never_panics() {
    for s in HOSTILE_TEXT {
        let _ = Series::from_name(s);
        let _ = Class::from_name(s);
        let _ = Fit::from_name(s);
        assert!(Thread::from_designation(s).is_err(), "{s:?}");
        for suffix in [" BSW", " BSF", "BA", " BA"] {
            let _ = Thread::from_designation(&format!("{s}{suffix}"));
            let _ = Thread::from_designation(&format!("{s}-{s}{suffix}"));
        }
    }
    for n in HOSTILE_U64 {
        if let Ok(n) = u8::try_from(n) {
            if let Some(t) = Thread::ba(n) {
                assert!(t.basic().is_ok());
            }
            let _ = whitworth::ba_rule_pitch(n);
        }
        if let Ok(n) = u16::try_from(n) {
            for s in Series::ALL {
                if let Some(t) = Thread::inch(s, n) {
                    assert!(t.basic().is_ok());
                    let _ = t.american_truncated_crests();
                }
            }
        }
    }
}

/// The review's finding W1: from about 135 threads per inch the nut's largest minor diameter reached its largest
/// pitch diameter. Now refused.
#[test]
fn a_nut_minor_reaching_its_pitch_diameter_is_refused() {
    let close_nut = Class::new(Fit::Close, Side::Internal);
    for (d, n) in [(0.3, 1000.0), (0.01, 135.0)] {
        assert!(
            matches!(
                failure(&whitworth::limits_by_rule(d, n, close_nut)),
                Some(ThreadFailure::Invalid { .. })
            ),
            "{d} {n}"
        );
    }
    // The class column of the limits file is the fit's name; the side is asked for apart.
    assert_eq!(close_nut.name(), "close (class 3)");
    assert_eq!(
        Class::from_name_and_side("close (class 3)", Side::Internal),
        Some(close_nut)
    );
}

/// The review's finding on the truncated crests: `american_truncated_crests(0.0013, 1000.0)` gave the screw's largest
/// major diameter 0.0012 in with the minus tolerance 0.0031 in (0.052 p + 0.0030), a smallest of -0.0019 in, while
/// the minor diameter was positive. Now `Invalid`: at 1000 threads per inch 0.0032 in is refused (a smallest of 0)
/// and 0.0033 in given (0.0032 less 0.0031); every answer of a sweep has a smallest above zero. The sizes of the
/// tables keep their crests (`crest_table_every_cell`).
#[test]
fn a_screw_major_tolerance_passing_the_largest_major_diameter_is_refused() {
    let refused = |d: f64| {
        matches!(
            failure(&whitworth::american_truncated_crests(d, 1000.0)),
            Some(ThreadFailure::Invalid { .. })
        )
    };
    assert!(whitworth::basic(0.0013, 1000.0).is_ok());
    assert!(refused(0.0013) && refused(0.0032));
    let c = whitworth::american_truncated_crests(0.0033, 1000.0).unwrap();
    assert_eq!(
        (c.screw_major_max, c.screw_major_tolerance),
        (0.0032, 0.0031)
    );
    let mut answered = 0;
    for k in 1..=400 {
        let d = f64::from(k) / 10000.0;
        for n in [40.0, 135.0, 360.0, 1000.0] {
            if let Ok(c) = whitworth::american_truncated_crests(d, n) {
                answered += 1;
                assert!(c.screw_major_max > c.screw_major_tolerance, "{d} {n}");
            }
        }
    }
    assert!(answered > 0);
}

/// The accepted ranges end at `MAX_DIAMETER_IN` and `MAX_TPI` (and the BA numbers at `MAX_DIAMETER_IN` too): at
/// the bound a number is not out of range, just beyond it is.
#[test]
fn the_accepted_ranges_end_at_their_bounds() {
    let out =
        |r: crate::Result<Thread>| matches!(failure(&r), Some(ThreadFailure::OutOfRange { .. }));
    let (d, n) = (1000.0, 1000.0); // the documented bounds, as numbers
    assert_eq!((whitworth::MAX_DIAMETER_IN, whitworth::MAX_TPI), (d, n));
    assert!(!out(whitworth::find(d, 4.0)) && out(whitworth::find(d + 1e-9, 4.0)));
    assert!(!out(whitworth::find(1.0, n)) && out(whitworth::find(1.0, n + 1e-9)));
    assert!(!out(whitworth::find_ba(d, 0.5)) && out(whitworth::find_ba(d + 1e-9, 0.5)));
    assert!(!out(whitworth::find_ba(6.0, d)) && out(whitworth::find_ba(6.0, d + 1e-9)));
    assert!(whitworth::basic(d, 4.0).is_ok());
    assert!(whitworth::basic(d + 1e-9, 4.0).is_err());
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1.
