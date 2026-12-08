
    use super::*;

    fn spec(test_class: i64, test_index: u64, owner: u64) -> ReportSpec {
        ReportSpec {
            reporter: Some(ObjectKey(owner)),
            test_index,
            test_class,
            owner: Some(ObjectKey(owner)),
            ..ReportSpec::default()
        }
    }

    #[test]
    fn label_lists_dispatch() {
        assert_eq!(assert_label_list(labels::CIRCLE_TYPE, 0), labels::CIRCLE);
        assert_eq!(assert_label_list(labels::CIRCLE_TYPE, 7), labels::CIRCLE);
        assert_eq!(
            assert_label_list(labels::BREP_TYPE, 3),
            labels::COINCIDENT_TOPOLOGY
        );
        assert_eq!(assert_label_list(labels::BREP_TYPE, 5), labels::DEFAULT);
        assert_eq!(
            assert_label_list(labels::POLAR_CONVERSION_TYPE, 1),
            labels::POLAR_IS_CURRENT
        );
        assert_eq!(assert_label_list(-1, 0), labels::DEFAULT);
        assert_eq!(labels::DEFAULT.len(), 1);
        for &(t, i) in labels::LABELLED {
            assert!(!assert_label_list(t, i).is_empty());
        }
    }

    /// Only `SmBrep` test 21 of list 0 (#2013) and test 147 of list 1 (#21105) are
    /// warnings: the labels whose text says "Warning" are failures, and another list's
    /// test 21 is not the warning.
    #[test]
    fn warnings_are_classified_by_label_not_text() {
        let warning = |t, list, i| {
            let mut s = spec(t, i, 1);
            s.list_index = list;
            AssertReport::new(s).unwrap().is_warning()
        };
        assert!(warning(labels::BREP_TYPE, 0, 21));
        assert!(!warning(labels::BREP_TYPE, 0, 20));
        assert!(!warning(labels::BREP_TYPE, 0, 22));
        assert!(!warning(labels::BREP_TYPE, 1, 21));
        for i in [5, 6, 7, 8, 11, 12, 13, 14] {
            assert!(
                !warning(labels::B_SPLINE_CURVE_TYPE, 0, i),
                "SmBSplineCurve test {i}"
            );
        }
        assert!(!warning(labels::EDGEUSE_TYPE, 0, 9));
        assert!(warning(labels::BREP_TYPE, 1, 147));
        assert!(!warning(labels::BREP_TYPE, 1, 146));
        let names: Vec<_> = labels::WARNINGS
            .iter()
            .map(|&(t, list, i)| assert_label_list(t, list).get(i as usize).unwrap().name)
            .collect();
        assert_eq!(names, ["Suspicious Shell Count", "Warn Reversed End"]);
    }

    #[test]
    fn new_report_from_label() {
        let r = AssertReport::new(spec(labels::CIRCLE_TYPE, 0, 5)).unwrap();
        assert!(!r.ok);
        assert_eq!(r.assert_type, AssertType::Radius);
        assert_eq!(r.name, "Radius");
        assert_eq!(
            r.message.as_deref(),
            Some("m_dRadiusAtXAxis and m_dRadiusAtYAxis are equal")
        );
        assert_eq!(r.message_for_file, None);
        assert_eq!(r.owner_param, Point2::UNDEF);
        assert_eq!(r.dist3d.to_bits(), UNDEF_DOUBLE.to_bits());
        assert_eq!(r.tol3d.to_bits(), UNDEF_DOUBLE.to_bits());
        assert!(AssertReport::new(spec(labels::CIRCLE_TYPE, 1, 5)).is_err());
    }

    #[test]
    fn optional_message_overrides_unless_empty() {
        let mut s = spec(labels::LINE_TYPE, 0, 1);
        s.message = Some(Cow::Borrowed(""));
        let r = AssertReport::new(s.clone()).unwrap();
        assert_eq!(
            r.message.as_deref(),
            labels::LINE.first().and_then(|l| l.message)
        );
        s.message = Some(Cow::Owned("custom".to_string()));
        assert_eq!(
            AssertReport::new(s).unwrap().message.as_deref(),
            Some("custom")
        );
    }

    #[test]
    fn poly_loop_label_without_message() {
        let i = labels::POLY_LOOP
            .iter()
            .position(|l| l.message.is_none())
            .unwrap();
        let r = AssertReport::new(spec(labels::POLY_LOOP_TYPE, i as u64, 1)).unwrap();
        assert_eq!(r.message, None);
    }

    #[test]
    fn general_format_matches_printf() {
        assert_eq!(c_general(0.0, 6, 8), "     0");
        assert_eq!(c_general(1e-5, 6, 8), " 1e-05");
        assert_eq!(c_general(1.0e-12, 6, 8), " 1e-12");
        assert_eq!(c_general(0.0001, 6, 8), "0.0001");
        assert_eq!(c_general(123_456_789.0, 6, 8), "1.2345679e+08");
        assert_eq!(c_general(12_345_678.0, 6, 8), "12345678");
        assert_eq!(c_general(-2.5, 6, 8), "  -2.5");
        assert_eq!(c_general(1.0 / 3.0, 6, 8), "0.33333333");
        assert_eq!(c_general(f64::INFINITY, 6, 8), "   inf");
        assert_eq!(c_general(1.23456e-61, 6, 8), "1.23456e-61");
    }

    #[test]
    fn log_message_and_type_strings() {
        let mut r = AssertReport::new(spec(labels::CIRCLE_TYPE, 0, 5)).unwrap();
        assert_eq!(
            r.format_log_message(),
            "m_dRadiusAtXAxis and m_dRadiusAtYAxis are equal"
        );
        r.value = 0.5;
        r.tol3d = 1e-6;
        assert_eq!(
            r.format_log_message(),
            "m_dRadiusAtXAxis and m_dRadiusAtYAxis are equal (offset=   0.5, tolerance= 1e-06)"
        );
        r.message = None;
        r.tol3d = UNDEF_DOUBLE;
        assert_eq!(r.format_log_message(), "? (offset=   0.5)");
        assert_eq!(obj_type_string(labels::LOOPUSE_TYPE), "SmLoopuse");
        assert_eq!(obj_type_string(-7), "SmDefault");
    }

    #[test]
    fn equality_and_unique_add() {
        let a = AssertReport::new(spec(labels::BREP_TYPE, 2, 9)).unwrap();
        let mut b = a.clone();
        b.set_value(3.0);
        b.set_owner_param(Point2::new(1.0, 2.0));
        b.reporter = Some(ObjectKey(77));
        assert_eq!(a, b);
        let mut c = a.clone();
        c.other = Some(ObjectKey(1));
        assert_ne!(a, c);

        let mut arr = AssertArray::new();
        assert!(!arr.last_add());
        assert!(arr.add_unique_delete_duplicate(a.clone()));
        assert!(arr.last_add());
        assert!(!arr.add_unique_delete_duplicate(b));
        assert!(!arr.last_add());
        assert!(arr.add_unique_delete_duplicate(c.clone()));
        assert_eq!(arr.len(), 2);
        assert!(arr.contains(&c));
        assert_eq!(arr.get(1), Some(&c));
        arr.set_last_add(false);
        assert!(!arr.last_add());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
