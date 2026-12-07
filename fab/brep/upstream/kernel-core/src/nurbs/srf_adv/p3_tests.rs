
    use super::*;
    use crate::nurbs::knots::Side;

    fn plane_srf(rational: bool) -> Surface {
        let w = if rational { 1.0 } else { NOW };
        let net: Net = (0..4)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        let (x, y, z) = (f64::from(i), f64::from(j), 0.1 * f64::from(i * j));
                        if rational {
                            CPoint::new(x * w, y * w, z * w, w)
                        } else {
                            CPoint::new(x, y, z, NOW)
                        }
                    })
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn grid_matches_surface_eval() {
        for rational in [false, true] {
            let s = plane_srf(rational);
            let u = [0.0, 0.3, 0.5, 1.0];
            let v = [0.0, 0.25, 1.0];
            let g = grid_pts_normals(&s, &u, &v, Side::Left, Side::Left).unwrap();
            assert_eq!(g.points.len(), u.len());
            assert_eq!(g.normals.len(), u.len());
            for (a, &uu) in u.iter().enumerate() {
                assert_eq!(g.points[a].len(), v.len());
                assert_eq!(g.normals[a].len(), v.len());
                for (b, &vv) in v.iter().enumerate() {
                    let p = s.eval(uu, vv, Side::Left, Side::Left).unwrap();
                    assert!((g.points[a][b] - p).length() < 1e-12);
                    assert!((g.normals[a][b].length() - 1.0).abs() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn grid_rejects_bad_params() {
        let s = plane_srf(false);
        for (u, v) in [
            (&[][..], &[0.0][..]),
            (&[0.0][..], &[][..]),
            (&[][..], &[][..]),
            (&[][..], &[1.5][..]),
            (&[-0.1][..], &[][..]),
        ] {
            assert_eq!(
                grid_pts_normals(&s, u, v, Side::Left, Side::Left).unwrap_err(),
                SolidError::nurbs(OP_GRID, NurbsFailure::Index)
            );
        }
        for (u, v) in [
            (&[-0.1][..], &[0.0][..]),
            (&[1.5][..], &[0.0][..]),
            (&[0.0][..], &[-0.1][..]),
            (&[0.0][..], &[1.5][..]),
            (&[-0.1][..], &[1.5][..]),
            (&[-0.1][..], &[0.0, 1.0, 1.0][..]),
        ] {
            assert_eq!(
                grid_pts_normals(&s, u, v, Side::Left, Side::Left).unwrap_err(),
                SolidError::nurbs(OP_GRID, NurbsFailure::Parameter)
            );
        }
    }

    #[test]
    fn grid_output_budget_boundaries_and_overflow() {
        let limit = crate::limits::MAX_ALLOC_BYTES;
        let point = size_of::<Vec3>();
        let row = size_of::<Vec<Vec3>>();
        assert_eq!(grid_output_bytes(4, 3), Some(2 * (4 * 3 * point + 4 * row)));
        assert_ne!(grid_output_bytes(4, 3), grid_output_bytes(3, 4));
        let cols = (limit / 2 - row) / point;
        assert!(admit_grid_output(grid_output_bytes(1, cols)).is_ok());
        let memory = SolidError::nurbs(OP_GRID, NurbsFailure::Memory);
        assert_eq!(
            admit_grid_output(grid_output_bytes(1, cols + 1)),
            Err(memory.clone())
        );
        assert!(admit_grid_output(Some(limit)).is_ok());
        assert_eq!(admit_grid_output(Some(limit + 1)), Err(memory.clone()));
        // Cell product, payload, metadata, sum, and final doubling overflow.
        for (rows, cols) in [
            (usize::MAX, 2),
            (1, usize::MAX / point + 1),
            (usize::MAX / row + 1, 0),
            (1, usize::MAX / point),
            (1, usize::MAX / point / 2 + 1),
            (usize::MAX, usize::MAX),
        ] {
            assert_eq!(grid_output_bytes(rows, cols), None, "{rows} x {cols}");
            assert_eq!(
                admit_grid_output(grid_output_bytes(rows, cols)),
                Err(memory.clone())
            );
        }
    }

    #[test]
    fn grid_preserves_basis_error_precedence() {
        let s = plane_srf(false);
        let (ku, kv) = s.knot_vectors().unwrap();
        let bad_u = [0.0, 1.0, 1.0];
        let bad_v = [0.25, 1.0, 1.0];
        let eu = basis_derivs_array(&ku, s.indices().p, &bad_u, Side::Left, 1).unwrap_err();
        let ev = basis_derivs_array(&kv, s.indices().q, &bad_v, Side::Left, 1).unwrap_err();
        for (u, v, error) in [
            (&bad_u[..], &[0.25][..], &eu),
            (&[0.25][..], &bad_v[..], &ev),
            (&bad_u[..], &bad_v[..], &eu),
        ] {
            assert_eq!(
                grid_pts_normals(&s, u, v, Side::Left, Side::Left).unwrap_err(),
                *error
            );
        }
    }

    /// Small inputs and linear basis workspace only: the output guard must be in
    /// place before this regression is run. Never run against the old allocator.
    #[test]
    fn grid_rejects_moderate_over_budget_output_after_basis() {
        let mut dim = 1usize;
        while admit_grid_output(grid_output_bytes(dim, dim)).is_ok() {
            dim += 1;
        }
        assert!(admit_grid_output(grid_output_bytes(dim - 1, dim - 1)).is_ok());
        assert!(dim < 10_000, "keep the parameter/basis inputs bounded");
        let valid: Vec<f64> = (0..dim).map(|i| (i as f64 + 0.5) / dim as f64).collect();
        let s = plane_srf(false);
        assert_eq!(
            grid_pts_normals(&s, &valid, &valid, Side::Left, Side::Left).unwrap_err(),
            SolidError::nurbs(OP_GRID, NurbsFailure::Memory)
        );
        // A basis-invalid inner domain endpoint wins over the output budget in
        // either direction, and the u basis still runs first when both fail.
        let mut bad = valid.clone();
        bad[dim - 2] = 1.0;
        bad[dim - 1] = 1.0;
        let (ku, kv) = s.knot_vectors().unwrap();
        let eu = basis_derivs_array(&ku, s.indices().p, &bad, Side::Left, 1).unwrap_err();
        let ev = basis_derivs_array(&kv, s.indices().q, &bad, Side::Left, 1).unwrap_err();
        for (u, v, error) in [(&bad, &valid, &eu), (&valid, &bad, &ev), (&bad, &bad, &eu)] {
            assert_eq!(
                grid_pts_normals(&s, u, v, Side::Left, Side::Left).unwrap_err(),
                *error
            );
        }
    }

    #[test]
    fn extensions_keep_old_domain() {
        for rational in [false, true] {
            let s = plane_srf(rational);
            for cont in [
                ExtendContinuity::G1,
                ExtendContinuity::G2,
                ExtendContinuity::Cmax,
                ExtendContinuity::G1R,
            ] {
                for (dir, end, par) in [
                    (Direction::U, CurveEnd::Start, -0.2),
                    (Direction::U, CurveEnd::End, 1.3),
                    (Direction::V, CurveEnd::Start, -0.4),
                    (Direction::V, CurveEnd::End, 1.1),
                ] {
                    let e = extend_by_param_dist(&s, par, dir, end, cont).unwrap();
                    let b = e.parameter_bounds();
                    let lim = match (dir, end) {
                        (Direction::U, CurveEnd::Start) => b.ul,
                        (Direction::U, _) => b.ur,
                        (_, CurveEnd::Start) => b.vb,
                        _ => b.vt,
                    };
                    assert!((lim - par).abs() < 1e-9, "{cont:?} {dir:?} {end:?} {lim}");
                    let p0 = s.eval(0.3, 0.6, Side::Left, Side::Left).unwrap();
                    let p1 = e.eval(0.3, 0.6, Side::Left, Side::Left).unwrap();
                    assert!((p0 - p1).length() < 1e-5, "{cont:?} {dir:?} {end:?}");
                }
            }
        }
    }

    #[test]
    fn large_extension_splits() {
        let s = plane_srf(false);
        let e = extend_by_param_dist(
            &s,
            -3.0,
            Direction::U,
            CurveEnd::Start,
            ExtendContinuity::G1,
        )
        .unwrap();
        assert!((e.parameter_bounds().ul + 3.0).abs() < 1e-9);
    }

    fn line(a: [f64; 3], b: [f64; 3], w: f64) -> Curve {
        let c = |p: [f64; 3]| {
            if w == NOW {
                CPoint::new(p[0], p[1], p[2], NOW)
            } else {
                CPoint::new(p[0] * w, p[1] * w, p[2] * w, w)
            }
        };
        Curve::new(vec![c(a), c(b)], 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap()
    }

    #[test]
    fn sweeps() {
        let s = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], NOW);
        let t = line([0.0, 0.0, 0.0], [0.0, 2.0, 1.0], 2.0);
        let sur = create_trans_sweep_srf(&t, &s).unwrap();
        let p = sur.eval(1.0, 1.0, Side::Left, Side::Left).unwrap();
        assert!((p - Vec3::new(1.0, 2.0, 1.0)).length() < 1e-12);
        let sw = create_swung_srf(&s, &t, 2.0).unwrap();
        assert_eq!(sw.indices().n, 1);
        assert_eq!(sw.cpt(1, 1).unwrap().w, 2.0);
    }

    #[test]
    fn skins() {
        let mut cs: Vec<Curve> = (0..4)
            .map(|i| {
                let z = f64::from(i);
                line([0.0, 0.0, z], [1.0, 0.1 * z, z], NOW)
            })
            .collect();
        for dir in [Direction::U, Direction::V] {
            let s = create_skin_srf(&mut cs, true, false, 2, dir, 0.0).unwrap();
            let p = s.eval(1.0, 1.0, Side::Left, Side::Left).unwrap();
            assert!((p - Vec3::new(1.0, 0.3, 3.0)).length() < 1e-9);
        }
        assert!(create_skin_srf(&mut cs, false, false, 2, Direction::UV, 0.0).is_err());
        let mut one = vec![cs[0].clone()];
        assert!(create_skin_srf(&mut one, false, true, 2, Direction::U, 0.0).is_err());
    }

    #[test]
    fn absurd_degrees_are_errors() {
        // fuzz (nlib.srf_adv_p3 fuzz00356, fuzz00379): degrees of i64::MAX overflowed
        // the extension's knot loop and the skin's knot count.
        let s = plane_srf(false);
        let (u, v) = (s.u_knots().to_vec(), s.v_knots().to_vec());
        let bad = Surface::new(s.cpts(), s.p(), i64::MAX as usize, u, v).unwrap();
        assert!(extend_by_param_dist(
            &bad,
            1.2,
            Direction::V,
            CurveEnd::End,
            ExtendContinuity::Cmax
        )
        .is_err());
        let mut cs: Vec<Curve> = (0..3)
            .map(|i| {
                let z = f64::from(i);
                line([0.0, 0.0, z], [1.0, 0.0, z], NOW)
            })
            .collect();
        assert!(
            create_skin_srf(&mut cs, false, false, i64::MAX as usize, Direction::V, 0.0).is_err()
        );
        // Byte counts past isize::MAX, so the reservation fails on every target; sizes
        // the OS merely cannot back (2^40 x 2^40) are granted lazily on macOS and the
        // zero fill then commits terabytes.
        assert!(net::<f64>(1 << 61, 0, "t").is_err());
        assert!(net::<f64>(0, 1 << 61, "t").is_err());
    }

    /// A degree-2 rational patch (the plane net of `plane_srf`) with weights `w(i, j)`.
    fn weighted_srf(w: impl Fn(usize, usize) -> f64) -> Surface {
        let net: Net = (0..4)
            .map(|i| {
                (0..3)
                    .map(|j| {
                        let (x, y, z) = (i as f64, j as f64, 0.1 * (i * j) as f64);
                        let w = w(i, j);
                        CPoint::new(x * w, y * w, z * w, w)
                    })
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    fn g1r_end(s: &Surface, par: f64) -> Surface {
        extend_by_param_dist(s, par, Direction::U, CurveEnd::End, ExtendContinuity::G1R).unwrap()
    }

    fn same(a: CPoint, b: CPoint) -> bool {
        a.x.to_bits() == b.x.to_bits()
            && a.y.to_bits() == b.y.to_bits()
            && a.z.to_bits() == b.z.to_bits()
            && a.w.to_bits() == b.w.to_bits()
    }

    /// #21383: with weight ratios `w_I / w_B` that vary along the side, the far row is
    /// `Q = cb (1 + t) B - t I` (`t = 2 (1.5 - 1) / (1 - 0.5) = 2`, exact), its weights
    /// are at least `cb w_B > 0`, and the next row out is `(Q + B) / 2` (degree 2).
    #[test]
    fn g1r_mixed_ratios_build_the_homogeneous_ruled_row() {
        let s = weighted_srf(|i, j| 1.0 + 0.25 * (i * j) as f64);
        let (pw, e) = (s.cpts(), g1r_end(&s, 1.5));
        let q = e.cpts();
        // The far row is the last whether or not upstream's conditional knot removal then
        // takes one multiplicity of u = 1 (which moves only the rows next to it).
        let last = q.len() - 1;
        let cb = (0..3)
            .map(|j| pw[2][j].w / pw[3][j].w)
            .fold(f64::MIN, f64::max);
        for j in 0..3 {
            let far = ruled_far_row(pw[3][j], pw[2][j], 2.0, cb);
            assert!(same(q[last][j], far), "column {j}");
            assert!(q[last][j].w >= cb * pw[3][j].w);
            if q.len() == 6 {
                assert!(same(q[3][j], pw[3][j]));
                assert!(same(q[4][j], CPoint::combine2(0.5, far, 0.5, pw[3][j])));
            }
        }
    }

    /// #21383 review: a far `par` (here `t = 4 (par - 1) = 2^54`) cancels `k w_B - t w_I`
    /// to zero in the column with the largest ratio; the factored weight
    /// `w_B (cb + t (cb - c))` keeps every far weight at least `cb w_B > 0`, as the
    /// derivation at `ruled_far_row` requires.
    #[test]
    fn g1r_far_step_keeps_far_weights_positive() {
        let s = weighted_srf(|i, j| 1.0 + 0.25 * (i * j) as f64);
        let pw = s.cpts();
        let e = g1r_end(&s, 4_503_599_627_370_497.0);
        let q = e.cpts();
        let cb = (0..3)
            .map(|j| pw[2][j].w / pw[3][j].w)
            .fold(f64::MIN, f64::max);
        let last = q.len() - 1;
        for j in 0..3 {
            assert!(
                q[last][j].w >= cb * pw[3][j].w,
                "column {j}: {}",
                q[last][j].w
            );
        }
        assert!(q.iter().flatten().all(|c| c.w > 0.0));
    }

    /// #21383: equal ratios (`w = a_i b_j`, with `b_j` powers of two so the rounded
    /// ratios are equal) keep upstream's row: `B + t (B - I)` in space, weight `w_I`.
    #[test]
    fn g1r_equal_ratios_keep_upstream_row() {
        let a = [1.0, 1.3, 0.7, 1.9];
        let s = weighted_srf(|i, j| a[i] * [1.0, 2.0, 0.5][j]);
        let (pw, e) = (s.cpts(), g1r_end(&s, 1.5));
        let q = e.cpts();
        for j in 0..3 {
            let (p1, p2) = (pw[2][j].to_euclid(), pw[3][j].to_euclid());
            let up = CPoint::weighted(pt_along_vector(p2, 2.0, p2 - p1), pw[2][j].w);
            assert!(same(q[q.len() - 1][j], up), "column {j}");
        }
    }

    /// #21383 review: an inward `par` gives `t < 0`, where the homogeneous row's weight
    /// bound fails (`cb (1 + t) - t c` can reach 0 for `t < -1`), so G1R keeps upstream's
    /// row there. Upstream then refuses the step anyway: the appended knots run backwards,
    /// and the conditional knot removal rejects them (`Parameter`). The
    /// guard keeps that refusal, mixed ratios or not, as upstream's.
    #[test]
    fn g1r_inward_par_is_refused_as_upstream() {
        for w in [
            |i: usize, j: usize| 1.0 + 3.0 * (i * j) as f64,
            |_: usize, _: usize| 1.0,
        ] {
            let s = weighted_srf(w);
            let r =
                extend_by_param_dist(&s, 0.25, Direction::U, CurveEnd::End, ExtendContinuity::G1R);
            assert_eq!(
                r.unwrap_err(),
                SolidError::nurbs(
                    "nurbs::srf_tool::p2::remove_knot_conditional",
                    NurbsFailure::Parameter
                )
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
