
    use super::super::p1::proto::{EdgeDefinition, ProtoGeometry, ProtoTopology, VertexDefinition};
    use super::*;
    use crate::curve::line::Line;
    use crate::error::SM_ERR;
    use crate::geom::extent2d::Extent2d;
    use crate::intersect::point_class::PointClassType;
    use crate::math::det;
    use crate::math::{Point2, Point3};
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::surface::surface::Surface;
    use crate::surface::volume::Volume;
    use crate::topology::Brep;

    /// An intersector without relationships has no mated pair to unlink.
    #[test]
    fn no_mates_has_no_relationship_to_remove() {
        let e = Mates::<H>::remove_relationship(&mut NoMates, vtx(0), vtx(1)).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NotAMatedPair));
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed, "{e}");
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(usize, ClassObjectKind);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            self.1
        }
    }

    const fn vtx(i: usize) -> H {
        H(i, ClassObjectKind::Vertex)
    }

    const fn edg(i: usize) -> H {
        H(i, ClassObjectKind::Edge)
    }

    /// Vertices 0 and 1 of B-rep 1 coincide and are joined by the long edges 0 and 1
    /// (both on curve 0); vertices 2 and 3 of B-rep 2 are far apart. Records every
    /// `GlueVertices` call and refuses one of a vertex already glued away; records
    /// every `SqueezeEdge` and `DeleteEdge` (after a squeeze, `edge_other_vertex` answers
    /// vertex 0).
    struct Pool {
        curves: Vec<Curve>,
        glued: Vec<(H, H)>,
        squeezed: Vec<H>,
        deleted: Vec<H>,
    }

    impl Pool {
        fn new() -> Self {
            Self::with_length(10.0)
        }

        /// As [`Pool::new`] with edges `length` long.
        fn with_length(length: f64) -> Self {
            let line = Line::create_line_segment(
                3,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(length, 0.0, 0.0),
                None,
            )
            .unwrap();
            Self {
                curves: vec![Curve::from(line)],
                glued: Vec::new(),
                squeezed: Vec::new(),
                deleted: Vec::new(),
            }
        }
    }

    impl ClassGeometry<H> for Pool {
        fn curve(&self, o: H) -> Option<&Curve> {
            (o.1 == ClassObjectKind::Curve)
                .then(|| self.curves.get(o.0))
                .flatten()
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            None
        }
        /// Vertices 4.. lie on the x axis: 4 at x = 20, then 1.5e-5 and 2.8e-5 past it.
        fn classification_vertex_point(&self, vertex: H) -> Option<Point3> {
            let dx = match vertex.0 {
                4 => 0.0,
                5 => 1.5e-5,
                6 => 2.8e-5,
                _ => return None,
            };
            Some(Point3::new(20.0 + dx, 0.0, 0.0))
        }
        fn topology_zone_tol_3d(&self, object: H) -> Option<f64> {
            (object.1 == ClassObjectKind::Vertex && object.0 >= 4).then_some(1e-5)
        }
    }

    impl ProtoGeometry<H> for Pool {
        fn curve_mut(&mut self, o: H) -> Option<&mut Curve> {
            (o.1 == ClassObjectKind::Curve)
                .then(|| self.curves.get_mut(o.0))
                .flatten()
        }
    }

    impl ProtoTopology<H> for Pool {
        fn vertex_use_faces(&self, _vertex: H) -> Result<Vec<Option<H>>> {
            Ok(Vec::new())
        }
        fn edge_use_faces(&self, _edge: H) -> Result<Vec<Option<H>>> {
            Ok(Vec::new())
        }
        fn edge_start_vertex(&self, _edge: H) -> Result<Option<H>> {
            Ok(Some(vtx(0)))
        }
        fn edge_other_vertex(&self, _edge: H, _vertex: Option<H>) -> Result<Option<H>> {
            Ok(Some(if self.squeezed.is_empty() {
                vtx(1)
            } else {
                vtx(0)
            }))
        }
        fn vertex_point(&self, vertex: H) -> Result<Point3> {
            Ok(match vertex.0 {
                2 => Point3::new(0.0, 5.0, 0.0),
                3 => Point3::new(0.0, -5.0, 0.0),
                _ => Point3::new(0.0, 0.0, 0.0),
            })
        }
        fn edge_brep(&self, _edge: H) -> Result<Option<crate::geom::attribute::ObjectKey>> {
            Ok(None)
        }
        fn edge_faces(&self, _edge: H) -> Result<Vec<H>> {
            Ok(Vec::new())
        }
    }

    impl ProtoBrep<H> for Pool {
        fn edge_interval(&self, _edge: H) -> Option<Extent1d> {
            Some(self.curves.first()?.natural_interval())
        }
        fn edge_curve(&self, _edge: H) -> Option<Option<H>> {
            Some(Some(H(0, ClassObjectKind::Curve)))
        }
        fn topology_tolerance(&self, _topo: H) -> Option<f64> {
            Some(1e-5)
        }
        fn face_uv_domain(&self, _face: H) -> Option<Extent2d> {
            None
        }
        fn set_face_uv_domain(&mut self, _face: H, _domain: Extent2d) -> Option<()> {
            None
        }
        fn face_surface(&self, _face: H) -> Option<Option<H>> {
            None
        }
        fn edge_edgeuse_of_face(&self, _edge: H, _face: H) -> Result<Option<H>> {
            Ok(None)
        }
        fn edge_is_connected_to_face(&self, _edge: H, _face: H) -> Result<bool> {
            Ok(false)
        }
        fn insert_curve(&mut self, curve: Curve) -> Option<H> {
            self.curves.push(curve);
            Some(H(self.curves.len() - 1, ClassObjectKind::Curve))
        }
        fn vertex_common_edges(&self, v1: H, v2: H) -> Result<Vec<H>> {
            Ok(if (v1, v2) == (vtx(0), vtx(1)) {
                vec![edg(0), edg(1)]
            } else {
                Vec::new()
            })
        }
        fn face_curve_on_classify(
            &self,
            _k: &Kernel,
            _face: H,
            _do_point_classify: bool,
            _cc: &mut CurveClassification<H>,
        ) -> Result<bool> {
            Ok(false)
        }
        fn face_trim_uv_domain(&mut self, _k: &Kernel, _face: H) -> Result<Extent2d> {
            Err(SolidError::invalid_input("test", "unused"))
        }
        fn face_point_classify_uv(
            &mut self,
            _k: &Kernel,
            _face: H,
            _uv: Point2,
            _source_tolerance: f64,
        ) -> Result<PointClassType> {
            Err(SolidError::invalid_input("test", "unused"))
        }
        fn brep_squeeze_edge(
            &mut self,
            _k: &mut Kernel,
            _brep: H,
            edge: H,
            _survivor: H,
        ) -> Result<()> {
            self.squeezed.push(edge);
            Ok(())
        }
        fn brep_point_3d_classify(
            &mut self,
            _k: &Kernel,
            _brep: H,
            _point: Point3,
            _tolerance: f64,
            _boundary_intersections: bool,
        ) -> Result<PointClassification<H>> {
            Err(SolidError::invalid_input("test", "unused"))
        }
        fn brep_make_edge_in_face(
            &mut self,
            _k: &Kernel,
            _brep: H,
            _face: H,
            _start: H,
            _end: H,
            _curve: Curve,
            _uv_curve: Option<Curve>,
            _interval: Extent1d,
            _orientation: OrientType,
            _tolerance: f64,
        ) -> Result<(Option<H>, Option<H>, Option<H>)> {
            Err(SolidError::invalid_input("test", "unused"))
        }
        fn edgeuse_evaluate_binormal(&mut self, _k: &Kernel, _eu: H, _param: f64) -> Result<Vec3> {
            Err(SolidError::invalid_input("test", "unused"))
        }
    }

    impl BrepGlue<H> for Pool {
        fn delete_edge(&mut self, _k: &mut Kernel, _brep: H, edge: H) -> Result<()> {
            self.deleted.push(edge);
            Ok(())
        }
        fn glue_vertices(
            &mut self,
            _k: &mut Kernel,
            _brep: H,
            v1: H,
            v2: H,
            _opt_wire_edges_in_brep: Option<&[H]>,
        ) -> Result<()> {
            let again = self.glued.iter().any(|&(_, gone)| gone == v2);
            self.glued.push((v1, v2));
            if again {
                return Err(SolidError::invalid_input(
                    "test",
                    "vertex already glued away",
                ));
            }
            Ok(())
        }
    }

    fn region_pc(o: H) -> PointClassification<H> {
        let mut pc = PointClassification::new(1e-5);
        pc.set_class_object(PointClassType::Region, Some(o));
        pc
    }

    #[test]
    fn glue_stops_once_the_second_vertex_is_glued_away() {
        // da8d05e (#371): two coincident vertices joined by two long common edges;
        // gluing for the first edge deletes the second vertex, which the second
        // edge's step glued again (upstream: a use-after-free)
        let mut k = Kernel::default();
        let mut pool = Pool::new();
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let mut m = ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let r = H(50, ClassObjectKind::Region);
        for (v1, v2) in [(vtx(0), vtx(2)), (vtx(1), vtx(3))] {
            let mut vd =
                VertexDefinition::new(&k, &pool, &region_pc(r), &region_pc(r), p, 1e-5, 1e-6, None)
                    .unwrap();
            vd.set_final_vertex(1, Some(v1));
            vd.set_final_vertex(2, Some(v2));
            let id = m.insert_vertex_definition(vd).unwrap();
            m.add_vertex_definition(pv, id).unwrap();
        }

        m.glue_coincident_brep_vertices(&mut k, &mut pool, &mut NoMates)
            .unwrap();
        assert_eq!(pool.glued, vec![(vtx(0), vtx(1))]);
        // the second definition, whose B-rep 1 vertex is gone, is deleted
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 1);
    }

    #[test]
    fn glue_deletes_a_second_short_common_edge_after_the_squeeze() {
        // the delete branch runs as upstream after a squeeze;
        // boolean.api_brep crossing_creases_union_d1e-05
        let mut k = Kernel::default();
        let mut pool = Pool::with_length(1e-6);
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let mut m = ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let r = H(50, ClassObjectKind::Region);
        for (v1, v2) in [(vtx(0), vtx(2)), (vtx(1), vtx(3))] {
            let mut vd =
                VertexDefinition::new(&k, &pool, &region_pc(r), &region_pc(r), p, 1e-5, 1e-6, None)
                    .unwrap();
            vd.set_final_vertex(1, Some(v1));
            vd.set_final_vertex(2, Some(v2));
            let id = m.insert_vertex_definition(vd).unwrap();
            m.add_vertex_definition(pv, id).unwrap();
        }

        m.glue_coincident_brep_vertices(&mut k, &mut pool, &mut NoMates)
            .unwrap();
        assert_eq!(pool.squeezed, vec![edg(0)]);
        assert_eq!(pool.deleted, vec![edg(1)]);
        assert!(pool.glued.is_empty());
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 1);
    }

    /// A vertex definition first placed by a grazing crossing is placed again by a later
    /// one whose misplacement bound along the edge (gap over sine) is smaller (here the
    /// same gap at a steeper angle), and not by one whose bound is larger (WR-410, #1059).
    /// Its points lie on a curve, not an edge, so no moved edge stretch needs a certificate.
    #[test]
    fn issue_1059_a_steeper_crossing_places_the_vertex_definition() {
        let k = Kernel::default();
        let pool = Pool::new();
        let curve = H(0, ClassObjectKind::Curve);
        let on_curve = |t: f64| {
            let mut pc = PointClassification::new(1e-6);
            pc.set_class_object(PointClassType::Curve, Some(curve));
            pc.set_t_param(t, false);
            pc
        };
        // two points 1e-8 apart, within the curve's zone tolerance
        let (pc1, pc2) = (on_curve(0.5), on_curve(0.5 + 1e-9));
        let mut vd = VertexDefinition::new(
            &k,
            &pool,
            &pc1,
            &pc2,
            Vec3::new(5.0, 0.0, 0.0),
            1e-6,
            0.0,
            None,
        )
        .unwrap();
        // the first crossing to arrive places it, here at a grazing angle
        assert!(!vd
            .place_by_crossing(&k, &pool, &pc1, &pc2, 0.02, None)
            .unwrap());
        // a steeper crossing fixes it more closely
        assert!(vd
            .place_by_crossing(&k, &pool, &pc1, &pc2, 0.9, None)
            .unwrap());
        // a more grazing one than that does not
        assert!(!vd
            .place_by_crossing(&k, &pool, &pc1, &pc2, 0.5, None)
            .unwrap());
    }

    /// A proto vertex relates two vertices within their intersection tolerance (two zones
    /// of 1e-5: 2e-5), and none farther apart: vertices 1.5e-5 apart make one, vertices
    /// 2.8e-5 apart (the corners of two pie slices whose arc centre misses the apex by
    /// 4.85e-5, each within 1.41e-5 of the cylinders' crossing) make none, where upstream
    /// made one of tolerance 2.8e-5 that merged the two corners.
    #[test]
    fn a_proto_vertex_never_relates_vertices_farther_apart_than_their_tolerance() {
        let k = Kernel::default();
        let pool = Pool::new();
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let mut m = ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
        let on = |v: usize| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Vertex, Some(vtx(v)));
            pc
        };
        let (pv, created) = m
            .find_or_create_proto_vertex_pcs(&k, &pool, &mut on(4), &mut on(6))
            .unwrap();
        assert_eq!((pv, created), (None, false));
        assert!(m.proto_vertices().is_empty());
        let (pv, created) = m
            .find_or_create_proto_vertex_pcs(&k, &pool, &mut on(4), &mut on(5))
            .unwrap();
        assert!(pv.is_some() && created);
    }

    /// The vertices' distance is measured even when a classification starts without
    /// parameters, where `sm_FindPositionFromPCs` reports a deviation of 0: vertices
    /// 2.8e-5 apart (past the 2e-5 band) still make no proto vertex, either way round.
    #[test]
    fn vertices_without_parameters_are_measured_before_they_are_related() {
        let k = Kernel::default();
        let pool = Pool::new();
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let mut m = ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
        let on = |v: usize, set: bool| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Vertex, Some(vtx(v)));
            if !set {
                pc.unset_parameters();
            }
            pc
        };
        let (mut unset, mut set) = (on(6, false), on(4, true));
        let found = find_position_from_pcs(&k, &pool, &mut unset, &mut set).unwrap();
        assert_eq!(found.deviation, 0.0);
        // with neither set there is no point to place the position at: the caller's input
        let e =
            find_position_from_pcs(&k, &pool, &mut on(6, false), &mut on(4, false)).unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::ClassificationParametersUnset)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        for (a, c) in [(false, true), (true, false)] {
            let (pv, created) = m
                .find_or_create_proto_vertex_pcs(&k, &pool, &mut on(4, a), &mut on(6, c))
                .unwrap();
            assert_eq!((pv, created), (None, false), "{a} {c}");
        }
        assert!(m.proto_vertices().is_empty());
        let (pv, created) = m
            .find_or_create_proto_vertex_pcs(&k, &pool, &mut on(4, false), &mut on(5, true))
            .unwrap();
        assert!(pv.is_some() && created);
    }

    /// A proto edge is not split at a point its definition refuses to split at: one
    /// 5e-5 from its end, farther than the proto edge's tolerance (1e-5) but within ten
    /// times the definition's. The split once went ahead without the definition, leaving
    /// an upper child with no definitions, on which the boolean stopped ("a proto edge
    /// has no edge definitions"); a join onto a wall whose sketch had two corner arcs
    /// tangent up to round-off met it.
    #[test]
    fn a_split_its_definition_refuses_leaves_the_proto_edge_whole() {
        let k = Kernel::default();
        let mut pool = Pool::new();
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let mut m = ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
        let ivl = pool.curves[0].natural_interval();
        let start = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let end = m
            .new_proto_vertex(Point3::new(10.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(start);
        m.add_proto_vertex(end);
        let pe = m.new_proto_edge(&k, Some(start), Some(end), ivl).unwrap();
        m.add_proto_edge(pe);
        for pv in [start, end] {
            m.proto_vertex_mut(pv).unwrap().add_proto_edge(pe);
        }
        let curve = H(0, ClassObjectKind::Curve);
        let ed = EdgeDefinition::new(Some(curve), ivl, edg(0), edg(1), 1e-5, None, None, None);
        let ed = m.insert_edge_definition(ed).unwrap();
        m.add_edge_definition(&k, &mut pool, pe, ed).unwrap();

        // 5e-5 short of the end of the 10-long line
        let dt = ivl.min() + (ivl.max() - ivl.min()) * (1.0 - 5e-6);
        let split = m.proto_edge_split(&k, &mut pool, pe, dt).unwrap();
        assert_eq!(split, (None, None));
        assert_eq!(m.proto_edges(), [pe]);
        assert_eq!(m.proto_edge(pe).unwrap().edge_definitions(), [ed]);
        assert_eq!(m.proto_edge(pe).unwrap().xsect_interval(), ivl);
    }

    /// Two coincident lines overlapping along 5e-5 (`x = 0..10` and `x = 9.99995..20`)
    /// overlap within one end of each, where their definitions refuse to split. There is
    /// no piece of either to combine: combining the whole edges would put the second's
    /// definition on the first's vertices. The pairwise split refuses before changing
    /// anything, and each proto edge keeps its definition on its own vertices.
    #[test]
    fn an_overlap_within_the_no_split_zone_of_an_end_is_refused_unchanged() {
        let k = Kernel::default();
        let mut pool = Pool::new();
        let b0 = 9.99995;
        pool.curves.push(Curve::from(
            Line::create_line_segment(3, Vec3::new(b0, 0.0, 0.0), Vec3::new(20.0, 0.0, 0.0), None)
                .unwrap(),
        ));
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let mut m = ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
        let mut edge = |m: &mut ProtoTopologyManager<H>, ci: usize, from: f64, to: f64| {
            let ivl = pool.curves[ci].natural_interval();
            let s = m
                .new_proto_vertex(Point3::new(from, 0.0, 0.0), 1e-5)
                .unwrap();
            let t = m.new_proto_vertex(Point3::new(to, 0.0, 0.0), 1e-5).unwrap();
            m.add_proto_vertex(s);
            m.add_proto_vertex(t);
            let pe = m.new_proto_edge(&k, Some(s), Some(t), ivl).unwrap();
            m.add_proto_edge(pe);
            for pv in [s, t] {
                m.proto_vertex_mut(pv).unwrap().add_proto_edge(pe);
            }
            let curve = H(ci, ClassObjectKind::Curve);
            let ed = EdgeDefinition::new(
                Some(curve),
                ivl,
                edg(2 * ci),
                edg(2 * ci + 1),
                1e-5,
                None,
                None,
                None,
            );
            let ed = m.insert_edge_definition(ed).unwrap();
            m.add_edge_definition(&k, &mut pool, pe, ed).unwrap();
            (pe, ed, ivl)
        };
        let (pe1, ed1, ivl1) = edge(&mut m, 0, 0.0, 10.0);
        let (pe2, ed2, ivl2) = edge(&mut m, 1, b0, 20.0);

        let e = m
            .split_intersecting_proto_edges(&k, &mut pool, pe1, pe2)
            .unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::OverlapBelowSplitResolution)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(m.proto_edges(), [pe1, pe2]);
        for (pe, ed, ivl, from, to) in [(pe1, ed1, ivl1, 0.0, 10.0), (pe2, ed2, ivl2, b0, 20.0)] {
            let p = m.proto_edge(pe).unwrap();
            assert_eq!(p.edge_definitions(), [ed]);
            assert_eq!(p.xsect_interval(), ivl);
            let at = |v: Option<ProtoVertexId>| m.proto_vertex(v.unwrap()).unwrap().position();
            assert_eq!(at(p.start_proto_vertex()), Point3::new(from, 0.0, 0.0));
            assert_eq!(at(p.end_proto_vertex()), Point3::new(to, 0.0, 0.0));
        }
        // a proto edge that an earlier split left without definitions stops the pair's split
        m.proto_edge_mut(pe2).unwrap().clear_edge_definitions();
        let e = m
            .split_intersecting_proto_edges(&k, &mut pool, pe1, pe2)
            .unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::IntersectingProtoEdgeEmpty)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed, "{e}");
    }

    /// An interval whose end proto vertices exist but whose `CreateProtoEdge` fails (its
    /// uv curve, over `5..6`, refuses the interval's trim) makes no edge. The helper drops
    /// the failure as upstream does, `(None, false)`; where the result needs the edge (an
    /// overlap group's replacement, a Boolean's interval) it is passed on, so the caller
    /// refuses rather than build a body without the interval (#18927).
    #[test]
    fn a_needed_edge_passes_on_the_failure_that_left_it_unmade() {
        use crate::error::nurbs::{BSplineFailure, NurbsFailure};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let k = Kernel::default();
        let mut pool = Pool::new();
        let mut uv = Curve::from(BSplineCurve::create_line_segment(3, Vec3::X, Vec3::Y).unwrap());
        assert!(uv
            .reparam_bspline_to(&Extent1d::from_min_max(5.0, 6.0))
            .unwrap());
        pool.curves.push(uv);
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let curve = H(0, ClassObjectKind::Curve);
        let ivl = pool.curves[0].natural_interval();
        let at = |class: PointClassType, o: H| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(class, Some(o));
            pc
        };
        let classification = |uv: Option<H>| {
            let mut cc = CurveClassification::with_curve_interval(&k, curve, ivl, 1e-5);
            cc.set_uv_curve1(uv);
            cc
        };
        let interval = |v: usize, ed: usize| CurveInterval {
            interval: ivl,
            start: at(PointClassType::Vertex, vtx(v)),
            mid: at(PointClassType::Edge, edg(ed)),
            end: at(PointClassType::Vertex, vtx(v)),
        };
        let cc1 = classification(Some(H(1, ClassObjectKind::Curve)));
        let cc2 = classification(None);
        for needed in [false, true] {
            let mut m =
                ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
            let (mut ci1, mut ci2) = (interval(4, 0), interval(5, 1));
            let r = if needed {
                m.find_or_create_needed_proto_edge(
                    &k, &mut pool, 1e-6, &cc1, &mut ci1, &cc2, &mut ci2,
                )
            } else {
                m.find_or_create_proto_edge(&k, &mut pool, 1e-6, &cc1, &mut ci1, &cc2, &mut ci2)
            };
            assert_eq!(m.proto_vertices().len(), 1, "{needed}");
            assert!(m.proto_edges().is_empty(), "{needed}");
            if needed {
                let e = r.unwrap_err();
                assert!(
                    matches!(
                        e.nurbs_failure(),
                        Some(NurbsFailure::BSpline(
                            BSplineFailure::ParameterOutside { .. }
                        ))
                    ),
                    "{e}"
                );
            } else {
                assert_eq!(r.unwrap(), (None, false));
            }
        }
    }

    /// An interval whose start proto vertex fails (neither classification of the start
    /// has parameters, so no position can be found) while its end makes one: the helper
    /// makes no edge, `(None, false)`; a needed edge passes the start's failure on. With
    /// its middle on a vertex the interval makes no edge for a geometric reason whatever
    /// its ends did, and gives `(None, false)` either way (#18927).
    #[test]
    fn a_needed_edge_passes_on_a_failed_end_unless_it_would_make_no_edge() {
        let k = Kernel::default();
        let mut pool = Pool::new();
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let curve = H(0, ClassObjectKind::Curve);
        let ivl = pool.curves[0].natural_interval();
        let at = |class: PointClassType, o: H, set: bool| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(class, Some(o));
            if !set {
                pc.unset_parameters();
            }
            pc
        };
        let cc = CurveClassification::with_curve_interval(&k, curve, ivl, 1e-5);
        let interval = |v: usize, class: PointClassType, mid: H| CurveInterval {
            interval: ivl,
            start: at(PointClassType::Vertex, vtx(v), false),
            mid: at(class, mid, true),
            end: at(PointClassType::Vertex, vtx(v), true),
        };
        for (mid_on_vertex, needed) in [(false, false), (false, true), (true, false), (true, true)]
        {
            let mut m =
                ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
            let (class, mid): (_, fn(usize) -> H) = if mid_on_vertex {
                (PointClassType::Vertex, vtx)
            } else {
                (PointClassType::Edge, edg)
            };
            let (mut ci1, mut ci2) = (interval(4, class, mid(0)), interval(5, class, mid(1)));
            let r = if needed {
                m.find_or_create_needed_proto_edge(
                    &k, &mut pool, 1e-6, &cc, &mut ci1, &cc, &mut ci2,
                )
            } else {
                m.find_or_create_proto_edge(&k, &mut pool, 1e-6, &cc, &mut ci1, &cc, &mut ci2)
            };
            let case = format!("mid on vertex {mid_on_vertex}, needed {needed}");
            // the end's proto vertex is made, the start's is not
            assert_eq!(m.proto_vertices().len(), 1, "{case}");
            assert!(m.proto_edges().is_empty(), "{case}");
            if needed && !mid_on_vertex {
                let e = r.unwrap_err();
                assert_eq!(
                    e.topology_failure(),
                    Some(&TopologyFailure::ClassificationParametersUnset),
                    "{case}: {e}"
                );
            } else {
                assert_eq!(r.unwrap(), (None, false), "{case}");
            }
        }
    }

    /// An `n`-sided prism of circumradius 30 from `z0` up `h`.
    fn prism(k: &mut Kernel, n: usize, z0: f64, h: f64) -> Brep {
        use crate::curve::curve::Curve;
        let point = |i: usize| {
            let t = core::f64::consts::TAU * i as f64 / n as f64;
            Vec3::new(30.0 * det::cos(t), 30.0 * det::sin(t), z0)
        };
        let curves: Vec<Curve> = (0..n)
            .map(|i| {
                Curve::from(
                    crate::primitive::api_curves::create_line_segment(point(i), point(i + 1))
                        .unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        crate::sweep::api_brep::create_linear_sweep(k, &refs, Vec3::new(0.0, 0.0, 1.0), h, true)
            .unwrap()
    }

    /// The stretch between a meeting and a point is enclosed, not sampled: two ends within the
    /// tolerance of the circle with the middle of the chord between them farther out of it
    /// (the end a hair inside the circle, the chord's middle `1.1 tol` inside it) is refused,
    /// and a short chord of the circle, its sagitta far below the tolerance, is taken.
    #[test]
    fn a_stretch_leaving_the_tolerance_of_the_circle_between_its_ends_is_refused() {
        let k = Kernel::default();
        let circle = crate::curve::ellipse::Ellipse::new(
            &k,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 6.0),
            1.0,
            1.0,
            &crate::curve::ellipse::EllipseOptions::default(),
        )
        .expect("circle");
        let tol = 2e-5;
        let y = 1.0 - 1.1 * tol;
        let b = (1.0_f64 - y * y).sqrt();
        let (meeting, at) = (Point3::new(-b, y, 0.0), Point3::new(0.35 * b, y, 0.0));
        assert!(!stretch_within_circle(&circle, meeting, at, tol));
        // a chord of 1e-3 on the circle: its sagitta is 1.25e-7
        let (from, to) = (
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.999_999_5, 1e-3, 0.0),
        );
        assert!(stretch_within_circle(&circle, from, to, tol));
        // the same chord lifted out of the circle's plane by more than the tolerance
        let lifted = Point3::new(to.x, to.y, 2.0 * tol);
        assert!(!stretch_within_circle(&circle, from, lifted, tol));
        // not finite, or no stretch at all
        assert!(!stretch_within_circle(
            &circle,
            from,
            Point3::new(f64::NAN, 0.0, 0.0),
            tol
        ));
        assert!(!stretch_within_circle(&circle, from, from, tol));
    }

    /// A Join of a prism into a prism of the same outline (z 1..2 into z 0..2: coincident
    /// sides and top) splits its proto edges where they cross. Every pair of proto edges
    /// is asked; a pair of lines whose boxes are apart now ends before any curve
    /// intersection (#14329). The intersections run stay flat as the outline grows:
    /// none here, where 558 (12 sides) and 10,008 (48 sides) ran before, growing with
    /// N². The union is the outer prism.
    #[test]
    fn a_join_of_coincident_prisms_intersects_no_far_apart_edges() {
        let mut counts = Vec::new();
        for n in [12, 48] {
            let mut k = Kernel {
                fixes: crate::kernel::UpstreamFixes::all(),
                ..Kernel::default()
            };
            let a = prism(&mut k, n, 0.0, 2.0);
            let b = prism(&mut k, n, 1.0, 1.0);
            k.work_counters.reset();
            let u = crate::boolean::api_brep::boolean_union(&mut k, a, b).unwrap();
            counts.push(k.work_counters.proto_edge_intersections());
            assert_eq!(u.faces().len(), n + 2, "{n} sides");
            assert_eq!(u.edges().len(), 3 * n, "{n} sides");
        }
        assert_eq!(counts, [0, 0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
