
    use super::*;

    #[test]
    fn finds_a_thin_crossing_between_trace_endpoints() {
        let trace = [Vec2::new(0.0, -40.0), Vec2::new(0.0, 40.0)];
        let axis = [Vec2::new(-12.0, 0.0), Vec2::new(12.0, 0.0)];
        assert_eq!(contact(trace, axis, [0.1, 0.1]), Some(Vec2::ZERO));
    }

    #[test]
    fn applies_the_local_radius_and_tests_round_caps() {
        let trace = [Vec2::new(0.0, 2.0), Vec2::new(10.0, 2.0)];
        let axis = [Vec2::ZERO, Vec2::new(10.0, 0.0)];
        assert_eq!(contact(trace, axis, [0.5, 3.5]), Some(trace[1]));
        assert_eq!(contact(trace, axis, [0.5, 1.5]), None);
        let cap_trace = [Vec2::new(12.0, -3.0), Vec2::new(12.0, 3.0)];
        assert_eq!(
            contact(cap_trace, axis, [0.5, 2.0]),
            Some(Vec2::new(12.0, 0.0))
        );
    }

    #[test]
    fn tests_stationary_traces_and_collapsed_axes() {
        let trace = [Vec2::new(2.0, 0.5); 2];
        let axis = [Vec2::ZERO, Vec2::new(10.0, 0.0)];
        assert_eq!(contact(trace, axis, [1.0; 2]), Some(trace[0]));
        assert_eq!(contact(trace, [Vec2::ZERO; 2], [1.0, 3.0]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
