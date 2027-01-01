
    use super::*;
    use crate::geom::extent1d::Extent1d;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;

    /// Solvers the Mixed entry points below never reach: they refuse the corner first.
    struct UnreachedSolvers;

    impl SweptSolvers for UnreachedSolvers {
        fn solver_of_edgeuse(&self, _: EdgeuseId) -> Result<&FilletSolver> {
            Err(SolidError::null_pointer("test"))
        }
        fn offset_radii_can_change(&self, _: EdgeuseId) -> Result<bool> {
            Err(SolidError::null_pointer("test"))
        }
        fn solver(&self, _: FilletSolverId) -> Result<&FilletSolver> {
            Err(SolidError::null_pointer("test"))
        }
        fn constant_offsets(&self, _: FilletSolverId) -> Result<Option<[f64; 2]>> {
            Err(SolidError::null_pointer("test"))
        }
    }

    /// `err` is the caller's corner without its Mixed event, with the `SM_ERR` status the
    /// site had before (a failed check, not the kind's `SM_ERR_NULL_POINTER` default;
    /// #20725's third review).
    fn assert_event_not_set_with_sm_err(err: &SolidError) {
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::EventNotSet,
                entity: None,
            }),
            "{err:?}"
        );
        assert_eq!(
            crate::error::upstream_status(err),
            Some(crate::error::SM_ERR)
        );
    }

    #[test]
    fn a_corner_without_its_mixed_event_keeps_the_vertex_sites_status() {
        use crate::blend::fillet_corner::p3::FilletCornerKind;
        let corner = FilletCorner::new(
            FilletCornerKind::ThreeByTwoMixed,
            None,
            None,
            None,
            1e-6,
            1e-3,
        );
        let k = Kernel::default();
        let err = calc_mixed_vert_geom(
            &k,
            &Brep::new(),
            &mut FilletBrep::new(),
            &corner,
            &UnreachedSolvers,
        )
        .unwrap_err();
        assert_event_not_set_with_sm_err(&err);
    }

    #[test]
    fn a_corner_without_its_mixed_event_keeps_the_edge_sites_status() {
        use crate::blend::fillet_corner::p3::FilletCornerKind;
        let mut corner = FilletCorner::new(
            FilletCornerKind::ThreeByTwoMixed,
            None,
            None,
            None,
            1e-6,
            1e-3,
        );
        let k = Kernel::default();
        let err = calc_mixed_edge_geom(
            &k,
            &mut Brep::new(),
            &mut FilletBrep::new(),
            &mut corner,
            &UnreachedSolvers,
        )
        .unwrap_err();
        assert_event_not_set_with_sm_err(&err);
    }

    /// A unit box's first edge, its curve replaced by the polyline from its start
    /// vertex P0 through its end vertex P1 on to P1 + n, n square to the edge, with the
    /// edge on the first half: the curve turns a right angle at the edge's end vertex.
    /// Also a vertex off the edge.
    fn kinked_edge() -> (Brep, EdgeId, VertexId, VertexId, VertexId) {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let e = b.edges().ids().next().unwrap();
        let (v0, v1) = edge::start_end_vertices(&b, e).unwrap();
        let (v0, v1) = (v0.unwrap(), v1.unwrap());
        let off = b.vertices().ids().find(|&v| v != v0 && v != v1).unwrap();
        let (p0, p1) = (b.vertex(v0).unwrap().point, b.vertex(v1).unwrap().point);
        let along = p1 - p0;
        let n = if along.cross(Vec3::Z).length() > 0.5 {
            along.cross(Vec3::Z)
        } else {
            along.cross(Vec3::X)
        };
        let mut cur = allocate_nurb_curve(2, 1, 4).unwrap();
        for (d, s) in cur.cpts_mut().iter_mut().zip([p0, p1, p1 + n]) {
            d.x = s.x;
            d.y = s.y;
            d.z = s.z;
            d.w = -f64::MAX;
        }
        cur.knots_mut().copy_from_slice(&[0.0, 0.0, 0.5, 1.0, 1.0]);
        let rec = b.edge_mut(e).unwrap();
        rec.curve = Some(Curve::from(BSplineCurve::from_nurb(cur, 3, false)));
        rec.interval = Extent1d::from_min_max(0.0, 0.5);
        (b, e, v0, v1, off)
    }

    /// Fork b785227: the tangent leaving the end vertex is the edge's own, taken from
    /// below its end and turned: from P1 to P0 here. Before it, the curve's tangent from above (the
    /// next segment's, along n) was kept, since it is square to the way to the 1e-3 sample.
    #[test]
    fn leaving_end_vertex_takes_the_edge_sense_from_inside() {
        let k = Kernel::default();
        let (b, e, v0, v1, off) = kinked_edge();
        let (p0, p1) = (b.vertex(v0).unwrap().point, b.vertex(v1).unwrap().point);
        let at_end = leaving(&k, &b, e, v1, "test").unwrap();
        assert_eq!(at_end, (p0 - p1).unitize().unwrap());
        let at_start = leaving(&k, &b, e, v0, "test").unwrap();
        assert_eq!(at_start, (p1 - p0).unitize().unwrap());
        // an edge that does not meet the vertex is an error
        assert!(leaving(&k, &b, e, off, "test").is_err());
    }

    /// An edge that does not meet the vertex is invalid caller input (`leaving`
    /// is reached from the public entry points with a caller's corner), with the `SM_ERR`
    /// status the bare status had.
    #[test]
    fn an_edge_off_the_vertex_is_invalid_input() {
        let k = Kernel::default();
        let (b, e, _, _, off) = kinked_edge();
        let err = leaving(&k, &b, e, off, OP_VERT).unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::EdgeOffVertex,
                entity: Some(EntityRef::Edge(e)),
            }),
            "{err:?}"
        );
        assert!(!err.is_defect(), "{err:?}");
        assert_eq!(err.operation(), OP_VERT);
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
