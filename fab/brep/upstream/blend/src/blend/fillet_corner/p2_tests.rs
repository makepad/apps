
    use super::*;
    use crate::math::det;

    /// A G^n section certificate that spent its work budget inside a corner's surface
    /// (`make_{variable,constant}_radius_fillet_with`, the analytic corner) is passed on,
    /// never read as a soft FALSE that makes the corner another way.
    #[test]
    fn a_certificate_past_its_budget_passes_the_corner_s_soft_statuses() {
        let e = SolidError::blend(
            "t",
            BlendFailure::NotCertified {
                halvings: 1,
                stations: 2,
            },
        );
        assert_eq!(soft::<()>(Err(e.clone())), Err(e.clone()));
        assert_eq!(soft(Ok(2)), Ok(Some(2)));
        assert_eq!(soft::<()>(Err(SolidError::sm_err("t"))), Ok(None));
    }

    /// A rail's or the corner's face without its surface (the corner sites through
    /// `no_surface`) is the body's [`BlendFailure::FaceHasNoSurface`] at that face, class
    /// invalid input, with the C++ `NER` status `SM_ERR_NULL_POINTER`.
    #[test]
    fn a_corner_face_without_surface_is_face_has_no_surface_at_the_face() {
        let face = FaceId::from_index(4);
        let e = no_surface("blend::fillet_corner::p2", face);
        assert_eq!(e.blend_failure(), Some(&BlendFailure::FaceHasNoSurface));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.entity(), Some(EntityRef::Face(face)));
        assert!(!e.is_defect());
    }

    /// A fillet geometry without its fillet surface (the variable-radius corner's primary
    /// and opposite fillets, through `no_fillet_surface`) is the solver's
    /// [`SolverFailure::FilletGeomWithoutSurface`] naming that geometry, at the corner's
    /// edge, class invalid input, with the C++ `NER` status `SM_ERR_NULL_POINTER`.
    #[test]
    fn a_corner_fillet_geometry_without_surface_is_the_solver_failure() {
        let fillet_geom = FilletGeomId(7);
        let edge = EdgeId::from_index(2);
        let e = no_fillet_surface("blend::fillet_corner::p2", fillet_geom, edge);
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::Solver(
                SolverFailure::FilletGeomWithoutSurface { fillet_geom }
            ))
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.entity(), Some(EntityRef::Edge(edge)));
        assert!(!e.is_defect());
        assert!(e.to_string().contains("has no fillet surface"), "{e}");
    }
    use crate::blend::fillet_corner::p3::FilletCornerKind;
    use crate::curve::line::Line;
    use crate::primitive::api_curves::create_analytic_circle;
    use crate::surface::surface::SurfaceKind;
    use crate::topology::Edgeuse;

    /// A pseudo B-rep with `n` fillet vertices on a circle and `n` curveless fillet edges
    /// joining them in a loop, and a corner of `kind` over them.
    fn loop_corner(kind: FilletCornerKind, n: usize) -> (FilletBrep, FilletCorner) {
        let k = Kernel::default();
        let mut pseudo = FilletBrep::new();
        let mut verts = Vec::new();
        for i in 0..n {
            let a = std::f64::consts::TAU * (i as f64) / (n as f64);
            let v = pseudo
                .brep_mut()
                .add_vertex(Point3::new(det::cos(a), det::sin(a), 0.0))
                .unwrap();
            let mut fv = FilletVertex::new(&k, None);
            fv.set_fillet_vertex_type(FilletVertexType::RailXRail);
            pseudo.insert_fillet_vertex(v, fv);
            verts.push(v);
        }
        let mut c = FilletCorner::new(kind, None, None, None, 1e-3, 0.1);
        for i in 0..n {
            let e = pseudo
                .make_fillet_edge(Some(verts[i]), Some(verts[(i + 1) % n]), None)
                .unwrap();
            c.edges.push(e);
        }
        c.vertices = verts;
        (pseudo, c)
    }

    fn with_env<T>(pseudo: &mut FilletBrep, run: impl FnOnce(&mut CornerEnv<'_>) -> T) -> T {
        let mut k = Kernel::default();
        let mut target = Brep::new();
        let mut exec = FilletExecutiveData::default();
        let mut env = CornerEnv {
            k: &mut k,
            target: &mut target,
            pseudo,
            exec: &mut exec,
            corner: None,
            solvers: &mut [],
            fillet: None,
        };
        run(&mut env)
    }

    /// The corner members `MakeAnalyticCornerSurface` may edit: its vertex and edge
    /// counts, and each fillet edge's type, status and curve (`None`: no curve,
    /// `Some(true)`: a line, `Some(false)`: another kind).
    #[derive(Debug, PartialEq, Eq)]
    struct CornerState {
        vertices: usize,
        edges: usize,
        per_edge: Vec<(FilletEdgeType, FilStatus, Option<bool>)>,
    }

    fn corner_state(pseudo: &FilletBrep, c: &FilletCorner) -> CornerState {
        CornerState {
            vertices: c.vertices.len(),
            edges: c.edges.len(),
            per_edge: c
                .edges
                .iter()
                .map(|&e| {
                    let fe = pseudo.fillet_edge(e).unwrap();
                    let line = pseudo
                        .brep()
                        .edge(e)
                        .unwrap()
                        .curve
                        .as_ref()
                        .map(|c| matches!(c.kind(), CurveKind::Line(_)));
                    (fe.fillet_edge_type(), fe.status(), line)
                })
                .collect(),
        }
    }

    /// The [`loop_corner`] model as a chamfer whose edges are the real lines between
    /// consecutive vertices (three of them make a plane).
    fn line_chamfer_corner(n: usize) -> (FilletBrep, FilletCorner) {
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, n);
        c.chamfer = true;
        for i in 0..n {
            let start = pseudo.vertex_point(c.vertices[i]).unwrap();
            let end = pseudo.vertex_point(c.vertices[(i + 1) % n]).unwrap();
            let curve = Curve::from(Line::from_points(start, end, 3));
            pseudo.brep_mut().edge_mut(c.edges[i]).unwrap().curve = Some(curve);
        }
        (pseudo, c)
    }

    /// The three-line [`line_chamfer_corner`] whose first edge is a rail-rail
    /// interpolating arc (a unit circle) with `original_face`.
    fn arc_chamfer_corner(original_face: Option<FaceId>) -> (FilletBrep, FilletCorner) {
        let k = Kernel::default();
        let (mut pseudo, c) = line_chamfer_corner(3);
        let e = c.edges[0];
        let circle = Curve::from(create_analytic_circle(&k, Point3::ZERO, 1.0).unwrap());
        pseudo.brep_mut().edge_mut(e).unwrap().curve = Some(circle);
        let fe = pseudo.fillet_edge_mut(e).unwrap();
        fe.set_fillet_edge_type(FilletEdgeType::RailRailInterpolation);
        fe.set_original_face(original_face);
        (pseudo, c)
    }

    #[test]
    fn analytic_corner_surface_needs_three_or_four_edges() {
        for n in [2, 5] {
            let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, n);
            let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
            assert!(!r.unwrap());
            assert!(c.surfaces.is_empty());
        }
    }

    /// An edge without curve exits through `SER(SM_ERR)`: no surface is made, so the
    /// result is `FALSE` (upstream reads the status as `TRUE` and skips the Coons
    /// patch) and the corner's state is unchanged (WR-254).
    #[test]
    fn analytic_corner_surface_reads_a_failing_status_as_false() {
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 3);
        let before = corner_state(&pseudo, &c);
        let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
        assert!(!r.unwrap());
        assert!(c.surfaces.is_empty());
        assert_eq!(corner_state(&pseudo, &c), before);

        // the FALSE comes from the SER arm: the inner exit is an upstream status
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 3);
        let inner = with_env(&mut pseudo, |env| {
            env.with_patch_env(|env| c.analytic_corner_surface(env))
        });
        let e = inner.unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR), "{e:?}");
        assert!(c.surfaces.is_empty());
    }

    /// A corner edge whose curve has no B-spline form (a composite) is a corner the
    /// analytic surface does not make: the miss names the curve's kind and the failure
    /// names the edge.
    #[test]
    fn analytic_corner_surface_names_the_edge_of_a_curve_without_b_spline_form() {
        use crate::curve::composite_curve::CompositeCurve;
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 3);
        let edge = c.edges[0];
        pseudo.brep_mut().edge_mut(edge).unwrap().curve = Some(Curve::from(CompositeCurve::new(3)));
        let e = with_env(&mut pseudo, |env| {
            env.with_patch_env(|env| c.analytic_corner_surface(env))
        })
        .unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(
                CornerPatchMiss::CurveNotBSpline { kind: "composite" }
            )),
            "{e:?}"
        );
        assert_eq!(e.entity(), Some(EntityRef::Edge(edge)), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR), "{e:?}");
        assert!(c.surfaces.is_empty());
    }

    /// The 3x2 corner patch reads a corner and a pseudo-B-rep a caller builds (pub
    /// `FilletCorner::edges`, `FilletBrep::make_fillet_edge`, `set_fillet_edge_type`), so
    /// four edges without its on-edge or on-extended-edge edge, or with the two not
    /// meeting at an on-vertex vertex, are the caller's invalid input, with the statuses
    /// upstream gives them (`SM_ERR_NULL_POINTER`; `SM_ERR`).
    #[test]
    fn corner_patch_3x2_refuses_a_caller_s_four_edges_as_invalid_input() {
        use crate::error::ErrorKind;
        let types = |ends: [FilletEdgeType; 4]| {
            let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ThreeByTwoMixed, 4);
            for (&e, t) in c.edges.iter().zip(ends) {
                pseudo.fillet_edge_mut(e).unwrap().set_fillet_edge_type(t);
            }
            let r = with_env(&mut pseudo, |env| c.create_corner_patch_3x2(env));
            (r.unwrap_err(), c)
        };
        let ext = FilletEdgeType::RailExtension;
        for (ends, input, status) in [
            (
                [ext; 4],
                CornerInput::MixedCornerWithoutOnEdgeEdge,
                SM_ERR_NULL_POINTER,
            ),
            (
                [FilletEdgeType::OnEdge, ext, ext, ext],
                CornerInput::MixedCornerWithoutOnExtendedEdgeEdge,
                SM_ERR_NULL_POINTER,
            ),
        ] {
            let (e, _) = types(ends);
            assert_eq!(
                e.blend_failure(),
                Some(&BlendFailure::CornerInputInvalid {
                    input,
                    entity: None
                }),
                "{e:?}"
            );
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e:?}");
            assert!(!e.is_defect(), "{e:?}");
            assert_eq!(e.upstream_status(), Some(status), "{e:?}");
        }
        // both edges there, but the on-edge edge starts at a rail-cross-rail vertex, not
        // an on-vertex one
        let (e, c) = types([
            FilletEdgeType::OnEdge,
            ext,
            FilletEdgeType::OnExtendEdge,
            ext,
        ]);
        let at = EntityRef::Vertex(c.vertices[0]);
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::MixedCornerEdgesDoNotMeet,
                entity: Some(at),
            }),
            "{e:?}"
        );
        assert_eq!(e.entity(), Some(at));
        assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR), "{e:?}");
    }

    /// After a failing analytic exit, `CreateCornerPatch` goes on to the Coons patch
    /// (WR-254), which needs every side's 3D curve. The exits here leave a side
    /// without one (an edge with no curve; a chamfer's arc whose curve was deleted to be
    /// recomputed), so the patch refuses with `SM_ERR_NULL_POINTER` where upstream
    /// reported success with no surface and no face.
    #[test]
    fn corner_patch_after_a_failing_analytic_exit_refuses_without_a_boundary_curve() {
        use crate::error::blend::BlendFailure;
        let arc_chamfer = || arc_chamfer_corner(None);

        // the chamfer's exit: NER on the missing original face, after the arc's curve
        // was deleted
        let (mut pseudo, mut c) = arc_chamfer();
        let inner = with_env(&mut pseudo, |env| {
            env.with_patch_env(|env| c.analytic_corner_surface(env))
        });
        let e = inner.unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::FilletSetUpInvalid(FilletSetUp::OriginalFace)),
            "{e:?}"
        );
        assert_eq!(e.entity(), Some(EntityRef::Edge(c.edges[0])), "{e:?}");
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert!(pseudo.brep().edge(c.edges[0]).unwrap().curve.is_none());

        for (name, (mut pseudo, mut c)) in [
            ("curveless", loop_corner(FilletCornerKind::ConvexNByN, 3)),
            ("arc chamfer", arc_chamfer()),
        ] {
            c.extended_surface_patch = false;
            let r = with_env(&mut pseudo, |env| c.create_corner_patch_default(env));
            let e = r.unwrap_err();
            assert!(
                matches!(
                    e.blend_failure(),
                    Some(BlendFailure::CornerInputInvalid {
                        input: CornerInput::EdgeWithoutCurve,
                        entity: Some(EntityRef::Edge(_)),
                    })
                ),
                "{name}: {e:?}"
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{name}");
            assert!(!e.is_defect(), "{name}");
            assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER), "{name}");
            assert!(c.surfaces.is_empty(), "{name}");
            assert!(c.surface_faces.is_empty(), "{name}");
        }
    }

    #[test]
    fn analytic_corner_surface_skips_cubic_rail_rail_interpolation() {
        // (the first edge: an edge without curve before it would exit through SER)
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 4);
        let e = c.edges[0];
        let fe = pseudo.fillet_edge_mut(e).unwrap();
        fe.set_fillet_edge_type(FilletEdgeType::RailRailInterpolation);
        fe.set_status(FilStatus::CubicRailRailInterpolate);
        let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
        assert!(!r.unwrap());
    }

    /// The corner's genuine `FALSE` controls (two or five edges, a cubic rail-rail
    /// interpolation) stay `FALSE`, with no surface and the corner's state unchanged.
    #[test]
    fn analytic_corner_surface_keeps_the_false_controls() {
        for n in [2, 5] {
            let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, n);
            let before = corner_state(&pseudo, &c);
            let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
            assert!(!r.unwrap(), "{n} edges");
            assert!(c.surfaces.is_empty());
            assert_eq!(corner_state(&pseudo, &c), before);
        }

        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 4);
        let e = c.edges[0];
        let fe = pseudo.fillet_edge_mut(e).unwrap();
        fe.set_fillet_edge_type(FilletEdgeType::RailRailInterpolation);
        fe.set_status(FilStatus::CubicRailRailInterpolate);
        let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
        assert!(!r.unwrap(), "cubic rail-rail");
        assert!(c.surfaces.is_empty());
    }

    /// Only the upstream-status exits read as `FALSE`: a non-linear chamfer edge
    /// without fillet geometry still reaches the port's null-dereference
    /// `InvalidInput`.
    #[test]
    fn analytic_corner_surface_keeps_invalid_input() {
        let k = Kernel::default();
        let (mut pseudo, mut c) = line_chamfer_corner(3);
        let e = c.edges[0];
        let circle = Curve::from(create_analytic_circle(&k, Point3::ZERO, 1.0).unwrap());
        pseudo.brep_mut().edge_mut(e).unwrap().curve = Some(circle);
        let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
    }

    /// An exit no upstream status stands for is passed on, never read as a made
    /// surface: here the chamfer's arc names an original face the target does not have
    /// (`NotFound`), after its curve was deleted to be recomputed. Read as `TRUE`, the
    /// corner skipped the Coons patch and reported success with no surface and no face.
    #[test]
    fn analytic_corner_surface_passes_on_an_exit_without_upstream_status() {
        let missing_face = FaceId::from_index(u32::MAX);
        let is_missing_face = |e: &SolidError| match e {
            SolidError::NotFound { entity, .. } => *entity == EntityRef::Face(missing_face),
            _ => false,
        };

        let (mut pseudo, mut c) = arc_chamfer_corner(Some(missing_face));
        let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
        let e = r.unwrap_err();
        assert!(is_missing_face(&e), "{e:?}");
        assert_eq!(e.upstream_status(), None, "{e:?}");
        assert!(c.surfaces.is_empty());
        assert!(pseudo.brep().edge(c.edges[0]).unwrap().curve.is_none());

        // the corner patch passes it on too, with no surface and no face
        let (mut pseudo, mut c) = arc_chamfer_corner(Some(missing_face));
        c.extended_surface_patch = false;
        let r = with_env(&mut pseudo, |env| c.create_corner_patch_default(env));
        let e = r.unwrap_err();
        assert!(is_missing_face(&e), "{e:?}");
        assert!(c.surfaces.is_empty());
        assert!(c.surface_faces.is_empty());
    }

    /// A chamfer of three real lines makes one surface, reported `TRUE`, that lies in
    /// the plane through the corner's three vertices (closed form: the signed distance
    /// of each evaluated point from that plane), with the corner's state unchanged.
    #[test]
    fn analytic_corner_surface_makes_the_chamfer_plane() {
        let (mut pseudo, mut c) = line_chamfer_corner(3);
        let before = corner_state(&pseudo, &c);
        let p: Vec<Point3> = (0..3)
            .map(|i| pseudo.vertex_point(c.vertices[i]).unwrap())
            .collect();
        let r = with_env(&mut pseudo, |env| c.make_analytic_corner_surface(env));
        assert!(r.unwrap());
        assert_eq!(c.surfaces.len(), 1);
        assert_eq!(corner_state(&pseudo, &c), before);

        let s = &c.surfaces[0];
        assert!(matches!(s.kind(), SurfaceKind::Plane(_)), "{:?}", s.kind());
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        let n_len = n.length();
        assert!(n_len > 0.0);
        let scale = p
            .iter()
            .map(|q| (*q - Point3::ZERO).length())
            .fold(1.0, f64::max);
        let k = Kernel::default();
        for uv in [
            Point2::new(0.0, 0.0),
            Point2::new(0.3, 0.7),
            Point2::new(-0.4, 0.2),
        ] {
            let q = s.evaluate_point(&k, uv).unwrap();
            let dist = (q - p[0]).dot(n) / n_len;
            assert!(
                dist.abs() <= 1e-12 * scale,
                "{uv:?}: {q:?} is {dist} off the plane"
            );
        }
    }

    #[test]
    fn variable_radius_fillet_needs_four_edges_and_an_interpolation() {
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 3);
        let e = with_env(&mut pseudo, |env| c.make_variable_radius_fillet(env)).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(
                CornerPatchMiss::VariableRadiusNotFourSides
            )),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported, "{e:?}");
        // four edges, none a rail-rail interpolation
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 4);
        let e = with_env(&mut pseudo, |env| c.make_variable_radius_fillet(env)).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(
                CornerPatchMiss::VariableRadiusWithoutInterpolation
            )),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
    }

    /// A variable-radius conversion whose re-solve fails is reported as the failure
    /// `unable` builds (here the conversion's named miss: operation, cause, status), keeping
    /// the re-solve's error as its cause, which decides whether it is a defect or a refusal
    /// (#13790).
    #[test]
    fn a_failed_variable_radius_re_solve_keeps_its_error() {
        use crate::blend::fillet_executive::NoRoomReason;
        let miss = BlendFailure::CornerPatchNotMade(CornerPatchMiss::VariableRadiusReSolveFailed);
        for cause in [
            SolidError::blend(
                "re-solve",
                BlendFailure::NoRoom(NoRoomReason::BallDoesNotFit),
            ),
            SolidError::blend("re-solve", BlendFailure::StageFailed),
            SolidError::sm_err("re-solve"),
        ] {
            let unable = || patch_miss(OP_VAR_RAD, CornerPatchMiss::VariableRadiusReSolveFailed);
            let e = super::super::p1::re_solved(Err(cause.clone()), unable).unwrap_err();
            assert_eq!(e.operation(), OP_VAR_RAD, "{e:?}");
            assert_eq!(e.blend_failure(), Some(&miss), "{e:?}");
            assert_eq!(e.sm_status(), Some(SM_ERR), "{e:?}");
            assert_eq!(e.kind(), crate::error::ErrorKind::Failed, "{e:?}");
            assert_eq!(e.cause(), Some(&cause), "{e:?}");
            assert_eq!(
                e.to_string(),
                format!("{OP_VAR_RAD}: failed: VariableRadiusReSolveFailed; caused by {cause}")
            );
            assert_eq!(e.is_defect(), cause.is_defect(), "{e:?}");
            assert_eq!(e.is_refusal(), cause.is_refusal(), "{e:?}");
        }
    }

    #[test]
    fn convex_nxn_topology_leaves_larger_corners_and_rejects_other_vertices() {
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 4);
        with_env(&mut pseudo, |env| c.adjust_topology_convex_nxn(env)).unwrap();
        assert_eq!((c.vertices.len(), c.edges.len()), (4, 4));
        assert!(!c.topology_adjusted);

        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConvexNByN, 3);
        pseudo
            .fillet_vertex_mut(c.vertices[1])
            .unwrap()
            .set_fillet_vertex_type(FilletVertexType::Mate);
        let e = with_env(&mut pseudo, |env| c.adjust_topology_convex_nxn(env)).unwrap_err();
        // the first vertex is rail-rail but the caller set it on no face
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::FilletSetUpInvalid(
                FilletSetUp::PointClassFace
            )),
            "{e:?}"
        );
        assert_eq!(e.entity(), Some(EntityRef::Vertex(c.vertices[0])));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    /// Three `SM_FV_RAIL_X_RAIL` vertices on faces with no cross sections: no candidate
    /// (the `SM_UNDEF_DOUBLE` iso-edge estimates have equal lengths and no distance).
    #[test]
    fn convex_nxn_topology_without_cross_sections_is_unchanged() {
        let (mut pseudo, mut c) = loop_corner(FilletCornerKind::ConcaveNByN, 3);
        for &v in &c.vertices {
            pseudo.fillet_vertex_mut(v).unwrap().set_point_class(
                PointClassType::Face,
                Some(EntityRef::Face(FaceId::from_index(0))),
            );
        }
        with_env(&mut pseudo, |env| c.adjust_topology_convex_nxn(env)).unwrap();
        assert_eq!((c.vertices.len(), c.edges.len()), (3, 3));
        assert!(!c.topology_adjusted);
    }

    #[test]
    fn empty_edge_use_list_is_invalid_input() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let v = VertexId::from_index(0);
        let r = find_concave_edgeuses(&k, &mut b, v, &[]);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
    }

    /// The difftest refusal arm: a pair edge use without edge (so without radial) is the
    /// `InvalidInput` of a null dereference upstream, which the runner reports as `refused`.
    #[test]
    fn edge_use_without_edge_is_invalid_input() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let eu = b.add_edgeuse_record(Edgeuse::default()).unwrap();
        let v = VertexId::from_index(0);
        let r = find_concave_edgeuses(&k, &mut b, v, &[eu]);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
    }

    /// #30530: when both flanking cross-sections share radius `r` and `opposite_rad` matches `r`
    /// within floating-point rounding (`±1e-14`), `corner_fillet_law` returns a constant `r`
    /// linear law regardless of sign of `opposite_rad - r`; when `opposite_rad` is genuinely
    /// smaller, or when flanking radii differ and `opposite_rad` sits at `max(start, end)`,
    /// it returns `OppositeRadiusNotLarger`.
    #[test]
    fn corner_fillet_law_handles_equal_radii_without_rounding_flip() {
        use crate::geom::extent1d::Extent1d;
        let r = 0.9_f64;
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        for opp in [r - 6.66e-16, r, r + 1.99e-14, 1.5] {
            let mut law = corner_fillet_law(r, r, opp, PI / 2.0).unwrap();
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let v = law.evaluate(t, &ivl, false).unwrap();
                assert!((v[0] - r).abs() < 1e-12, "opp={opp} t={t}: got {}", v[0]);
            }
        }
        // Genuinely smaller opposite radius is refused.
        let err = corner_fillet_law(r, r, 0.5, PI / 2.0).unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CornerPatchNotMade(
                CornerPatchMiss::OppositeRadiusNotLarger
            ))
        );
        // Unequal flanking radii with opposite_rad sitting at max(start, end) ± rounding is refused
        // instead of producing a degenerate zero-axis ellipse.
        for opp in [0.9 - 1e-14, 0.9, 0.9 + 1e-14] {
            let err = corner_fillet_law(0.5, 0.9, opp, PI / 2.0).unwrap_err();
            assert_eq!(
                err.blend_failure(),
                Some(&BlendFailure::CornerPatchNotMade(
                    CornerPatchMiss::OppositeRadiusNotLarger
                ))
            );
        }
        // Unequal flanking radii with strictly larger opposite radius uses the elliptical blend.
        let mut law = corner_fillet_law(0.5, 0.9, 1.5, PI / 2.0).unwrap();
        let v0 = law.evaluate(0.0, &ivl, false).unwrap();
        let v1 = law.evaluate(1.0, &ivl, false).unwrap();
        assert!((v0[0] - 0.5).abs() < 1e-6, "start {}", v0[0]);
        assert!((v1[0] - 0.9).abs() < 1e-6, "end {}", v1[0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
