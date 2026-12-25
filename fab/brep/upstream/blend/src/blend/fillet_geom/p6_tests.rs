
    use super::*;
    use crate::blend::fillet_solver::p1::FilletExecutiveRef;
    use crate::error::blend::BlendFailure;
    use crate::error::{ErrorKind, SM_ERR, SM_ERR_NULL_POINTER};
    use crate::geom::attribute::ObjectKey;
    use crate::geom::context::ALL_MARKS;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::topology::{Edgeuse, Vertexuse, VertexuseOwner};

    use super::super::p1::{
        FilletEdgeuse, FilletGeom, FilletGeomType, FilletSolverId, FilletVertex, FilletVertexuse,
    };

    fn code(e: &SolidError) -> Option<i32> {
        e.upstream_status()
    }

    fn failure(e: &SolidError) -> (Option<&BlendFailure>, Option<i32>) {
        (e.blend_failure(), e.upstream_status())
    }

    fn vertex(fb: &mut FilletBrep, k: &Kernel, p: Point3) -> VertexId {
        let v = fb.brep_mut().add_vertex(p).unwrap();
        fb.insert_fillet_vertex(v, FilletVertex::new(k, None));
        v
    }

    /// A pseudo-B-rep edge from `vs` to `ve` with two edge uses (`SAME` at `vs`,
    /// `OPPOSITE` at `ve`) and their vertex uses.
    fn edge_with_uses(
        fb: &mut FilletBrep,
        vs: VertexId,
        ve: VertexId,
        edge_type: FilletEdgeType,
    ) -> (EdgeId, [EdgeuseId; 2]) {
        let e = fb.new_fillet_edge(vs, ve, None).unwrap();
        fb.fillet_edge_mut(e)
            .unwrap()
            .set_fillet_edge_type(edge_type);
        let mut eus = Vec::new();
        for (v, o) in [(vs, OrientType::Same), (ve, OrientType::Opposite)] {
            let b = fb.brep_mut();
            let eu = b.add_edgeuse_record(Edgeuse::default()).unwrap();
            let vu = b.add_vertexuse_record(Vertexuse::default()).unwrap();
            let r = b.edgeuse_mut(eu).unwrap();
            r.edge = Some(e);
            r.orientation = o;
            r.vertexuse = Some(vu);
            let u = b.vertexuse_mut(vu).unwrap();
            u.vertex = Some(v);
            u.owner = VertexuseOwner::Edgeuse(Some(eu));
            b.vertex_mut(v).unwrap().vertexuses.push(vu);
            b.edge_mut(e).unwrap().edgeuses.push(eu);
            fb.insert_fillet_edgeuse(eu, FilletEdgeuse::default());
            fb.insert_fillet_vertexuse(vu, FilletVertexuse::new());
            eus.push(eu);
        }
        (e, [eus[0], eus[1]])
    }

    /// A line from `a` to `b` on `[t0, t1]` (dimension 3, or 2 dropping `z`).
    fn line(a: Point3, b: Point3, t0: f64, t1: f64, dim: u64) -> Curve {
        let mut c = BSplineCurve::create_line_segment(dim, a, b).unwrap();
        c.edit_parameterization(&Extent1d::from_min_max(t0, t1))
            .unwrap();
        Curve::from(c)
    }

    /// The bilinear patch `(u, v) -> (u, v, 0)` over the unit square.
    fn flat_patch() -> Surface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 1.0, 0.0, NOW),
            ],
        ];
        let nl = crate::nurbs::srf_basic::Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(
            nl, false,
        ))
    }

    /// A geometry on solver 0 with two rails from `(0, y, 0)` to `(1, y, 0)`, `y` 0 and
    /// 1, each with its line curve; returns the geometry and the rails.
    fn two_rail_geom(fb: &mut FilletBrep, k: &Kernel) -> (FilletGeomId, [EdgeId; 2]) {
        let mut geom = FilletGeom::new(k, None, FilletGeomType::Blends).unwrap();
        geom.solver = Some(FilletSolverId(0));
        let g = fb.add_geom(geom);
        let mut rails = [EdgeId::from_index(0); 2];
        for (i, y) in [0.0, 1.0].into_iter().enumerate() {
            let a = Point3::new(0.0, y, 0.0);
            let b = Point3::new(1.0, y, 0.0);
            let vs = vertex(fb, k, a);
            let ve = vertex(fb, k, b);
            let (rail, eus) = edge_with_uses(fb, vs, ve, FilletEdgeType::Rail);
            fb.brep_mut().edge_mut(rail).unwrap().curve = Some(line(a, b, 0.0, 1.0, 3));
            for eu in eus {
                fb.set_edgeuse_fillet_geom(eu, Some(g)).unwrap();
            }
            fb.geom_mut(g).unwrap().set_rail(i, Some(rail));
            rails[i] = rail;
        }
        (g, rails)
    }

    fn solver(executive: bool) -> FilletSolver {
        let mut s = FilletSolver::new(1e-6, 1e-3, 1e-6);
        s.executive = executive.then_some(FilletExecutiveRef);
        s
    }

    fn tsect(x: f64, dx: f64) -> TsectPnt {
        let mut t = TsectPnt::new();
        *t.crv_pos_mut() = Point3::new(x, 0.0, 0.0);
        *t.crv_deriv_mut() = Vec3::new(dx, 0.0, 0.0);
        t
    }

    #[test]
    fn blending_rail_hermite_canonical_drops_a_control_point() {
        // CalcBlendingRail's Hermite branch: degree 2, four control points, end
        // multiplicities 4 (upstream issue WR-190); CreateCanonical makes a quadratic of
        // three of the points, without the start tangent's
        let herm = HermiteCurve::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            2,
        );
        let cntrl_poly = herm.bezier_points();
        let r = BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 2,
            control_points: &cntrl_poly,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[4, 4],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        });
        let c = r.unwrap();
        assert_eq!(c.degree().unwrap(), 2);
        let pts: Vec<_> = c
            .gw_nurb()
            .unwrap()
            .cpts()
            .iter()
            .map(|p| (p.x, p.y))
            .collect();
        assert_eq!(pts.len(), 3);
        assert_eq!((pts[0], pts[2]), ((0.0, 0.0), (1.0, 1.0)));
        assert!((pts[1].1 - 2.0 / 3.0).abs() < 1e-15 && pts[1].0 == 1.0);
    }

    #[test]
    fn move_tsp_moves_only_out_of_order_points() {
        let pts = [tsect(0.0, 1.0), tsect(1.0, 1.0), tsect(2.0, 1.0)];
        let get = |&i: &usize| Ok(pts[i].clone());

        // in order along the curve: unchanged
        let mut order = vec![0usize, 1, 2];
        move_tsp(&mut order, 0, 2, get).unwrap();
        assert_eq!(order, [0, 1, 2]);

        // out of order: the first moves to the end
        let mut order = vec![2usize, 0, 1];
        move_tsp(&mut order, 0, 2, get).unwrap();
        assert_eq!(order, [0, 1, 2]);

        // two points: swapped
        let mut order = vec![1usize, 0];
        move_tsp(&mut order, 1, 0, get).unwrap();
        assert_eq!(order, [0, 1]);

        // an index past the list: SM_ERR, unchanged
        let mut order = vec![1usize, 0];
        let err = move_tsp(&mut order, 0, 2, get).unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect {
                    why: MOVE_PAST_LIST
                }),
                Some(SM_ERR)
            )
        );
        assert_eq!(order, [1, 0]);
    }

    #[test]
    fn rail_lookups() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, rails) = two_rail_geom(&mut fb, &k);

        // the start and end vertices of each rail
        let v00 = fb.rail_vertex(g, 0, 0).unwrap();
        let v01 = fb.rail_vertex(g, 0, 1).unwrap();
        assert_eq!(Some(v00), edge::vertex(fb.brep(), rails[0]).unwrap());
        assert_eq!(fb.vertex_point(v01).unwrap(), Point3::new(1.0, 0.0, 0.0));

        // the rail of each rail-end vertex use
        for rail in 0..2 {
            for end in 0..2 {
                let vu = fb.rail_vertexuse(g, rail, end).unwrap().unwrap();
                assert_eq!(fb.rail_index_of_vertexuse(g, Some(vu)).unwrap(), rail);
            }
        }

        // a vertex use on another edge: SM_ERR
        let a = vertex(&mut fb, &k, Point3::new(5.0, 5.0, 5.0));
        let b = vertex(&mut fb, &k, Point3::new(6.0, 5.0, 5.0));
        let (_, eus) = edge_with_uses(&mut fb, a, b, FilletEdgeType::CrossSection);
        let other = fb.brep().edgeuse(eus[0]).unwrap().vertexuse.unwrap();
        let err = fb.rail_index_of_vertexuse(g, Some(other)).unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect { why: VU_OFF_RAILS }),
                Some(SM_ERR)
            )
        );
    }

    #[test]
    fn set_up_rail_point_places_an_unprocessed_corner() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, _) = two_rail_geom(&mut fb, &k);

        // without a fillet surface: the point is set, then SM_ERR_NULL_POINTER
        let err = fb.set_up_rail_point(&k, g, 1, 1, 0.25, None).unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect {
                    why: GEOM_NO_SURFACE
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        let v = fb.rail_vertex(g, 1, 1).unwrap();
        assert_eq!(fb.vertex_point(v).unwrap(), Point3::new(0.25, 1.0, 0.0));

        fb.geom_mut(g)
            .unwrap()
            .set_fillet_surface(Some(flat_patch()));
        let mut pc = PointClassification::new(1e-6);
        pc.set_class_object(
            PointClassType::Edge,
            Some(EntityRef::Edge(EdgeId::from_index(0))),
        );
        fb.set_up_rail_point(&k, g, 1, 1, 0.5, Some(&pc)).unwrap();
        let fv = fb.fillet_vertex(v).unwrap();
        assert!(fv.is_processed());
        assert_eq!(fv.fillet_vertex_type(), FilletVertexType::RailXEdgeuse);
        assert_eq!(fb.vertex_point(v).unwrap(), Point3::new(0.5, 1.0, 0.0));
        let vu = fb.rail_vertexuse(g, 1, 1).unwrap().unwrap();
        // the u parameter, at the v of the rail's corner of the domain
        assert_eq!(
            fb.fillet_vertexuse(vu).unwrap().uv_point(),
            Point2::new(0.5, 1.0)
        );

        // processed: nothing changes
        fb.set_up_rail_point(&k, g, 1, 1, 0.75, None).unwrap();
        assert_eq!(fb.vertex_point(v).unwrap(), Point3::new(0.5, 1.0, 0.0));
    }

    #[test]
    fn copy_geom_needs_the_same_solver_and_both_curves() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (a, _) = two_rail_geom(&mut fb, &k);
        let (b, rails_b) = two_rail_geom(&mut fb, &k);
        let solvers = [solver(false)];
        let set_up = BlendFailure::FilletSetUpInvalid;
        let caller_set_up = |err: &SolidError| {
            assert_eq!(err.kind(), ErrorKind::InvalidInput);
            assert!(!err.is_defect());
        };

        // no fillet surface to copy: the caller's set-up, upstream's SM_ERR_NULL_POINTER
        let err = fb.copy_geom(&k, b, a, &solvers).unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&set_up(FilletSetUp::CopySourceSurface)),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        caller_set_up(&err);

        // a fillet surface but no centre line: as above, after the surface is copied
        fb.geom_mut(a)
            .unwrap()
            .set_fillet_surface(Some(flat_patch()));
        let err = fb.copy_geom(&k, b, a, &solvers).unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&set_up(FilletSetUp::CopySourceCentreLine)),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        caller_set_up(&err);
        assert!(fb.geom(b).unwrap().fillet_surface(None).unwrap().is_some());
        fb.geom_mut(b).unwrap().set_fillet_surface(None);

        // both: the rails take the other rails' types, faces and curves
        fb.geom_mut(a).unwrap().center_line_curve = Some(
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.5, 1.0),
                Point3::new(1.0, 0.5, 1.0),
            )
            .unwrap()
            .into(),
        );
        fb.geom_mut(a).unwrap().deviations = [1e-3, 2e-3];
        let rail_a = fb.geom(a).unwrap().rail(0).unwrap();
        fb.fillet_edge_mut(rail_a)
            .unwrap()
            .set_original_face(Some(FaceId::from_index(7)));
        fb.brep_mut().edge_mut(rails_b[0]).unwrap().curve = None;

        // different solvers, with everything else in place: the caller's set-up,
        // upstream's SM_ERR, through both entry points, and nothing is copied
        fb.geom_mut(b).unwrap().solver = Some(FilletSolverId(1));
        for err in [
            fb.copy_geom(&k, b, a, &solvers).unwrap_err(),
            fb.copy_geom_with_solver(&k, b, a, &solvers[0]).unwrap_err(),
        ] {
            assert_eq!(
                failure(&err),
                (Some(&set_up(FilletSetUp::CopySourceSolver)), Some(SM_ERR))
            );
            caller_set_up(&err);
        }
        let gb = fb.geom(b).unwrap();
        assert!(gb.fillet_surface(None).unwrap().is_none() && gb.center_line_curve().is_none());
        fb.geom_mut(b).unwrap().solver = Some(FilletSolverId(0));

        fb.copy_geom(&k, b, a, &solvers).unwrap();
        let gb = fb.geom(b).unwrap();
        assert!(gb.fillet_surface(None).unwrap().is_some() && gb.center_line_curve().is_some());
        assert_eq!(gb.deviations, [1e-3, 2e-3]);
        assert_eq!(
            fb.fillet_edge(rails_b[0]).unwrap().original_face(),
            Some(FaceId::from_index(7))
        );
        assert!(fb.brep().edge(rails_b[0]).unwrap().curve.is_some());
    }

    /// The patch `(u, v) -> (66 u, 1.26 v, 0)` over the unit square: a round 66 long
    /// whose arc is 1.26 long.
    fn round_like_patch() -> Surface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.26, 0.0, NOW),
            ],
            vec![
                CPoint::new(66.0, 0.0, 0.0, NOW),
                CPoint::new(66.0, 1.26, 0.0, NOW),
            ],
        ];
        let nl = crate::nurbs::srf_basic::Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(
            nl, false,
        ))
    }

    /// #18204: the join in UV, on a surface 66 long along u and 1.26 along v with the
    /// tolerance 4e-5 (`uv_tol` 4e-5 / 66 = 6.06e-7). The chain ends at uv (1, 0) and the
    /// side edge starts off it by `gap`. Whether it is joined follows the 3D gap, not
    /// the gap's length in UV alone.
    #[test]
    fn join_in_uv_judges_a_gap_by_its_direction_and_its_3d_length() {
        let k = Kernel::default();
        let tol = 4e-5;
        let uv_tol = tol / 66.0;
        let joined = |gap: [f64; 2]| {
            let mut fb = FilletBrep::new();
            let (g, rails) = two_rail_geom(&mut fb, &k);
            fb.geom_mut(g)
                .unwrap()
                .set_fillet_surface(Some(round_like_patch()));
            let solvers = [FilletSolver::new(tol, 1e-3, 1e-6)];
            let start = fb.rail_vertex(g, 0, 1).unwrap();
            let end = fb.rail_vertex(g, 1, 1).unwrap();
            let (side, eus) = edge_with_uses(&mut fb, start, end, FilletEdgeType::CrossSection);
            fb.brep_mut().edge_mut(side).unwrap().curve = Some(line(
                Point3::new(66.0, 0.0, 0.0),
                Point3::new(66.0, 1.26, 0.0),
                0.0,
                1.0,
                3,
            ));
            fb.brep_mut().edgeuse_mut(eus[0]).unwrap().uv_trim_curve = Some(line(
                Point3::new(1.0 + gap[0], gap[1], 0.0),
                Point3::new(1.0, 1.0, 0.0),
                0.0,
                1.0,
                2,
            ));
            fb.geom_mut(g).unwrap().add_side_fillet_edgeuse(eus[0]);
            let mut c3 = vec![fb.brep().edge(rails[0]).unwrap().curve.clone()];
            let mut cuv = vec![Some(line(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                0.0,
                1.0,
                2,
            ))];
            let mut orients = vec![OrientType::Same];
            let sides = fb.geom(g).unwrap().side_eus.clone();
            join_two_fillet_verts_by_curves(
                &k,
                &fb,
                g,
                Some(start),
                Some(end),
                &sides,
                uv_tol,
                &mut c3,
                &mut cuv,
                &mut orients,
                &solvers,
            )
            .unwrap()
        };
        // no gap, and a gap along u inside uv_tol
        assert!(joined([0.0, 0.0]));
        assert!(joined([5e-7, 0.0]));
        // across the round, 1.6e-5 in UV is 2.0e-5 in 3D, inside the tolerance: joined
        // (upstream skips it, as over 20 * uv_tol = 1.2e-5)
        assert!(joined([0.0, 1.6e-5]));
        assert!(joined([0.0, -1.6e-5]));
        // along u, 2e-5 in UV is 1.3e-3 in 3D: skipped, as upstream
        assert!(!joined([2e-5, 0.0]));
        // both ways at once, (1e-5, 1e-5) is 6.6e-4 in 3D, over 10 * 4e-5: skipped
        assert!(!joined([1e-5, 1e-5]));
        assert!(!joined([-1e-5, 1e-5]));
        // across the round, 1e-3 in UV is 1.26e-3 in 3D: skipped
        assert!(!joined([0.0, 1e-3]));
    }

    #[test]
    fn join_follows_side_edges_in_3d() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, rails) = two_rail_geom(&mut fb, &k);
        let solvers = [solver(false)];
        let start = fb.rail_vertex(g, 0, 1).unwrap();
        let end = fb.rail_vertex(g, 1, 1).unwrap();
        // a side edge from the end of rail 1 back to the end of rail 0 (backwards)
        let (side, eus) = edge_with_uses(&mut fb, end, start, FilletEdgeType::CrossSection);
        fb.brep_mut().edge_mut(side).unwrap().curve = Some(line(
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            0.0,
            1.0,
            3,
        ));
        fb.geom_mut(g).unwrap().add_side_fillet_edgeuse(eus[0]);

        let mut c3 = vec![fb.brep().edge(rails[0]).unwrap().curve.clone()];
        let mut cuv = vec![None];
        let mut orients = vec![OrientType::Same];
        let sides = fb.geom(g).unwrap().side_eus.clone();
        let made = join_two_fillet_verts_by_curves(
            &k,
            &fb,
            g,
            Some(start),
            Some(end),
            &sides,
            1e-6,
            &mut c3,
            &mut cuv,
            &mut orients,
            &solvers,
        )
        .unwrap();
        assert!(made);
        assert_eq!(orients, [OrientType::Same, OrientType::Opposite]);
        assert_eq!(c3.len(), 2);
        assert!(cuv.iter().all(Option::is_none));

        // empty lists: upstream reads GetLast() of an empty array
        let err = join_two_fillet_verts_by_curves(
            &k,
            &fb,
            g,
            Some(start),
            Some(end),
            &sides,
            1e-6,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &solvers,
        )
        .unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");

        // The same actual geometry can resolve a nonzero retained solver slot.
        let retained = [solver(false), solver(false)];
        let actual_id = FilletSolverId(1);
        fb.geom_mut(g).unwrap().solver = Some(actual_id);
        let mut live3 = vec![fb.brep().edge(rails[0]).unwrap().curve.clone()];
        let mut live_uv = vec![None];
        let mut live_orients = vec![OrientType::Same];
        let resolver = |id, _| {
            assert_eq!(id, actual_id);
            Ok(&retained[1])
        };
        assert!(join_two_fillet_verts_by_curves_resolved(
            &k,
            &fb,
            g,
            Some(start),
            Some(end),
            &sides,
            1e-6,
            &mut live3,
            &mut live_uv,
            &mut live_orients,
            &resolver,
        )
        .unwrap());
        assert_eq!(live_orients, orients);
        assert_eq!(live3.len(), c3.len());
        assert!(live_uv.iter().all(Option::is_none));

        // A real lookup failure occurs before any curve list is appended.
        let mut failed3 = vec![fb.brep().edge(rails[0]).unwrap().curve.clone()];
        let mut failed_uv = vec![None];
        let mut failed_orients = vec![OrientType::Same];
        let failed = join_two_fillet_verts_by_curves_resolved(
            &k,
            &fb,
            g,
            Some(start),
            Some(end),
            &sides,
            1e-6,
            &mut failed3,
            &mut failed_uv,
            &mut failed_orients,
            &|id, _| {
                assert_eq!(id, actual_id);
                Err(SolidError::sm_err("retained solver lookup"))
            },
        )
        .unwrap_err();
        assert_eq!(code(&failed), Some(SM_ERR));
        assert_eq!(failed3.len(), 1);
        assert_eq!(failed_uv.len(), 1);
        assert_eq!(failed_orients, [OrientType::Same]);
    }

    #[test]
    fn rail_edgeuse_intersect_restores_the_solver_geometry() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, _) = two_rail_geom(&mut fb, &k);
        let mut s = solver(false);
        let saved = Some(FilletGeomId(3));
        s.set_fillet_geom_for_surfaces(saved);
        let err = fb
            .rail_edgeuse_intersect(
                &k,
                g,
                &mut s,
                &mut Brep::new(),
                0,
                EdgeuseId::from_index(0),
                0.5,
                &mut TsectPnt::default(),
            )
            .unwrap_err();
        // the solver reads its surfaces through the geometry, which has none: upstream's
        // GetOffsetSurface recurses through GetSurface without bound (UB-204), refused
        assert!(!err.is_unported(), "{err:?}");
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
        assert_eq!(s.fillet_geom_for_surfaces(), saved);
        assert_eq!(s.lent_geometry, None);

        // a geometry without solver: NER(pFS), the solver untouched
        fb.geom_mut(g).unwrap().solver = None;
        let err = fb
            .rail_edgeuse_intersect(
                &k,
                g,
                &mut s,
                &mut Brep::new(),
                0,
                EdgeuseId::from_index(0),
                0.5,
                &mut TsectPnt::default(),
            )
            .unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect {
                    why: GEOM_NO_SOLVER
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(s.fillet_geom_for_surfaces(), saved);
    }

    #[test]
    fn record_fillet_error_needs_an_executive() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, rails) = two_rail_geom(&mut fb, &k);
        fb.geom_mut(g).unwrap().status = FilStatus::Processed;
        let none = fb
            .record_fillet_error(
                g,
                FilletErrorType::BadTrim,
                None,
                None,
                None,
                None,
                None,
                &[solver(false)],
            )
            .unwrap_err();
        assert!(matches!(none, SolidError::InvalidInput { .. }), "{none:?}");

        let fe = EdgeId::from_index(4);
        let tf = FaceId::from_index(7);
        let mut info = ErrorInfo::default();
        fb.record_fillet_error_in(
            g,
            FilletErrorType::BadMerge,
            Some(fe),
            Some(tf),
            Some(rails[0]),
            Some(GeomErrorObject::FilletSurface(g)),
            Some("merge failed"),
            &[solver(true)],
            Some(&mut info),
        )
        .unwrap();
        assert_eq!(info.code, FilletErrorType::BadMerge as i32);
        assert_eq!(info.status, FilStatus::Processed as i32);
        assert_eq!(info.edge, Some(GeomErrorObject::FilletedEdge(fe)));
        assert_eq!(info.side_face, Some(GeomErrorObject::SideFace(tf)));
        assert_eq!(
            info.edges,
            vec![Some(GeomErrorObject::FilletEdge(rails[0]))]
        );
        assert_eq!(info.surfaces, vec![Some(GeomErrorObject::FilletSurface(g))]);
        assert_eq!(info.comment, "merge failed");
    }

    #[test]
    fn should_swap_without_a_point_is_false() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let a = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let b = vertex(&mut fb, &k, Point3::new(1.0, 0.0, 0.0));
        let (e, _) = edge_with_uses(&mut fb, a, b, FilletEdgeType::Rail);
        let mut target = Brep::new();
        let f = FaceId::from_index(0);
        // no interval, classification or corner: "unhandled case", FALSE
        assert!(!fb.should_swap_faces(&k, e, f, f, &mut target, &[]).unwrap());
        // an interval but no curve: upstream dereferences NULL
        fb.brep_mut().edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        let err = fb
            .should_swap_faces(&k, e, f, f, &mut target, &[])
            .unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect { why: FE_NO_CURVE }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
    }

    #[test]
    fn find_edge_tangent_reads_edge_classifications_only() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, _) = two_rail_geom(&mut fb, &k);
        let mut target = Brep::new();
        let ta = target.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let tb = target.add_vertex(Point3::new(0.0, 0.0, 2.0)).unwrap();
        let te = target.add_edge(ta, tb).unwrap();
        target.edge_mut(te).unwrap().curve = Some(line(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 2.0),
            0.0,
            1.0,
            3,
        ));

        // unclassified: not found
        assert_eq!(
            fb.find_edge_tangent_at_point(&k, g, 0, 1, &target).unwrap(),
            None
        );

        let v = fb.rail_vertex(g, 0, 1).unwrap();
        let fv = fb.fillet_vertex_mut(v).unwrap();
        fv.set_point_class(PointClassType::Edge, Some(EntityRef::Edge(te)));
        fv.set_original_t_param(0.5);
        let t = fb
            .find_edge_tangent_at_point(&k, g, 0, 1, &target)
            .unwrap()
            .unwrap();
        assert!((t - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12);

        // a rail index past the two rails
        let err = fb
            .find_edge_tangent_at_point(&k, g, 2, 0, &target)
            .unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
    }

    /// `CalcFilletEnd` on a body whose side edge's curve stops at the fillet vertex: a
    /// curve of degree 6 whose first six control points coincide has no derivative of order
    /// 1 to 5 at its start, so the side tangent there has no direction the evaluation finds
    /// (a curve that only stalls there, with a second derivative, has one since #33566, the
    /// way it leaves the point, and is not refused). The fillet end is refused
    /// at that edge and parameter, a refusal no size decides (`SideEdgeDegenerate`), under
    /// upstream's `SM_ERR`; at an interior parameter the same curve has a tangent and the
    /// refusal is not raised.
    #[test]
    fn fillet_end_refuses_a_side_edge_whose_tangent_vanishes() {
        let k = Kernel::default();

        // the body: a side edge from (0, 0, 0) to (0, 0, 1) on a curve of degree 6 with its
        // first control point six times, and an edge use the fillet vertices are classified to
        let mut target = Brep::new();
        let o = Point3::new(0.0, 0.0, 0.0);
        let top = Point3::new(0.0, 0.0, 1.0);
        let ta = target.add_vertex(o).unwrap();
        let tb = target.add_vertex(top).unwrap();
        let te = target.add_edge(ta, tb).unwrap();
        let stalled = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 6,
            control_points: &[o, o, o, o, o, o, top],
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[7, 7],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        target.edge_mut(te).unwrap().curve = Some(Curve::from(stalled));
        let teu = target
            .add_edgeuse_record(Edgeuse {
                edge: Some(te),
                ..Edgeuse::default()
            })
            .unwrap();
        target.edge_mut(te).unwrap().edgeuses.push(teu);

        // the fillet B-rep: an end edge across the flat patch, both end vertices processed
        // and classified to the side edge's use, its primary use on a geometry with the
        // patch as its fillet surface
        let mut fb = FilletBrep::new();
        let vs = vertex(&mut fb, &k, Point3::new(0.5, 0.2, 0.0));
        let ve = vertex(&mut fb, &k, Point3::new(0.5, 0.8, 0.0));
        let (e, [prim, _]) = edge_with_uses(&mut fb, vs, ve, FilletEdgeType::FilletEnd);
        let mut geom = FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap();
        geom.solver = Some(FilletSolverId(0));
        geom.set_fillet_surface(Some(flat_patch()));
        let g = fb.add_geom(geom);
        fb.set_edgeuse_fillet_geom(prim, Some(g)).unwrap();
        for v in [vs, ve] {
            let fv = fb.fillet_vertex_mut(v).unwrap();
            fv.set_status(FilStatus::Processed);
            fv.set_point_class(PointClassType::Edgeuse, Some(EntityRef::Edgeuse(teu)));
            fv.set_original_t_param(0.0);
        }
        let corner = FilletCorner::new(
            crate::blend::fillet_corner::p3::FilletCornerKind::NByOne,
            Some(ta),
            None,
            None,
            1e-3,
            1e-6,
        );
        let solvers = [solver(false)];

        let err = fb
            .calc_fillet_end(&k, e, &target, Some(&corner), &solvers)
            .unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::SideEdgeTangentVanishes { edge: te, t: 0.0 }),
            "{err:?}"
        );
        assert_eq!(err.kind(), ErrorKind::SideEdgeDegenerate);
        assert!(
            err.is_refusal() && !err.is_defect() && !err.sized(),
            "{err:?}"
        );
        assert_eq!(err.upstream_status(), Some(SM_ERR));
        assert_eq!(err.entity(), Some(EntityRef::Edge(te)));

        // at the middle of the same curve the tangent is (0, 0, 1): no refusal there
        for v in [vs, ve] {
            fb.fillet_vertex_mut(v).unwrap().set_original_t_param(0.5);
        }
        let other = fb.calc_fillet_end(&k, e, &target, Some(&corner), &solvers);
        assert!(
            !matches!(
                other.as_ref().err().and_then(SolidError::blend_failure),
                Some(BlendFailure::SideEdgeTangentVanishes { .. })
            ),
            "{other:?}"
        );
    }

    /// Body-qualified trim marks kept in one store, as the session's retained marks are.
    #[derive(Default)]
    struct RetainedMarks(
        std::collections::BTreeMap<(bool, Entity), crate::topology::topology::Topology>,
    );

    impl TrimOriginalSurfacesMarks for RetainedMarks {
        fn is_marked(
            &self,
            k: &Kernel,
            body: TrimOriginalBody,
            entity: Entity,
            mark: MarkType,
        ) -> bool {
            self.0
                .get(&(body == TrimOriginalBody::Target, entity))
                .is_some_and(|record| record.is_marked(&k.context, mark))
        }
        fn mark(&mut self, k: &Kernel, body: TrimOriginalBody, entity: Entity, mark: MarkType) {
            self.0
                .entry((body == TrimOriginalBody::Target, entity))
                .or_default()
                .mark(Some(&k.context), mark);
        }
    }

    #[test]
    fn retained_trim_keeps_body_marks_and_successful_prefix_on_error() {
        let mut k = Kernel::default();
        let mut fillet =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let mut target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let mut pseudo = FilletBrep::new();
        let (g, rails) = two_rail_geom(&mut pseudo, &k);
        let id = FilletSolverId(23);
        pseudo.geom_mut(g).unwrap().solver = Some(id);
        let fs = solver(false);
        let edge = fillet.edge_list()[0];
        pseudo.fillet_edge_mut(rails[0]).unwrap().fillet_brep_edge1 = Some(edge);
        // the geometry's surface is the fillet B-rep's face on the rail's edge: the rail's
        // edge use on the fillet's own face is the one the trim follows (the fork's 794946e)
        let own = edge::faces(&fillet, edge, None).unwrap()[0];
        pseudo.geom_mut(g).unwrap().fillet_surface = Some(
            crate::blend::fillet_geom::p1::FilletSurfaceStorage::ManagedFace {
                body: crate::topology::brep::p3::topology_ref(
                    fillet.notify_serial().unwrap(),
                    EntityRef::Brep(crate::topology::BrepId::from_index(0)),
                ),
                face: own,
            },
        );
        let lock = MarkLock::new(core::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        let mark = lock.mark_type();
        let locks = [lock];
        let mut records = RetainedMarks::default();
        let face = target.face_list()[0];
        assert_eq!(face, fillet.face_list()[0]);
        records.mark(&k, TrimOriginalBody::Target, Entity::Face(face), mark);
        let original_target_record = *records.0.get(&(true, Entity::Face(face))).unwrap();
        let key = |_: EdgeId| ObjectRef {
            type_code: 16001,
            key: ObjectKey(0),
        };
        // A dangling mate fails AFTER collecting the real fillet faces. This
        // defined Rust error tests retained prefix state, not native parity.
        let dangling_mate = |_: EdgeId| Some(EdgeId::from_index(u32::MAX));
        let env = TrimOriginalSurfacesEnv {
            brep_mate: &dangling_mate,
            fillet_edge_key: &key,
            target_context: Some(0),
        };
        let mut kept = Vec::new();
        let mut deleted = Vec::new();

        // Wrong actual solver is rejected before touching marks or outputs.
        let before = records.0.clone();
        let error = pseudo
            .trim_original_surfaces_with_solver(
                &k,
                g,
                &mut fillet,
                &mut target,
                &mut records,
                &mut kept,
                &mut deleted,
                &locks,
                &env,
                FilletSolverId(22),
                &fs,
            )
            .unwrap_err();
        assert!(matches!(error, SolidError::InvalidInput { .. }));
        assert_eq!(records.0, before);
        assert!(kept.is_empty() && deleted.is_empty());

        pseudo
            .trim_original_surfaces_with_solver(
                &k,
                g,
                &mut fillet,
                &mut target,
                &mut records,
                &mut kept,
                &mut deleted,
                &locks,
                &env,
                id,
                &fs,
            )
            .unwrap_err();
        assert_eq!(kept.len(), fillet.face_list().len());
        assert!(deleted.is_empty());
        assert_eq!(
            *records.0.get(&(true, Entity::Face(face))).unwrap(),
            original_target_record
        );
        for &f in fillet.face_list() {
            assert!(records.is_marked(&k, TrimOriginalBody::Fillet, Entity::Face(f), mark));
        }
        // One body-qualified store distinguishes equal local ids. The target
        // seed does not suppress the actual fillet traversal.
        assert!(records.is_marked(&k, TrimOriginalBody::Target, Entity::Face(face), mark));
    }

    #[test]
    fn trim_original_surfaces_with_solver_skips_rails_without_mated_edges() {
        let mut k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, rails) = two_rail_geom(&mut fb, &k);
        let id = FilletSolverId(0);
        let fs = solver(false);
        let lock = MarkLock::new(core::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        let locks = [lock];

        // a fillet B-rep edge (a wire: no face) for rail 0, its curve owned by it
        let mut fillet = Brep::new();
        let a = fillet.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let b = fillet.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let fe = fillet.add_edge(a, b).unwrap();
        let key = |e: EdgeId| ObjectRef {
            type_code: 16001,
            key: ObjectKey(u64::from(e.index())),
        };
        let mut c = line(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            0.0,
            1.0,
            3,
        );
        let _ = c.set_owner(Some(key(fe)), None);
        fillet.edge_mut(fe).unwrap().curve = Some(c);
        fb.fillet_edge_mut(rails[0]).unwrap().fillet_brep_edge1 = Some(fe);

        let mut target = Brep::new();
        let mut marks = RetainedMarks::default();
        let (mut kept, mut deleted) = (Vec::new(), Vec::new());
        let unmated = |_: EdgeId| None;
        let env = TrimOriginalSurfacesEnv {
            brep_mate: &unmated,
            fillet_edge_key: &key,
            target_context: Some(0),
        };
        let leaked = fb
            .trim_original_surfaces_with_solver(
                &k,
                g,
                &mut fillet,
                &mut target,
                &mut marks,
                &mut kept,
                &mut deleted,
                &locks,
                &env,
                id,
                &fs,
            )
            .unwrap();
        assert!(!leaked);
        assert!(kept.is_empty() && deleted.is_empty());

        // mated to a target edge without faces: the (empty) fillet faces are collected,
        // the non-manifold target edge is skipped
        let ta = target.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let tb = target.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let te = target.add_edge(ta, tb).unwrap();
        let mated = move |_: EdgeId| Some(te);
        let env = TrimOriginalSurfacesEnv {
            brep_mate: &mated,
            fillet_edge_key: &key,
            target_context: Some(0),
        };
        let err = fb
            .trim_original_surfaces_with_solver(
                &k,
                g,
                &mut fillet,
                &mut target,
                &mut marks,
                &mut kept,
                &mut deleted,
                &locks,
                &env,
                id,
                &fs,
            )
            .unwrap_err();
        // the fillet B-rep edge has no edge use (upstream dereferences NULL)
        assert!(
            matches!(
                err,
                SolidError::InvalidInput {
                    reason: "fillet B-rep edge without edge use",
                    ..
                }
            ),
            "{err:?}"
        );

        // no mark locks, no solver
        let err = fb
            .trim_original_surfaces_with_solver(
                &k,
                g,
                &mut fillet,
                &mut target,
                &mut marks,
                &mut kept,
                &mut deleted,
                &[],
                &env,
                id,
                &fs,
            )
            .unwrap_err();
        assert!(
            matches!(
                err,
                SolidError::InvalidInput {
                    reason: "no mark locks",
                    ..
                }
            ),
            "{err:?}"
        );
        fb.geom_mut(g).unwrap().solver = None;
        let err = fb
            .trim_original_surfaces_with_solver(
                &k,
                g,
                &mut fillet,
                &mut target,
                &mut marks,
                &mut kept,
                &mut deleted,
                &locks,
                &env,
                id,
                &fs,
            )
            .unwrap_err();
        assert!(
            matches!(
                err,
                SolidError::InvalidInput {
                    reason: "fillet geometry without solver",
                    ..
                }
            ),
            "{err:?}"
        );
    }

    // ---- the fillet's side at a rail (#15129) ----

    /// Two planes meeting along the z axis at the wedge angle `w`: face 1 is the plane y = 0
    /// running from the edge along +x, face 2 the plane through the edge along
    /// `(cos w, sin w, 0)`; the fillet lies between them. With offsets `r1`, `r2` along the
    /// unit normals towards the fillet, the centre `m` and the rails `rho_i = m - r_i n_i`.
    fn wedge(w: f64, r1: f64, r2: f64) -> (Point3, Point3) {
        let (s, c) = det::sin_cos(w);
        let n1 = Vec3::new(0.0, 1.0, 0.0);
        let n2 = Vec3::new(s, -c, 0.0);
        // m . n1 = r1 and m . n2 = r2
        let m = Point3::new((r2 + c * r1) / s, r1, 0.0);
        (m - n1 * r1, m - n2 * r2)
    }

    /// Face 1's direction square to the edge from its rail towards the edge: into its piece
    /// under the fillet, between the rail and the edge.
    const INTO: Vec3 = Vec3::new(-1.0, 0.0, 0.0);

    /// Between planes the chord from rail 1 points into face 1's piece under the fillet by
    /// `r2 sin(w)` (its unit part by that over the chord's length) for wedges from 10 to 170
    /// degrees and equal and unequal offsets, so that piece is always the one chosen.
    #[test]
    fn the_chord_points_into_the_piece_under_the_fillet_at_every_wedge() {
        for deg in [10.0_f64, 45.0, 60.0, 90.0, 120.0, 150.0, 170.0] {
            for (r1, r2) in [(5.0, 5.0), (4.0, 8.0), (8.0, 4.0)] {
                let w = deg.to_radians();
                let (rho1, rho2) = wedge(w, r1, r2);
                let side = fillet_side_at_rail(rho1, Vec3::new(0.0, 0.0, 1.0), rho2).unwrap();
                let want = r2 * det::sin(w) / (rho2 - rho1).length();
                assert!(want > 0.0);
                assert!(
                    (side.dot(INTO) - want).abs() < 1e-12,
                    "{deg} {r1} {r2}: {}",
                    side.dot(INTO)
                );
                assert_eq!(
                    inside_piece(side, &[(0, INTO), (2, -INTO)]),
                    Some(0),
                    "{deg} {r1} {r2}"
                );
            }
        }
    }

    /// A section that leaves its rail at more than 90 degrees from its face (a convex weld
    /// bead past its overhang bound: at 90 degrees with 5 mm offsets, a sagitta past
    /// 1.4645 mm) has a face binormal at the rail that points into the outer piece: the old
    /// rule took that piece, the chord takes the piece under the fillet.
    #[test]
    fn a_section_steeper_than_its_rail_keeps_the_chord_side() {
        let (rho1, rho2) = wedge(std::f64::consts::FRAC_PI_2, 5.0, 5.0);
        let tangent = Vec3::new(0.0, 0.0, 1.0);
        let into = INTO;
        let normal = Vec3::new(0.0, 1.0, 0.0);
        let pieces = [(0, into), (2, -into)];
        // the face's binormal at the rail, the section leaving at 95 degrees from `into`
        let a = 95.0_f64.to_radians();
        let face_binormal = into * det::cos(a) + normal * det::sin(a);
        assert_eq!(
            inside_piece(face_binormal, &pieces),
            Some(2),
            "the old rule's wrong piece"
        );
        let side = fillet_side_at_rail(rho1, tangent, rho2).unwrap();
        assert_eq!(inside_piece(side, &pieces), Some(0));
    }

    /// Faces tangent along the edge (the chord square to the face) and a chord along the rail
    /// give no side: the chord chooses no piece.
    #[test]
    fn a_chord_square_to_the_face_or_along_the_rail_has_no_side() {
        let tangent = Vec3::new(0.0, 0.0, 1.0);
        let at = Point3::new(0.0, 0.0, 0.0);
        let into = Vec3::new(1.0, 0.0, 0.0);
        let pieces = [(0, into), (2, -into)];
        let side = fillet_side_at_rail(at, tangent, Point3::new(0.0, 3.0, 0.0)).unwrap();
        assert_eq!(inside_piece(side, &pieces), None);
        assert_eq!(
            fillet_side_at_rail(at, tangent, Point3::new(0.0, 0.0, 2.0)),
            None
        );
        assert_eq!(
            fillet_side_at_rail(at, Vec3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            None
        );
    }

    /// A rail with no candidate piece (a rollover's other rail whose edge uses lie on none of
    /// the main rail's faces) chooses none and deletes none, as before the chord rule, and
    /// never asks for the side, so it neither fails nor looks for the other rail.
    #[test]
    fn a_rail_with_no_candidate_piece_deletes_none_and_does_not_fail() {
        let never = || -> Result<Option<Vec3>> { panic!("the side was asked for no piece") };
        assert_eq!(chosen_piece(&[], INTO, never).unwrap(), None);
    }

    /// With pieces, the chord's side picks its piece even against the face's binormal; no
    /// side, or a chord square to the pieces, leaves the choice to the binormal, and neither
    /// giving a piece chooses none. None of these fails.
    #[test]
    fn the_chord_decides_and_the_binormal_only_where_the_chord_has_no_side() {
        let pieces = [(0, INTO), (2, -INTO)];
        let square = Vec3::new(0.0, 1.0, 0.0);
        assert_eq!(
            chosen_piece(&pieces, -INTO, || Ok(Some(INTO))).unwrap(),
            Some(0)
        );
        assert_eq!(
            chosen_piece(&pieces, INTO, || Ok(Some(-INTO))).unwrap(),
            Some(2)
        );
        assert_eq!(chosen_piece(&pieces, -INTO, || Ok(None)).unwrap(), Some(2));
        assert_eq!(
            chosen_piece(&pieces, INTO, || Ok(Some(square))).unwrap(),
            Some(0)
        );
        assert_eq!(
            chosen_piece(&pieces, square, || Ok(Some(square))).unwrap(),
            None
        );
    }

    /// The end of a bottom round of radius 2 where it runs onto the next round at a tray's
    /// corner (`issue_416_fillet_seam`): the fillet edge runs across the round, round its
    /// arc at y = 2, and its other rail ends in the same plane, so the chord has no part
    /// along the round's pieces (+y and -y); the fillet face's binormal (-y) takes the
    /// piece the fillet lies over. The chord rule alone refused this tray.
    #[test]
    fn an_edge_across_the_fillet_takes_the_binormal_s_piece() {
        let at = Point3::new(0.585_786_437_626_905_1, 2.0, 0.585_786_437_626_904_9);
        let tangent = Vec3::new(-1.0, 0.0, 1.0);
        let other = Point3::new(2.0, 2.0, 0.0);
        let along = Vec3::new(0.0, 1.0, 0.0);
        let pieces = [(0, along), (2, -along)];
        let side = fillet_side_at_rail(at, tangent, other).unwrap();
        assert_eq!(inside_piece(side, &pieces), None);
        assert_eq!(
            chosen_piece(&pieces, -along, || Ok(Some(side))).unwrap(),
            Some(2)
        );
    }

    #[test]
    fn same_degenerate_boundary_matches_open_pole_and_excludes_closed_pole() {
        use crate::surface::cone::p1::Cone;

        let k = Kernel::default();
        // Open 90-degree cone whose apex (v = 0) collapses to a single point along an open u span.
        let open_cone = Surface::from(Cone::new_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            0.0,
            1.0,
            0.0,
            90.0,
            1.0,
            false,
            false,
            false,
        ));
        let open_dom = open_cone.natural_uv_domain_with_nurb(&k).unwrap();
        let (o_lo, o_hi) = (open_dom.min(), open_dom.max());
        let u_mid = 0.5 * (o_lo.x + o_hi.x);
        // Two distinct u parameters on the open degenerate apex side match.
        assert!(same_degenerate_boundary(
            &k,
            &open_cone,
            Point2::new(u_mid, o_lo.y),
            Point2::new(o_hi.x, o_lo.y),
        )
        .unwrap());
        // Two distinct u parameters on the non-degenerate base side do not match.
        assert!(!same_degenerate_boundary(
            &k,
            &open_cone,
            Point2::new(u_mid, o_hi.y),
            Point2::new(o_hi.x, o_hi.y),
        )
        .unwrap());

        // Full 360-degree closed cone: apex iso-curve is closed along u, so opposite seam ends
        // must remain distinct and return false.
        let closed_cone = Surface::from(Cone::new_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            0.0,
            1.0,
            0.0,
            360.0,
            1.0,
            false,
            false,
            false,
        ));
        let closed_dom = closed_cone.natural_uv_domain_with_nurb(&k).unwrap();
        let (c_lo, c_hi) = (closed_dom.min(), closed_dom.max());
        assert!(!same_degenerate_boundary(
            &k,
            &closed_cone,
            Point2::new(c_lo.x, c_lo.y),
            Point2::new(c_hi.x, c_lo.y),
        )
        .unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
