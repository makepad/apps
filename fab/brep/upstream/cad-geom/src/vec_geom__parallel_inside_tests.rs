
    use super::*;

    /// An edge along x from 0 to 10, its inside up (+y). A line 3 up beside part of it is 3 inside,
    /// whichever way it runs; one below, one past its end, one slanted and one on it are not.
    #[test]
    fn a_parallel_line_beside_the_edge_is_measured_inside_it() {
        let p = Vec2::new;
        let (a, b) = (p(0.0, 0.0), p(10.0, 0.0));
        assert_eq!(
            parallel_inside(a, b, p(-5.0, 3.0), p(1.0, 0.0), 8.0, false),
            Some(3.0)
        );
        assert_eq!(
            parallel_inside(a, b, p(12.0, 3.0), p(-1.0, 0.0), 4.0, true),
            Some(3.0)
        );
        assert_eq!(
            parallel_inside(a, b, p(2.0, -3.0), p(1.0, 0.0), 4.0, false),
            None
        );
        assert_eq!(
            parallel_inside(a, b, p(11.0, 3.0), p(1.0, 0.0), 4.0, false),
            None
        );
        assert_eq!(
            parallel_inside(a, b, p(-4.0, 3.0), p(1.0, 0.0), 4.0, false),
            None
        );
        let slant = p(1.0, 1e-3).normalized().unwrap_or_else(|| p(1.0, 0.0));
        assert_eq!(parallel_inside(a, b, p(2.0, 3.0), slant, 4.0, false), None);
        assert_eq!(
            parallel_inside(a, b, p(2.0, 0.0), p(1.0, 0.0), 4.0, false),
            None
        );
        assert_eq!(
            parallel_inside(a, a, p(2.0, 3.0), p(1.0, 0.0), 4.0, false),
            None
        );
        assert_eq!(
            parallel_inside(a, b, p(2.0, 3.0), p(1.0, 0.0), f64::NAN, false),
            None
        );
    }

    /// The same line 3 inside, by the side that faces the edge: its right where it runs the edge's
    /// way, its left where it runs back. Turned away from the edge, it is not measured.
    #[test]
    fn a_parallel_line_counts_only_by_the_side_that_faces_the_edge() {
        let p = Vec2::new;
        let (a, b) = (p(0.0, 0.0), p(10.0, 0.0));
        let inside = |origin, dir, left| parallel_inside(a, b, origin, dir, 4.0, left);
        assert_eq!(inside(p(2.0, 3.0), p(1.0, 0.0), false), Some(3.0));
        assert_eq!(inside(p(2.0, 3.0), p(1.0, 0.0), true), None);
        assert_eq!(inside(p(6.0, 3.0), p(-1.0, 0.0), true), Some(3.0));
        assert_eq!(inside(p(6.0, 3.0), p(-1.0, 0.0), false), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
