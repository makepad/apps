
    use super::*;

    /// tangency-labs/scx#79, krev: an End's patch is built on its face's analytic only where
    /// its face builds there; a face that does not build on it (forced here) is built on the
    /// spline copy main builds it on, never refused for it. A copy that is already the
    /// spline's is not tried; a cancelled trial stops the blend.
    #[test]
    fn an_end_patch_that_does_not_build_on_its_face_s_analytic_takes_the_spline_copy() {
        use crate::math::Vec2;
        let k = Kernel::default();
        let mut plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0),
        );
        plane.make_nurb().unwrap();
        let plane = Surface::from(plane);
        let spline = Surface::from(
            crate::blend::fillet_section::station::as_b_spline(&k, &plane)
                .unwrap()
                .unwrap()
                .into_owned(),
        );
        assert!(matches!(spline.kind(), SurfaceKind::BSpline(_)));
        let is_plane = |s: &Surface| matches!(s.kind(), SurfaceKind::Plane(_));
        let failed = || SolidError::invalid_input("test", "the face does not build");
        // builds on the analytic: the analytic
        let got = end_patch_choice(spline.clone(), plane.clone(), |_| Ok(true)).unwrap();
        assert!(is_plane(&got));
        // forced not to build, or to fail building: the copy
        let got = end_patch_choice(spline.clone(), plane.clone(), |_| Ok(false)).unwrap();
        assert!(!is_plane(&got));
        let got = end_patch_choice(spline.clone(), plane.clone(), |_| Err(failed())).unwrap();
        assert!(!is_plane(&got));
        // the copy itself: no trial
        let got = end_patch_choice(spline.clone(), spline.clone(), |_| {
            panic!("no trial of the copy")
        })
        .unwrap();
        assert!(!is_plane(&got));
        // a cancelled trial stops the blend
        let stopped = end_patch_choice(spline, plane, |_| Err(SolidError::cancelled("test")));
        assert!(stopped.is_err_and(|e| e.is_unported_or_cancelled()));
    }

    /// rev-51: a cancel met in the trial of an End's patch on its face's analytic stops the
    /// blend with `Cancelled`, whatever the trial's face builder reports (here the corner has no
    /// edges, so the face is not made at all): never `false`, which would build the patch on
    /// the spline copy. Uncancelled, the same failed trial is `false`. The corner's surfaces are
    /// as they were after either.
    #[test]
    fn a_cancel_met_in_the_end_patch_trial_is_a_cancel() {
        use crate::blend::fillet_corner::p3::IndexedSolvers;
        use crate::geom::attribute::AttributeStore;
        use crate::topology::topology::NotifyRecords;
        let plane = {
            let mut p = Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                crate::math::Vec2::new(1.0, 1.0),
                &Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0),
            );
            p.make_nurb().unwrap();
            Surface::from(p)
        };
        let trial = |cancelled: bool| {
            let token = crate::kernel::CancelToken::new();
            if cancelled {
                token.cancel();
            }
            let mut k = Kernel {
                cancel: Some(token),
                ..Kernel::default()
            };
            let target = Brep::new_with_infinite_region().unwrap();
            let mut pseudo = FilletBrep::new();
            let mut fillet = Brep::new_with_infinite_region().unwrap();
            let (mut records, mut attributes) = (NotifyRecords::new(), AttributeStore::default());
            let mut made = CornerFilletBrep {
                brep: &mut fillet,
                notify: edge::NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: None,
                    key_of: &scratch_key_of,
                },
            };
            let mut note = |_: &FilletCorner| {};
            let solvers: Vec<FilletSolver> = Vec::new();
            let store = IndexedSolvers(&solvers);
            let mut env = CornerPatchEnv {
                k: &mut k,
                target: &target,
                pseudo: &mut pseudo,
                solvers: &store,
                fillet: Some(&mut made),
                note_face_error: &mut note,
            };
            let mut corner =
                FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-3, 0.1);
            let got = corner.end_patch_builds_on(&mut env, &plane);
            assert!(corner.surfaces.is_empty() && corner.surface_faces.is_empty());
            got
        };
        assert!(
            matches!(trial(true), Err(SolidError::Cancelled { .. })),
            "{:?}",
            trial(true)
        );
        assert!(matches!(trial(false), Ok(false)), "{:?}", trial(false));
    }

    /// rev-51 (CodeRabbit): the search for the face's analytic under an End's patch stops the
    /// blend when it is cancelled, never builds the patch on the copy for it; any other failure
    /// of the search leaves main's spline copy, and a patch the analytic does not hold too.
    #[test]
    fn a_cancelled_search_for_the_end_patch_s_analytic_stops_the_blend() {
        let k = Kernel::default();
        let mut plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            crate::math::Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0),
        );
        plane.make_nurb().unwrap();
        let plane = Surface::from(plane);
        let spline = Surface::from(
            crate::blend::fillet_section::station::as_b_spline(&k, &plane)
                .unwrap()
                .unwrap()
                .into_owned(),
        );
        let is_plane = |s: &Surface| matches!(s.kind(), SurfaceKind::Plane(_));
        let stopped = settle_end_patch(Err(SolidError::cancelled("test")), spline.clone());
        assert!(stopped.is_err_and(|e| e.is_unported_or_cancelled()));
        let failed = SolidError::invalid_input("test", "the drop failed");
        assert!(!is_plane(
            &settle_end_patch(Err(failed), spline.clone()).unwrap()
        ));
        assert!(!is_plane(
            &settle_end_patch(Ok(None), spline.clone()).unwrap()
        ));
        assert!(is_plane(
            &settle_end_patch(Ok(Some(plane)), spline).unwrap()
        ));
    }

    #[test]
    fn edge_failure_retains_completed_prefix_and_reads_live_merge_flag() {
        use crate::blend::fillet_geom::p1::FilletCornerId;
        let mut pseudo = FilletBrep::new();
        let start = pseudo.brep_mut().add_vertex(Point3::ZERO).unwrap();
        let end = pseudo
            .brep_mut()
            .add_vertex(Point3::new(1.0, 0.0, 0.0))
            .unwrap();
        let mut edges = Vec::new();
        for _ in 0..3 {
            let edge = pseudo
                .new_fillet_edge(start, end, Some(FilletCornerId(0)))
                .unwrap();
            pseudo
                .fillet_edge_mut(edge)
                .unwrap()
                .set_fillet_edge_type(FilletEdgeType::FilletXSideFace);
            let record = pseudo.brep_mut().edge_mut(edge).unwrap();
            record.curve = Some(Curve::from(
                BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0))
                    .unwrap(),
            ));
            record.interval = Extent1d::from_min_max(5.0, 6.0);
            edges.push(edge);
        }
        let mut corner = FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-3, 0.1);
        corner.edges.clone_from(&edges);
        let mut context = (pseudo, Vec::new(), true);
        let result = corner.calc_corner_edge_geom_with(
            &mut context,
            |(_, visited, global_merge), _, edge| {
                visited.push(edge);
                if edge == edges[1] {
                    *global_merge = false;
                    return Err(SolidError::sm_err("defined edge failure"));
                }
                Ok(())
            },
            |(_, _, global_merge)| *global_merge,
            |(pseudo, _, _)| pseudo,
            |_, _| Ok(()),
        );
        let e = result.unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(
                CornerPatchMiss::EdgeGeometryNotCalculated
            )),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(context.1, edges[..2]);
        assert_eq!(
            context.0.fillet_edge(edges[0]).unwrap().status(),
            FilStatus::Processed
        );
        assert_ne!(
            context.0.fillet_edge(edges[1]).unwrap().status(),
            FilStatus::Processed
        );
        assert_ne!(
            context.0.fillet_edge(edges[2]).unwrap().status(),
            FilStatus::Processed
        );
        assert_eq!(
            context.0.brep().edge(edges[0]).unwrap().interval,
            Extent1d::from_min_max(0.0, 1.0)
        );
        assert_eq!(
            context.0.brep().edge(edges[1]).unwrap().interval,
            Extent1d::from_min_max(5.0, 6.0)
        );
        assert_eq!(corner.edges, edges);
    }

    #[test]
    fn vertex_geometry_failure_retains_completed_prefix_and_stops_law_adjustment() {
        use crate::blend::fillet_geom::p1::FilletVertex;

        let k = Kernel::default();
        let mut pseudo = FilletBrep::new();
        let first = pseudo.brep_mut().add_vertex(Point3::ZERO).unwrap();
        let second = pseudo.brep_mut().add_vertex(Point3::ZERO).unwrap();
        let third = pseudo.brep_mut().add_vertex(Point3::ZERO).unwrap();
        for vertex in [first, second, third] {
            pseudo.insert_fillet_vertex(vertex, FilletVertex::new(&k, None));
        }
        let mut corner = FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-3, 0.1);
        corner.vertices = vec![first, second, third];
        corner.set_calc_as_const_rad(true);
        let mut context = (pseudo, Vec::new(), false);
        let result = corner.calc_corner_vert_geom_with(
            &mut context,
            |(pseudo, _, _), vertex| Ok(pseudo.fillet_vertex(vertex)?.is_processed()),
            |(pseudo, visited, _), vertex| {
                visited.push(vertex);
                if vertex == second {
                    return Err(SolidError::null_pointer("defined calculator failure"));
                }
                pseudo
                    .fillet_vertex_mut(vertex)?
                    .set_status(FilStatus::Processed);
                Ok(())
            },
            |(_, _, adjusted), _, _| {
                *adjusted = true;
                Ok(())
            },
        );
        let e = result.unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(
                CornerPatchMiss::VertexGeometryNotCalculated
            )),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(context.1, [first, second]);
        assert!(context.0.fillet_vertex(first).unwrap().is_processed());
        assert!(!context.0.fillet_vertex(second).unwrap().is_processed());
        assert!(!context.0.fillet_vertex(third).unwrap().is_processed());
        assert!(!context.2);
    }

    /// Calculator errors: a refusal, a stage failure (a defect), a solidcore-side failure
    /// and a bare status (no class).
    fn calculator_errors() -> [SolidError; 4] {
        use crate::error::blend::BlendFailure;
        [
            SolidError::blend(
                "calculator",
                BlendFailure::NoRoom(crate::blend::fillet_executive::NoRoomReason::BallDoesNotFit),
            ),
            SolidError::blend("calculator", BlendFailure::StageFailed),
            SolidError::PreparationRequired {
                operation: "calculator",
            },
            SolidError::sm_err("calculator"),
        ]
    }

    /// `e` is the corner failure `operation` reports as the patch miss `miss`, as before
    /// its cause was kept (the same operation and status), now with `cause` as its cause:
    /// its class is the cause's (#13790).
    fn assert_corner_failure_keeps(
        e: &SolidError,
        operation: &str,
        miss: CornerPatchMiss,
        cause: &SolidError,
    ) {
        use crate::error::blend::BlendFailure;
        assert_eq!(e.operation(), operation, "{e:?}");
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(miss)),
            "{e:?}"
        );
        assert_eq!(e.sm_status(), Some(SM_ERR), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR), "{e:?}");
        assert_eq!(e.kind(), crate::error::kind_of_status(SM_ERR), "{e:?}");
        assert_eq!(e.cause(), Some(cause), "{e:?}");
        let source = std::error::Error::source(e.failure().unwrap()).map(ToString::to_string);
        assert_eq!(source, Some(cause.to_string()));
        assert_eq!(
            e.to_string(),
            format!("{operation}: failed: {miss:?}; caused by {cause}")
        );
        assert_eq!(e.is_refusal(), cause.is_refusal(), "{e:?}");
        assert_eq!(e.is_defect(), cause.is_defect(), "{e:?}");
        assert_eq!(e.sized(), cause.sized(), "{e:?}");
        assert_eq!(e.is_port_failure(), cause.is_port_failure(), "{e:?}");
    }

    /// A corner vertex whose calculation fails is reported as before, keeping the
    /// calculator's error as its cause.
    #[test]
    fn a_failed_corner_vertex_keeps_the_calculators_error() {
        for cause in calculator_errors() {
            assert_corner_failure_keeps(
                &corner_vertex_failure(&cause),
                OP_VERT_GEOM,
                CornerPatchMiss::VertexGeometryNotCalculated,
                &cause,
            );
        }
        // the class the cause gives: a refusal under it reads as the refusal, a stage
        // failure as a defect, a solidcore-side failure as no status answer; a bare status
        // leaves it unclassed, as it was without its cause
        let [refusal, stage, port, bare] =
            calculator_errors().map(|cause| corner_vertex_failure(&cause));
        assert!(refusal.is_refusal() && !refusal.is_defect() && refusal.sized());
        assert!(refusal.is_status_answer());
        assert!(stage.is_defect() && !stage.is_refusal() && stage.is_status_answer());
        assert!(port.is_port_failure() && !port.is_status_answer());
        assert!(!port.is_defect() && !port.is_refusal());
        assert!(!bare.is_defect() && !bare.is_refusal() && bare.is_status_answer());
    }

    /// The corner vertex failure of a calculator that fails with `cause`.
    fn corner_vertex_failure(cause: &SolidError) -> SolidError {
        use crate::blend::fillet_geom::p1::FilletVertex;

        let k = Kernel::default();
        let mut pseudo = FilletBrep::new();
        let vertex = pseudo.brep_mut().add_vertex(Point3::ZERO).unwrap();
        pseudo.insert_fillet_vertex(vertex, FilletVertex::new(&k, None));
        let mut corner = FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-3, 0.1);
        corner.vertices = vec![vertex];
        corner
            .calc_corner_vert_geom_with(
                &mut pseudo,
                |pseudo, vertex| Ok(pseudo.fillet_vertex(vertex)?.is_processed()),
                |_, _| Err(cause.clone()),
                |_, _, _| Ok(()),
            )
            .unwrap_err()
    }

    /// A corner edge whose calculation fails, outside a global merge, is reported as
    /// before, keeping the calculator's error as its cause.
    #[test]
    fn a_failed_corner_edge_keeps_the_calculators_error() {
        use crate::blend::fillet_geom::p1::FilletCornerId;

        for cause in calculator_errors() {
            let mut pseudo = FilletBrep::new();
            let start = pseudo.brep_mut().add_vertex(Point3::ZERO).unwrap();
            let end = pseudo
                .brep_mut()
                .add_vertex(Point3::new(1.0, 0.0, 0.0))
                .unwrap();
            let edge = pseudo
                .new_fillet_edge(start, end, Some(FilletCornerId(0)))
                .unwrap();
            let mut corner =
                FilletCorner::new(FilletCornerKind::NByOne, None, None, None, 1e-3, 0.1);
            corner.edges = vec![edge];
            let e = corner
                .calc_corner_edge_geom_with(
                    &mut pseudo,
                    |_, _, _| Err(cause.clone()),
                    |_| false,
                    |pseudo| pseudo,
                    |_, _| Ok(()),
                )
                .unwrap_err();
            assert_corner_failure_keeps(
                &e,
                OP_EDGE_GEOM,
                CornerPatchMiss::EdgeGeometryNotCalculated,
                &cause,
            );
        }
    }

    /// An end face that `make_face_brep` does not make is reported as before (`SM_ERR`),
    /// keeping the face builder's error as its cause (rule 6).
    #[test]
    fn an_end_face_not_made_keeps_the_face_builders_error() {
        for cause in calculator_errors() {
            assert_corner_failure_keeps(
                &end_face_not_made(cause.clone()),
                OP_END_PATCH,
                CornerPatchMiss::FaceNotMade,
                &cause,
            );
        }
    }

    /// A calculator error whose own cause chain holds a cancellation: the corner failure
    /// keeps it, so the failure is no longer a status answer (it was one without its
    /// cause), while its status and class stay as the outer error reports them.
    #[test]
    fn a_failed_corner_vertex_over_a_cancellation_is_no_status_answer() {
        let cancelled = SolidError::Cancelled {
            operation: "re-solve",
        };
        let cause = Failure::new(
            "calculator",
            BlendFailure::Failed("the calculation stopped"),
        )
        .caused_by(cancelled.clone())
        .into_error();
        // the site passes on only a cancellation itself, not one beneath another error
        assert!(!cause.is_unported_or_cancelled());
        let e = corner_vertex_failure(&cause);
        assert_corner_failure_keeps(
            &e,
            OP_VERT_GEOM,
            CornerPatchMiss::VertexGeometryNotCalculated,
            &cause,
        );
        assert_eq!(e.root_cause(), &cancelled);
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert!(!e.is_status_answer(), "{e:?}");
        assert!(!e.is_port_failure() && !e.is_defect() && !e.is_refusal());
    }

    /// A constant-radius conversion whose re-solve fails is reported as before (the
    /// failure `unable` builds, here the conversion's named miss), keeping the
    /// re-solve's error as its cause; an unported call, a cancellation or a certificate
    /// past its budget passes on as it is, and a re-solve that succeeds goes on.
    #[test]
    fn a_failed_constant_radius_re_solve_keeps_its_error() {
        let miss = CornerPatchMiss::ConstantRadiusReSolveFailed;
        let sm_err = || patch_miss(OP_CONST_RAD, miss);
        for cause in calculator_errors() {
            let e = re_solved(Err(cause.clone()), sm_err).unwrap_err();
            assert_corner_failure_keeps(&e, OP_CONST_RAD, miss, &cause);
        }
        assert_eq!(re_solved(Ok(()), sm_err), Ok(()));
        for passed in [
            SolidError::unported("ReCalcFilletGeom", "blend.fillet_geom_p3"),
            SolidError::Cancelled {
                operation: "re-solve",
            },
        ] {
            assert_eq!(re_solved(Err(passed.clone()), sm_err), Err(passed));
        }
        // an error without a record has no cause to keep (no caller passes one)
        let bare = SolidError::sm_err(OP_CONST_RAD);
        assert_eq!(
            keeping_cause(bare.clone(), SolidError::sm_err("re-solve")),
            bare
        );
    }

    /// `SqueezeEdge` moves one rail vertex use at a time: a closed rail at the vertex to
    /// delete keeps its other end there when the loop stops with `SM_ERR` at a non-rail
    /// edge that is not the corner's (reviewer's scenario: rail use, missing edge, rail
    /// use).
    #[test]
    fn squeeze_moves_one_end_of_a_closed_rail_per_vertex_use() {
        use crate::blend::fillet_geom::p1::{FilletEdge, FilletVertex};
        use crate::topology::{Edgeuse, EdgeuseOwner, Vertexuse, VertexuseOwner};

        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let b = fb.brep_mut();
        let d = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let kv = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let rail = b.add_edge(d, d).unwrap();
        let squeezed = b.add_edge(d, kv).unwrap();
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
            vu
        };
        // the deleted vertex's uses in order: the rail's first use, the squeezed (non-rail,
        // not the corner's) edge's use, the rail's second use
        let r0_vu = add_eu(b, rail, OrientType::Same, d);
        let _s0_vu = add_eu(b, squeezed, OrientType::Same, d);
        let r1_vu = add_eu(b, rail, OrientType::Opposite, d);
        let _s1_vu = add_eu(b, squeezed, OrientType::Opposite, kv);
        let mut fv = FilletVertex::new(&k, None);
        fv.set_status(FilStatus::ToBeDeleted);
        fb.insert_fillet_vertex(d, fv);
        fb.insert_fillet_vertex(kv, FilletVertex::new(&k, None));
        let mut fe = FilletEdge::with_corner(None);
        fe.set_fillet_edge_type(FilletEdgeType::Rail);
        fb.insert_fillet_edge(rail, fe);
        fb.insert_fillet_edge(squeezed, FilletEdge::with_corner(None));
        fb.add_edge(rail);
        fb.add_edge(squeezed);

        let mut c = FilletCorner::new(FilletCornerKind::NByTwo, None, None, None, 1e-3, 0.1);
        c.vertices = vec![d, kv];
        // the corner's edge list lacks the squeezed edge: SM_ERR at its vertex use
        let r = c.squeeze_edge(&mut fb, squeezed);
        let e = r.unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::EdgeNotInCorner,
                entity: Some(EntityRef::Edge(squeezed)),
            }),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        let b = fb.brep();
        assert_eq!(b.edge(rail).unwrap().vertices, [kv, d]);
        assert_eq!(b.vertexuse(r0_vu).unwrap().vertex, Some(kv));
        assert_eq!(b.vertexuse(r1_vu).unwrap().vertex, Some(d));
        assert_eq!(b.vertex(d).unwrap().vertexuses.len(), 2);
        assert_eq!(b.vertex(kv).unwrap().vertexuses.len(), 2);
    }
    /// `CheckAndFixDegeneracy` refines a vertex's UV point only with a computed one, as
    /// the fork does (tangency-labs/smlib 66b02de) and the default kernel now does: a
    /// degenerate corner whose rail's original face has no surface (the projection fails
    /// with `SM_ERR_NULL_POINTER`) still merges, keeps the UV position it had, is marked
    /// degenerate and returns `TRUE`. Upstream wrote `SM_UNDEF_DOUBLE` there.
    #[test]
    fn degeneracy_fix_ignores_a_failed_uv_projection() {
        use crate::blend::fillet_geom::p1::{
            FilletEdge, FilletEdgeuse, FilletGeom, FilletGeomType, FilletVertex, FilletVertexuse,
        };
        use crate::topology::{
            Edgeuse, EdgeuseOwner, Face, Faceuse, Loopuse, Vertexuse, VertexuseOwner,
        };

        let mut k = Kernel::default();
        let corner_pnt = Point3::new(1.0, 2.0, 3.0);

        // the filleted B-rep: the corner vertex, used by a loop edge use of a face without
        // surface
        let mut target = Brep::default();
        let shell = target.add_shell().unwrap();
        let face = target.add_face_record(Face::new(shell)).unwrap();
        let fu = target
            .add_faceuse_record(Faceuse {
                shell: Some(shell),
                face: Some(face),
                ..Faceuse::default()
            })
            .unwrap();
        target.face_mut(face).unwrap().faceuse = Some(fu);
        let lu = target
            .add_loopuse_record(Loopuse {
                faceuse: Some(fu),
                ..Loopuse::default()
            })
            .unwrap();
        let cv = target.add_vertex(corner_pnt).unwrap();
        let teu = target
            .add_edgeuse_record(Edgeuse {
                owner: EdgeuseOwner::Loopuse(Some(lu)),
                ..Edgeuse::default()
            })
            .unwrap();
        let tvu = target
            .add_vertexuse_record(Vertexuse {
                vertex: Some(cv),
                owner: VertexuseOwner::Edgeuse(Some(teu)),
                ..Vertexuse::default()
            })
            .unwrap();
        target.edgeuse_mut(teu).unwrap().vertexuse = Some(tvu);
        target.vertex_mut(cv).unwrap().vertexuses.push(tvu);

        // the pseudo B-rep: one processed corner vertex at the corner point, the end of a
        // rail on that face whose edge use's geometry has the solver
        let mut fb = FilletBrep::new();
        let g = {
            let mut g = FilletGeom::new(&k, None, FilletGeomType::Default).unwrap();
            g.solver = Some(FilletSolverId(0));
            fb.add_geom(g)
        };
        let b = fb.brep_mut();
        let fv0 = b.add_vertex(corner_pnt).unwrap();
        let far = b.add_vertex(Point3::new(5.0, 0.0, 0.0)).unwrap();
        let rail = b.add_edge(fv0, far).unwrap();
        let eu = b
            .add_edgeuse_record(Edgeuse {
                edge: Some(rail),
                ..Edgeuse::default()
            })
            .unwrap();
        let vu = b
            .add_vertexuse_record(Vertexuse {
                vertex: Some(fv0),
                owner: VertexuseOwner::Edgeuse(Some(eu)),
                ..Vertexuse::default()
            })
            .unwrap();
        b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
        b.edge_mut(rail).unwrap().edgeuses.push(eu);
        b.vertex_mut(fv0).unwrap().vertexuses.push(vu);
        let mut fv = FilletVertex::new(&k, None);
        fv.set_status(FilStatus::Processed);
        fb.insert_fillet_vertex(fv0, fv);
        fb.insert_fillet_vertex(far, FilletVertex::new(&k, None));
        let mut fe = FilletEdge::with_corner(None);
        fe.set_fillet_edge_type(FilletEdgeType::Rail);
        fe.orig_face = Some(face);
        fb.insert_fillet_edge(rail, fe);
        fb.insert_fillet_edgeuse(
            eu,
            FilletEdgeuse {
                fillet_geom: Some(g),
            },
        );
        fb.insert_fillet_vertexuse(vu, FilletVertexuse::new());
        let original_uv = Point2::new(4.0, 5.0);
        *fb.fillet_vertexuse_mut(vu)
            .unwrap()
            .tsect_pnt_mut()
            .uv_pos_mut(SrfIndex::First) = original_uv;

        let solvers = [FilletSolver::new(1e-3, 1e-3, 0.01)];
        let mut exec = FilletExecutiveData::default();
        let mut c = FilletCorner::new(FilletCornerKind::NByTwo, Some(cv), None, None, 1e-3, 0.1);
        c.vertices = vec![fv0];
        let r = {
            let mut env = CornerEnv {
                k: &mut k,
                target: &mut target,
                pseudo: &mut fb,
                exec: &mut exec,
                corner: None,
                solvers: &mut [],
                fillet: None,
            };
            c.check_and_fix_degeneracy(&mut env, &solvers)
        };
        // fork 66b02de: only a computed UV point refines the position, and the
        // corner is still degenerate
        assert!(vertexuse::compute_uv_point(&k, &mut target, tvu, true).is_err());
        assert!(r.unwrap());
        assert!(c.degenerate);
        assert_eq!(c.vertices, vec![fv0]);
        let tp = fb.fillet_vertexuse(vu).unwrap().tsect_pnt();
        assert_eq!(tp.uv_pos(SrfIndex::First), original_uv);
        assert_eq!(
            fb.fillet_vertex(fv0).unwrap().fillet_vertex_type(),
            FilletVertexType::OnVertex
        );
    }
    use crate::error::SM_ERR;

    #[test]
    fn planar_surface_point_counts() {
        let k = Kernel::default();
        let p = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        assert!(create_planar_surface(&k, &p[..3], 0.0).is_ok());
        assert!(create_planar_surface(&k, &p, 0.0).is_ok());
        let e = create_planar_surface(&k, &p[..2], 0.0).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(
                CornerPatchMiss::PlanarPatchPointCount { points: 2 }
            )),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        let line = [p[0], p[1], Point3::new(2.0, 0.0, 0.0)];
        assert!(create_planar_surface(&k, &line, 0.0).is_err());
    }

    #[test]
    fn audit_483_corner_tangency_is_none_without_a_tangent() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let e = b.edges().ids().next().unwrap();
        let v = edge::start_vertex(&b, e).unwrap().unwrap();
        let curve = Curve::from(BSplineCurve::default());
        b.edge_mut(e).unwrap().curve = Some(curve.clone());
        let _evaluation_fails = curve
            .evaluate(&k, b.edge(e).unwrap().interval.min(), 1, true, true)
            .unwrap_err();
        // fork 66b02de: a tangent that cannot be evaluated is no tangency (upstream
        // tested the unset SM_UNDEF_DOUBLE tangents, about 1e-61, shorter than
        // SM_EFF_ZERO, and found none either)
        assert_eq!(
            test_g1_continuity(&k, &b, Some(v), Some(e), Some(e), 2.0).unwrap(),
            (false, None)
        );
        assert_eq!(
            test_g1_continuity(&k, &b, None, Some(e), Some(e), 2.0).unwrap(),
            (false, None)
        );
        // Degenerate but successfully evaluated tangents are a valid false result.
        b.edge_mut(e).unwrap().curve =
            Some(BSplineCurve::create_point_curve(Vec3::ZERO).unwrap().into());
        assert_eq!(
            test_g1_continuity(&k, &b, Some(v), Some(e), Some(e), 2.0).unwrap(),
            (false, None)
        );
    }

    #[test]
    fn fillet_radius_quarter_turn() {
        // normals at right angles, points sqrt(2) apart: radius 1, span PI/2
        let (r, a) = fillet_radius(
            Point3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            -1.0,
        )
        .unwrap();
        assert!((a - PI / 2.0).abs() < 1e-12);
        assert!((r - 1.0).abs() < 1e-12);
    }

    #[test]
    fn missing_inputs() {
        let b = Brep::default();
        let k = Kernel::default();
        assert_eq!(
            test_g1_continuity(&k, &b, None, None, None, 1.0).unwrap(),
            (false, None)
        );
        assert_eq!(face_by_two_edgeuses(&b, None, None, None).unwrap(), None);
        let k = Kernel::default();
        assert!(create_srf_of_revolution(&k, &[], 0, 0.0).is_err());
    }

    /// A corner loop of a quarter circle, `(1, 0, 0)` to `(0, 1, 0)` about Z, and two
    /// lazy lines (`Line::from_points`, no NURB yet, as upstream's two-point `SmLine`):
    /// `(0, 1, 0)`–`(0, 0, 1)` after the arc and the generator `(0, 0, 1)`–`(1, 0, 0)`
    /// before it. The generator revolved about the arc's axis is the cone
    /// `sqrt(x² + y²) + z = 1`, and the line after the arc lies on it.
    #[test]
    fn a_lazy_line_generator_fills_a_corner_by_revolution() {
        for fixes in [
            crate::kernel::UpstreamFixes::default(),
            crate::kernel::UpstreamFixes::all(),
        ] {
            let k = Kernel {
                fixes,
                ..Kernel::default()
            };
            let h = 0.5_f64.sqrt();
            let arc = crate::curve::ellipse::Ellipse::circle_from_3_points(
                &k,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(h, h, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                3,
                false,
            )
            .unwrap();
            let after =
                Line::from_points(Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 1.0), 3);
            let gen = Line::from_points(Point3::new(0.0, 0.0, 1.0), Point3::new(1.0, 0.0, 0.0), 3);
            assert!(gen.base().gw_nurb().is_none());
            let curves = [Curve::from(arc), Curve::from(after), Curve::from(gen)];
            let s = create_srf_of_revolution(&k, &curves, 0, 1e-6).unwrap();
            let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
            for (fu, fv) in [(0.25, 0.5), (0.5, 0.25), (0.75, 0.75)] {
                let uv = Point2::new(
                    dom.min().x + fu * (dom.max().x - dom.min().x),
                    dom.min().y + fv * (dom.max().y - dom.min().y),
                );
                let p = s.evaluate_point(&k, uv).unwrap();
                let on = det::hypot(p.x, p.y) + p.z - 1.0;
                assert!(on.abs() <= 1e-9, "{p:?} is {on:e} off the cone");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
