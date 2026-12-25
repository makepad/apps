
    use super::*;

    #[test]
    fn only_a_shifted_tangent_circle_reserves_half_the_endpoint_zone() {
        let zone = 1.0 / 1024.0;
        let edge_at: f64 = 3.0 * zone / 8.0;
        assert_eq!(
            rail_lift_tolerance(edge_at.next_down(), Some(zone)),
            edge_at.next_down() / 3.0
        );
        assert_eq!(rail_lift_tolerance(edge_at, Some(zone)), zone / 8.0);
        assert_eq!(
            rail_lift_tolerance(edge_at.next_up(), Some(zone)),
            zone / 8.0
        );
    }

    #[test]
    fn an_ordinary_edge_keeps_its_own_lift_tolerance() {
        let body_zone = 1e-5;
        let reconstructed_edge_zone = 4.0 * body_zone;
        let ordinary = rail_lift_tolerance(reconstructed_edge_zone, None);
        let shifted = rail_lift_tolerance(reconstructed_edge_zone, Some(body_zone));
        assert_eq!(ordinary, reconstructed_edge_zone / 3.0);
        assert!(ordinary > body_zone / 4.0);
        assert_eq!(shifted, body_zone / 8.0);
    }

    #[test]
    fn split_land_needs_two_distinct_faces_and_two_independent_contacts() {
        let p = Vec3::new(1.0, 2.0, 3.0);
        let a = Some((10, p));
        let b = Some((20, p));
        let both = Some([20, 10]);
        assert_eq!(two_distinct_faces(&[8]), None); // same face on both sides of a periodic seam
        assert_eq!(two_distinct_faces(&[8, 8]), None);
        assert_eq!(two_distinct_faces(&[8, 9, 10]), None); // a foreign radial use
        assert_eq!(two_distinct_faces(&[8, 9]), Some([8, 9]));
        assert_eq!(common_round_contact([a, b], both, 2e-5), Some(p));
        assert_eq!(common_round_contact([a, None], both, 2e-5), None);
        assert_eq!(common_round_contact([None, b], both, 2e-5), None);
        assert_eq!(common_round_contact([a, a], both, 2e-5), None);
        assert_eq!(common_round_contact([a, b], Some([10, 30]), 2e-5), None);
        assert_eq!(
            common_round_contact([a, Some((20, p + Vec3::Y * 0.001))], both, 2e-5),
            None
        );
    }

    #[test]
    fn the_source_generator_end_must_be_inside_the_quarter_zone() {
        // Binary-exact coordinates distinguish contact and either adjacent float.
        let old = TangentCircle {
            center: Vec3::ZERO,
            axis: Vec3::Y,
            radius: Ivl::from(4.),
        };
        let new = TangentCircle {
            center: Vec3::Y * 0.25,
            axis: Vec3::Y,
            radius: Ivl::from(5.),
        };
        let tolerance = 1.0 / 1024.0;
        let h: f64 = tolerance / 4.;
        for (height, allowed) in [(h.next_down(), true), (h, true), (h.next_up(), false)] {
            assert_eq!(
                old.moved_generator_end(&new, Vec3::new(4., height, 0.), Vec3::Y, tolerance)
                    .is_some(),
                allowed
            );
        }
        // The radius check encloses floating point subtraction. Exactly on the
        // zone boundary its outward-rounded interval can reach beyond it.
        let at = 4.0 + h;
        for (radius, allowed) in [(at.next_down(), true), (at, false), (at.next_up(), false)] {
            assert_eq!(
                old.moved_generator_end(&new, Vec3::X * radius, Vec3::Y, tolerance)
                    .is_some(),
                allowed
            );
        }
    }

    #[test]
    fn two_separate_passages_of_the_same_physical_corner_have_no_projection() {
        use crate::curve::curve::p1::GlobalPointSolveOptions;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::surface::surface::p4::NoObject;
        let k = Kernel::default();
        // Two diagonal segments pass through the origin at different parameters.
        let points =
            [(-1., -1.), (1., 1.), (-1., 1.), (1., -1.)].map(|(x, y)| CPoint::new(x, y, 0., NOW));
        let curve = super::super::Curve::from(
            BSplineCurve::from_data(3, 3, 5, 1, &points, &[0., 0., 1., 2., 3., 3.]).unwrap(),
        );
        let measure = |point| {
            let roots: super::super::SolutionArray<NoObject> = curve
                .global_point_solve(
                    &k,
                    &curve.natural_interval(),
                    SolverOperation::Minimize,
                    point,
                    1e-8,
                    SolutionRequested::All,
                    &GlobalPointSolveOptions::default(),
                )
                .unwrap();
            if point == Vec3::ZERO {
                let matches = |expected: f64| {
                    roots.as_slice().iter().any(|root| {
                        let t = root.start.param(0).unwrap();
                        (t - expected).abs() <= 1e-8
                            && curve.evaluate_point(&k, t).unwrap().distance(point) <= 1e-7
                    })
                };
                assert!(matches(0.5) && matches(2.5));
            }
            unique_thread_projection(&k, &curve, &roots, point, 1e-7).unwrap()
        };
        assert!(measure(Vec3::new(-0.5, -0.5, 0.)).is_some());
        assert_eq!(measure(Vec3::ZERO), None);
        assert_eq!(measure(Vec3::Z), None);
    }

    #[test]
    fn a_split_generator_uses_the_shifted_tangent_circle_on_its_own_meridian() {
        let old = TangentCircle {
            center: Vec3::new(1.0, 33.0, -50.0),
            axis: Vec3::Y,
            radius: Ivl::from(5.0),
        };
        let moved = TangentCircle {
            center: Vec3::new(1.0, 32.95, -50.0),
            axis: -Vec3::Y,
            radius: Ivl::from(5.05),
        };
        let point = Vec3::new(1.0, 33.0, -55.0);
        let expected = Vec3::new(1.0, 32.95, -55.05);
        assert_eq!(
            old.moved_generator_end(&moved, point, Vec3::Y, 2e-5),
            Some(expected)
        );
        assert_eq!(
            old.moved_generator_end(&moved, point, -Vec3::Y, 2e-5),
            Some(expected)
        );
        assert_eq!(
            old.moved_generator_end(&moved, point + Vec3::Y * 0.005, Vec3::Y, 2e-5),
            None
        );
        assert_eq!(
            old.moved_generator_end(&moved, point + Vec3::Z * 0.005, Vec3::Y, 2e-5),
            None
        );
        assert_eq!(old.moved_generator_end(&moved, point, Vec3::Z, 2e-5), None);
        assert_eq!(
            old.moved_generator_end(&moved, point, Vec3::ZERO, 2e-5),
            None
        );
    }

    #[test]
    fn only_a_common_circle_translated_along_the_axis_uses_the_round_trim() {
        let k = Kernel::default();
        let tolerance = 2e-5;
        let original = TangentCircle {
            center: Vec3::ZERO,
            axis: Vec3::Z,
            radius: Ivl::from(5.0),
        };
        let moved = TangentCircle {
            center: Vec3::Z * 0.2,
            axis: Vec3::Z,
            radius: Ivl::from(4.8),
        };
        let circle = |center, radius| {
            let frame = Axis2Placement::new(center, Vec3::X, Vec3::Y);
            Ellipse::create_canonical_circle(&k, &frame, radius, None, None).unwrap()
        };
        let arc = circle(Vec3::ZERO, 5.0);
        assert!(original.supplies_shifted_rail(&moved, &arc, tolerance));
        assert!(!original.supplies_shifted_rail(&original, &arc, tolerance));
        assert!(!original.supplies_shifted_rail(&moved, &circle(Vec3::ZERO, 4.9), tolerance));
        assert!(!original.supplies_shifted_rail(&moved, &circle(Vec3::Z * 0.1, 5.0), tolerance));
        let transverse = TangentCircle {
            center: Vec3::new(0.1, 0.0, 0.2),
            ..moved
        };
        assert!(!original.supplies_shifted_rail(&transverse, &arc, tolerance));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
