
    use super::*;
    use crate::blend::fillet_geom::p1::{FilletGeom, FilletVertex};
    use crate::error::ErrorKind;

    /// The operation of `e`, its typed blend failure and the upstream status it keeps
    /// (#13790).
    fn failure(e: &SolidError) -> (&'static str, Option<&BlendFailure>, Option<i32>) {
        (e.operation(), e.blend_failure(), e.upstream_status())
    }

    fn kernel() -> Kernel {
        Kernel::default()
    }

    /// A bilinear plane patch over `[0, 1]^2` scaled by `s`.
    fn plane_patch(s: f64) -> Surface {
        let mut p = Plane::from_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        p.make_nurb().unwrap();
        let _ = s;
        Surface::from(p)
    }

    fn fb_with_points(k: &Kernel, pts: &[Point3]) -> (FilletBrep, Vec<VertexId>) {
        let mut fb = FilletBrep::new();
        let mut ids = Vec::new();
        for &p in pts {
            let v = fb.brep_mut().add_vertex(p).unwrap();
            fb.insert_fillet_vertex(v, FilletVertex::new(k, None));
            ids.push(v);
        }
        (fb, ids)
    }

    #[test]
    fn uv_curve_on_plane_is_a_line() {
        let k = kernel();
        let srf = plane_patch(1.0);
        let dom = srf.natural_uv_domain_if_built();
        let a = srf.evaluate_point(&k, dom.evaluate(0.2, 0.3)).unwrap();
        let b = srf.evaluate_point(&k, dom.evaluate(0.2, 0.9)).unwrap();
        let (fb, v) = fb_with_points(&k, &[a, b]);
        let r = create_uv_curve(&k, &fb, v[0], v[1], false, &srf, 1e-6).unwrap();
        assert!(r.curve_3d.is_none());
        assert!(r.uv_curve2.is_none());
        let c = r.uv_curve1.unwrap();
        let ivl = c.natural_interval();
        let s = c.evaluate_point(&k, ivl.min()).unwrap();
        let e = c.evaluate_point(&k, ivl.max()).unwrap();
        let ua = dom.evaluate(0.2, 0.3);
        let ub = dom.evaluate(0.2, 0.9);
        assert!((s.x - ua.x).abs() < 1e-9 && (s.y - ua.y).abs() < 1e-9);
        assert!((e.x - ub.x).abs() < 1e-9 && (e.y - ub.y).abs() < 1e-9);
    }

    #[test]
    fn uv_curve_diagonal_without_vertexuse_falls_back_to_line() {
        let k = kernel();
        let srf = plane_patch(1.0);
        let dom = srf.natural_uv_domain_if_built();
        let a = srf.evaluate_point(&k, dom.evaluate(0.1, 0.1)).unwrap();
        let b = srf.evaluate_point(&k, dom.evaluate(0.8, 0.7)).unwrap();
        let (fb, v) = fb_with_points(&k, &[a, b]);
        let r = create_uv_curve(&k, &fb, v[0], v[1], false, &srf, 1e-6).unwrap();
        assert!(r.uv_curve1.is_some() && r.curve_3d.is_none());
    }

    #[test]
    fn seam_on_open_surface_fails() {
        let k = kernel();
        let srf = plane_patch(1.0);
        let (fb, v) = fb_with_points(
            &k,
            &[Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)],
        );
        let e = create_uv_curve(&k, &fb, v[0], v[1], true, &srf, 1e-6).unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_UV,
                Some(&BlendFailure::SeamSurfaceNotClosed),
                Some(SM_ERR)
            )
        );
        // the caller's surface, not the kernel's fault
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert!(!e.is_defect());
    }

    /// #2403: a curve from a patch's pole (a ball's triangle, the pole its `v = min` side)
    /// to a corner of its other side is that corner's `u` iso-curve.
    #[test]
    fn uv_curve_from_a_pole_is_the_iso_curve_through_its_other_end() {
        use crate::blend::blend_corner::ball::ball_triangle_patch;
        let dirs = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let (net, _, _) = ball_triangle_patch(Point3::ZERO, 2.0, &dirs, 0, false).unwrap();
        let srf = Surface::from(net);
        let k = kernel();
        let dom = srf.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (dom.min(), dom.max());
        let pole = Point3::new(0.0, 0.0, 2.0);
        for t in [0.0, 0.3, 1.0] {
            let at = Point2::new(lo.x + (hi.x - lo.x) * t, lo.y);
            assert!(srf.evaluate_point(&k, at).unwrap().distance(pole) < 1e-12);
        }
        let isos = |k: &Kernel| -> Vec<bool> {
            [lo.x, hi.x]
                .iter()
                .map(|&u| {
                    let end = srf.evaluate_point(k, Point2::new(u, hi.y)).unwrap();
                    let (fb, v) = fb_with_points(k, &[pole, end]);
                    let Ok(r) = create_uv_curve(k, &fb, v[0], v[1], false, &srf, 1e-6) else {
                        return false;
                    };
                    let c = r.uv_curve1.unwrap();
                    let ivl = c.natural_interval();
                    let s = c.evaluate_point(k, ivl.min()).unwrap();
                    let e = c.evaluate_point(k, ivl.max()).unwrap();
                    r.curve_3d.is_none()
                        && (s.x - u).abs() < 1e-12
                        && (s.y - lo.y).abs() < 1e-12
                        && (e.x - u).abs() < 1e-12
                        && (e.y - hi.y).abs() < 1e-12
                })
                .collect()
        };
        assert_eq!(isos(&k), [true, true]);
    }

    #[test]
    fn b_spline_cast_accepts_b_spline_derived_kinds() {
        // SM_CAST_PTR(SmBSplineCurve, ..) succeeds for an SmLine (derived from
        // SmBSplineCurve upstream)
        let line = Curve::from(crate::curve::line::Line::from_points(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 2.0, 3.0),
            3,
        ));
        assert!(as_b_spline(&line).is_some());
        let seg = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
        )
        .unwrap();
        assert!(as_b_spline(&Curve::from(seg)).is_some());
    }

    #[test]
    fn rail_index_of_missing_vertex_is_null() {
        let k = kernel();
        let mut fb = FilletBrep::new();
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        let e = fb.rail_index_of_vertex(g, None).unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_RAIL_IDX,
                Some(&BlendFailure::NoVertexGiven),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        let v = fb
            .brep_mut()
            .add_vertex(Point3::new(0.0, 0.0, 0.0))
            .unwrap();
        // no rails: upstream dereferences the missing rail; p1's `rail_vertexuse`
        // (outside this file) refuses it first, keeping the status
        let e = fb.rail_index_of_vertex(g, Some(v)).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    #[test]
    fn nx2_without_fillet_surfaces_is_surf_int_failure() {
        // No cross-section edge: both fillet surfaces stay NULL, sm_SrfSrfIntersection's
        // NER fails, so upstream marks the vertex SM_FIL_SURF_INT_FAILURE and returns
        // SM_ERR (not SM_ERR_NULL_POINTER).
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::new(0.0, 0.0, 0.0)]);
        fb.fillet_vertex_mut(v[0])
            .unwrap()
            .set_fillet_corner(Some(super::super::p1::FilletCornerId(0)));
        let e = fb.calc_nx2_vert_fillet_x_fillet(&k, v[0], &[]).unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_NX2,
                Some(&BlendFailure::FilletSetUpInvalid(
                    FilletSetUp::VertexCrossSection
                )),
                Some(SM_ERR)
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert!(!e.is_defect());
        assert_eq!(
            fb.fillet_vertex(v[0]).unwrap().status(),
            FilStatus::SurfIntFailure
        );
    }

    #[test]
    fn int_2_fillets_without_corner_is_null() {
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::new(0.0, 0.0, 0.0)]);
        let e = fb
            .calc_fillet_int_2_fillets(&k, v[0], CornerLookup::default(), &[], &Brep::new())
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_INT2,
                Some(&BlendFailure::FilletVertexWithoutCorner),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert!(!e.is_defect());
        fb.fillet_vertex_mut(v[0])
            .unwrap()
            .set_fillet_corner(Some(super::super::p1::FilletCornerId(0)));
        let e = fb
            .calc_fillet_int_2_fillets(&k, v[0], CornerLookup::default(), &[], &Brep::new())
            .unwrap_err();
        // a typed blend failure keeps the status of the bare `Upstream` (#13790)
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    #[test]
    fn rail_int_extended_without_edge_is_null() {
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::new(0.0, 0.0, 0.0)]);
        let e = fb
            .calc_rail_int_extended_edgeuse(
                &k,
                v[0],
                CornerLookup::default(),
                &[],
                &mut Brep::new(),
            )
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                // the corner is looked up first, in CalcRailIntEndSurface
                "blend::fillet_geom::p4::FilletBrep::calc_rail_int_end_surface",
                Some(&BlendFailure::FilletVertexWithoutCorner),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
    }

    #[test]
    fn nx2_without_corner_is_null() {
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::new(0.0, 0.0, 0.0)]);
        let e = fb.calc_nx2_vert_fillet_x_fillet(&k, v[0], &[]).unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_NX2,
                Some(&BlendFailure::FilletVertexWithoutCorner),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert_eq!(e.entity(), Some(EntityRef::Vertex(v[0])));
    }

    #[test]
    fn make_face_without_surface_is_null() {
        let mut k = kernel();
        let mut fb = FilletBrep::new();
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        let mut b = Brep::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let key_of = |_e: EntityRef| crate::geom::object::ObjectRef {
            type_code: 0,
            key: crate::geom::attribute::ObjectKey(0),
        };
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        // an untraced geometry: only a caller can ask for its face
        let e = fb
            .make_face_brep(&mut k, g, &[], &mut b, &mut env)
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_FACE,
                Some(&BlendFailure::Solver(
                    SolverFailure::FilletGeomWithoutSurface { fillet_geom: g }
                )),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert!(!e.is_defect());
    }

    /// A side edge without a curve, set up by a caller through the public API (the
    /// fillet B-rep's body, a geometry's rails and side edge uses), reaches the face's
    /// loop through the side-edge join (p6 pushes the side edge's curve unchecked):
    /// the caller's input, an [`BlendFailure::EdgeWithoutCurve`] with no entity (the
    /// curve list keeps no edge ids), not a defect.
    #[test]
    fn make_face_with_a_curveless_side_edge_is_the_callers_input() {
        use crate::blend::fillet_geom::p1::{FilletGeomType, FilletSolverId};
        let mut k = kernel();
        let solvers = [FilletSolver::new(1e-6, 1e-3, 1e-3)];
        let mut fb = FilletBrep::new();
        *fb.brep_mut() =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        // one face of the box: two opposite edges as the rails, the other two as the
        // side edges, both without their curves
        let face = fb.brep().face_list()[0];
        let lp = fb.brep().face(face).unwrap().loops[0];
        let edges: Vec<EdgeId> = fb
            .brep()
            .loop_(lp)
            .unwrap()
            .edges
            .iter()
            .map(|u| u.edge)
            .collect();
        assert_eq!(edges.len(), 4);
        let mut side_eus = Vec::new();
        for &side in &[edges[1], edges[3]] {
            side_eus.push(primary_edgeuse(fb.brep(), side).unwrap().unwrap());
            fb.brep_mut().edge_mut(side).unwrap().curve = None;
        }
        let mut geom = FilletGeom::new(
            &k,
            Some((FilletSolverId(0), &solvers[0])),
            FilletGeomType::CliffSidePatch,
        )
        .unwrap();
        geom.set_fillet_surface(Some(plane_patch(1.0)));
        geom.rails = [Some(edges[0]), Some(edges[2])];
        geom.side_eus = side_eus;
        let g = fb.add_geom(geom);
        let mut b = Brep::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::default();
        let key_of = |_e: EntityRef| crate::geom::object::ObjectRef {
            type_code: 0,
            key: crate::geom::attribute::ObjectKey(0),
        };
        let mut env = edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        let e = fb
            .make_face_brep(&mut k, g, &solvers, &mut b, &mut env)
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_FACE,
                Some(&BlendFailure::EdgeWithoutCurve),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert_eq!(e.entity(), None);
        assert!(!e.is_defect());
    }

    #[test]
    fn blending_without_solver_is_null() {
        let k = kernel();
        let mut fb = FilletBrep::new();
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        let e = fb
            .calc_blending_geom(&k, g, &[], &mut Brep::new())
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                OP_BLEND,
                Some(&BlendFailure::Solver(
                    SolverFailure::FilletGeomWithoutSolver { fillet_geom: g }
                )),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(e.kind(), ErrorKind::InvalidInput);
        assert!(!e.is_defect());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
