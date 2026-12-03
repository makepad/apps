
    use super::*;
    use crate::geom::assert_array::{labels::SURFACE_TYPE, AssertArray, AssertReport, ReportSpec};

    #[test]
    fn a_conic_support_intersection_names_the_unsupported_sharp_curve() {
        let spine = ExactBlend {
            spine: BlendSpine::Conic,
            ..Default::default()
        };
        let err = sharp_corner(&spine, Point3::ZERO, Point3::ZERO, Vec3::Z).unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::RemovalRefused(R::UnsupportedSharpSpine(
                BlendSpine::Conic
            )))
        );
    }

    #[test]
    fn chain_validation_identifies_the_check_that_refused_the_edit() {
        let input = validation::Standing {
            check: validation::BrepCheck {
                pointers: validation::PointerCheck::Passed,
                pointer_reports: AssertArray::new(),
                assert_valid: Some(true),
                reports: AssertArray::new(),
            },
            manifold: true,
        };
        let check_reason = |found: &validation::Standing, why| {
            let err = validate_chain(&input, found).unwrap_err();
            assert_eq!(err.blend_failure(), Some(&BlendFailure::Defect { why }));
        };
        let mut found = input.clone();
        found.manifold = false;
        check_reason(&found, "the chain edit made a manifold solid non-manifold");
        found.check.assert_valid = None;
        check_reason(&found, "the edited body's geometry could not be checked");
        let report = AssertReport::new(ReportSpec {
            test_class: SURFACE_TYPE,
            test_index: 4,
            ..Default::default()
        })
        .unwrap();
        let name = report.name;
        found.check.assert_valid = Some(false);
        assert!(found.check.reports.add_unique_delete_duplicate(report));
        check_reason(&found, name);
        assert!(validate_chain(&found, &found).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
