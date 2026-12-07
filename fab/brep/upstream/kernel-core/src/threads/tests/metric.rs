//! The metric family against the database: every row of `all/limits-metric.csv`, the ISO metric and MJ rows of
//! `catalogue/threads.csv`, every cell of the three ISO 965-1 tables of `all/tables-all.csv` and every exception
//! of `all/rule-exceptions.csv`, the places where the database was corrected to its sources, the standards' own
//! worked examples, and hostile input to every public function.



use super::common::{
    failure, HOSTILE_F64, HOSTILE_TEXT,
    HOSTILE_U64,
};
use crate::math::det;
use crate::threads::metric::iso965::{
    self, Position, Tolerance, CREST_STEP_OFFSETS, PITCHES,
    PITCH_STEP_OFFSETS, PITCH_TOLERANCE_ROWS, RESTORED_BY_THE_STEP,
};
use crate::threads::metric::oracle;
use crate::threads::metric::{self, Class, Profile, Series, Thread, TolerancesFrom};
use crate::threads::num::{self, R40Tie};
use crate::threads::{Side, ThreadFailure};











// ---------------------------------------------------------------------------------------------------------------
// The ISO 965-1 tables, cell by cell
// ---------------------------------------------------------------------------------------------------------------
















/// Away from the exceptions the table is the rule: every cell of every row equals the rule's value but the 66
/// cells of the exceptions.
#[test]
fn the_tables_are_the_rule_but_the_exceptions() {
    let mut differ = 0;
    for &q in &PITCHES {
        let p = f64::from(q) / 100.0;
        for pos in Position::ALL {
            if let Some(v) = iso965::table_deviation(p, pos) {
                differ += usize::from(iso965::rule_deviation(p, pos).unwrap() != v);
            }
        }
        for side in [Side::Internal, Side::External] {
            for g in 3..=9 {
                if let Some(v) = iso965::table_crest_tolerance(p, side, g) {
                    differ += usize::from(iso965::rule_crest_tolerance(p, side, g).unwrap() != v);
                }
            }
        }
    }
    for &(lo, hi, ps) in &PITCH_TOLERANCE_ROWS {
        for &q in ps {
            for side in [Side::Internal, Side::External] {
                for g in 3..=9 {
                    if let Some(v) = iso965::row_pitch_tolerance((lo, hi), q, side, g) {
                        let d = f64::from(hi) / 100.0;
                        differ += usize::from(
                            iso965::rule_pitch_tolerance(d, f64::from(q) / 100.0, side, g).unwrap()
                                != v,
                        );
                    }
                }
            }
        }
    }
    assert_eq!(differ, 66);
}

/// The values nearest a rounding boundary, by name: they decide the convention (RULES.md).
#[test]
fn boundary_cases_by_name() {
    // 180 to 355 mm pitch 3: T = 242.87 lies 0.014 per cent under the boundary 242.90 between 236 and 250; the rule
    // gives 236, the table prints 250 (a stored offset of one step).
    let raw = iso965::pitch_tolerance_grade_6(180.0, 355.0, 3.0).unwrap();
    let boundary = (236.0f64 * 250.0).sqrt();
    assert!(
        raw < boundary && (boundary - raw) / boundary < 0.0002,
        "{raw}"
    );
    assert_eq!(
        iso965::rule_pitch_tolerance(200.0, 3.0, Side::External, 6).unwrap(),
        236.0
    );
    assert_eq!(
        iso965::table_pitch_tolerance(200.0, 3.0, Side::External, 6),
        Some(250.0)
    );
    // Pitch 0.75 Td(6): 144.95, 0.025 per cent over the boundary 144.91 between 140 and 150; printed 140.
    let td = iso965::major_tolerance_grade_6(0.75).unwrap();
    assert!(td > (140.0f64 * 150.0).sqrt() && td < 145.0);
    assert_eq!(
        iso965::rule_crest_tolerance(0.75, Side::External, 6).unwrap(),
        150.0
    );
    assert_eq!(
        iso965::table_crest_tolerance(0.75, Side::External, 6),
        Some(140.0)
    );
    // Pitch 8, G: 15 + 88 = 103, just over the boundary 102.96 between 100 and 106; printed 100.
    assert_eq!(
        iso965::rule_deviation(8.0, Position::InternalG).unwrap(),
        106.0
    );
    assert_eq!(
        iso965::table_deviation(8.0, Position::InternalG),
        Some(100.0)
    );
    // The two cells the step between grades restores are the rule's values.
    for c in RESTORED_BY_THE_STEP {
        let side = if c.tolerance == Tolerance::PitchInternal {
            Side::Internal
        } else {
            Side::External
        };
        assert_eq!(
            iso965::row_pitch_tolerance(c.range, c.pitch, side, c.grade),
            Some(c.restored)
        );
    }
    assert_eq!(CREST_STEP_OFFSETS.len() + PITCH_STEP_OFFSETS.len(), 9);
}

/// Every value the rule rounds for a cell of the tables lies at least 0.014 per cent from an R40 boundary (the
/// row 180 to 355 mm pitch 3 is the nearest), so the last bit of `powf`, which may differ between platforms,
/// cannot move a cell.
#[test]
fn every_cell_is_far_from_a_boundary() {
    let margin = |x: f64| {
        let k = num::r40_step(x, R40Tie::Larger).unwrap();
        let v = |k: i32| num::r40_value(k).unwrap();
        let (lo, hi) = ((v(k - 1) * v(k)).sqrt(), (v(k) * v(k + 1)).sqrt());
        (x / lo - 1.0).min(1.0 - x / hi)
    };
    let mut least = f64::INFINITY;
    for &q in &PITCHES {
        let p = f64::from(q) / 100.0;
        for a in [15.0, 30.0, 50.0] {
            least = least.min(margin(a + 11.0 * p));
        }
        least = least.min(margin(iso965::major_tolerance_grade_6(p).unwrap()));
        least = least.min(margin(iso965::minor_tolerance_grade_6(p).unwrap()));
    }
    for &(lo, hi, ps) in &PITCH_TOLERANCE_ROWS {
        for &q in ps {
            least = least.min(margin(
                iso965::pitch_tolerance_grade_6(
                    f64::from(lo) / 100.0,
                    f64::from(hi) / 100.0,
                    f64::from(q) / 100.0,
                )
                .unwrap(),
            ));
        }
    }
    assert!(least > 1.3e-4 && least < 1.5e-4, "{least}");
}

// ---------------------------------------------------------------------------------------------------------------
// The sources' own numbers
// ---------------------------------------------------------------------------------------------------------------

/// FED-STD-H28/21B examples 1 and 2 (text lines 419 to 485): MJ 6.5 x 1, 4h6h and 4H5H.
#[test]
fn the_federal_worked_example() {
    let e = metric::limits(Profile::Mj, 6.5, 1.0, Class::from_name("4h6h").unwrap()).unwrap();
    let l = e.limits;
    assert_eq!(
        (l.major_max, l.major_min, l.pitch_max, l.pitch_min),
        (Some(6.5), Some(6.32), Some(5.85), Some(5.779))
    );
    assert_eq!((l.minor_max, l.minor_min), (Some(5.345), Some(5.214)));
    let i = metric::limits(Profile::Mj, 6.5, 1.0, Class::from_name("4H5H").unwrap()).unwrap();
    let l = i.limits;
    assert_eq!(
        (
            l.major_min,
            l.pitch_min,
            l.pitch_max,
            l.minor_min,
            l.minor_max
        ),
        (Some(6.5), Some(5.85), Some(5.945), Some(5.526), Some(5.716))
    );
    // 6.5 mm pitch 1 is a row of tables 4 and 5 (5.6 to 11.2 mm): the tolerances the example uses are the table's.
    assert_eq!(e.tolerances_from, TolerancesFrom::Tables);
    assert_eq!(
        (
            e.crest_tolerance,
            e.pitch_tolerance,
            i.pitch_tolerance,
            i.crest_tolerance
        ),
        (180.0, 71.0, 95.0, 190.0)
    );
}

/// ISO 965-2:1998's own limits (downloads/iso-previews/ISO-965-2-1998-sample-a.txt, tables 1 and 2): M10 6H
/// pitch 9.206 to 9.026, minor 8.676 to 8.376; M10 6g major 9.968 to 9.732, pitch 8.994 to 8.862 (the second
/// pitch column is read from table 2's line of M10).
#[test]
fn iso_965_2_limits() {
    let t = Thread::from_designation("M10").unwrap();
    let h = t.limits(Class::from_name("6H").unwrap()).unwrap().limits;
    assert_eq!(
        (h.pitch_max, h.pitch_min, h.minor_max, h.minor_min),
        (Some(9.206), Some(9.026), Some(8.676), Some(8.376))
    );
    let g = t.limits(Class::from_name("6g").unwrap()).unwrap().limits;
    assert_eq!(
        (g.major_max, g.major_min, g.pitch_max),
        (Some(9.968), Some(9.732), Some(8.994))
    );
    // M48 coarse, 6g: major 47.929 to 47.399, pitch max 44.681 (the 45 to 90 mm pitch 5 row, one step below the rule).
    let g = Thread::from_designation("M48")
        .unwrap()
        .limits(Class::from_name("6g").unwrap())
        .unwrap()
        .limits;
    assert_eq!(
        (g.major_max, g.major_min, g.pitch_max),
        (Some(47.929), Some(47.399), Some(44.681))
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Where the database was corrected to its sources
// ---------------------------------------------------------------------------------------------------------------









// ---------------------------------------------------------------------------------------------------------------
// The library beyond the files
// ---------------------------------------------------------------------------------------------------------------

/// A size the tables have no row for is worked out by the rule, and says so.
#[test]
fn the_rule_beyond_the_tables() {
    // 10 mm pitch 0.5 is no row of tables 4 and 5 (5.6 to 11.2 mm starts at pitch 0.75).
    assert!(metric::find(Profile::M, 10.0, 0.5).is_err());
    let l = metric::limits(Profile::M, 10.0, 0.5, Class::from_name("6g").unwrap()).unwrap();
    assert_eq!(l.tolerances_from, TolerancesFrom::Rule);
    assert_eq!(
        l.deviation,
        iso965::table_deviation(0.5, Position::ExternalG).unwrap()
    );
    assert_eq!(
        l.pitch_tolerance,
        iso965::rule_pitch_tolerance(10.0, 0.5, Side::External, 6).unwrap()
    );
    // A pitch no table has: the rule for every ingredient, but not for f, nor for e below 1 mm.
    let l = metric::limits(Profile::M, 20.0, 1.1, Class::from_name("6H").unwrap()).unwrap();
    assert_eq!(l.tolerances_from, TolerancesFrom::Rule);
    assert!(matches!(
        failure(&iso965::rule_deviation(1.1, Position::ExternalF)),
        Some(ThreadFailure::Invalid { .. })
    ));
    assert!(matches!(
        failure(&iso965::rule_deviation(0.9, Position::ExternalE)),
        Some(ThreadFailure::Invalid { .. })
    ));
    assert!(iso965::rule_deviation(1.1, Position::ExternalE).is_ok());
    assert!(metric::limits(Profile::M, 20.0, 1.1, Class::from_name("6f").unwrap()).is_err());
    // A series thread in its classes stands on the tables.
    for t in metric::all_threads() {
        for c in t.classes() {
            assert_eq!(
                t.limits(c).unwrap().tolerances_from,
                TolerancesFrom::Tables,
                "{t} {c}"
            );
        }
    }
    // Outside the tables' span.
    assert!(metric::limits(Profile::M, 400.0, 6.0, Class::from_name("6g").unwrap()).is_err());
    assert!(metric::limits(Profile::M, 0.9, 0.2, Class::from_name("6g").unwrap()).is_err());
    assert!(metric::limits(Profile::Mj, 10.0, 1.5, Class::from_name("6g").unwrap()).is_err());
}

#[test]
fn designations_and_names() {
    for s in Series::ALL {
        assert_eq!(Series::from_name(s.name()), Some(s));
        for t in s.threads() {
            assert_eq!(
                Thread::from_designation(&t.designation()).unwrap(),
                t,
                "{t}"
            );
            assert_eq!(
                Thread::from_designation(&oracle::designation(t)).unwrap(),
                t,
                "{t}"
            );
            assert_eq!(metric::find_in(s, t.diameter(), t.pitch()).unwrap(), t);
            assert_eq!(
                metric::find(s.profile(), t.diameter(), t.pitch()).unwrap(),
                t
            );
        }
    }
    for c in Class::ALL {
        assert_eq!(Class::from_name(&c.name()), Some(c));
    }
    assert_eq!(
        Thread::from_designation("m8 x 1,25").unwrap().designation(),
        "M8"
    );
    assert_eq!(
        Thread::from_designation("M8×1").unwrap().designation(),
        "M8x1"
    );
    assert_eq!(
        Thread::from_designation("MJ1,6 x 0,35")
            .unwrap()
            .designation(),
        "MJ1.6x0.35"
    );
    assert!(Thread::from_designation("MJ8").is_err());
    assert_eq!(Class::from_name("4H5H").unwrap().side(), Side::Internal);
    assert_eq!(Class::from_name("6h").unwrap().side(), Side::External);
    assert_eq!(Class::from_name("4H5h"), None);
    assert_eq!(Class::from_name("6d"), None);
    assert_eq!(metric::all_threads().len(), 431);
}

#[test]
fn basic_dimensions() {
    let b = metric::basic(Profile::M, 10.0, 1.5).unwrap();
    assert_eq!(b.pitch_diameter, 10.0 - 0.649519 * 1.5);
    assert_eq!(b.minor_external, 10.0 - 1.226869 * 1.5);
    let b = Thread::from_designation("MJ6x1").unwrap().basic().unwrap();
    assert_eq!(b.minor_internal, 6.0 - 0.974279);
    assert_eq!(b.root_radius, Some((0.15011, 0.18042)));
}

// ---------------------------------------------------------------------------------------------------------------
// Hostile input
// ---------------------------------------------------------------------------------------------------------------

fn finite(l: &metric::ClassLimits) {
    for (_, v) in l.limits.named() {
        assert!(v.is_none_or(f64::is_finite));
    }
    assert!(l.deviation.is_finite() && l.pitch_tolerance > 0.0 && l.crest_tolerance > 0.0);
}

/// Hostile numbers to every public function: an error or a finite answer, never a panic.
#[test]
fn hostile_input_never_panics() {
    let mut answered = 0;
    let classes: Vec<Class> = Class::ALL.to_vec();
    for &d in &HOSTILE_F64 {
        for &p in &HOSTILE_F64 {
            for profile in [Profile::M, Profile::Mj] {
                let _ = metric::find(profile, d, p);
                match metric::basic(profile, d, p) {
                    Ok(b) => assert!(b.pitch_diameter.is_finite() && b.minor_external > 0.0),
                    Err(e) => assert!(!e.to_string().is_empty()),
                }
                for &c in &classes {
                    if let Ok(l) = metric::limits(profile, d, p, c) {
                        answered += 1;
                        finite(&l);
                    }
                }
            }
            for s in Series::ALL {
                let _ = metric::find_in(s, d, p);
            }
            for side in [Side::Internal, Side::External] {
                for g in [0, 3, 4, 6, 8, 9, 255] {
                    for v in [
                        iso965::rule_pitch_tolerance(d, p, side, g).ok(),
                        iso965::table_pitch_tolerance(d, p, side, g),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        assert!(v.is_finite() && v > 0.0);
                    }
                }
            }
            let _ = iso965::pitch_tolerance_row(d, p);
        }
        let _ = num::r40_step(d, R40Tie::Larger);
        let _ = num::r40_step(d, R40Tie::Smaller);
        let _ = iso965::range_of(d);
        for pos in Position::ALL {
            for v in [
                iso965::rule_deviation(d, pos).ok(),
                iso965::table_deviation(d, pos),
            ]
            .into_iter()
            .flatten()
            {
                assert!(v.is_finite());
            }
        }
        for side in [Side::Internal, Side::External] {
            for g in 0..=10 {
                let _ = iso965::rule_crest_tolerance(d, side, g);
                let _ = iso965::table_crest_tolerance(d, side, g);
            }
        }
    }
    assert!(answered > 0);
    for k in [i32::MIN, -1000, -1, 0, 80, 1000, i32::MAX] {
        let _ = num::r40_value(k);
        let _ = num::r40_printed(k);
    }
    assert!(matches!(
        failure(&metric::limits(Profile::M, f64::NAN, 1.0, Class::ALL[0])),
        Some(ThreadFailure::NotFinite { .. })
    ));
    assert!(matches!(
        failure(&metric::limits(Profile::M, 10.0, 0.0, Class::ALL[0])),
        Some(ThreadFailure::OutOfRange { .. })
    ));
    assert!(matches!(
        failure(&metric::limits(Profile::M, 2.0, 8.0, Class::ALL[0])),
        Some(ThreadFailure::Invalid { .. })
    ));
}

/// A sweep of ordinary and odd diameters and pitches through every class.
#[test]
fn sweep_never_panics() {
    let mut d = 0.5;
    let mut answered = 0;
    while d < 500.0 {
        for p in [
            0.1, 0.2, 0.21, 0.35, 0.5, 0.75, 0.99, 1.0, 1.1, 2.5, 3.0, 5.5, 6.0, 7.9, 8.0, 8.1,
            20.0,
        ] {
            for c in Class::ALL {
                for profile in [Profile::M, Profile::Mj] {
                    if let Ok(l) = metric::limits(profile, d, p, c) {
                        answered += 1;
                        finite(&l);
                        let lim = l.limits;
                        if let (Some(a), Some(b)) = (lim.pitch_max, lim.pitch_min) {
                            assert!(a > b, "{d} {p} {c}");
                        }
                    }
                }
            }
        }
        d *= 1.29;
    }
    assert!(answered > 1000);
}

#[test]
fn hostile_text_never_panics() {
    for s in HOSTILE_TEXT.iter().chain(&[
        "M",
        "MJ",
        "Mx",
        "M0",
        "M1x",
        "Mx1",
        "M1,6,5",
        "MJ1,6 x ",
        "M99999999999",
        "M1.0000001",
    ]) {
        let _ = Series::from_name(s);
        let _ = Class::from_name(s);
        match Thread::from_designation(s) {
            Ok(t) => assert_eq!(*s, "M10x1.5", "{t}"),
            Err(e) => assert!(!e.to_string().is_empty()),
        }
    }
    for n in HOSTILE_U64 {
        if let Ok(n) = u32::try_from(n) {
            for s in Series::ALL {
                let _ = Thread::new(s, n, 100);
                let _ = Thread::new(s, 1000, n);
                let _ = Thread::new(s, n, n);
            }
        }
        if let Ok(g) = u8::try_from(n) {
            for pos in Position::ALL {
                let _ = Class::new(pos, g, g).map(Class::name);
                let _ = Class::new(pos, 6, g);
            }
            for t in [
                Tolerance::MinorInternal,
                Tolerance::MajorExternal,
                Tolerance::PitchInternal,
                Tolerance::PitchExternal,
            ] {
                let _ = t.from_pitch(g);
            }
        }
    }
}

/// The review's findings M1 (second review) and M3: an MJ external class at a pitch coarse for the diameter gave a
/// negative smallest minor diameter. Now refused, though `basic` still gives the basic dimensions.
#[test]
fn an_mj_minor_diameter_below_zero_is_refused() {
    for (d, p, c) in [(1.0, 0.8, "4h6h"), (2.5, 2.0, "4h6h"), (1.0, 0.8, "6h")] {
        let class = Class::from_name(c).unwrap();
        assert!(
            matches!(
                failure(&metric::limits(Profile::Mj, d, p, class)),
                Some(ThreadFailure::Invalid { .. })
            ),
            "{d} {p} {c}"
        );
    }
    assert_eq!(
        metric::basic(Profile::Mj, 1.0, 0.8).map(|b| (b.minor_external * 1e4).round()),
        Ok(762.0)
    );
}

/// A pitch too coarse for the diameter is judged by the profile's root diameter of the external thread at the
/// basic size (`Basic::minor_external`): D - 1.226869 P for M, and for MJ, whose root is rounded, the larger
/// D - 1.154701 P. At 1.2 mm and 1 mm pitch the MJ root is 0.045299 mm and both MJ minor diameters lie below the pitch
/// diameter: `basic` gives the dimensions and `limits` the internal class 4H6H, while the external class 4h6h is
/// refused as no thread (its smallest minor diameter would be below zero), not as too coarse. The M root would be
/// 1.2 - 1.226869 mm, below zero: both refuse M1.2x1 as too coarse. Each profile's bound is where its root reaches
/// zero.
#[test]
fn a_coarse_pitch_is_judged_by_the_profiles_root() {
    let too_coarse = |f: Option<&ThreadFailure>| match f {
        Some(ThreadFailure::Invalid { why }) => why.contains("too coarse"),
        _ => false,
    };
    let class = |name: &str| Class::from_name(name).unwrap();
    let b = metric::basic(Profile::Mj, 1.2, 1.0).unwrap();
    assert_eq!((b.minor_external * 1e6).round(), 45_299.0);
    assert!(b.minor_external.max(b.minor_internal) < b.pitch_diameter);
    let nut = metric::limits(Profile::Mj, 1.2, 1.0, class("4H6H"))
        .unwrap()
        .limits;
    assert_eq!(
        (nut.major_min, nut.pitch_min, nut.minor_min),
        (Some(1.2), Some(0.55), Some(0.226))
    );
    let screw = metric::limits(Profile::Mj, 1.2, 1.0, class("4h6h"));
    let refused = failure(&screw);
    assert!(
        matches!(refused, Some(ThreadFailure::Invalid { .. })) && !too_coarse(refused),
        "{screw:?}"
    );
    let m_basic = metric::basic(Profile::M, 1.2, 1.0);
    assert!(too_coarse(failure(&m_basic)), "{m_basic:?}");
    let m_nut = metric::limits(Profile::M, 1.2, 1.0, class("6H"));
    assert!(too_coarse(failure(&m_nut)), "{m_nut:?}");
    for (profile, k) in [
        (Profile::M, metric::K_MINOR_EXTERNAL),
        (Profile::Mj, metric::K_MJ_ROOT),
    ] {
        for p in [0.5, 1.0, 8.0] {
            let at = metric::basic(profile, k * p, p);
            let above = metric::basic(profile, k * p * (1.0 + 1e-9), p);
            assert!(
                too_coarse(failure(&at)) && above.is_ok(),
                "{profile:?} {p}: {at:?} {above:?}"
            );
        }
    }
}

/// The review's finding M4: the three grade 6 formulas gave NaN, infinity or a negative number for input outside
/// their domain; now `None`. Inside it they give the same numbers as before.
#[test]
fn grade_6_formulas_give_none_outside_their_domain() {
    for p in [
        0.0,
        -0.0,
        f64::NAN,
        -1.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.001,
    ] {
        assert_eq!(iso965::major_tolerance_grade_6(p), None, "{p}");
    }
    for p in [0.0, -0.0, f64::NAN, -1.0, f64::INFINITY] {
        assert_eq!(iso965::minor_tolerance_grade_6(p), None, "{p}");
    }
    for (a, b, p) in [
        (f64::NAN, 1.0, 1.0),
        (1.0, 2.0, -1.0),
        (-5.6, 11.2, 1.0),
        (5.6, 1e308, 1e308),
        (5.6, 11.2, f64::INFINITY),
        (11.2, 5.6, 1.0),
        (0.0, 5.6, 1.0),
    ] {
        assert_eq!(
            iso965::pitch_tolerance_grade_6(a, b, p),
            None,
            "{a} {b} {p}"
        );
    }
    assert!(iso965::major_tolerance_grade_6(1.0).is_some_and(|x| (x - 176.85).abs() < 1e-9));
    assert!(iso965::minor_tolerance_grade_6(1.0).is_some_and(|x| (x - 230.0).abs() < 1e-9));
    assert!(iso965::pitch_tolerance_grade_6(5.6, 11.2, 1.0).is_some_and(|x| x > 0.0));
}

/// The review's finding L4: an R40 step far outside a float's range read as 0 (`r40_value(i32::MIN)` was
/// `Some(0.0)`). An R40 number is never 0: now `None`; an R40 step of a tiny value stays exact or is `None`.
#[test]
fn r40_helpers_give_no_zero() {
    assert_eq!(num::r40_value(i32::MIN), None);
    assert_eq!(num::r40_printed(i32::MIN), None);
    assert_eq!(num::r40_value(i32::MAX), None);
    assert_eq!(num::r40_value(400), Some(1e10));
    assert_eq!(num::r40_value(0), Some(1.0));
    assert_eq!(num::r40_step(1e-300, R40Tie::Larger), Some(-12000));
    assert_eq!(num::r40_step(5e-324, R40Tie::Larger), None);
    for k in -12_000..12_000 {
        if let Some(v) = num::r40_value(k) {
            assert!(v.is_normal() && v > 0.0, "{k}");
        }
    }
}

/// The checker's finding on the basic dimensions: a pitch so fine beside the diameter (below about 1e-16 of it)
/// gave `Ok` with the minor, pitch and major diameters equal, a thread with no depth. Now `Invalid`; a fine pitch
/// the floats still resolve stays Ok and in order.
#[test]
fn a_pitch_too_fine_for_the_diameter_gives_no_basic_dimensions() {
    for (profile, d, p) in [
        (Profile::M, 1.0, 1e-16),
        (Profile::Mj, 0.001, 1e-30),
        (Profile::M, 1e4, 1e-13),
    ] {
        assert!(
            matches!(
                failure(&metric::basic(profile, d, p)),
                Some(ThreadFailure::Invalid { .. })
            ),
            "{profile:?} {d} {p}"
        );
    }
    let b = metric::basic(Profile::M, 1.0, 1e-12).unwrap();
    assert!(
        b.minor_external < b.minor_internal
            && b.minor_internal < b.pitch_diameter
            && b.pitch_diameter < b.major
    );
    // Every power of ten of diameter and pitch: an Ok is strictly in order and above zero.
    for i in -300..=4 {
        for j in -320..=4 {
            let (d, p) = (det::powi(10f64, i), det::powi(10f64, j));
            for profile in [Profile::M, Profile::Mj] {
                if let Ok(b) = metric::basic(profile, d, p) {
                    assert!(
                        b.minor_external > 0.0 && b.minor_internal > 0.0,
                        "{profile:?} {d} {p}"
                    );
                    assert!(
                        b.minor_external.max(b.minor_internal) < b.pitch_diameter,
                        "{profile:?} {d} {p}"
                    );
                    assert!(b.pitch_diameter < b.major, "{profile:?} {d} {p}");
                }
            }
        }
    }
}

/// A class name with anything but a digit where a grade belongs is refused, and so is a grade the tolerances do
/// not have.
#[test]
fn class_names_with_a_letter_for_a_grade_are_refused() {
    for name in [
        "ag", "AH", "a6g", "6ga6", "4hah", "Ah6h", "xg", "g6", "66", "6", "", "6g6", "10g", "0H",
    ] {
        assert_eq!(Class::from_name(name), None, "{name:?}");
    }
    for name in ["6g", "6H", "4h6h", "4H5H", " 6e "] {
        assert!(Class::from_name(name).is_some(), "{name:?}");
    }
}

/// The accepted ranges end at `MAX_DIAMETER` (for the diameter and the pitch): at the bound a number is not out
/// of range, just beyond it is.
#[test]
fn the_accepted_ranges_end_at_their_bounds() {
    let max = 10_000.0; // the documented bound, as a number, so that the constant is pinned
    assert_eq!(metric::MAX_DIAMETER, max);
    let out =
        |r: crate::Result<Thread>| matches!(failure(&r), Some(ThreadFailure::OutOfRange { .. }));
    assert!(
        !out(metric::find(Profile::M, max, 6.0)) && out(metric::find(Profile::M, max + 1e-9, 6.0))
    );
    assert!(
        !out(metric::find(Profile::M, 8.0, max)) && out(metric::find(Profile::M, 8.0, max + 1e-9))
    );
    assert!(
        !out(metric::find_in(Series::Fine, max, 6.0))
            && out(metric::find_in(Series::Fine, max + 1e-9, 6.0))
    );
    assert!(metric::basic(Profile::M, max, 6.0).is_ok());
    assert!(matches!(
        failure(&metric::basic(Profile::M, max + 1e-9, 6.0)),
        Some(ThreadFailure::OutOfRange { .. })
    ));
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1, patch 0017.
