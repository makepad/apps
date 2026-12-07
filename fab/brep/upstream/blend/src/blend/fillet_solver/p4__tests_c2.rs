
    use super::*;
    use crate::blend::fillet_custom_solver::{ConstantRadiusAssistedFs, SurfaceId};
    use crate::geom::vector2d::Vec2;
    use crate::intersect::surface_intersector::p1::SrfIndex;
    use crate::math::BIG_DOUBLE;

    /// The plane z = 0 over `[0,1]^2` (u along x, v along y).
    fn plane() -> Surface {
        Surface::from(crate::surface::plane::Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn solver(k: &Kernel, tol: f64) -> ConstantRadiusAssistedFs {
        let off =
            |d: f64, id: u32| OffsetSurface::new(k, d, plane(), SurfaceId::Free(id), 0).unwrap();
        ConstantRadiusAssistedFs::from_parts(
            tol,
            1e-3,
            1e-6,
            [0.25, 0.25],
            [Some(off(0.25, 0)), Some(off(0.25, 1))],
            [1.0, 1.0],
            [None, None],
        )
    }

    /// Setup state over the edge interval `[0,1]` with local points at `uvs` (UV of
    /// both surfaces) in that order.
    fn state(uvs: &[(f64, f64)]) -> (CalcState, Vec<TsRef>) {
        let line = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let mut st = CalcState::new(
            line,
            Extent1d::from_min_max(0.0, 1.0),
            [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            [plane(), plane()],
            FilletGeomId(0),
            false,
        );
        let refs = uvs
            .iter()
            .map(|&(u, v)| {
                let mut p = TsectPnt::new();
                *p.uv_pos_mut(SrfIndex::First) = Point2::new(u, v);
                *p.uv_pos_mut(SrfIndex::Second) = Point2::new(u, v);
                p.curve_parameter = 0.5;
                st.store.alloc(p)
            })
            .collect();
        (st, refs)
    }

    /// The UV trim curve of the edge: u from 0 to 1 at v = 0.5 (z = 0).
    fn uv_line() -> Curve {
        Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.5, 0.0),
                Point3::new(1.0, 0.5, 0.0),
            )
            .unwrap(),
        )
    }

    #[test]
    fn insert_index_dedups_and_orders() {
        let p = [0.1, 0.5, 0.9];
        assert_eq!(c2_insert_index(&[], 0.3, 1.0), Some(0));
        assert_eq!(c2_insert_index(&p, 0.0, 1.0), Some(0));
        assert_eq!(c2_insert_index(&p, 0.3, 1.0), Some(1));
        assert_eq!(c2_insert_index(&p, 0.95, 1.0), Some(3));
        assert_eq!(c2_insert_index(&p, 0.5 + 0.5e-6, 1.0), None);
        // the threshold scales with dScale
        assert_eq!(c2_insert_index(&p, 0.5 + 2.0e-6, 1.0), Some(2));
        assert_eq!(c2_insert_index(&p, 0.5 + 2.0e-6, 3.0), None);
        // the scan stops at the first greater entry: no dedup against later ones
        assert_eq!(c2_insert_index(&[0.2, 0.2], 0.1, 1.0), Some(0));
    }

    #[test]
    fn sort_orders_dedups_marks_and_extends_past_the_end() {
        let k = Kernel::default();
        let mut fs = solver(&k, 1e-6);
        let mut target = Brep::new();
        let mut fillets = FilletBrep::new();
        let mut cx = Cx {
            k: &k,
            target: &mut target,
            fillets: &mut fillets,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let (mut st, refs) = state(&[
            (0.7, 0.4),
            (-BIG_DOUBLE, 0.5), // skipped
            (0.2, 0.6),
            (0.2 + 1.0e-8, 0.5), // duplicate of the previous drop
            (1.25, 0.5),         // beyond the edge end: tangent-line drop
        ]);
        let pass = SurfPass {
            uv_curve: uv_line(),
            all: refs.clone(),
        };
        c2_sort_points(&mut fs, &mut cx, &mut st, 1, &pass).unwrap();
        assert_eq!(st.tsect_pnts, vec![refs[2], refs[0], refs[4]]);
        for (i, r) in refs.iter().enumerate() {
            let cp = st.store.get(cx.fillets, *r).unwrap().curve_parameter;
            let marked = matches!(i, 0 | 2 | 4);
            assert_eq!(cp, if marked { -BIG_DOUBLE } else { 0.5 }, "point {i}");
        }
        assert!(c2_sort_points(&mut fs, &mut cx, &mut st, 2, &pass).is_err());
    }

    #[test]
    fn clean_ends_drops_close_end_points() {
        let k = Kernel::default();
        let mut fs = solver(&k, 1e-3);
        let mut target = Brep::new();
        let mut fillets = FilletBrep::new();
        let mut cx = Cx {
            k: &k,
            target: &mut target,
            fillets: &mut fillets,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };

        // no points
        let (mut st, _) = state(&[]);
        let e = c2_clean_ends(&mut fs, &mut cx, &mut st).unwrap_err();
        assert_eq!(e, fail(SolverFailure::NoTracePoints));
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));

        // two points are never pruned, however close
        let (mut st, refs) = state(&[(0.5, 0.5), (0.5, 0.5)]);
        st.tsect_pnts = refs.clone();
        c2_clean_ends(&mut fs, &mut cx, &mut st).unwrap();
        assert_eq!(st.tsect_pnts, refs);

        // close at both ends: the penultimate goes (the last stays), then the second
        let (mut st, refs) = state(&[
            (0.1, 0.5),
            (0.1, 0.5001),
            (0.5, 0.5),
            (0.9, 0.5001),
            (0.9, 0.5),
        ]);
        st.tsect_pnts = refs.clone();
        c2_clean_ends(&mut fs, &mut cx, &mut st).unwrap();
        assert_eq!(st.tsect_pnts, vec![refs[0], refs[2], refs[4]]);

        // three points, last two close: only the end test runs before n drops to 2
        let (mut st, refs) = state(&[(0.1, 0.5), (0.1, 0.5001), (0.1, 0.5002)]);
        st.tsect_pnts = refs.clone();
        c2_clean_ends(&mut fs, &mut cx, &mut st).unwrap();
        assert_eq!(st.tsect_pnts, vec![refs[0], refs[2]]);

        // far apart: unchanged
        let (mut st, refs) = state(&[(0.1, 0.5), (0.5, 0.5), (0.9, 0.5)]);
        st.tsect_pnts = refs.clone();
        c2_clean_ends(&mut fs, &mut cx, &mut st).unwrap();
        assert_eq!(st.tsect_pnts, refs);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
