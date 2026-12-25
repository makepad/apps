
    use super::*;

    /// #13790: `SetFilletParameters` refuses a G^n section of an order outside 2 to 4 with
    /// a typed blend failure that keeps the `SM_ERR_INVALID_INPUT` status of the bare
    /// `Upstream` it replaced.
    #[test]
    fn an_invalid_gn_order_is_a_named_invalid_input() {
        let mut k = Kernel::default();
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let edge = crate::topology::brep::p1::edges(&body, None).unwrap()[0];
        let mut session =
            crate::blend::fillet_executive::session::FilletSession::new(&mut k, &mut body).unwrap();
        let error = session
            .prepare_constant_radius_edges(&mut k, &[edge], 1.0, 2, 9, 0.5)
            .unwrap_err();
        assert!(
            matches!(
                error.blend_failure(),
                Some(&BlendFailure::GnSectionInvalid { order: 9, .. })
            ),
            "{error:?}"
        );
        assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR_INVALID_INPUT));
        assert_eq!(
            error.upstream_status(),
            Some(crate::error::SM_ERR_INVALID_INPUT)
        );
        assert_eq!(error.operation(), OP);
    }

    #[test]
    fn linear_law_edge_map_defaults() {
        let law = FilletLaw::linear(1.0, 2.0, None);
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.0, 1.0));
        let map = Extent1d::from_min_max(0.25, 0.75);
        let law = FilletLaw::linear(1.0, 2.0, Some(&map));
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.25, 0.75));
        let short = Extent1d::from_min_max(0.5, 0.5);
        let law = FilletLaw::linear(1.0, 2.0, Some(&short));
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.0, 1.0));
    }

    #[test]
    fn bspline_law_keeps_curve_and_edge_map() {
        let curve = || {
            BSplineCurve::create_line_segment(
                3,
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(4.0, 0.0, 0.0),
            )
            .unwrap()
        };
        let map = Extent1d::from_min_max(0.25, 0.75);
        let law = FilletLaw::bspline(curve(), &map);
        assert!(matches!(
            law.kind,
            FilletLawKind::BSpline {
                extended_law: None,
                ..
            }
        ));
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.25, 0.75));
        let short = Extent1d::from_min_max(0.5, 0.5);
        let law = FilletLaw::bspline(curve(), &short);
        assert_eq!((law.edge_map.min(), law.edge_map.max()), (0.0, 1.0));
    }

    #[test]
    fn elliptical_law_is_quadratic() {
        let law = FilletLaw::bspline_elliptical(1.0, 2.0, 3.0, PI / 2.0, 0.0, 0.0, None).unwrap();
        let FilletLawKind::BSpline { law_curve, .. } = &law.kind else {
            panic!("not a B-spline law");
        };
        assert_eq!(law_curve.degree().unwrap(), 2);
    }

    #[test]
    fn single_list_classification() {
        assert_eq!(single(1, 3), Some(true));
        assert_eq!(single(3, 3), Some(false));
        assert_eq!(single(2, 3), None);
        assert_eq!(single(1, 1), Some(true));
    }

    use crate::blend::fillet_executive::p1::ExecutiveObjects;
    use crate::geom::solution_array::ObjectKind;
    use crate::intersect::point_class::ClassObjectKind;
    use crate::topology::{Brep, EdgeId};

    #[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
    struct TestId(usize);

    impl ClassObject for TestId {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Other
        }
    }

    impl SolutionObject for TestId {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Other
        }
    }

    type MockSolver = (
        TestId,
        Option<TestId>,
        Option<TestId>,
        Option<TestId>,
        Option<TestId>,
    );

    struct MockSmoothAccess {
        // Each solver i maps to (edge, corner0, corner1, tangent_at_c0, tangent_at_c1).
        solvers: Vec<MockSolver>,
        edge_uses: std::collections::BTreeMap<TestId, Vec<TestId>>,
    }

    impl SmoothSequenceAccess<TestId> for MockSmoothAccess {
        fn smooth_edge_edgeuses(&self, edge: TestId) -> Result<Vec<TestId>> {
            Ok(self.edge_uses.get(&edge).cloned().unwrap_or_default())
        }
        fn smooth_solver_edge(&self, solver: TestId) -> Result<TestId> {
            Ok(self.solvers[solver.0].0)
        }
        fn smooth_solver_corner(
            &self,
            _executive: &FilletExecutive<TestId>,
            solver: TestId,
            index: usize,
        ) -> Result<Option<TestId>> {
            Ok(if index == 0 {
                self.solvers[solver.0].1
            } else {
                self.solvers[solver.0].2
            })
        }
        fn smooth_corner_tangent_solver(
            &self,
            _k: &Kernel,
            _executive: &FilletExecutive<TestId>,
            corner: TestId,
            solver: TestId,
        ) -> Result<Option<TestId>> {
            let s = self.solvers[solver.0];
            if s.1 == Some(corner) {
                Ok(s.3)
            } else if s.2 == Some(corner) {
                Ok(s.4)
            } else {
                Ok(None)
            }
        }
        fn smooth_solver_edge0_id(&self, _solver: TestId) -> Result<EdgeId> {
            unreachable!()
        }
        fn smooth_target_brep(&self) -> Result<&Brep> {
            unreachable!()
        }
        fn smooth_with_target_mut<T>(
            &mut self,
            _edges: &[EdgeId],
            _f: impl FnOnce(&mut Brep) -> Result<T>,
        ) -> Result<T> {
            unreachable!()
        }
        fn smooth_set_edge_curve(
            &mut self,
            _k: &mut Kernel,
            _edge: EdgeId,
            _curve: Curve,
        ) -> Result<()> {
            unreachable!()
        }
        fn smooth_solver_original_curve(&self, _solver: TestId) -> Result<Option<&Curve>> {
            unreachable!()
        }
        fn smooth_set_solver_original_curve(
            &mut self,
            _solver: TestId,
            _curve: Curve,
        ) -> Result<()> {
            unreachable!()
        }
        fn smooth_set_solver_law_interval(
            &mut self,
            _solver: TestId,
            _interval: Extent1d,
        ) -> Result<()> {
            unreachable!()
        }
    }

    fn reference_collect(
        ex: &FilletExecutive<TestId>,
        k: &Kernel,
        access: &MockSmoothAccess,
        solvers: &mut Vec<Option<TestId>>,
        sequence: &mut Vec<TestId>,
    ) -> Result<()> {
        sequence.clear();
        if solvers.len() < 2 {
            return Ok(());
        }
        let mut start_edge: Option<TestId> = None;
        for list in &ex.law_sequence_edges {
            for fs in solvers.iter() {
                let fs = fs.ok_or_else(|| null_defect("empty"))?;
                let this_edge = access.smooth_solver_edge(fs)?;
                if list.contains(&this_edge) {
                    start_edge = list.first().copied();
                    break;
                }
            }
            if start_edge.is_some() {
                break;
            }
        }
        let bound = solvers.len() + 1;
        let mut idx = 0usize;
        let mut ii = 0;
        while ii < solvers.len() {
            let Some(mut fs) = solvers.get(ii).copied().flatten() else {
                ii += 1;
                continue;
            };
            if let Some(slot) = solvers.get_mut(ii) {
                *slot = None;
            }
            ii += 1;
            if start_edge.is_none() {
                let corner0 = access
                    .smooth_solver_corner(ex, fs, 0)?
                    .ok_or_else(|| null_defect(CORNERS_BUILT))?;
                let mut curr_fs = fs;
                let mut prev_fs = access.smooth_corner_tangent_solver(k, ex, corner0, fs)?;
                if prev_fs == Some(curr_fs) {
                    continue;
                }
                if prev_fs.is_some() {
                    sequence.push(fs);
                }
                let mut curr_corner = corner0;
                let mut steps = 0;
                while let Some(prev) = prev_fs.filter(|&p| p != fs) {
                    steps += 1;
                    if steps > bound {
                        return Err(invalid("tangent solver chain longer than the solver list"));
                    }
                    sequence.insert(0, prev);
                    if let Some(found) = solvers.iter().position(|s| *s == Some(prev)) {
                        idx = found;
                    }
                    if let Some(slot) = solvers.get_mut(idx) {
                        *slot = None;
                    }
                    let prev_corner = access
                        .smooth_solver_other_corner(ex, prev, curr_corner)?
                        .ok_or_else(|| null_defect(CORNERS_BUILT))?;
                    curr_fs = prev;
                    prev_fs = access.smooth_corner_tangent_solver(k, ex, prev_corner, curr_fs)?;
                    curr_corner = prev_corner;
                }
            }
            if let Some(edge) = start_edge {
                fs = ex
                    .fillet_solver_of_edge_with(edge, |e| access.smooth_edge_edgeuses(e))?
                    .ok_or_else(|| null_defect("missing law solver"))?;
            }
            let corner0 = access.smooth_solver_corner(ex, fs, 0)?;
            let corner1 = access
                .smooth_solver_corner(ex, fs, 1)?
                .ok_or_else(|| null_defect(CORNERS_BUILT))?;
            if Some(corner1) == corner0 {
                continue;
            }
            let curr_fs = fs;
            let mut next_fs = access.smooth_corner_tangent_solver(k, ex, corner1, fs)?;
            if next_fs.is_some() && sequence.is_empty() {
                sequence.push(fs);
            }
            if next_fs == Some(curr_fs) {
                continue;
            }
            if next_fs.is_some_and(|next| sequence.contains(&next)) {
                break;
            }
            let mut curr_corner = corner1;
            let mut steps = 0;
            while let Some(next) = next_fs.filter(|&n| n != fs) {
                steps += 1;
                if steps > bound {
                    return Err(invalid("tangent solver chain longer than the solver list"));
                }
                sequence.push(next);
                if let Some(found) = solvers.iter().position(|s| *s == Some(next)) {
                    idx = found;
                }
                if let Some(slot) = solvers.get_mut(idx) {
                    *slot = None;
                }
                let next_corner = access
                    .smooth_solver_other_corner(ex, next, curr_corner)?
                    .ok_or_else(|| null_defect(CORNERS_BUILT))?;
                let curr_fs = next;
                next_fs = access.smooth_corner_tangent_solver(k, ex, next_corner, curr_fs)?;
                curr_corner = next_corner;
            }
            if sequence.len() > 1 {
                break;
            }
        }
        solvers.retain(Option::is_some);
        Ok(())
    }

    fn build_chain_fixture(
        n: usize,
        chain_len: usize,
        with_laws: bool,
    ) -> (FilletExecutive<TestId>, MockSmoothAccess) {
        let mut solvers = Vec::with_capacity(n);
        let mut edge_uses = std::collections::BTreeMap::new();
        let mut edgeuse_solver_map = std::collections::BTreeMap::new();
        let mut law_sequence_edges = Vec::new();
        let mut next_corner = 0usize;

        let mut i = 0;
        while i < n {
            let len = chain_len.min(n - i);
            let base = next_corner;
            next_corner += len + 1;
            let mut law_edges = Vec::with_capacity(len);
            for j in 0..len {
                let id = i + j;
                let edge = TestId(100_000 + id);
                let eu = TestId(200_000 + id);
                let prev = if j > 0 { Some(TestId(id - 1)) } else { None };
                let next = if j + 1 < len {
                    Some(TestId(id + 1))
                } else {
                    None
                };
                solvers.push((
                    edge,
                    Some(TestId(base + j)),
                    Some(TestId(base + j + 1)),
                    prev,
                    next,
                ));
                edge_uses.insert(edge, vec![eu]);
                edgeuse_solver_map.insert(eu, TestId(id));
                law_edges.push(edge);
            }
            if with_laws {
                law_sequence_edges.push(law_edges);
            }
            i += len;
        }
        let mut ex = FilletExecutive::new(
            None,
            ExecutiveObjects {
                executive: TestId(900_000),
                pseudo_brep: TestId(900_001),
                edge_attribute: TestId(900_002),
            },
        );
        ex.solvers = (0..n).map(TestId).collect();
        ex.edgeuse_solver_map = edgeuse_solver_map;
        ex.law_sequence_edges = law_sequence_edges;
        (ex, MockSmoothAccess { solvers, edge_uses })
    }

    #[test]
    fn indexed_smooth_sequence_matches_reference_bit_for_bit() {
        let k = Kernel::default();
        // 1. Standalone collect starting from the end (exercises long backwards walk).
        let (ex, access) = build_chain_fixture(120, 120, false);
        let mut ref_solvers: Vec<Option<TestId>> =
            (0..120).rev().map(|i| Some(TestId(i))).collect();
        let mut opt_solvers = ref_solvers.clone();
        let mut ref_seq = Vec::new();
        let mut opt_seq = Vec::new();
        reference_collect(&ex, &k, &access, &mut ref_solvers, &mut ref_seq).unwrap();
        ex.collect_tangent_edge_sequence_narrow(&k, &access, &mut opt_solvers, &mut opt_seq)
            .unwrap();
        assert_eq!(opt_seq, ref_seq);
        assert_eq!(opt_solvers, ref_solvers);

        // 2. Multi-pass disjoint chains of length 8 with per-chain law lists.
        for n in [200_usize, 800] {
            let (ex, access) = build_chain_fixture(n, 8, true);
            let mut ref_solvers: Vec<Option<TestId>> = (0..n).map(|i| Some(TestId(i))).collect();
            let mut ref_seqs = Vec::new();
            let mut tmp = Vec::new();
            while ref_solvers.len() > 1 {
                reference_collect(&ex, &k, &access, &mut ref_solvers, &mut tmp).unwrap();
                ref_seqs.push(tmp.clone());
            }

            let mut opt_solvers: Vec<Option<TestId>> = (0..n).map(|i| Some(TestId(i))).collect();
            let mut opt_seqs = Vec::new();
            let mut state =
                SmoothSolverIndex::new(&opt_solvers, &ex.law_sequence_edges, &access).unwrap();
            while state.live_count > 1 {
                ex.collect_tangent_edge_sequence_indexed(
                    &k,
                    &access,
                    &mut opt_solvers,
                    &mut state,
                    &mut tmp,
                )
                .unwrap();
                opt_seqs.push(tmp.clone());
            }

            assert_eq!(opt_seqs, ref_seqs, "parity mismatch at n={n}");
        }

        // 3. Standalone collect with a lone live solver or all-empty slots must clear residuals.
        let (lone_ex, lone_access) = build_chain_fixture(1, 1, false);
        for input in [vec![Some(TestId(0)), None], vec![None, None]] {
            let mut ref_solvers = input.clone();
            let mut opt_solvers = input;
            let mut ref_seq = Vec::new();
            let mut opt_seq = Vec::new();
            reference_collect(&lone_ex, &k, &lone_access, &mut ref_solvers, &mut ref_seq).unwrap();
            lone_ex
                .collect_tangent_edge_sequence_narrow(
                    &k,
                    &lone_access,
                    &mut opt_solvers,
                    &mut opt_seq,
                )
                .unwrap();
            assert_eq!(opt_seq, ref_seq);
            assert_eq!(opt_solvers, ref_solvers);
            assert!(opt_solvers.is_empty());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
