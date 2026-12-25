
    use super::square_or_parallel_to_any;

    const Z: [f64; 3] = [0.0, 0.0, 1.0];
    const X: [f64; 3] = [1.0, 0.0, 0.0];

    /// A direction along a panel's normal, against it or square to it is aligned; one in between
    /// is not, nor one a little past the tolerance; a direction aligned with any one normal of
    /// several is.
    #[test]
    fn a_direction_is_aligned_when_parallel_or_square_to_a_normal_and_not_when_slanted() {
        let tol = 1e-4;
        assert!(
            square_or_parallel_to_any([0.0, 0.0, 3.0], &[Z], tol),
            "parallel"
        );
        assert!(
            square_or_parallel_to_any([0.0, 0.0, -3.0], &[Z], tol),
            "against it"
        );
        assert!(
            square_or_parallel_to_any([2.0, -5.0, 0.0], &[Z], tol),
            "square to it"
        );
        assert!(
            square_or_parallel_to_any([1.0, 0.0, 5e-5], &[Z], tol),
            "within the tolerance"
        );
        assert!(
            !square_or_parallel_to_any([1.0, 0.0, 2e-4], &[Z], tol),
            "past it"
        );
        assert!(
            !square_or_parallel_to_any([1.0, 0.0, 1.0], &[Z], tol),
            "slanted"
        );
        assert!(
            !square_or_parallel_to_any([1.0, 1.0, 1.0], &[Z, X], tol),
            "slanted to both"
        );
        assert!(
            square_or_parallel_to_any([1.0, 0.0, 0.0], &[Z, X], tol),
            "aligned with one"
        );
    }

    /// No normal, or a direction with no length, is not aligned.
    #[test]
    fn nothing_is_aligned_with_no_normal_or_no_direction() {
        assert!(!square_or_parallel_to_any(Z, &[], 1e-4));
        assert!(!square_or_parallel_to_any([0.0; 3], &[Z], 1e-4));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
