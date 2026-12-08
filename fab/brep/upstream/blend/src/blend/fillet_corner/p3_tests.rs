
    use super::*;

    #[test]
    fn face_closing_tangents_propagate_cancellation_only() {
        use crate::topology::edgeuse::p3::NormalizedEval;

        let cancelled = SolidError::Cancelled {
            operation: "test::endpoint_tangent",
        };
        let error = face_closing_tangent(Err(cancelled.clone())).unwrap_err();
        assert_eq!(error, cancelled);
        for error in [
            SolidError::invalid_input(OP_CREATE, "unevaluable endpoint"),
            SolidError::Unsupported {
                operation: OP_CREATE,
                reason: "unsupported endpoint",
            },
        ] {
            assert_eq!(face_closing_tangent(Err(error)).unwrap(), None);
        }
        for (tangent, expected) in [
            (None, None),
            (Some(Vec3::ZERO), None),
            (Some(Vec3::X), Some(Vec3::X)),
        ] {
            let evaluated = NormalizedEval {
                point: Point3::ZERO,
                first_deriv: tangent,
            };
            assert_eq!(face_closing_tangent(Ok(evaluated)).unwrap(), expected);
        }
    }

    #[test]
    fn filleted_edgeuses_other_than_two_are_typed_failures() {
        let corner = |eus: Option<Vec<EdgeuseId>>| {
            FilletCorner::new(FilletCornerKind::NByTwo, None, eus, None, 1e-3, 0.1)
        };
        let e = corner(None).filleted_edgeuses().unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::FilletedEdgeUsesNotGiven {
                    kind: FilletCornerKind::NByTwo
                },
                entity: None,
            }),
            "{e:?}"
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        for given in [0, 1, 3] {
            let at = VertexId::from_index(7);
            let mut c = corner(Some(vec![EdgeuseId::from_index(0); given]));
            c.vertex = Some(at);
            let e = c.filleted_edgeuses().unwrap_err();
            assert_eq!(
                e.blend_failure(),
                Some(&BlendFailure::CornerInputInvalid {
                    input: CornerInput::FilletedEdgeUsesNotTwo {
                        kind: FilletCornerKind::NByTwo,
                        given,
                    },
                    entity: Some(EntityRef::Vertex(at)),
                }),
                "{e:?}"
            );
            assert_eq!(e.entity(), Some(EntityRef::Vertex(at)));
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
            assert!(!e.is_defect(), "{e:?}");
            assert_eq!(e.upstream_status(), Some(SM_ERR));
        }
        let two = [EdgeuseId::from_index(0), EdgeuseId::from_index(1)];
        assert_eq!(
            corner(Some(two.to_vec())).filleted_edgeuses().unwrap(),
            (two[0], two[1])
        );
    }

    /// The curve join is shared with fillet removal, so a curve without a B-spline part
    /// names the join's own cause and the kind, not the corner's patch (`SM_ERR_NULL_POINTER`
    /// as the cast's `NER`).
    #[test]
    fn a_join_of_a_curve_without_b_spline_part_names_the_join_and_the_kind() {
        use crate::curve::composite_curve::CompositeCurve;
        let k = Kernel::default();
        let mut this = Curve::from(CompositeCurve::new(3));
        let mut other = Curve::from(CompositeCurve::new(3));
        let e = join_with(&k, &mut this, true, &mut other, false).unwrap_err();
        assert_eq!(e.operation(), OP_JOIN, "{e:?}");
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::JoinCurveNotBSpline { kind: "composite" }),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported, "{e:?}");
    }

    #[test]
    fn kinds_map_to_upstream_types_and_names() {
        assert_eq!(
            FilletCornerKind::NByTwo.corner_type(),
            FilletCornerType::NByTwo
        );
        assert_eq!(
            FilletCornerKind::ConcaveNByN.corner_type(),
            FilletCornerType::NByNConcave
        );
        assert_eq!(FilletCornerKind::Open.name(), "SmFilletOpenCorner");
    }

    #[test]
    fn constructor_defaults() {
        let c = FilletCorner::new(FilletCornerKind::Degenerate, None, None, None, 1e-3, 0.1);
        assert!(c.degenerate);
        assert!(c.extended_surface_patch);
        assert!(!c.bevel && !c.blending && !c.chamfer);
        assert_eq!(c.set_back_dist, 0.0);
        let c = FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-3, 0.1);
        assert!(!c.degenerate);
    }

    /// A vertex with a filleted edge use whose side edge uses exist (clockwise
    /// neighbour, radial's counter-clockwise neighbour) but bound no face: the Nx1
    /// degeneracy test's binormal evaluation returns a status (`SmEdgeuse::EvaluateBinormal`
    /// on a non-loop edge use), which `Create`'s `if (CheckNx1Degeneracy(...))` reads as
    /// true. The standalone helper keeps the status.
    #[test]
    fn nx1_degeneracy_status_selects_the_degenerate_corner() {
        use crate::geom::extent1d::Extent1d;
        use crate::topology::{Edgeuse, EdgeuseOwner, Vertexuse, VertexuseOwner};

        let k = Kernel::default();
        let mut b = Brep::new();
        let v = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let w = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let e_fil = b.add_edge(v, w).unwrap();
        let e_side = b.add_edge(v, w).unwrap();
        for e in [e_fil, e_side] {
            b.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        }
        let add_eu = |b: &mut Brep, e: EdgeId, orientation: OrientType, at: VertexId| {
            let eu = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(e),
                    owner: EdgeuseOwner::Unknown,
                    orientation,
                    ..Edgeuse::default()
                })
                .unwrap();
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(at),
                    owner: VertexuseOwner::Edgeuse(Some(eu)),
                    ..Vertexuse::default()
                })
                .unwrap();
            b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
            b.edge_mut(e).unwrap().edgeuses.push(eu);
            b.vertex_mut(at).unwrap().vertexuses.push(vu);
            eu
        };
        let fil = add_eu(&mut b, e_fil, OrientType::Same, v);
        let fil_radial = add_eu(&mut b, e_fil, OrientType::Opposite, w);
        let side1 = add_eu(&mut b, e_side, OrientType::Same, v);
        let _side1_mate = add_eu(&mut b, e_side, OrientType::Opposite, w);
        // the clockwise neighbour of the filleted edge use and the counter-clockwise
        // neighbour of its radial coincide: the 2x1 case, the second side is its mate
        b.edgeuse_mut(fil).unwrap().cw = Some(side1);
        b.edgeuse_mut(fil_radial).unwrap().ccw = Some(side1);
        // Create's walk closes through the mate's clockwise neighbour
        b.edgeuse_mut(_side1_mate).unwrap().cw = Some(fil_radial);

        let raw = p1::check_nx1_degeneracy(&k, &mut b, v, fil);
        assert!(
            raw.as_ref().is_err_and(|e| e.upstream_status().is_some()),
            "{raw:?}"
        );
        assert!(check_nx1_degeneracy(&k, &mut b, v, fil).unwrap());

        // through Create: the status selects the degenerate corner ...
        let (exec, solvers) = one_solver(fil);
        let c = FilletCorner::create(&k, &mut b, v, &[fil], &exec, &solvers).unwrap();
        assert_eq!(c.map(|c| c.kind), Some(FilletCornerKind::Degenerate));

        // ... while a null dereference inside the test (the side edge use without
        // vertex use) is a guard, not a status, and fails the construction
        b.edgeuse_mut(side1).unwrap().vertexuse = None;
        let raw = p1::check_nx1_degeneracy(&k, &mut b, v, fil);
        assert!(
            matches!(raw, Err(SolidError::InvalidInput { .. })),
            "{raw:?}"
        );
        let r = FilletCorner::create(&k, &mut b, v, &[fil], &exec, &solvers);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
    }

    /// An executive with one base linear solver for `eu` (the tolerances `Create` reads).
    fn one_solver(eu: EdgeuseId) -> (FilletExecutiveData, Vec<FilletSolver>) {
        let mut exec = FilletExecutiveData::default();
        exec.edgeuse_solver_map.insert(eu, FilletSolverId(0));
        let mut fs = FilletSolver::new(1e-3, 1e-3, 0.01);
        fs.fsg = Some(crate::blend::fillet_solver::p1::FilletSurfaceGenerator::Linear);
        (exec, vec![fs])
    }

    /// The same vertex with side loop edge uses whose edge carries an `SmOffsetCurve`
    /// with a zero binormal (base line along `z`, offset-plane normal `z`): upstream's
    /// `SmOffsetCurve::Evaluate` returns `SM_ERR_INVALID_INPUT` from `SER(sUBin.Unitize())`
    /// before the binormal evaluation reads the face, `CheckNx1Degeneracy` forwards it and
    /// `Create` reads the nonzero value as true. The Rust evaluator reports the same
    /// failure as `InvalidInput`, which the wrapper must read as true too.
    #[test]
    fn nx1_degeneracy_evaluator_status_selects_the_degenerate_corner() {
        use crate::curve::line::Line;
        use crate::curve::offset_curve::OffsetCurve;
        use crate::geom::extent1d::Extent1d;
        use crate::topology::{Edgeuse, EdgeuseOwner, Vertexuse, VertexuseOwner};

        let k = Kernel::default();
        let mut b = Brep::new();
        let v = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let w = b.add_vertex(Point3::new(0.0, 0.0, 1.0)).unwrap();
        let e_fil = b.add_edge(v, w).unwrap();
        let e_side = b.add_edge(v, w).unwrap();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        for e in [e_fil, e_side] {
            b.edge_mut(e).unwrap().interval = ivl;
        }
        let line = Line::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 1.0), 3);
        let offset = OffsetCurve::new(
            3,
            Curve::from(line),
            ivl,
            Vec3::new(0.0, 0.0, 1.0),
            1.0,
            false,
        )
        .unwrap();
        b.edge_mut(e_side).unwrap().curve = Some(Curve::from(offset));
        let add_eu = |b: &mut Brep,
                      e: EdgeId,
                      orientation: OrientType,
                      at: VertexId,
                      owner: EdgeuseOwner| {
            let eu = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(e),
                    owner,
                    orientation,
                    ..Edgeuse::default()
                })
                .unwrap();
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(at),
                    owner: VertexuseOwner::Edgeuse(Some(eu)),
                    ..Vertexuse::default()
                })
                .unwrap();
            b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
            b.edge_mut(e).unwrap().edgeuses.push(eu);
            b.vertex_mut(at).unwrap().vertexuses.push(vu);
            eu
        };
        let fil = add_eu(&mut b, e_fil, OrientType::Same, v, EdgeuseOwner::Unknown);
        let fil_radial = add_eu(
            &mut b,
            e_fil,
            OrientType::Opposite,
            w,
            EdgeuseOwner::Unknown,
        );
        // the side edge uses bound a loop: the evaluation reaches the curve
        let side1 = add_eu(
            &mut b,
            e_side,
            OrientType::Same,
            v,
            EdgeuseOwner::Loopuse(None),
        );
        let _side1_mate = add_eu(
            &mut b,
            e_side,
            OrientType::Opposite,
            w,
            EdgeuseOwner::Loopuse(None),
        );
        b.edgeuse_mut(fil).unwrap().cw = Some(side1);
        b.edgeuse_mut(fil_radial).unwrap().ccw = Some(side1);
        b.edgeuse_mut(_side1_mate).unwrap().cw = Some(fil_radial);

        let raw = p1::check_nx1_degeneracy(&k, &mut b, v, fil);
        assert!(
            matches!(raw, Err(SolidError::InvalidInput { .. })),
            "{raw:?}"
        );
        assert!(check_nx1_degeneracy(&k, &mut b, v, fil).unwrap());

        // through Create: the evaluator's status selects the degenerate corner
        let (exec, solvers) = one_solver(fil);
        let c = FilletCorner::create(&k, &mut b, v, &[fil], &exec, &solvers).unwrap();
        assert_eq!(c.map(|c| c.kind), Some(FilletCornerKind::Degenerate));
    }

    fn box_corner() -> Result<(Kernel, Brep, VertexId, Vec<EdgeuseId>)> {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 2.0, 3.0, 4.0)?;
        let vertex = b
            .vertices()
            .ids()
            .next()
            .ok_or_else(|| invalid(OP_CREATE, "box vertex"))?;
        let mut edges = std::collections::BTreeSet::new();
        let mut outgoing = Vec::new();
        for &vu in &b.vertex(vertex)?.vertexuses {
            if let Some(eu) = crate::topology::vertexuse::edgeuse(&b, vu)? {
                if let Some(edge) = eu1::edge(&b, eu)? {
                    if edges.insert(edge) {
                        outgoing.push(eu);
                    }
                }
            }
        }
        Ok((k, b, vertex, outgoing))
    }

    #[test]
    fn factory_borrows_live_solver_state_in_edgeuse_order() {
        use std::cell::RefCell;

        let (k, mut b, vertex, outgoing) = box_corner().unwrap();
        assert_eq!(outgoing.len(), 3);
        let mut solvers = [
            FilletSolver::new(0.03, 0.1, 0.3),
            FilletSolver::new(0.02, 0.1, 0.2),
            FilletSolver::new(0.01, 0.1, 0.1),
        ];
        for solver in &mut solvers {
            solver.fsg = Some(crate::blend::fillet_solver::p1::FilletSurfaceGenerator::Linear);
        }
        let seen = RefCell::new(Vec::new());
        let corner = FilletCorner::create_with_solver_lookup(
            &k,
            &mut b,
            vertex,
            &outgoing,
            &[],
            |_| true,
            |eu| {
                seen.borrow_mut().push(eu);
                let index = outgoing
                    .iter()
                    .position(|&candidate| candidate == eu)
                    .unwrap();
                Ok(solvers.get(index).unwrap())
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(*seen.borrow(), outgoing);
        assert_eq!(corner.kind, FilletCornerKind::ConvexNByN);
        assert_eq!(corner.approx_tol_3d, 0.01);
        assert_eq!(corner.tangency_tol_radians, 0.1);

        // The next factory call sees the same owned solver's updated state.
        solvers.get_mut(1).unwrap().approx_tol_3d = 0.001;
        let corner = FilletCorner::create_with_solver_lookup(
            &k,
            &mut b,
            vertex,
            &outgoing,
            &[],
            |_| true,
            |eu| {
                let index = outgoing
                    .iter()
                    .position(|&candidate| candidate == eu)
                    .unwrap();
                Ok(solvers.get(index).unwrap())
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(corner.approx_tol_3d, 0.001);
    }

    #[test]
    fn factory_lookup_failure_preserves_native_lazy_prefix() {
        use std::cell::RefCell;

        let (k, mut b, vertex, outgoing) = box_corner().unwrap();
        assert_eq!(outgoing.len(), 3);
        let mut solver = FilletSolver::new(0.01, 0.1, 0.1);
        solver.fsg = Some(crate::blend::fillet_solver::p1::FilletSurfaceGenerator::Linear);
        let seen = RefCell::new(Vec::new());
        let failure = invalid("factory_lookup_test", "second solver unavailable");
        let result = FilletCorner::create_with_solver_lookup(
            &k,
            &mut b,
            vertex,
            &outgoing,
            &[],
            |_| true,
            |eu| {
                seen.borrow_mut().push(eu);
                if seen.borrow().len() == 2 {
                    Err(failure.clone())
                } else {
                    Ok(&solver)
                }
            },
        );
        assert_eq!(result.unwrap_err(), failure);
        assert_eq!(*seen.borrow(), outgoing.get(..2).unwrap());

        // Invalid topology fails before the first native solver read.
        seen.borrow_mut().clear();
        b.edgeuse_mut(*outgoing.first().unwrap()).unwrap().cw = None;
        let result = FilletCorner::create_with_solver_lookup(
            &k,
            &mut b,
            vertex,
            &outgoing,
            &[],
            |_| true,
            |eu| {
                seen.borrow_mut().push(eu);
                Ok(&solver)
            },
        );
        assert!(result.is_err());
        assert!(seen.borrow().is_empty());
    }

    /// A split cap has four boundary pieces. Without a usable end patch, neither
    /// entrypoint may silently skip the face and report success (#25320 review).
    #[test]
    fn split_wide_cap_without_end_patch_is_refused_by_both_entrypoints() {
        let mut k = Kernel::default();
        let mut target = Brep::new();
        let mut pseudo = FilletBrep::new();
        let mut exec = FilletExecutiveData::default();
        let mut corner = FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-3, 0.1);
        // Only the boundary count is inspected: a rejected end surface must fail
        // before either entrypoint tries to build or look up any geometry.
        corner.edges = (0..4).map(EdgeId::from_index).collect();
        corner.extended_surface_patch = false;
        assert!(corner.wide_cap());
        let mut env = CornerEnv {
            k: &mut k,
            target: &mut target,
            pseudo: &mut pseudo,
            exec: &mut exec,
            corner: None,
            solvers: &mut [],
            fillet: None,
        };
        let direct = corner.create_corner_patch_nx1(&mut env).unwrap_err();
        let mut no_note = |_: &FilletCorner| {};
        let through_patch = env
            .with_patch_env(|patch| {
                corner.create_corner_patch_nx1_with(patch, |_| None, &mut no_note)
            })
            .unwrap_err();
        for error in [direct, through_patch] {
            assert_eq!(
                error.blend_failure(),
                Some(&BlendFailure::CornerShapeNotBuilt(
                    CornerShape::WideCapEndFaceNotExtended,
                ))
            );
            assert_eq!(error.upstream_status(), Some(SM_ERR));
            assert_eq!(error.kind(), crate::error::ErrorKind::Unsupported);
            assert!(!error.is_defect());
        }
        assert!(corner.surfaces.is_empty());
        assert!(corner.surface_faces.is_empty());
    }

    #[test]
    fn calc_corner_geom_early_outs() {
        let mut k = Kernel::default();
        let mut target = Brep::new();
        let mut pseudo = FilletBrep::new();
        let mut exec = FilletExecutiveData::default();
        let mut env = CornerEnv {
            k: &mut k,
            target: &mut target,
            pseudo: &mut pseudo,
            exec: &mut exec,
            corner: None,
            solvers: &mut [],
            fillet: None,
        };
        let mut c = FilletCorner::new(FilletCornerKind::FourByThree, None, None, None, 1e-3, 0.1);
        assert!(c.calc_corner_geom(&mut env).is_ok());
    }

    #[test]
    fn create_rejects_empty() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let v = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let r = FilletCorner::create(&k, &mut b, v, &[], &FilletExecutiveData::default(), &[]);
        assert!(r.is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
