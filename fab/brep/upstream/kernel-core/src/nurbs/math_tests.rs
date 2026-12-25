
    use super::*;

    #[test]
    fn rounding_bounds_keep_the_previous_bits() {
        assert_eq!(UNIT.to_bits(), (f64::EPSILON / 2.0).to_bits());
        assert_eq!(UNIT.to_bits(), (f64::EPSILON * 0.5).to_bits());
        // Both former expressions scale the converted usize exactly by powers of two:
        // neither overflows nor enters the subnormal range, even at usize::MAX.
        // Cover small counts and neighbours of every power of two, including the
        // gamma denominator's zero at 2^53 on 64-bit targets.
        let powers = (0..usize::BITS).flat_map(|bit| {
            let n = 1usize << bit;
            [n - 1, n, n + 1]
        });
        for n in (0..=4096).chain(powers).chain([usize::MAX]) {
            let old_nurbs_nu = n as f64 * f64::EPSILON / 2.0;
            let old_collapse_nu = n as f64 * (f64::EPSILON * 0.5);
            let bits = gamma(n).to_bits();
            assert_eq!(bits, (old_nurbs_nu / (1.0 - old_nurbs_nu)).to_bits());
            assert_eq!(bits, (old_collapse_nu / (1.0 - old_collapse_nu)).to_bits());
        }
    }

    fn full(rows: &[&[f64]]) -> RealMatrix {
        let n = rows.len() - 1;
        let m = rows[0].len() - 1;
        RealMatrix::from_rows(
            n,
            m,
            rows.iter().map(|r| r.to_vec()).collect(),
            MatrixType::Full,
            n,
        )
        .unwrap()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * (1.0 + b.abs())
    }

    #[test]
    fn null_matrix_has_a_defined_full_type() {
        // tangency-labs/smlib a05e288 (#370): N_InitRealMatrix left the type
        // indeterminate, and N_RealMatrixIsNULL loads it; the fork sets NL_MT_FULL.
        // The port's null matrix has that type, and the first N_CheckMemRealMatrix
        // allocates it with the caller's type.
        let mut a = RealMatrix::null();
        assert_eq!(a.matrix_type(), MatrixType::Full);
        assert!(a.is_null());
        a.ensure(2, 3, MatrixType::Full, 1).unwrap();
        assert!(!a.is_null());
        assert_eq!(a.matrix_type(), MatrixType::Full);
        assert_eq!(a.get(2, 3).unwrap(), 0.0);
    }

    #[test]
    fn cpoint_markers_propagate() {
        let a = CPoint::new(1.0, 2.0, NOZ, NOW);
        let b = CPoint::new(3.0, 4.0, 5.0, 2.0);
        let c = CPoint::combine2(2.0, a, 1.0, b);
        assert_eq!(c, CPoint::new(5.0, 8.0, 5.0, NOW));
        assert_eq!(CPoint::sum(a, b).z, 5.0);
        assert_eq!(CPoint::diff(a, b).z, -5.0);
        assert_eq!(a.to_euclid(), Vec3::new(1.0, 2.0, 0.0));
        assert_eq!(b.to_euclid(), Vec3::new(1.5, 2.0, 2.5));
        assert_eq!(b.unweighted(), CPoint::new(1.5, 2.0, 2.5, NOW));
        assert_eq!(a.drop_w(), Vec3::new(1.0, 2.0, 0.0));
        assert_eq!(CPoint::weighted(Vec3::new(1.0, 2.0, 3.0), NOW).w, NOW);
        assert_eq!(
            CPoint::weighted(Vec3::new(1.0, 2.0, 3.0), 2.0),
            CPoint::new(2.0, 4.0, 6.0, 2.0)
        );
        assert_eq!(CPoint::dot_4d(a, b), 3.0 + 8.0 + 2.0);
        let mut d = b;
        d.blend(1.0, a);
        assert_eq!(d, CPoint::new(4.0, 6.0, NOZ, NOW));
        assert!(b.approx_eq(CPoint::new(3.0, 4.0, 5.0, 2.0 + 1e-9), MODEL_TOL));
        assert!(!b.approx_eq(CPoint::new(3.0, 4.0, 5.0, 2.1), MODEL_TOL));
        // Translation acts on the Euclidean point and keeps the weight.
        let t = b.translate(Vec3::new(1.0, 1.0, 1.0));
        assert_eq!(t, CPoint::new(5.0, 6.0, 7.0, 2.0));
        let s = b.scale_about(Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0));
        assert_eq!(s, CPoint::new(6.0, 8.0, 10.0, 2.0));
    }

    #[test]
    fn transform_with_translation_matrix() {
        // Column-vector convention: translation in the last column.
        let m = full(&[
            &[1.0, 0.0, 0.0, 2.0],
            &[0.0, 1.0, 0.0, -1.0],
            &[0.0, 0.0, 1.0, 3.0],
            &[0.0, 0.0, 0.0, 1.0],
        ]);
        let p = CPoint::new(2.0, 4.0, 6.0, 2.0);
        assert_eq!(p.transform(&m).unwrap(), CPoint::new(6.0, 2.0, 12.0, 2.0));
        let small = full(&[&[1.0, 0.0], &[0.0, 1.0]]);
        assert!(matches!(
            p.transform(&small),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn quadratic_cases() {
        assert_eq!(
            solve_quadratic(1.0, -3.0, 2.0).unwrap(),
            QuadraticRoots::Two(1.0, 2.0)
        );
        assert_eq!(
            solve_quadratic(1.0, 2.0, 1.0).unwrap(),
            QuadraticRoots::One(-1.0)
        );
        assert_eq!(
            solve_quadratic(1.0, 1.0, 1.0).unwrap(),
            QuadraticRoots::None
        );
        assert_eq!(
            solve_quadratic(0.0, 0.0, 1.0).unwrap(),
            QuadraticRoots::None
        );
        assert_eq!(
            solve_quadratic(0.0, 2.0, -4.0).unwrap(),
            QuadraticRoots::One(2.0)
        );
        assert_eq!(
            solve_quadratic(-1.0, 5.0, 0.0).unwrap(),
            QuadraticRoots::Two(0.0, 5.0)
        );
        assert_eq!(solve_quadratic(1.0, 0.0, 4.0).unwrap().count(), 0);
        // Overflowing division reports NL_NUM_ERR.
        assert!(matches!(
            solve_quadratic(0.0, 1e-11, -1e300),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Numerical))
        ));
        // NaN coefficients fail every tolerance test; the final division check rejects them.
        assert!(matches!(
            solve_quadratic(f64::NAN, 1.0, 1.0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Numerical))
        ));
    }

    #[test]
    fn float_op_edges() {
        use FloatOp::{Addition, Division, Multiplication, Subtraction};
        assert!(float_op_is_bad(f64::MAX, 2.0, Multiplication));
        assert!(!float_op_is_bad(f64::MAX, 0.5, Multiplication));
        assert!(float_op_is_bad(1e-200, 1e-200, Multiplication));
        assert!(float_op_is_bad(1.0, 0.0, Division));
        assert!(!float_op_is_bad(0.0, 3.0, Division));
        assert!(float_op_is_bad(f64::MAX, 0.5, Division));
        assert!(float_op_is_bad(f64::MAX, f64::MAX, Addition));
        assert!(!float_op_is_bad(f64::MAX, -f64::MAX, Addition));
        assert!(float_op_is_bad(f64::MAX, -f64::MAX, Subtraction));
        assert!(!float_op_is_bad(1.0, 2.0, Subtraction));
        // NaN: every comparison fails, so the final verdict is "bad".
        assert!(float_op_is_bad(f64::NAN, 2.0, Multiplication));
        assert!(float_op_is_bad(1.0, f64::NAN, Division));
        assert_eq!(Division.flag(), 4);
    }

    #[test]
    fn pascal_const_table_matches_rows() {
        let t = pascal_triangle(MAX_DEGREE).unwrap();
        for (k, row) in t.iter().enumerate() {
            for (j, &b) in row.iter().enumerate() {
                assert_eq!(PASCAL_TRI[k][j], b);
                assert_eq!(pascal_entry(k, j), Some(b as f64));
            }
            assert_eq!(pascal_entry(k, k + 1), None);
        }
        assert_eq!(pascal_entry(MAX_DEGREE + 1, 0), None);
    }

    #[test]
    fn pascal_rows() {
        let t = pascal_triangle(5).unwrap();
        assert_eq!(t[5], vec![1, 5, 10, 10, 5, 1]);
        assert_eq!(pascal_triangle(0).unwrap(), vec![vec![1]]);
        let big = pascal_triangle(66).unwrap();
        assert_eq!(big[66][33], 7_219_428_434_016_265_740);
        assert!(matches!(
            pascal_triangle(67),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn solve_with_pivoting_matches_upstream_test() {
        // prog_test my_test_matrix: x = (1, 2, 3).
        let mut a = full(&[&[1.0, 1.0, 2.0], &[2.0, 4.0, -3.0], &[3.0, 6.0, -5.0]]);
        let ind = a.lu_decompose_pivot().unwrap();
        let mut b = vec![9.0, 1.0, 0.0];
        a.for_back_pivot(&ind, &mut b).unwrap();
        for (x, e) in b.iter().zip([1.0, 2.0, 3.0]) {
            assert!(close(*x, e), "{b:?}");
        }
        let mut s = full(&[&[1.0, 1.0], &[2.0, 2.0]]);
        assert!(matches!(
            s.lu_decompose_pivot(),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Numerical))
        ));
    }

    #[test]
    fn lu_inverse_and_least_squares() {
        let a0 = full(&[&[4.0, 1.0, 0.0], &[1.0, 4.0, 1.0], &[0.0, 1.0, 4.0]]);
        let mut a = a0.clone();
        let inv = a.inverse(false).unwrap();
        let id = a0.multiply(&inv).unwrap();
        for i in 0..3 {
            for j in 0..3 {
                let e = if i == j { 1.0 } else { 0.0 };
                assert!(close(id.get(i, j).unwrap(), e));
            }
        }
        // Same system banded (bw 3) gives the same LU factors.
        let mut band = RealMatrix::from_rows(
            2,
            2,
            vec![
                vec![0.0, 4.0, 1.0],
                vec![1.0, 4.0, 1.0],
                vec![1.0, 4.0, 0.0],
            ],
            MatrixType::Banded,
            3,
        )
        .unwrap();
        band.lu_decompose().unwrap();
        let mut f = a0.clone();
        f.lu_decompose().unwrap();
        for i in 0..3usize {
            for j in i.saturating_sub(1)..=(i + 1).min(2) {
                assert_eq!(band.get(i, j + 1 - i).unwrap(), f.get(i, j).unwrap());
            }
        }
        let x = band.right_for_back(&[5.0, 6.0, 5.0]).unwrap();
        for v in &x {
            assert!(close(*v, 1.0));
        }
        let pts = band
            .for_back_points(&[
                Vec3::new(5.0, 0.0, 0.0),
                Vec3::new(6.0, 0.0, 0.0),
                Vec3::new(5.0, 0.0, 0.0),
            ])
            .unwrap();
        assert!(pts.iter().all(|p| close(p.x, 1.0) && p.w == NOW));
        // Least squares line fit through exact data.
        let a = full(&[&[1.0, 0.0], &[1.0, 1.0], &[1.0, 2.0]]);
        let x = a.lst_sq_solve(&[1.0, 3.0, 5.0]).unwrap();
        assert!(close(x[0], 1.0) && close(x[1], 2.0));
        assert!(matches!(
            full(&[&[1.0, 0.0], &[0.0, 1.0]]).lst_sq_solve(&[1.0, 1.0]),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Index))
        ));
    }

    #[test]
    fn multiply_transpose_and_storage() {
        let ll = RealMatrix::from_rows(
            1,
            1,
            vec![vec![2.0, 99.0], vec![1.0, 3.0]],
            MatrixType::LowerLeft,
            1,
        )
        .unwrap();
        let p = ll.multiply(&ll).unwrap();
        assert_eq!(p.matrix_type(), MatrixType::LowerLeft);
        assert_eq!(
            (
                p.get(0, 0).unwrap(),
                p.get(1, 0).unwrap(),
                p.get(1, 1).unwrap()
            ),
            (4.0, 5.0, 9.0)
        );
        let mut t = ll.clone();
        t.transpose_in_place().unwrap();
        assert_eq!(t.matrix_type(), MatrixType::UpperRight);
        assert_eq!(t.get(0, 1).unwrap(), 1.0);
        let a = full(&[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]]);
        let at = a.transpose().unwrap();
        assert_eq!(at.max_index(), (2, 1));
        assert_eq!(at.get(2, 1).unwrap(), 6.0);
        // Too-small output: NL_STO_ERR; bandwidth 0 counts as null and is reallocated.
        let mut out = RealMatrix::new(0, 0, MatrixType::Full, 1).unwrap();
        assert!(matches!(
            a.multiply_into(&at, &mut out),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Storage))
        ));
        let mut out = RealMatrix::new(0, 0, MatrixType::Full, 0).unwrap();
        assert!(out.is_null());
        a.multiply_into(&at, &mut out).unwrap();
        assert_eq!(out.get(1, 1).unwrap(), 16.0 + 25.0 + 36.0);
        assert!(RealMatrix::null().is_null());
        assert_eq!(
            RealMatrix::new(3, 3, MatrixType::Banded, 1)
                .unwrap()
                .storage_shape(),
            Some((4, 2))
        );
        assert!(matches!(
            a.multiply(&a),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Index))
        ));
        let q = a.multiply_points(&[Vec3::X, Vec3::Y, Vec3::Z]).unwrap();
        assert_eq!(q, vec![Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)]);
        assert!(matches!(
            a.multiply_points(&[Vec3::X]),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn power_basis_surface() {
        // S(u,v) = (u, v, u*v) as power-basis coefficients.
        let c = |x: f64, y: f64, z: f64| CPoint::new(x, y, z, NOW);
        let net = vec![
            vec![c(0.0, 0.0, 0.0), c(0.0, 1.0, 0.0)],
            vec![c(1.0, 0.0, 0.0), c(0.0, 0.0, 1.0)],
        ];
        let s = srf_power_basis_eval_pt(&net, 0.25, 0.5).unwrap();
        assert_eq!(s, Vec3::new(0.25, 0.5, 0.125));
        let sd = srf_power_basis_eval_derivs(&net, 1, 1, 0.25, 0.5, false, 1, 1).unwrap();
        assert_eq!(sd[0][0], s);
        assert_eq!(sd[1][0], Vec3::new(1.0, 0.0, 0.5));
        assert_eq!(sd[0][1], Vec3::new(0.0, 1.0, 0.25));
        assert_eq!(sd[1][1], Vec3::new(0.0, 0.0, 1.0));
        // Rational with constant weight 2 (all coefficients doubled, w only at [0][0]).
        let r = |x: f64, y: f64, z: f64, w: f64| CPoint::new(x, y, z, w);
        let rnet = vec![
            vec![r(0.0, 0.0, 0.0, 2.0), r(0.0, 2.0, 0.0, 0.0)],
            vec![r(2.0, 0.0, 0.0, 0.0), r(0.0, 0.0, 2.0, 0.0)],
        ];
        let rd = srf_power_basis_eval_derivs(&rnet, 1, 1, 0.25, 0.5, false, 1, 1).unwrap();
        assert_eq!(rd, sd);
        assert!(matches!(
            srf_power_basis_eval_derivs(&net, 1, 1, 0.0, 0.0, false, 5, 0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        // Scratch-array overflow upstream: InvalidInput here.
        let big = vec![vec![c(0.0, 0.0, 0.0); 6]; 6];
        assert!(matches!(
            srf_power_basis_eval_derivs(&big, 5, 5, 0.5, 0.5, false, 3, 3),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn realloc_keeps_prefix() {
        let mut a = vec![1.0, 2.0, 3.0];
        realloc_1d(&mut a, 2, 4).unwrap();
        assert_eq!(a, vec![1.0, 2.0, 3.0, 0.0, 0.0]);
        realloc_1d(&mut a, 4, 1).unwrap();
        assert_eq!(a, vec![1.0, 2.0]);
        let mut b = vec![vec![1i16, 2], vec![3, 4]];
        realloc_2d(&mut b, 1, 1, 2, 0).unwrap();
        assert_eq!(b, vec![vec![1], vec![3], vec![0]]);
        assert!(realloc_1d(&mut vec![1.0], 3, 3).is_err());
    }

    /// Fuzz regression: a triangular matrix with a huge logical column count over
    /// tiny storage is transposed without walking the empty outer iterations.
    #[test]
    fn transpose_triangular_huge_logical_size() {
        let mut a = RealMatrix::from_rows(
            0,
            usize::MAX >> 1,
            vec![vec![2.0]],
            MatrixType::UpperRight,
            0,
        )
        .unwrap();
        a.transpose_in_place().unwrap();
        assert_eq!(a.get(0, 0).unwrap(), 2.0);
    }

    /// The cause and kind of an error a routine returned.
    #[track_caller]
    fn assert_cause<T: core::fmt::Debug>(
        got: Result<T>,
        cause: &NurbsFailure,
        kind: crate::error::ErrorKind,
    ) {
        let e = got.unwrap_err();
        assert_eq!(e.nurbs_failure(), Some(cause), "{e:?}");
        assert_eq!(e.kind(), kind, "{e:?}");
    }

    /// The negative cases of the NLib fixtures, as typed causes: a caller's bad matrix
    /// or argument is `InvalidInput`, a singular one `Failed` (`Numerical`, #21871).
    #[test]
    fn matrix_routines_name_their_cause() {
        use crate::error::ErrorKind::{Failed, InvalidInput, NotConverged};
        use NurbsFailure::{Index, Input, Numerical, Storage};
        let banded = |rows: Vec<Vec<f64>>, mtp| {
            let n = rows.len() - 1;
            RealMatrix::from_rows(n, n, rows, mtp, 2).unwrap()
        };
        let lower = || banded(vec![vec![2.0, 0.0], vec![1.0, 3.0]], MatrixType::LowerLeft);
        let upper = || banded(vec![vec![2.0, 1.0], vec![0.0, 3.0]], MatrixType::UpperRight);
        // Not decomposable, not square, singular.
        let mut a = full(&[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]]);
        assert_cause(a.lu_decompose(), &Index, InvalidInput);
        assert_cause(lower().lu_decompose(), &Input, InvalidInput);
        let singular = || full(&[&[1.0, 1.0, 1.0], &[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]]);
        assert_cause(singular().lu_decompose(), &Numerical, Failed);
        assert_cause(singular().inverse(false), &Numerical, Failed);
        // Substitution with a triangular matrix, and with a zero diagonal.
        let pts = [Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)];
        let cpts = [
            CPoint::new(1.0, 2.0, 3.0, 1.0),
            CPoint::new(4.0, 5.0, 6.0, 2.0),
        ];
        let zero_diagonal = full(&[&[0.0, 0.0], &[0.0, 1.0]]);
        assert_cause(lower().for_back_points(&pts), &Input, InvalidInput);
        assert_cause(zero_diagonal.for_back_points(&pts), &Numerical, Failed);
        assert_cause(lower().for_back_cpoints(&cpts), &Input, InvalidInput);
        assert_cause(zero_diagonal.for_back_cpoints(&cpts), &Numerical, Failed);
        assert_cause(upper().right_for_back(&[1.0, 2.0]), &Input, InvalidInput);
        assert_cause(
            zero_diagonal.right_for_back(&[1.0, 2.0]),
            &Numerical,
            Failed,
        );
        // An output smaller than the result.
        let mut a = RealMatrix::from_rows(
            2,
            2,
            vec![
                vec![1.0, 1.0, 2.0],
                vec![2.0, 4.0, -3.0],
                vec![3.0, 6.0, -5.0],
            ],
            MatrixType::Full,
            2,
        )
        .unwrap();
        let mut small =
            RealMatrix::from_rows(1, 2, vec![vec![0.0; 3]; 2], MatrixType::Full, 1).unwrap();
        assert_cause(a.inverse_into(false, &mut small), &Storage, InvalidInput);
        let mut m =
            RealMatrix::from_rows(1, 1, vec![vec![0.0; 2]; 2], MatrixType::Full, 1).unwrap();
        assert_cause(m.ensure(2, 1, MatrixType::Full, 2), &Storage, InvalidInput);
        // Banded operands are not multiplied.
        let b = RealMatrix::from_rows(
            3,
            3,
            vec![
                vec![0.0, 4.0, 1.0],
                vec![1.0, 4.0, 1.0],
                vec![1.0, 4.0, 1.0],
                vec![1.0, 4.0, 0.0],
            ],
            MatrixType::Banded,
            3,
        )
        .unwrap();
        assert_cause(
            b.multiply_into(&b, &mut RealMatrix::null()),
            &Input,
            InvalidInput,
        );
        // A rational surface whose weight vanishes at the point.
        let w = |w: f64| CPoint::new(0.0, 0.0, 0.0, w);
        let net = vec![vec![w(1.0), w(0.0)], vec![w(-1.0), w(0.0)]];
        assert_cause(
            srf_power_basis_eval_derivs(&net, 1, 1, 1.0, 0.0, false, 0, 0),
            &NurbsFailure::NotConverged,
            NotConverged,
        );
        // Each overflowing division of the quadratic formula.
        for (a, b, c) in [
            (1e-11, 0.0, 1e300),
            (1e-11, 1e300, 0.0),
            (1e-11, 1e200, 1.0),
            (2.0, 1e200, 1.0),
        ] {
            assert_cause(solve_quadratic(a, b, c), &Numerical, Failed);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
