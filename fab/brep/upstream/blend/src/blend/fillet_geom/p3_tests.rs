
    use super::*;
    use crate::blend::fillet_solver::p1::FilletExecutiveRef;
    use crate::error::blend::BlendFailure;
    use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};
    use crate::topology::{Edgeuse, EdgeuseId, Vertexuse, VertexuseOwner};

    use super::super::p1::{FilletEdgeuse, FilletVertexuse};

    fn code(e: &SolidError) -> Option<i32> {
        // a typed blend failure reads as the status of the bare `Upstream` (#13790)
        e.upstream_status()
    }

    fn failure(e: &SolidError) -> (Option<&BlendFailure>, Option<i32>) {
        (e.blend_failure(), e.upstream_status())
    }

    fn unit_of(e: &SolidError) -> Option<&'static str> {
        match e {
            SolidError::Unported { unit, .. } => Some(*unit),
            _ => None,
        }
    }

    fn vertex(fb: &mut FilletBrep, k: &Kernel, p: Point3) -> VertexId {
        let v = fb.brep_mut().add_vertex(p).unwrap();
        fb.insert_fillet_vertex(v, FilletVertex::new(k, None));
        v
    }

    /// A pseudo-B-rep edge from `vs` to `ve` with two edge uses (`SAME` at `vs`,
    /// `OPPOSITE` at `ve`) and their vertex uses, as the runner's `link_uses`.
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

    /// A blend geometry with two rails whose edge uses all belong to it; returns the
    /// geometry and each rail's end edge use.
    fn two_rail_geom(fb: &mut FilletBrep, k: &Kernel) -> (FilletGeomId, [EdgeuseId; 2]) {
        let g = fb.add_geom(FilletGeom::new(k, None, FilletGeomType::Blends).unwrap());
        let mut ends = [EdgeuseId::from_index(0); 2];
        for (i, y) in [0.0, 1.0].into_iter().enumerate() {
            let vs = vertex(fb, k, Point3::new(0.0, y, 0.0));
            let ve = vertex(fb, k, Point3::new(2.0, y, 0.0));
            let (rail, eus) = edge_with_uses(fb, vs, ve, FilletEdgeType::Rail);
            for eu in eus {
                fb.set_edgeuse_fillet_geom(eu, Some(g)).unwrap();
            }
            fb.geom_mut(g).unwrap().set_rail(i, Some(rail));
            ends[i] = eus[1];
        }
        (g, ends)
    }

    fn solver(executive: bool) -> FilletSolver {
        let mut s = FilletSolver::new(1e-6, 1e-3, 1e-6);
        s.executive = executive.then_some(FilletExecutiveRef);
        s
    }

    #[test]
    fn solver_fillet_geom_starts_unprocessed_with_the_solver() {
        let k = Kernel::default();
        let g = new_solver_fillet_geom(
            &k,
            FilletSolverId(4),
            &solver(false),
            FilletGeomType::Blends,
        )
        .unwrap();
        assert_eq!(g.fillet_solver(), Some(FilletSolverId(4)));
        assert_eq!(g.fillet_geom_type(), FilletGeomType::Blends);
        assert_eq!(g.status, FilStatus::Unprocessed);
        assert!(g.rail(0).is_none() && g.rail(1).is_none());
        assert!(g.off_surfs.iter().all(Option::is_none));
    }

    #[test]
    fn topology_split_needs_an_executive() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, _) = two_rail_geom(&mut fb, &k);
        let e = fb
            .topology_split(
                &k,
                g,
                FilletGeomType::Blends,
                FilletSolverId(0),
                &solver(false),
                &Brep::new(),
                &mut NoCorners,
            )
            .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }), "{e:?}");
        // no orphan geometry is left behind
        assert_eq!(fb.geoms().len(), 1);
    }

    #[test]
    fn topology_split_stops_at_the_new_rail_edgeuse() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, ends) = two_rail_geom(&mut fb, &k);
        let split_vertex_index = fb.brep().vertices().len();
        let rail0 = fb.geom(g).unwrap().rail(0).unwrap();
        let e = fb
            .topology_split(
                &k,
                g,
                FilletGeomType::Blends,
                FilletSolverId(0),
                &solver(true),
                &Brep::new(),
                &mut NoCorners,
            )
            .unwrap_err();
        // MakeRailEdgeuse (blend.fillet_geom_p5) needs the pseudo B-rep's region and
        // shell for its new edge use, which this bare FilletBrep lacks
        // (with topology.brep_p3 ported, this is a null pointer, not a deferral)
        // a defect with its reason (#15034) that keeps the bare `Upstream`'s status (#13790)
        assert_eq!(
            (e.operation(), e.blend_failure(), code(&e)),
            (
                "blend::fillet_geom::p5::FilletBrep::make_rail_edgeuse",
                Some(&BlendFailure::Defect {
                    why: crate::blend::fillet_geom::p5::SOLVER_NO_EU
                }),
                Some(SM_ERR_NULL_POINTER)
            ),
            "{e:?}"
        );
        // the end edge use was taken off the first rail before the stub
        assert!(!fb.brep().edge(rail0).unwrap().edgeuses.contains(&ends[0]));
        assert_eq!(fb.brep().edgeuse(ends[0]).unwrap().edge, None);
        // The first allocation is the split vertex; rail-use construction can
        // subsequently allocate a shell placeholder before failing.
        // SmFilletVertex() inherits SmVertex's zero tolerance, not ZoneTol3d.
        let (split_id, split_vertex) = fb.brep().vertices().iter().nth(split_vertex_index).unwrap();
        assert_eq!(split_vertex.point, Point3::ZERO);
        assert_eq!(split_vertex.tolerance, 0.0);
        assert!(!fb.brep().vertex_list().contains(&split_id));
    }

    #[test]
    fn topology_split_without_rail_end_use_is_a_null_pointer() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, ends) = two_rail_geom(&mut fb, &k);
        // the first rail's end use belongs to another geometry
        let other = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        fb.set_edgeuse_fillet_geom(ends[0], Some(other)).unwrap();
        let e = fb
            .topology_split(
                &k,
                g,
                FilletGeomType::Blends,
                FilletSolverId(0),
                &solver(true),
                &Brep::new(),
                &mut NoCorners,
            )
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                Some(&BlendFailure::Defect {
                    why: RAIL_END_NO_VU
                }),
                Some(SM_ERR_NULL_POINTER)
            ),
            "{e:?}"
        );
    }

    #[test]
    fn mate_cycle_is_bounded() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let a = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let b = vertex(&mut fb, &k, Point3::new(1.0, 0.0, 0.0));
        for (v, m) in [(a, b), (b, a)] {
            let fv = fb.fillet_vertex_mut(v).unwrap();
            fv.set_fillet_vertex_type(FilletVertexType::Mate);
            fv.set_mate(0, Some(m));
        }
        let e = fb
            .calc_mate_geom(&k, a, CornerLookup::default(), &mut Brep::new(), &mut [])
            .unwrap_err();
        assert!(is_depth_error(&e), "{e:?}");
        let e = fb
            .calc_corner_vert_geom(&k, b, CornerLookup::default(), &mut Brep::new(), &mut [])
            .unwrap_err();
        assert!(is_depth_error(&e), "{e:?}");
        assert!(!fb.fillet_vertex(a).unwrap().is_processed());
    }

    /// Fork 9b7cd48 (`CalcMateGeom`: `SER( pMainFV->CalcCornerVertGeom() )`): the main
    /// vertex's geometry fails. Upstream drops the status and the mate stays
    /// unprocessed (success); the error is returned, as the fork does (WR-661).
    #[test]
    fn mate_returns_a_failed_main_vertex() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let a = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let b = vertex(&mut fb, &k, Point3::new(1.0, 0.0, 0.0));
        let fv = fb.fillet_vertex_mut(a).unwrap();
        fv.set_fillet_vertex_type(FilletVertexType::Mate);
        fv.set_mate(0, Some(b));
        let r = fb.calc_mate_geom_with(
            &k,
            a,
            &mut Brep::new(),
            &mut (),
            0,
            |_, _, (), _| Err(SolidError::sm_err("main vertex")),
            |(), _, _, _| Ok(0),
        );
        assert_eq!(r.unwrap_err(), SolidError::sm_err("main vertex"));
        assert!(!fb.fillet_vertex(a).unwrap().is_processed());
    }

    #[test]
    fn mate_without_main_vertex_is_the_callers_set_up() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let a = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let e = fb
            .calc_mate_geom(&k, a, CornerLookup::default(), &mut Brep::new(), &mut [])
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                Some(&BlendFailure::FilletSetUpInvalid(
                    FilletSetUp::MateMainVertex
                )),
                Some(SM_ERR_NULL_POINTER)
            ),
            "{e:?}"
        );
    }

    #[test]
    fn corner_vertex_dispatch() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let v = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let mut target = Brep::new();
        // the calculators of parts 2 and 4 run (here they stop at the missing corner or
        // geometry), those of part 5 are stubs, the rest do nothing
        let ported = ["blend.fillet_geom_p2", "blend.fillet_geom_p4"];
        for t in [
            FilletVertexType::RailXRail,
            FilletVertexType::RailXEdgeuse,
            FilletVertexType::OnCrossSection,
            FilletVertexType::Setback,
            FilletVertexType::RailXExtendedEdgeuse,
            FilletVertexType::FilletX2Fillets,
        ] {
            fb.fillet_vertex_mut(v).unwrap().set_fillet_vertex_type(t);
            let r = fb.calc_corner_vert_geom(&k, v, CornerLookup::default(), &mut target, &mut []);
            let unit = r.as_ref().err().and_then(unit_of);
            assert!(unit.is_none_or(|u| !ported.contains(&u)), "{t:?}: {r:?}");
            assert!(r.is_err(), "{t:?}: {r:?}");
        }
        for (t, unit) in [
            (FilletVertexType::FilletXEdgeuse, None),
            (FilletVertexType::RailEnd, None),
            (FilletVertexType::Unknown, None),
        ] {
            fb.fillet_vertex_mut(v).unwrap().set_fillet_vertex_type(t);
            let r = fb.calc_corner_vert_geom(&k, v, CornerLookup::default(), &mut target, &mut []);
            assert_eq!(r.as_ref().err().and_then(unit_of), unit, "{t:?}: {r:?}");
        }
        // a processed vertex is not recomputed
        fb.fillet_vertex_mut(v)
            .unwrap()
            .set_fillet_vertex_type(FilletVertexType::RailXRail);
        fb.fillet_vertex_mut(v)
            .unwrap()
            .set_status(FilStatus::Processed);
        assert!(fb
            .calc_corner_vert_geom(&k, v, CornerLookup::default(), &mut target, &mut [])
            .is_ok());
    }

    #[test]
    fn corner_edge_dispatch() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let a = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let b = vertex(&mut fb, &k, Point3::new(1.0, 0.0, 0.0));
        let (e, _) = edge_with_uses(&mut fb, a, b, FilletEdgeType::CrossSection);

        // not made by a fillet corner
        let mut target = Brep::new();
        let err = fb
            .calc_corner_edge_geom(&k, e, CornerLookup::table(&[]), &mut [], &mut target)
            .unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect { why: FE_NO_CORNER }),
                Some(SM_ERR_NULL_POINTER)
            ),
            "{err:?}"
        );

        fb.fillet_edge_mut(e)
            .unwrap()
            .set_fillet_corner(Some(FilletCornerId(0)));
        // the part 5 calculators run
        for t in [
            FilletEdgeType::CrossSection,
            FilletEdgeType::FilletXSideFace,
            FilletEdgeType::OnExtendEdge,
        ] {
            fb.fillet_edge_mut(e).unwrap().set_fillet_edge_type(t);
            let r = fb.calc_corner_edge_geom(&k, e, CornerLookup::table(&[]), &mut [], &mut target);
            assert_ne!(
                r.as_ref().err().and_then(unit_of),
                Some("blend.fillet_geom_p5"),
                "{t:?}: {r:?}"
            );
        }
        for (t, unit) in [
            (FilletEdgeType::Rail, None),
            (FilletEdgeType::Unknown, None),
        ] {
            fb.fillet_edge_mut(e).unwrap().set_fillet_edge_type(t);
            let r = fb.calc_corner_edge_geom(&k, e, CornerLookup::table(&[]), &mut [], &mut target);
            assert_eq!(r.as_ref().err().and_then(unit_of), unit, "{t:?}: {r:?}");
        }
        // CalcRailRailInterpolation (part 2) runs
        fb.fillet_edge_mut(e)
            .unwrap()
            .set_fillet_edge_type(FilletEdgeType::RailRailInterpolation);
        let r = fb.calc_corner_edge_geom(&k, e, CornerLookup::table(&[]), &mut [], &mut target);
        assert_ne!(
            r.as_ref().err().and_then(unit_of),
            Some("blend.fillet_geom_p2"),
            "{r:?}"
        );

        // the part 6 calculators run: without an original edge, or a corner in the
        // table (both SM_ERR_NULL_POINTER)
        for (t, want) in [
            (FilletEdgeType::OnEdge, Some(SM_ERR_NULL_POINTER)),
            (FilletEdgeType::FilletEnd, Some(SM_ERR_NULL_POINTER)),
            (FilletEdgeType::SetbackRail, Some(SM_ERR_NULL_POINTER)),
            (FilletEdgeType::RailExtension, Some(SM_ERR_NULL_POINTER)),
        ] {
            fb.fillet_edge_mut(e).unwrap().set_fillet_edge_type(t);
            let err = fb
                .calc_corner_edge_geom(&k, e, CornerLookup::table(&[]), &mut [], &mut target)
                .unwrap_err();
            assert!(!err.is_unported(), "{t:?}: {err:?}");
            assert_eq!(code(&err), want, "{t:?}: {err:?}");
        }
    }

    #[test]
    fn fillet_int_fillet_needs_a_processed_end() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let a = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let b = vertex(&mut fb, &k, Point3::new(1.0, 0.0, 0.0));
        let (e, [eu0, eu1]) = edge_with_uses(&mut fb, a, b, FilletEdgeType::FilletXFillet);

        // uses without fillet geometry
        let err = fb
            .calc_edge_fillet_int_fillet(
                &k,
                e,
                None,
                CornerLookup::default(),
                &[],
                &mut Brep::new(),
            )
            .unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect { why: EU_NO_GEOM }),
                Some(SM_ERR_NULL_POINTER)
            ),
            "{err:?}"
        );

        let g1 = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        let g2 = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        fb.set_edgeuse_fillet_geom(eu0, Some(g1)).unwrap();
        fb.set_edgeuse_fillet_geom(eu1, Some(g2)).unwrap();

        // neither end processed
        let err = fb
            .calc_edge_fillet_int_fillet(
                &k,
                e,
                None,
                CornerLookup::default(),
                &[],
                &mut Brep::new(),
            )
            .unwrap_err();
        assert_eq!(code(&err), Some(SM_ERR), "{err:?}");
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::FilletXFilletEndsUnplaced {
                start: FilStatus::Unprocessed,
                end: FilStatus::Unprocessed,
            }),
            "{err:?}"
        );
        assert!(err.is_defect(), "{err:?}");
        // the uses were still added to their geometries' side edge uses
        assert!(fb.geom(g1).unwrap().side_eus.contains(&eu0));
        assert!(fb.geom(g2).unwrap().side_eus.contains(&eu1));

        // one end processed: the vertex calculator (part 5) takes over
        fb.fillet_vertex_mut(a)
            .unwrap()
            .set_status(FilStatus::Processed);
        let r = fb.calc_edge_fillet_int_fillet(
            &k,
            e,
            None,
            CornerLookup::default(),
            &[],
            &mut Brep::new(),
        );
        assert_ne!(
            r.as_ref().err().and_then(unit_of),
            Some("blend.fillet_geom_p5"),
            "{r:?}"
        );

        // both processed, but the geometries have no solver
        fb.fillet_vertex_mut(b)
            .unwrap()
            .set_status(FilStatus::Processed);
        let err = fb
            .calc_edge_fillet_int_fillet(
                &k,
                e,
                None,
                CornerLookup::default(),
                &[],
                &mut Brep::new(),
            )
            .unwrap_err();
        assert_eq!(code(&err), Some(SM_ERR_NULL_POINTER), "{err:?}");
    }

    #[test]
    fn recalc_needs_a_solver() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let (g, _) = two_rail_geom(&mut fb, &k);
        let mut s = solver(true);
        let err = fb
            .re_calc_fillet_geom(&k, g, &mut s, &Brep::new(), false, None, None)
            .unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
    }

    #[test]
    fn record_fillet_error_records_bad_int_with_or_without_error_info() {
        use crate::blend::fillet_corner::p3::FilletCornerKind;

        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let a = vertex(&mut fb, &k, Point3::new(0.0, 0.0, 0.0));
        let b = vertex(&mut fb, &k, Point3::new(1.0, 0.0, 0.0));
        let corner = FilletCorner::new(FilletCornerKind::FourByThree, None, None, None, 1e-6, 0.01);

        // without the executive's record the note goes to a scratch record
        record_fillet_error(&corner, None, FilletGeomId(0), FilletGeomId(1), a, b, None);

        let mut error_info = ErrorInfo::default();
        record_fillet_error(
            &corner,
            Some(&mut error_info),
            FilletGeomId(0),
            FilletGeomId(1),
            a,
            b,
            None,
        );
        assert_eq!(error_info.code, FilletErrorType::BadInt as i32);
        assert_eq!(
            error_info.surfaces,
            vec![
                Some(ExecutiveErrorObject::FilletGeomSurface(FilletGeomId(0))),
                Some(ExecutiveErrorObject::FilletGeomSurface(FilletGeomId(1))),
            ]
        );
        assert_eq!(
            error_info.fillet_vertices,
            [
                Some(ExecutiveErrorObject::FilletVertex(a)),
                Some(ExecutiveErrorObject::FilletVertex(b)),
            ]
        );
        assert_eq!(error_info.entity_name, "SmFillet4x3Corner");
        assert!(error_info.location.is_none());
        assert!(error_info.comment.contains(
            "SmFilletEdge::CalcFilletIntFillet(): failure to calculate intersection of two fillet surfaces"
        ));

        let site = Point3::new(978.0, 45.0, 66.5);
        let mut located = ErrorInfo::default();
        record_fillet_error(
            &corner,
            Some(&mut located),
            FilletGeomId(0),
            FilletGeomId(1),
            a,
            b,
            Some(site),
        );
        assert_eq!(located.location, Some(site));
        assert!(
            located.comment.contains(
                "SmFilletEdge::CalcFilletIntFillet(): failure to calculate intersection of two fillet surfaces at (978.000, 45.000, 66.500)"
            ),
            "{}",
            located.comment
        );
    }

    /// A non-rational curve of dimension `dim` (`NOW` weights; `NOZ` z for 2D).
    fn nl_curve(dim: u64, cpts: &[[f64; 3]], p: usize, u: &[f64]) -> Curve {
        use crate::nurbs::math::{CPoint, NOW};
        let pw = cpts
            .iter()
            .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
            .collect();
        let nurb = crate::nurbs::crv_basic::Curve::new(pw, p, u.to_vec()).unwrap();
        Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::from_nurb(
            nurb, dim, false,
        ))
    }

    fn nl_surface(net: &[&[[f64; 3]]], p: usize, q: usize, u: &[f64], v: &[f64]) -> Surface {
        use crate::nurbs::math::{CPoint, NOW};
        let net = net
            .iter()
            .map(|r| {
                r.iter()
                    .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let nl = crate::nurbs::srf_basic::Surface::new(net, p, q, u.to_vec(), v.to_vec()).unwrap();
        Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(
            nl, false,
        ))
    }

    /// Regression for #1260: `SmFilletEdge::CalcFilletIntFillet` trims the edge's 3D
    /// curve with `SmTol::GetZoneTol3d` of its holding edge (tolerance 0 here), not the
    /// system zone tolerance (1e-5). `blend.fillet_geom_p3` case gen0252 (seed
    /// 9207379614715588057): the trimmed curve's last span is about 5e-6 long, which a
    /// 1e-5 trim removes as degenerate; the C++ reference keeps it.
    #[test]
    fn fillet_int_fillet_trims_with_the_holding_edges_zone_tolerance() {
        use crate::nurbs::math::NOZ;
        // the C++ reference's trimmed 3D curve: degree 1, three control points
        const CPP_KNOTS: [f64; 5] = [
            -1.104_513_452_122_645_8,
            -1.104_513_452_122_645_8,
            1.201_280_111_256_772_8,
            1.222_877_848_654_892_6,
            1.222_877_848_654_892_6,
        ];
        const CPP_LAST_CPT: [f64; 3] = [
            0.000_338_501_802_028_413_25,
            0.000_078_518_153_924_537_57,
            -0.000_248_006_678_376_056_8,
        ];
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let mut processed = |p: Point3| {
            let v = vertex(&mut fb, &k, p);
            let fv = fb.fillet_vertex_mut(v).unwrap();
            fv.set_fillet_vertex_type(FilletVertexType::FilletXFillet);
            fv.set_status(FilStatus::Processed);
            v
        };
        let vs = processed(Point3::new(
            0.000_105_817_878_476_310_83,
            -0.000_066_443_487_047_124_61,
            0.000_112_863_628_475_403_11,
        ));
        let ve = processed(Point3::new(
            0.000_338_501_802_028_413_25,
            0.000_078_518_153_924_537_57,
            -0.000_248_006_678_376_056_8,
        ));
        let (e, [eu0, eu1]) = edge_with_uses(&mut fb, vs, ve, FilletEdgeType::FilletXFillet);
        let (a, b) = (-2.177_188_262_530_754_6, 3.695_862_267_709_534_5);
        {
            let edge = fb.brep_mut().edge_mut(e).unwrap();
            edge.curve = Some(nl_curve(
                3,
                &[
                    [
                        0.0,
                        -0.000_133_769_082_604_263_4,
                        0.000_280_931_205_387_305_47,
                    ],
                    [
                        0.000_333_333_333_333_333_3,
                        0.000_078_339_309_224_387_8,
                        -0.000_248_352_554_485_777_14,
                    ],
                    [
                        0.000_666_666_666_666_666_6,
                        0.000_089_873_654_030_745_55,
                        -0.000_226_045_746_923_379_07,
                    ],
                    [
                        0.001,
                        -0.000_255_656_071_096_027,
                        -0.000_239_737_035_766_988_37,
                    ],
                ],
                1,
                &[a, a, 1.201_280_111_256_772_8, 2.594_196_703_017_6, b, b],
            ));
            edge.interval = crate::geom::extent1d::Extent1d::from_min_max(a, b);
        }
        fb.brep_mut().edgeuse_mut(eu0).unwrap().uv_trim_curve = Some(nl_curve(
            2,
            &[
                [0.277_635_386_028_107_06, 0.881_132_710_821_883_4, NOZ],
                [0.893_729_069_862_596_6, 0.388_682_638_272_226_16, NOZ],
                [2.234_800_311_318_374, 0.193_686_268_600_660_4, NOZ],
                [2.702_601_334_513_802_5, -0.644_854_980_880_039_2, NOZ],
            ],
            2,
            &[0.0, 0.0, 0.0, 0.145_627_121_098_850_12, 1.0, 1.0, 1.0],
        ));
        fb.brep_mut().edgeuse_mut(eu1).unwrap().uv_trim_curve = Some(nl_curve(
            2,
            &[
                [0.0, 0.293_485_605_878_511_3, NOZ],
                [0.25, 0.162_720_483_899_117_97, NOZ],
                [0.5, -0.056_321_910_574_329_476, NOZ],
                [0.75, -0.255_386_910_539_379_5, NOZ],
                [1.0, -0.261_044_370_175_247_56, NOZ],
            ],
            2,
            &[
                a,
                a,
                a,
                2.650_093_897_450_678_2,
                3.015_371_142_299_211_5,
                b,
                b,
                b,
            ],
        ));

        let solvers = [
            FilletSolver::new(1.000_000_000_000_000_1e-7, 0.003_870_572_434_734_073, 0.01),
            FilletSolver::new(1.000_000_000_000_000_1e-7, 0.096_393_681_031_218_52, 0.01),
        ];
        let s1 = nl_surface(
            &[
                &[
                    [0.0, 0.0, -0.000_173_903_058_274_925_46],
                    [0.0, 0.0005, -0.000_172_803_636_844_708_77],
                    [0.0, 0.001, 0.000_038_076_718_940_271_59],
                ],
                &[
                    [
                        0.000_333_333_333_333_333_3,
                        0.0,
                        -0.000_085_774_398_936_551_81,
                    ],
                    [
                        0.000_333_333_333_333_333_3,
                        0.0005,
                        0.000_133_617_778_651_449_14,
                    ],
                    [
                        0.000_333_333_333_333_333_3,
                        0.001,
                        -0.000_076_690_057_952_548_91,
                    ],
                ],
                &[
                    [
                        0.000_666_666_666_666_666_6,
                        0.0,
                        0.000_026_802_323_645_016_252,
                    ],
                    [
                        0.000_666_666_666_666_666_6,
                        0.0005,
                        0.000_107_681_378_539_725_81,
                    ],
                    [
                        0.000_666_666_666_666_666_6,
                        0.001,
                        -0.000_179_497_678_246_563_82,
                    ],
                ],
                &[
                    [0.001, 0.0, -0.000_128_131_732_519_285_1],
                    [0.001, 0.0005, 0.000_096_610_858_228_524_5],
                    [0.001, 0.001, 0.000_057_059_943_579_616_247],
                ],
            ],
            2,
            1,
            &[0.0, 0.0, 0.0, 0.499_833_800_950_345_1, 1.0, 1.0, 1.0],
            &[0.0, 0.0, 0.164_652_975_445_663_43, 1.0, 1.0],
        );
        let s2 = nl_surface(
            &[
                &[
                    [0.0, 0.0, 0.000_411_449_121_375_960_54],
                    [0.0, 0.000_333_333_333_333_333_3, 0.000_349_270_388_934_398],
                    [
                        0.0,
                        0.000_666_666_666_666_666_6,
                        0.000_584_502_492_069_972_4,
                    ],
                    [0.0, 0.001, 0.000_645_357_628_003_180_3],
                ],
                &[
                    [0.0005, 0.0, 0.000_374_530_506_766_174_14],
                    [
                        0.0005,
                        0.000_333_333_333_333_333_3,
                        0.000_451_442_735_062_868_35,
                    ],
                    [
                        0.0005,
                        0.000_666_666_666_666_666_6,
                        0.000_649_504_122_310_550_2,
                    ],
                    [0.0005, 0.001, 0.000_674_899_707_060_231_2],
                ],
                &[
                    [0.001, 0.0, 0.000_608_871_472_768_614_4],
                    [
                        0.001,
                        0.000_333_333_333_333_333_3,
                        0.000_361_322_113_274_977_2,
                    ],
                    [
                        0.001,
                        0.000_666_666_666_666_666_6,
                        0.000_693_412_711_301_771,
                    ],
                    [0.001, 0.001, 0.000_463_392_478_135_597_3],
                ],
            ],
            2,
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            &[0.0, 0.0, 0.0, 0.242_484_947_411_334_47, 1.0, 1.0, 1.0],
        );
        for (i, (eu, srf)) in [(eu0, s1), (eu1, s2)].into_iter().enumerate() {
            let id = FilletSolverId(i as u32);
            let mut g =
                new_solver_fillet_geom(&k, id, &solvers[i], FilletGeomType::Blends).unwrap();
            g.set_fillet_surface(Some(srf));
            let g = fb.add_geom(g);
            fb.set_edgeuse_fillet_geom(eu, Some(g)).unwrap();
        }

        fb.calc_edge_fillet_int_fillet(
            &k,
            e,
            None,
            CornerLookup::default(),
            &solvers,
            &mut Brep::new(),
        )
        .unwrap();

        let curve = fb.brep().edge(e).unwrap().curve.as_ref().unwrap();
        let nurb = match curve.kind() {
            CurveKind::BSpline(bs) => bs.gw_nurb().unwrap(),
            other => panic!("not a B-spline: {other:?}"),
        };
        assert_eq!(nurb.knots(), &CPP_KNOTS[..]);
        assert_eq!(nurb.cpts().len(), 3);
        let last = nurb.cpts().last().unwrap();
        assert_eq!([last.x, last.y, last.z], CPP_LAST_CPT);
    }

    #[test]
    fn a_split_off_rail_end_alone_wraps_at_the_seam() {
        use OrientType::{Opposite, Same};
        // the main rails start at 1.0 and end after it; the split-off rail's end lies
        // before that start, so it alone puts the piece across the seam
        let wrapped = [
            (1.0, Same, true),
            (2.0, Opposite, true),
            (0.25, Opposite, false),
        ];
        assert_eq!(seam_wrap_start(&wrapped), Some(1.0));
        // every end in order: no wrap
        let in_order = [
            (1.0, Same, true),
            (2.0, Opposite, true),
            (3.0, Opposite, false),
        ];
        assert_eq!(seam_wrap_start(&in_order), None);
    }

    #[test]
    fn a_failed_end_drop_keeps_its_error_or_names_the_miss() {
        use crate::blend::fillet_executive::NoRoomReason;
        use crate::error::ErrorKind;
        // a drop that errs: a defect over the drop's error, whose class decides
        let refusal = SolidError::blend(
            "blend::drop",
            BlendFailure::NoRoom(NoRoomReason::BandsOverlap),
        );
        let defect = SolidError::blend("blend::drop", BlendFailure::StageFailed);
        for cause in [refusal, defect] {
            let e = end_drop_failed::<()>(Err(cause.clone()), true, 1e-4);
            assert_eq!(e.operation(), OP_FIF, "{e:?}");
            assert_eq!(
                failure(&e),
                (
                    Some(&BlendFailure::Defect {
                        why: END_DROP_FAILED
                    }),
                    Some(SM_ERR)
                ),
                "{e:?}"
            );
            assert_eq!(e.cause(), Some(&cause), "{e:?}");
            assert_eq!(
                (e.is_defect(), e.is_refusal()),
                (cause.is_defect(), cause.is_refusal()),
                "{e:?}"
            );
        }
        // a drop that found no point: the named miss, with nothing below it
        for at_end in [false, true] {
            let e = end_drop_failed(Ok(()), at_end, 1e-4);
            assert_eq!(e.operation(), OP_FIF, "{e:?}");
            assert_eq!(
                failure(&e),
                (
                    Some(&BlendFailure::FilletEndOffIntersectionCurve {
                        at_end,
                        tolerance: 1e-4
                    }),
                    Some(SM_ERR)
                ),
                "{e:?}"
            );
            assert_eq!(e.kind(), ErrorKind::NotFound, "{e:?}");
            assert_eq!(e.cause(), None, "{e:?}");
            assert!(!e.is_defect() && !e.is_refusal(), "{e:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
