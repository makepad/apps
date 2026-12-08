
    use super::*;

    #[test]
    fn a_diagonal_matrix_sorts_its_values_and_columns() {
        let e = symmetric3([[3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 2.0]]).unwrap();
        assert_eq!(e.values, [1.0, 2.0, 3.0]);
        assert_eq!(
            e.vectors,
            [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        );
        assert_eq!(e.rotations, 0);
    }

    #[test]
    fn a_rotation_diagonalises_and_an_asymmetric_matrix_is_refused() {
        let e = symmetric3([[2.0, 1.0, 0.0], [1.0, 2.0, 0.0], [0.0, 0.0, 5.0]]).unwrap();
        assert!((e.values[0] - 1.0).abs() < 1e-14 && (e.values[1] - 3.0).abs() < 1e-14);
        assert_eq!(e.values[2], 5.0);
        assert_eq!(
            symmetric3([[1.0, 2.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            Err(EigenRefused::NotSymmetric)
        );
        assert_eq!(
            symmetric3([[1.0, f64::NAN, 0.0], [f64::NAN, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            Err(EigenRefused::NotSymmetric)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
