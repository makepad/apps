//! The hose coupling threads against the database: every row of `all/limits-hose.csv`, the NPSH rows of
//! `catalogue/threads.csv`, the handbook's table as `all/tables-all.csv` holds it (a cross-check), the kept cell by
//! name, the series and designations, and hostile input to every public function.

use super::common::{
    failure, HOSTILE_F64, HOSTILE_TEXT,
    HOSTILE_U64,
};
use crate::threads::hose::{
    self, oracle, Angle, Class, HoseSize, Series, Service, Thread, NIPPLE_MINOR_MAX_KEPT, 
};
use crate::threads::pipe::{Size, Spelling};
use crate::threads::{Provenance, Side, ThreadFailure};

fn hs(text: &str) -> HoseSize {
    HoseSize::parse(text).unwrap()
}















/// The cell kept as printed, by name: 1 1/2-9NH nipple largest minor 1.8457 (the rule of the other rows gives
/// 1.8456), and the coupling's minor limits follow from it (1.8457 + 0.012 = 1.8577, + 0.0222 = 1.8799).
#[test]
fn the_kept_cell() {
    let t = Thread::from_designation("1 1/2-9NH").unwrap();
    let (_, _, kept) = NIPPLE_MINOR_MAX_KEPT;
    let n = t.limits(Class::Nipple).unwrap();
    assert_eq!(n.limits.minor_max, Some(1.8457));
    assert_eq!(kept.construction, 1.8456);
    assert_eq!(n.kept_as_printed, Some(kept));
    let c = t.limits(Class::Coupling).unwrap();
    assert_eq!(
        (c.limits.minor_min, c.limits.minor_max),
        (Some(1.8577), Some(1.8799))
    );
    assert_eq!(c.kept_as_printed, Some(kept));
    assert_eq!(t.basic().unwrap().minor, 1.8457);
    // No other thread keeps a cell.
    let others = hose::all_threads()
        .into_iter()
        .filter(|x| *x != t && !x.classes().is_empty());
    for x in others {
        assert_eq!(
            x.limits(Class::Nipple).unwrap().kept_as_printed,
            None,
            "{x}"
        );
    }
    // The free construction gives the rule's value for the same inputs.
    let free = hose::limits(1.99, 9.0, 0.012, Class::Nipple).unwrap();
    assert_eq!(free.limits.minor_max, Some(1.8456));
    assert_eq!(free.provenance, Provenance::HandbookConstruction);
    assert_eq!(n.provenance, Provenance::HandbookTable);
}

/// The NPSH rows hang on the NPT E1: 1 in, E1 = 1.23863 (table VII.2, five places) gives 1.2386, D = 1.2386 +
/// 0.05648 = 1.2951 (the collection had another figure and `apply_primary.py` corrected it to E1).
#[test]
fn npsh_takes_the_npt_e1() {
    let t = Thread::from_designation("1-11 1/2NPSH").unwrap();
    let b = t.basic().unwrap();
    assert_eq!(
        (b.pitch_diameter, b.major, b.minor),
        (1.2386, 1.2951, 1.1821)
    );
    assert_eq!(b.allowance, Some(0.01));
    assert_eq!(b.coupling_basic, Some((1.1921, 1.2486, 1.3051)));
    // Above 2 in: basic diameters by the same rule, no allowance, no limits.
    let big = Thread::from_designation("4-8NPSH").unwrap();
    let b = big.basic().unwrap();
    assert_eq!((b.pitch_diameter, b.major), (4.3871, 4.4683));
    assert_eq!((b.allowance, b.coupling_basic), (None, None));
    assert!(matches!(
        failure(&big.limits(Class::Nipple)),
        Some(ThreadFailure::NotFound { .. })
    ));
    assert!(big.classes().is_empty());
    // An allowance of one's own gives limits by the construction.
    let l = hose::npsh_limits(Size::parse("4").unwrap(), 0.015, Class::Coupling).unwrap();
    assert_eq!(l.limits.pitch_min, Some(4.4021));
    assert_eq!(l.pitch_tolerance, 0.0111);
    assert!(matches!(
        failure(&hose::npsh_limits(
            Size::parse("1/8").unwrap(),
            0.01,
            Class::Nipple
        )),
        Some(ThreadFailure::NotFound { .. })
    ));
}

/// The series and their threads: NPSH has the ten NPT sizes 1/2 to 4 in, NH the 13 hose sizes of its 10 rows
/// (the garden hose thread three, the booster thread two), NH(SPL) one.
#[test]
fn series_and_designations() {
    let npsh: Vec<String> = Series::Npsh
        .threads()
        .iter()
        .map(|t| t.designation())
        .collect();
    assert_eq!(npsh.len(), 10);
    assert_eq!(npsh.first().unwrap(), "1/2-14NPSH");
    assert_eq!(npsh.get(3).unwrap(), "1 1/4-11 1/2NPSH");
    assert_eq!(npsh.last().unwrap(), "4-8NPSH");
    assert_eq!(Series::Nh.threads().len(), 13);
    assert_eq!(Series::NhSpecial.threads().len(), 1);
    assert_eq!(hose::all_threads().len(), 24);
    for t in hose::all_threads() {
        assert_eq!(Thread::from_designation(&t.designation()), Ok(t));
        assert_eq!(
            Thread::from_designation(&oracle::designation(t)),
            Ok(t),
            "{}",
            oracle::designation(t)
        );
        assert_eq!(hose::find(t.hose_size().inches(), t.tpi()), Ok(t));
        assert_eq!(t.to_string(), t.designation());
    }
    for s in Series::ALL {
        assert_eq!(Series::from_name(s.name()), Some(s));
        assert_eq!(s.to_string(), s.name());
    }
    for c in Class::ALL {
        assert_eq!(Class::from_name(c.name()), Some(c));
    }
    assert_eq!(Class::Nipple.side(), Side::External);
    assert_eq!(Class::Coupling.side(), Side::Internal);
    // The hose size, not a diameter: three threads for 3/4 in hose.
    let three: Vec<Thread> = hose::all_threads()
        .into_iter()
        .filter(|t| t.hose_size() == hs("3/4"))
        .collect();
    assert_eq!(three.len(), 3);
    assert_eq!(
        hose::find(0.75, 11.5).unwrap().service(),
        Service::GardenHose
    );
    assert_eq!(
        hose::find(0.75, 8.0).unwrap().service(),
        Service::ChemicalEngineAndBoosterHose
    );
    assert_eq!(hose::find(0.75, 14.0).unwrap().series(), Series::Npsh);
    assert_eq!(
        hose::find(0.625, 11.5).unwrap().designation(),
        "5/8-11 1/2NH"
    );
    assert_eq!(hose::find(4.0, 6.0).unwrap().designation(), "4-6NH(SPL)");
    assert!(matches!(
        failure(&hose::find(1.0625, 11.5)),
        Some(ThreadFailure::NotFound { .. })
    ));
    // Usual spellings.
    for text in ["3/4-8NH", "3/4-8 NH", ".75-8NST", "0.75-8nh", "1-8NST"] {
        assert_eq!(Thread::from_designation(text).unwrap().tpi(), 8.0, "{text}");
    }
    for text in [
        "1-1/4-11-1/2 NPSH",
        "1 1/4-11 1/2NPSH",
        "1.25-11.5NPSH",
        "1 1/4--11 1/2NPSH",
    ] {
        assert_eq!(
            Thread::from_designation(text).unwrap().designation(),
            "1 1/4-11 1/2NPSH",
            "{text}"
        );
    }
    for text in [
        "4-6NH", "3/4-14NH", "2-11.5NH", "1/2-8NH", "1/2-14", "NPSH", "-14NPSH",
    ] {
        assert!(Thread::from_designation(text).is_err(), "{text}");
    }
    assert_eq!(hs("1-1/4").label(Spelling::Hyphenated), "1-1/4");
    assert_eq!(oracle::decimal_nominal(hs("4 1/2")), "4.5");
}

/// Table X.6's deviations in lead and half angle, by name: 4 threads per inch, T = 0.025, lead 0.0072, half angle
/// 1 deg 55 min; 7 1/2: 0.0046 and 2 deg 17 min (the largest minutes, 137.44).
#[test]
fn tolerances_by_name() {
    let t = hose::tolerances(4.0, 0.025).unwrap();
    assert_eq!(
        (
            t.pitch_diameter,
            t.lead_deviation,
            t.major_nipple_minor_coupling
        ),
        (0.025, 0.0072, 0.05)
    );
    assert_eq!(
        t.half_angle_deviation,
        Angle {
            degrees: 1,
            minutes: 55
        }
    );
    assert_eq!(t.half_angle_deviation.to_string(), "1\u{b0} 55'");
    let t = hose::tolerances(7.5, 0.015).unwrap();
    assert_eq!(
        (t.lead_deviation, t.half_angle_deviation),
        (
            0.0046,
            Angle {
                degrees: 2,
                minutes: 17
            }
        )
    );
    assert!(matches!(
        failure(&hose::tolerances(10.0, 0.01)),
        Some(ThreadFailure::NotFound { .. })
    ));
}

/// A sweep of ordinary and odd numbers through the free construction: every answer is ordered and finite.
#[test]
fn sweep_of_sizes() {
    let mut answered = 0;
    for d10 in 1..=120 {
        let d = f64::from(d10) / 10.0;
        for tpi in [4.0, 6.0, 7.5, 8.0, 9.0, 11.5, 14.0, 10.0, 27.0] {
            for a in [0.0, 0.0075, 0.025, 1.0] {
                for c in Class::ALL {
                    match hose::limits(d, tpi, a, c) {
                        Ok(l) => {
                            answered += 1;
                            let v = l.limits;
                            assert!(v.major_min.unwrap() < v.major_max.unwrap());
                            assert!(v.pitch_min.unwrap() < v.pitch_max.unwrap());
                            assert!(v.minor_min.unwrap() < v.minor_max.unwrap());
                            assert!(
                                v.minor_max.unwrap() < v.pitch_max.unwrap()
                                    && v.pitch_max.unwrap() < v.major_max.unwrap()
                            );
                        }
                        Err(e) => assert!(!e.to_string().is_empty()),
                    }
                }
            }
        }
    }
    assert!(answered > 5000);
    for t in hose::all_threads() {
        assert!(
            t.basic().unwrap().major > t.hose_size().inches() * 0.9,
            "{t}"
        );
    }
}

#[test]
fn hostile_numbers_never_panic() {
    let mut answered = 0;
    for &a in &HOSTILE_F64 {
        for &b in &HOSTILE_F64 {
            let _ = hose::find(a, b);
            let _ = hose::tolerances(a, b);
            for c in Class::ALL {
                if let Ok(l) = hose::npsh_limits(Size::parse("1").unwrap(), a, c) {
                    assert!(l.limits.major_max.unwrap().is_finite());
                }
                for &x in &[0.0, 0.01, f64::NAN, 1.0, -0.0, 5e-324] {
                    match hose::limits(a, b, x, c) {
                        Ok(l) => {
                            answered += 1;
                            assert!(l
                                .limits
                                .named()
                                .iter()
                                .all(|(_, v)| v.unwrap().is_finite() && v.unwrap() > 0.0));
                        }
                        Err(e) => assert!(!e.to_string().is_empty()),
                    }
                    if let Ok(l) = hose::limits(a, 8.0, x, c) {
                        answered += 1;
                        assert!(l
                            .limits
                            .named()
                            .iter()
                            .all(|(_, v)| v.unwrap().is_finite() && v.unwrap() > 0.0));
                    }
                    let _ = hose::limits(2.0, a, b, c);
                }
            }
        }
    }
    assert!(answered > 0);
    assert!(matches!(
        failure(&hose::find(f64::NAN, 8.0)),
        Some(ThreadFailure::NotFinite { .. })
    ));
    assert!(matches!(
        failure(&hose::limits(1.0, 8.0, -0.01, Class::Nipple)),
        Some(ThreadFailure::Invalid { .. })
    ));
    assert!(matches!(
        failure(&hose::limits(0.1, 4.0, 0.0, Class::Nipple)),
        Some(ThreadFailure::Invalid { .. })
    ));
}

#[test]
fn hostile_integers_never_panic() {
    for n in HOSTILE_U64 {
        if let Ok(v) = u32::try_from(n) {
            if let Some(h) = HoseSize::sixteenths(v) {
                let _ = h.inches();
                let _ = h.label(Spelling::Spaced);
                for s in Series::ALL {
                    for halves in [0, 1, 8, 23, v, u32::MAX] {
                        if let Some(t) = Thread::new(s, h, halves) {
                            let _ = t.basic().unwrap();
                        }
                    }
                }
            }
            if let Some(t) = HoseSize::sixteenths(16).and_then(|h| Thread::new(Series::Nh, h, v)) {
                let _ = t.limits(Class::Nipple).unwrap();
            }
            let _ = hose::npsh_limits(Size::sixteenths(v), 0.01, Class::Nipple);
        }
    }
    assert_eq!(HoseSize::sixteenths(0), None);
}

#[test]
fn hostile_text_never_panics() {
    for text in HOSTILE_TEXT {
        for t in [
            text.to_string(),
            format!("{text}NH"),
            format!("{text}-8NH"),
            format!("3/4-{text}NH"),
            format!("{text} NPSH"),
        ] {
            if let Ok(th) = Thread::from_designation(&t) {
                assert!(th.limits(Class::Nipple).is_ok() || th.classes().is_empty());
            }
            let _ = HoseSize::parse(&t);
            let _ = Series::from_name(&t);
            let _ = Class::from_name(&t);
        }
    }
    assert!(Thread::from_designation(&"1-".repeat(10_000)).is_err());
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1.
