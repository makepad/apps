
    use super::*;
    use crate::error::ErrorKind;

    fn m(rows: usize, cols: usize, v: &[f64]) -> Matrix {
        Matrix::from_row_major(rows, cols, v.to_vec()).unwrap()
    }

    #[test]
    fn upstream_my_test_matrix() {
        // tests/prog_test/src/smCurveTest.cpp my_test_matrix
        let a = m(2, 2, &[1.0, 1.0, 2.0, 2.0]);
        let s = a.solve_linear_system(&[4.0, 6.0]).unwrap();
        assert!(s.near_singular);
        let a = m(2, 2, &[1.0, 2.0, 2.0, 2.0]);
        let s = a.solve_linear_system(&[4.0, 6.0]).unwrap();
        assert!(!s.near_singular);
        assert!((s.x[0] - 2.0).abs() < 1e-12 && (s.x[1] - 1.0).abs() < 1e-12);
        let a = m(3, 3, &[1.0, 1.0, 2.0, 2.0, 4.0, -3.0, 3.0, 6.0, -5.0]);
        let s = a.solve_linear_system(&[9.0, 1.0, 0.0]).unwrap();
        for (x, e) in s.x.iter().zip([1.0, 2.0, 3.0]) {
            assert!((x - e).abs() < 1e-12);
        }
    }

    #[test]
    fn solve_errors() {
        let a = m(2, 3, &[1.0; 6]);
        assert!(matches!(
            a.solve_linear_system(&[1.0, 2.0]),
            Err(SolidError::InvalidInput { .. })
        ));
        let a = m(2, 2, &[1.0, 0.0, 0.0, 1.0]);
        assert!(matches!(
            a.solve_linear_system(&[1.0]),
            Err(SolidError::InvalidInput { .. })
        ));
        let z = m(2, 2, &[1.0, 2.0, 0.0, 0.0]);
        let singular = z.solve_linear_system(&[1.0, 2.0]).unwrap_err();
        assert_eq!(singular.upstream_status(), Some(1001));
        assert_eq!(
            singular.geom_failure(),
            Some(&GeomFailure::CallFailed {
                class: ErrorKind::Degenerate
            })
        );
        assert_eq!(singular.kind(), ErrorKind::Degenerate);
        assert!(singular
            .to_string()
            .contains("; caused by geom::matrix::Matrix::lu_decompose"));
        let big = Matrix::new(MAX_MATRIX_SIZE + 1, MAX_MATRIX_SIZE + 1);
        assert!(matches!(
            big.solve_linear_system(&vec![0.0; MAX_MATRIX_SIZE + 1]),
            Err(SolidError::InvalidInput { .. })
        ));
        let empty = Matrix::new(0, 0);
        assert_eq!(empty.solve_linear_system(&[]).unwrap().x, Vec::<f64>::new());
    }

    #[test]
    fn lu_zero_row_leaves_matrix() {
        let mut a = m(2, 2, &[3.0, 1.0, 0.0, 1e-13]);
        let before = a.clone();
        assert!(a.lu_decompose().is_err());
        assert_eq!(a, before);
        let mut r = m(2, 3, &[0.0; 6]);
        assert!(matches!(
            r.lu_decompose(),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn lu_round_trip() {
        let a = m(3, 3, &[0.0, 2.0, 1.0, 4.0, 1.0, 0.0, 1.0, 1.0, 5.0]);
        let mut lu = a.clone();
        let d = lu.lu_decompose().unwrap();
        let x = lu.solve_with_lu(&d.index, &[3.0, 5.0, 7.0]).unwrap();
        for r in 0..3 {
            let row = a.row(r).unwrap();
            let ax: f64 = row.iter().zip(&x).map(|(p, q)| p * q).sum();
            assert!((ax - [3.0, 5.0, 7.0][r]).abs() < 1e-12);
        }
        assert!(lu.solve_with_lu(&[5, 0, 0], &[1.0, 2.0, 3.0]).is_err());
        assert!(lu.solve_with_lu(&d.index, &[1.0]).is_err());
    }

    #[test]
    fn identity_access_resize() {
        let mut a = Matrix::new(3, 3);
        a.make_identity().unwrap();
        assert_eq!(a.as_slice(), &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        assert!(a.is_symmetric());
        a.add_to(0, 2, 2.5).unwrap();
        assert_eq!(a.at(0, 2).unwrap(), 2.5);
        assert!(!a.is_symmetric());
        a.set_at(2, 0, 2.5).unwrap();
        assert!(a.is_symmetric());
        assert!(a.at(3, 0).is_err());
        assert!(a.set_at(0, 3, 1.0).is_err());
        assert_eq!(a.row(1).unwrap(), &[0.0, 1.0, 0.0]);
        assert!(a.row(3).is_none());
        a.row_mut(1).unwrap()[0] = 7.0;
        assert_eq!(a.at(1, 0).unwrap(), 7.0);
        let keep = a.clone();
        a.set_size(3, 3).unwrap();
        assert_eq!(a, keep);
        a.set_size(2, 4).unwrap();
        assert_eq!((a.num_rows(), a.num_columns()), (2, 4));
        assert!(a.make_identity().is_err());
        a.clear();
        assert!(a.as_slice().iter().all(|&x| x == 0.0));
        assert!(!Matrix::new(0, 0).is_symmetric());
        assert!(Matrix::from_row_major(2, 2, vec![1.0]).is_err());
    }

    /// Fuzz regression: caller-chosen sizes whose element count overflows or cannot
    /// be allocated return `InvalidInput` instead of aborting.
    #[test]
    fn huge_sizes_fail_softly() {
        assert!(matches!(
            Matrix::try_new(1 << 32, 1 << 32),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            Matrix::try_new(usize::MAX / 8, 2),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut a = m(2, 2, &[1.0, 2.0, 3.0, 4.0]);
        let keep = a.clone();
        assert!(a.set_size(usize::MAX, 3).is_err());
        assert!(a.set_size(1 << 40, 1 << 20).is_err());
        assert_eq!(a, keep);
        assert_eq!(Matrix::try_new(2, 3).unwrap(), Matrix::new(2, 3));
    }

    #[test]
    fn allocation_ceiling_rejected() {
        let rows = crate::limits::MAX_ALLOC_BYTES / size_of::<f64>() + 1;
        assert!(matches!(
            Matrix::try_new(rows, 1),
            Err(SolidError::InvalidInput {
                operation: "geom::matrix::Matrix::try_new",
                reason: "matrix too large to allocate",
            })
        ));
    }

    #[test]
    fn element_count_overflow_rejected() {
        assert!(matches!(
            Matrix::try_new(usize::MAX, 2),
            Err(SolidError::InvalidInput {
                operation: "geom::matrix::Matrix::try_new",
                reason: "element count overflows",
            })
        ));
    }

    #[test]
    fn failed_resize_preserves_matrix() {
        let mut a = m(2, 3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let keep = a.clone();
        let rows = crate::limits::MAX_ALLOC_BYTES / size_of::<f64>() + 1;
        for (rows, cols) in [(rows, 1), (usize::MAX, 2)] {
            assert!(matches!(
                a.set_size(rows, cols),
                Err(SolidError::InvalidInput { .. })
            ));
            assert_eq!(a, keep);
        }
    }

    #[test]
    fn jacobi_symmetric() {
        let mut a = m(3, 3, &[2.0, -1.0, 0.0, -1.0, 2.0, -1.0, 0.0, -1.0, 2.0]);
        let orig = a.clone();
        let e = a.eigen_system_jacobi().unwrap();
        assert_eq!(a, orig);
        let s2 = 2f64.sqrt();
        for (x, ex) in e.values.iter().zip([2.0 - s2, 2.0, 2.0 + s2]) {
            assert!((x - ex).abs() < 1e-12);
        }
        assert!(e.rotations > 0);
        let mut b = orig.clone();
        let (vals, vecs) = b.compute_3x3_eigen_vectors().unwrap();
        assert_eq!(vals.to_vec(), e.values);
        assert_eq!(vecs[1].x, e.vectors.at(0, 1).unwrap());
        let mut ns = m(2, 2, &[1.0, 2.0, 3.0, 4.0]);
        assert!(ns.eigen_system_jacobi().is_err());
        assert!(ns.compute_3x3_eigen_vectors().is_err());
        let mut ns3 = m(3, 3, &[1.0, 2.0, 0.0, 3.0, 4.0, 0.0, 0.0, 0.0, 1.0]);
        assert!(matches!(
            ns3.compute_3x3_eigen_vectors(),
            Err(e) if e.upstream_status() == Some(1001)
        ));
    }

    #[test]
    fn jacobi_non_finite() {
        let mut a = m(2, 2, &[f64::INFINITY, 1.0, 1.0, 0.0]);
        let e = a.eigen_system_jacobi().unwrap();
        assert_eq!(e.values, vec![0.0, f64::INFINITY]);
        let mut b = m(
            3,
            3,
            &[f64::INFINITY, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        );
        assert!(b.compute_3x3_eigen_vectors().is_ok());
        let mut nan = m(1, 1, &[f64::NAN]);
        let e = nan.eigen_system_jacobi().unwrap();
        assert!(e.values[0].is_nan());
    }

    /// `cad_geom::eigen::symmetric3` is this solver on a 3x3 matrix: the same values, vectors,
    /// rotation count and refusals, bit for bit.
    #[test]
    #[allow(clippy::needless_range_loop)] // fills the upper triangle and mirrors it
    fn cad_geom_symmetric3_matches_eigen_system_jacobi_bit_for_bit() {
        use cad_geom::eigen::{symmetric3, EigenRefused};
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let unit = (seed >> 11) as f64 / (1u64 << 53) as f64;
            let scale = [1e-9, 1e-3, 1.0, 1e3, 1e8][(seed % 5) as usize];
            (unit * 2.0 - 1.0) * scale
        };
        let mut checked = 0;
        for case in 0..20_000 {
            let mut a = [[0.0; 3]; 3];
            for i in 0..3 {
                for j in i..3 {
                    a[i][j] = next();
                    a[j][i] = a[i][j];
                }
            }
            match case % 10 {
                // repeated eigenvalues and zero entries
                1 => {
                    a = [
                        [a[0][0], 0.0, 0.0],
                        [0.0, a[0][0], 0.0],
                        [0.0, 0.0, a[2][2]],
                    ];
                }
                // a covariance-like matrix, as Form projection builds one
                2 => {
                    let q = [next(), next(), next()];
                    for i in 0..3 {
                        for j in 0..3 {
                            a[i][j] = q[i] * q[j] / 3.0;
                        }
                    }
                }
                // not symmetric past the tolerance, or within it
                3 => a[0][2] += 1e-6,
                4 => a[1][2] += 5e-13,
                5 => a[2][1] = f64::NAN,
                _ => {}
            }
            let mut matrix = m(3, 3, &a.concat());
            let kernel = matrix.eigen_system_jacobi();
            match (kernel, symmetric3(a)) {
                (Ok(k), Ok(c)) => {
                    assert_eq!(
                        k.values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                        c.values.map(f64::to_bits)
                    );
                    for (row, c_row) in c.vectors.iter().enumerate() {
                        for (col, value) in c_row.iter().enumerate() {
                            assert_eq!(
                                k.vectors.at(row, col).unwrap().to_bits(),
                                value.to_bits(),
                                "{a:?}"
                            );
                        }
                    }
                    assert_eq!(k.rotations, c.rotations);
                    checked += 1;
                }
                (Err(k), Err(c)) => {
                    let words = k.to_string();
                    assert!(words.ends_with(&c.to_string()), "{words} / {c}");
                    assert!(matches!(
                        c,
                        EigenRefused::NotSymmetric | EigenRefused::NotConverged { .. }
                    ));
                }
                (k, c) => panic!("{a:?}: kernel {k:?}, cad-geom {c:?}"),
            }
        }
        assert!(checked > 15_000);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
