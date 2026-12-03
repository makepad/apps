
    use super::common_radius;

    #[test]
    fn rounds_each_within_tolerance_of_the_first_share_a_radius() {
        let got = common_radius(&[(2.0, 1e-3), (2.0005, 1e-3), (1.9995, 1e-3)]);
        assert_eq!(got, Some((2.0, 1e-3)));
    }

    #[test]
    fn a_chain_of_near_radii_that_drifts_past_the_tolerance_is_not_one_radius() {
        // adjacent radii differ by 0.8 tol, the first and last by 1.6 tol
        assert_eq!(
            common_radius(&[(2.0, 1e-3), (2.0008, 1e-3), (2.0016, 1e-3)]),
            None
        );
    }

    #[test]
    fn the_least_tolerance_decides() {
        assert_eq!(
            common_radius(&[(2.0, 1e-3), (2.0005, 1e-4), (2.0, 1e-3)]),
            None
        );
        assert_eq!(common_radius(&[(2.0, 1e-3), (f64::NAN, 1e-3)]), None);
        assert_eq!(common_radius(&[]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
