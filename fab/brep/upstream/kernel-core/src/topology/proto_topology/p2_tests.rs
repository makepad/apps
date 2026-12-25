
    use super::*;
    use crate::curve::line::Line;
    use crate::intersect::point_class::{ClassGeometry, ClassObjectKind};
    use crate::surface::surface::Surface;
    use crate::surface::volume::Volume;
    use crate::topology::Brep;

    #[test]
    fn a_diagonal_seam_projects_the_error_in_every_coordinate() {
        // The hull point's box projects to ±sqrt(3) times its coordinate error.
        // The same bound applies at a large translation, where forming the box in
        // world coordinates would lose the coordinate error to rounding.
        let line = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0), 3));
        let axis = straight_seam_axis(&line).unwrap();
        let tolerance = 3e-7;
        for centre in [Vec3::ZERO, Vec3::new(1e12, 1e12, 1e12)] {
            let offset = seam_projection_offset(axis, centre, centre, 1e-7);
            assert!(offset.is_finite());
            assert!(2.0 * offset > tolerance);
            let offset = seam_projection_offset(axis, centre, centre, 5e-8);
            assert!(2.0 * offset <= tolerance);
        }
    }

    #[test]
    fn a_straight_spline_seam_has_the_same_projection_as_its_line() {
        let k = Kernel::default();
        let line = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0), 3));
        let spline = Curve::from(
            crate::curve::from_parameters::b_spline_part(&k, &line)
                .unwrap()
                .unwrap()
                .into_owned(),
        );
        // A displacement perpendicular to (1, 1, 0) has zero projection.
        for seam in [&line, &spline] {
            let axis = straight_seam_axis(seam).unwrap();
            let offset = seam_projection_offset(axis, Vec3::ZERO, Vec3::new(1.0, -1.0, 0.0), 0.0);
            assert!(offset < 1e-14);
        }
    }

    #[test]
    fn grazing_region_search_polls_during_the_overlap_walk() {
        use super::super::p1::DeclaredContact;
        use crate::kernel::CancelToken;

        let mut k = Kernel::default();
        let mut m = manager();
        let origin = Vec3::ZERO;
        let far = Vec3::new(1.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(origin, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for point in [origin, Vec3::new(0.05, 0.0, 0.0), far] {
            m.note_region(pv, DeclaredContact::of_point(point, 0.1));
        }
        assert!(!m
            .points_not_proved_apart_at(&k, pv, origin, 1e-5, far, 1e-5)
            .unwrap());
        // Three polls collect the regions and three initialise the walk. The
        // seventh poll is inside the overlap walk, before it can return false.
        k.set_cancel_token(CancelToken::after_polls(7));
        let err = m
            .points_not_proved_apart_at(&k, pv, origin, 1e-5, far, 1e-5)
            .unwrap_err();
        assert!(err.is_cancelled());
    }

    /// #16640: the contract's `edge_tol + vertex_tol` at each end makes a closed edge's ends
    /// up to twice that apart; only a gap beyond it is a stretch.
    #[test]
    fn end_gap_is_a_stretch_only_beyond_the_validity_contract() {
        let (edge, vertex) = (1e-6, 4e-6);
        let bound = 2.0 * (edge + vertex);
        assert!(!ends_are_a_stretch(0.0, edge, [vertex, 1e-7]).unwrap());
        assert!(!ends_are_a_stretch(bound * (1.0 - 1e-9), edge, [vertex, 1e-7]).unwrap());
        assert!(ends_are_a_stretch(bound * (1.0 + 1e-9), edge, [1e-7, vertex]).unwrap());
        assert!(ends_are_a_stretch(1.6e-3, edge, [vertex, vertex]).unwrap());
    }

    /// A non-finite tolerance or gap is an error, never ignored.
    #[test]
    fn end_gap_with_non_finite_data_is_an_error() {
        for (gap, edge, vertex) in [
            (1.0, f64::NAN, [1e-6, 1e-6]),
            (1.0, 1e-6, [f64::NAN, 1e-6]),
            (1.0, 1e-6, [1e-6, f64::NAN]),
            (1.0, f64::INFINITY, [1e-6, 1e-6]),
            (1.0, 1e-6, [1e-6, -1.0]),
            (f64::NAN, 1e-6, [1e-6, 1e-6]),
            (f64::INFINITY, 1e-6, [1e-6, 1e-6]),
        ] {
            assert!(ends_are_a_stretch(gap, edge, vertex).is_err());
        }
    }

    /// Pool handles: an index and a kind.
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(usize, ClassObjectKind);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            self.1
        }
    }

    #[derive(Default)]
    struct Geo {
        curves: Vec<Curve>,
        edge_ivl: Vec<(usize, Extent1d, f64, usize)>,
        points: Vec<Point3>,
        /// the zone tolerance of every vertex handle, when set (`None`: unresolved)
        vertex_tol: Option<f64>,
        /// whether the point classification fails (a status the split ignores)
        classify_fails: bool,
        /// `(vertex, face)` index pairs: the faces each vertex handle is used in
        vertex_faces: Vec<(usize, usize)>,
        /// `(edge, face)` index pairs: the faces each edge handle is used in
        edge_faces: Vec<(usize, usize)>,
        /// `(edge, start_vertex, end_vertex)` index triples for edges
        edge_verts: Vec<(usize, usize, usize)>,
        /// when `Some`, `topology_entity` resolves `H` handles to deterministic `EntityRef`s
        entity_brep: Option<Brep>,
        /// scripted `merge_point_class_into_brep` outcomes popped in LIFO order:
        /// `(overwritten_vertex_opt, result_outputs)`
        merge_plan: Vec<(Option<H>, Result<MergeOutputs<H>>)>,
        /// optional real B-rep entity map for `topology_entity`
        brep_edge: Option<(Brep, crate::topology::EdgeId)>,

        /// `(edge, normal_z)`: a face of the edge in the plane z = 0, facing `normal_z`
        /// (its handle is its place in this list)
        cap_faces: Vec<(usize, f64)>,
    }

    impl ClassGeometry<H> for Geo {
        fn topology_entity(&self, object: H) -> Option<(&Brep, EntityRef)> {
            if let (ClassObjectKind::Edge, Some((brep, edge))) = (object.1, &self.brep_edge) {
                return Some((brep, EntityRef::Edge(*edge)));
            }
            let brep = self.entity_brep.as_ref()?;
            let idx = u32::try_from(object.0).ok()?;
            let entity = match object.1 {
                ClassObjectKind::Vertex => EntityRef::Vertex(VertexId::from_index(idx)),
                ClassObjectKind::Edge => EntityRef::Edge(crate::EdgeId::from_index(idx)),
                ClassObjectKind::Face => EntityRef::Face(crate::FaceId::from_index(idx)),
                _ => return None,
            };
            Some((brep, entity))
        }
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
        fn point(&self, o: H) -> Option<Point3> {
            (o.1 == ClassObjectKind::Point)
                .then(|| self.points.get(o.0))
                .flatten()
                .copied()
        }
        fn classification_vertex_point(&self, vertex: H) -> Option<Point3> {
            (vertex.1 == ClassObjectKind::Vertex)
                .then(|| self.points.get(vertex.0))
                .flatten()
                .copied()
        }
        fn topology_zone_tol_3d(&self, object: H) -> Option<f64> {
            if object.1 == ClassObjectKind::Vertex {
                self.vertex_tol
            } else if object.1 == ClassObjectKind::Edge {
                self.edge_ivl.iter().find(|e| e.0 == object.0).map(|e| e.2)
            } else {
                None
            }
        }
    }

    impl ProtoGeometry<H> for Geo {
        fn curve_mut(&mut self, o: H) -> Option<&mut Curve> {
            (o.1 == ClassObjectKind::Curve)
                .then(|| self.curves.get_mut(o.0))
                .flatten()
        }
    }

    /// The bare stand-ins: no uses, no B-rep; an edge's start vertex dereferences its
    /// missing primary edge use.
    impl ProtoTopology<H> for Geo {
        fn vertex_use_faces(&self, vertex: H) -> Result<Vec<Option<H>>> {
            Ok(self
                .vertex_faces
                .iter()
                .filter(|&&(v, _)| vertex.1 == ClassObjectKind::Vertex && v == vertex.0)
                .map(|&(_, f)| Some(H(f, ClassObjectKind::Face)))
                .collect())
        }
        fn edge_use_faces(&self, edge: H) -> Result<Vec<Option<H>>> {
            Ok(self
                .edge_faces
                .iter()
                .filter(|&&(e, _)| edge.1 == ClassObjectKind::Edge && e == edge.0)
                .map(|&(_, f)| Some(H(f, ClassObjectKind::Face)))
                .collect())
        }
        fn edge_start_vertex(&self, edge: H) -> Result<Option<H>> {
            if let Some(&(_, s, _)) = self
                .edge_verts
                .iter()
                .find(|&&(e, _, _)| edge.1 == ClassObjectKind::Edge && e == edge.0)
            {
                return Ok(Some(H(s, ClassObjectKind::Vertex)));
            }
            Err(SolidError::invalid_input("test", "no primary edge use"))
        }
        fn edge_other_vertex(&self, edge: H, vertex: Option<H>) -> Result<Option<H>> {
            if let Some(&(_, s, e)) = self
                .edge_verts
                .iter()
                .find(|&&(id, _, _)| edge.1 == ClassObjectKind::Edge && id == edge.0)
            {
                return Ok(match vertex {
                    Some(v) if v == H(s, ClassObjectKind::Vertex) => {
                        Some(H(e, ClassObjectKind::Vertex))
                    }
                    Some(v) if v == H(e, ClassObjectKind::Vertex) => {
                        Some(H(s, ClassObjectKind::Vertex))
                    }
                    _ => None,
                });
            }
            Ok(None)
        }
        fn vertex_point(&self, _vertex: H) -> Result<Point3> {
            Ok(Point3::new(0.0, 0.0, 0.0))
        }
        fn edge_brep(&self, _edge: H) -> Result<Option<crate::geom::attribute::ObjectKey>> {
            Ok(None)
        }
        fn edge_faces(&self, edge: H) -> Result<Vec<H>> {
            Ok(self
                .cap_faces
                .iter()
                .enumerate()
                .filter(|(_, &(e, _))| e == edge.0)
                .map(|(f, _)| H(f, ClassObjectKind::Face))
                .collect())
        }
        fn face_outward_plane(&self, _k: &Kernel, face: H) -> Result<Option<(Point3, Vec3)>> {
            Ok(self
                .cap_faces
                .get(face.0)
                .map(|&(_, z)| (Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, z))))
        }
    }

    impl ProtoBrep<H> for Geo {
        fn brep_make_edge_in_face(
            &mut self,
            _k: &Kernel,
            _b: H,
            _f: H,
            _v1: H,
            _v2: H,
            _c: Curve,
            _uv: Option<Curve>,
            _ivl: Extent1d,
            _o: OrientType,
            _tol: f64,
        ) -> Result<(Option<H>, Option<H>, Option<H>)> {
            Err(SolidError::unported(
                "SmBrep::MakeEdgeInFace (no B-rep behind the test handles)",
                "harness:proto-test-brep-edit",
            ))
        }
        fn edgeuse_evaluate_binormal(&mut self, _k: &Kernel, _eu: H, _t: f64) -> Result<Vec3> {
            Err(SolidError::unported(
                "SmEdgeuse::EvaluateBinormal (no B-rep behind the test handles)",
                "harness:proto-test-brep-edit",
            ))
        }
        fn brep_squeeze_edge(&mut self, _k: &mut Kernel, _b: H, _e: H, _v: H) -> Result<()> {
            Err(SolidError::unported(
                "SmBrep::SqueezeEdge (no B-rep behind the test handles)",
                "harness:proto-test-brep-edit",
            ))
        }
        fn edge_interval(&self, edge: H) -> Option<Extent1d> {
            self.edge_ivl.iter().find(|e| e.0 == edge.0).map(|e| e.1)
        }
        fn edge_curve(&self, edge: H) -> Option<Option<H>> {
            self.edge_ivl
                .iter()
                .find(|e| e.0 == edge.0)
                .map(|e| Some(H(e.3, ClassObjectKind::Curve)))
        }
        fn topology_tolerance(&self, topo: H) -> Option<f64> {
            Some(
                self.edge_ivl
                    .iter()
                    .find(|e| e.0 == topo.0)
                    .map_or(0.0, |e| e.2),
            )
        }
        fn face_uv_domain(&self, _face: H) -> Option<Extent2d> {
            None
        }
        fn face_trim_uv_domain(&mut self, _k: &Kernel, _face: H) -> Result<Extent2d> {
            Err(dangling("test handle has no owning face"))
        }
        fn face_point_classify_uv(
            &mut self,
            _k: &Kernel,
            _face: H,
            _uv: Point2,
            _tolerance: f64,
        ) -> Result<PointClassType> {
            Err(dangling("test handle has no owning face"))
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
        fn vertex_common_edges(&self, _v1: H, _v2: H) -> Result<Vec<H>> {
            Ok(Vec::new())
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
        fn brep_point_3d_classify(
            &mut self,
            _k: &Kernel,
            _brep: H,
            point: Point3,
            tolerance: f64,
            _boundary_intersections: bool,
        ) -> Result<PointClassification<H>> {
            if self.classify_fails {
                return Err(SolidError::sm_err("classify"));
            }
            let idx = self.points.len();
            self.points.push(point);
            let v = H(idx, ClassObjectKind::Vertex);
            let mut pc = PointClassification::new(tolerance);
            pc.set_class_object(PointClassType::Vertex, Some(v));
            Ok(pc)
        }
        fn merge_point_class_into_brep(
            &mut self,
            k: &mut Kernel,
            pc: &mut PointClassification<H>,
            src_point: Point3,
        ) -> Result<MergeOutputs<H>> {
            if let Some((overwrite_v, out)) = self.merge_plan.pop() {
                if let Some(v) = overwrite_v {
                    pc.set_class_object(PointClassType::Vertex, Some(v));
                }
                return out;
            }
            pc.merge_into_object(k, src_point)
        }
    }

    fn line(p: [f64; 3], q: [f64; 3]) -> Curve {
        Curve::from(
            Line::create_line_segment(3, Vec3::from_array(p), Vec3::from_array(q), None).unwrap(),
        )
    }

    const R0: H = H(10, ClassObjectKind::Region);
    const R1: H = H(11, ClassObjectKind::Region);
    const L0: H = H(12, ClassObjectKind::Loop);

    fn manager() -> ProtoTopologyManager<H> {
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        ProtoTopologyManager::new(&Kernel::default(), (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0)
            .unwrap()
    }

    /// fork bcc6f01 (`SmProtoEdge::CombineProtoEdge` returns `SmStatus`,
    /// `SER(pOtherStartPV->RemoveProtoEdge(pOtherPE))`): the other proto edge's start
    /// vertex does not list it. Upstream drops the failed removal and goes on; the port
    /// returns its error, as the fork does.
    #[test]
    fn combine_proto_edge_passes_on_a_failed_removal() {
        let k = Kernel::default();
        let mut geo = Geo {
            curves: vec![line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
            ..Geo::default()
        };
        let mut m = manager();
        let ivl = geo.curves[0].natural_interval();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v2 = m
            .new_proto_vertex(Point3::new(0.0, 1.0, 0.0), 1e-5)
            .unwrap();
        let v3 = m
            .new_proto_vertex(Point3::new(1.0, 1.0, 0.0), 1e-5)
            .unwrap();
        let pe = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
        // `other` is not listed at v2 or v3: its removal there fails
        let other = m.new_proto_edge(&k, Some(v2), Some(v3), ivl).unwrap();
        let r = m.combine_proto_edge(&k, &mut geo, pe, other);
        assert!(r.is_err(), "{r:?}");
    }

    /// `SplitIntersectingProtoEdges` combines two overlapping proto edges and removes the
    /// second (#18546). Running the other way between the same two proto vertices, the
    /// second's ends were moved crosswise onto the first's: unlisted at both, pointed at
    /// proto vertices that no longer listed it, and the removal that follows failed at
    /// both, "the proto edge is not listed" (a status the port passes on, as the fork
    /// does). Now it keeps its ends, so the removal succeeds, the second is
    /// listed nowhere, and the first is listed exactly once at each of its ends, as when
    /// both run the same way. A second edge that ends at a third proto vertex still has
    /// that end moved as upstream, and its removal still fails there.
    #[test]
    fn a_proto_edge_combined_into_one_running_either_way_is_removed() {
        for way in ["same", "backwards", "elsewhere"] {
            let k = Kernel::default();
            let mut geo = Geo {
                curves: vec![line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
                ..Geo::default()
            };
            let mut m = manager();
            let ivl = geo.curves[0].natural_interval();
            let v0 = m
                .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
                .unwrap();
            let v1 = m
                .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
                .unwrap();
            let v2 = m
                .new_proto_vertex(Point3::new(2.0, 0.0, 0.0), 1e-5)
                .unwrap();
            let (s, e) = match way {
                "same" => (v0, v1),
                "backwards" => (v1, v0),
                _ => (v0, v2),
            };
            let pe = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
            let other = m.new_proto_edge(&k, Some(s), Some(e), ivl).unwrap();
            // listed in the manager and once at each end, as `create_proto_edge` lists
            for (x, ends) in [(pe, [v0, v1]), (other, [s, e])] {
                m.add_proto_edge(x);
                for v in ends {
                    m.proto_vertex_mut(v).unwrap().add_proto_edge(x);
                }
            }
            let what = way;
            let count = |m: &ProtoTopologyManager<H>, v, x| {
                let listed = m.proto_vertex(v).unwrap().proto_edges();
                listed.iter().filter(|&&y| y == x).count()
            };
            let ends = |m: &ProtoTopologyManager<H>, x| {
                let x = m.proto_edge(x).unwrap();
                (x.start_proto_vertex(), x.end_proto_vertex())
            };

            m.combine_proto_edge(&k, &mut geo, pe, other).unwrap();
            let r = m.remove_proto_edge(other);
            assert!(!m.proto_edges().contains(&other), "{what}");
            assert_eq!(ends(&m, pe), (Some(v0), Some(v1)), "{what}");
            if way == "elsewhere" {
                assert_eq!(ends(&m, other), (Some(v0), Some(v1)), "{what}");
                assert!(r.is_err(), "{what}: {r:?}");
                continue;
            }
            assert_eq!(ends(&m, other), (Some(s), Some(e)), "{what}");
            assert!(r.is_ok(), "{what}: {r:?}");
            for v in [v0, v1] {
                assert_eq!(count(&m, v, other), 0, "{what}: {v:?}");
                assert_eq!(count(&m, v, pe), 1, "{what}: {v:?}");
            }
        }
    }

    /// fork bcc6f01 (`SER( pOwner->RemoveVertexDefinition(pVD) )`,
    /// `SER( pStartPV->RemoveProtoEdge(pPE) )`, `SER( pOwner->RemoveEdgeDefinition(pED) )`
    /// in the manager's `RemoveVertexDefinition`, `RemoveProtoEdge` and
    /// `RemoveEdgeDefinition`): the owner does not list the entry. Upstream drops the
    /// failed removal and reports success; the port returns its `SM_ERR`, as the fork
    /// does. Discriminating.
    #[test]
    fn manager_removals_pass_on_unlisted_entries() {
        let k = Kernel::default();
        let geo = Geo {
            curves: vec![line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
            ..Geo::default()
        };
        let mut m = manager();
        let ivl = geo.curves[0].natural_interval();
        let p = Point3::new(0.0, 0.0, 0.0);
        let v0 = m.new_proto_vertex(p, 1e-5).unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();

        // a vertex definition owned by v0 that v0 no longer lists
        let vd =
            VertexDefinition::new(&k, &geo, &region_pc(R0), &region_pc(R1), p, 1e-5, 0.0, None)
                .unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(v0, vd).unwrap();
        m.proto_vertex_mut(v0)
            .unwrap()
            .vertex_definitions_mut()
            .clear();
        let r = m.remove_vertex_definition(vd, false);
        assert!(r.is_err(), "{r:?}");

        // a listed proto edge that its end proto vertices do not list
        let pe = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
        m.add_proto_edge(pe);
        let r = m.remove_proto_edge(pe);
        assert!(r.is_err(), "{r:?}");

        // an edge definition owned by a proto edge that does not list it
        let pe = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
        let ed = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(H(0, ClassObjectKind::Curve)),
                ivl,
                R0,
                R1,
                1e-5,
                None,
                None,
                Some(pe),
            ))
            .unwrap();
        let r = m.remove_edge_definition(ed, false);
        assert!(r.is_err(), "{r:?}");
    }

    /// fork bcc6f01 (`SER( pOwningPE->RemoveEdgeDefinition(pEdgeDef) )` in
    /// `SmProtoEdge::AddEdgeDefinition`): the definition's previous owner does not list
    /// it. Upstream drops the failed removal and adds it; the port returns the error, as
    /// the fork does. Discriminating.
    #[test]
    fn add_edge_definition_passes_on_a_failed_removal_from_its_owner() {
        let k = Kernel::default();
        let mut geo = Geo {
            curves: vec![line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
            ..Geo::default()
        };
        let mut m = manager();
        let ivl = geo.curves[0].natural_interval();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let owner = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
        let target = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
        let ed = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(H(0, ClassObjectKind::Curve)),
                ivl,
                R0,
                R1,
                1e-5,
                None,
                None,
                Some(owner),
            ))
            .unwrap();
        let r = m.add_edge_definition(&k, &mut geo, target, ed);
        assert!(r.is_err(), "{r:?}");
    }

    /// fork bcc6f01 (`SER( m_pXSectCurve3d->EvaluatePoint(dT, rPosition) )` in
    /// `SmEdgeDefinition::GetEndPosition`): the definition's curve cannot be evaluated.
    /// Upstream returns the unset point; the port the error, as the fork does.
    /// Discriminating.
    #[test]
    fn end_position_of_an_unevaluable_curve_is_passed_on() {
        let k = Kernel::default();
        let geo = Geo {
            curves: vec![Curve::from(crate::curve::offset_curve::OffsetCurve::empty())],
            ..Geo::default()
        };
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let d = EdgeDefinition::new(
            Some(H(0, ClassObjectKind::Curve)),
            ivl,
            R0,
            R1,
            1e-5,
            None,
            None,
            None,
        );
        let r = d.end_position(&k, &geo, true);
        assert!(r.is_err(), "{r:?}");
    }

    fn region_pc(o: H) -> PointClassification<H> {
        let mut pc = PointClassification::new(1e-5);
        pc.set_class_object(PointClassType::Region, Some(o));
        pc
    }

    #[test]
    fn combine_vertex_definitions_by_topology() {
        let k = Kernel::default();
        let geo = Geo::default();
        let mut m = manager();
        let p = Point3::new(1.0, 2.0, 3.0);
        let mk = |m: &mut ProtoTopologyManager<H>, a: H, b: H, gap: f64| {
            let vd =
                VertexDefinition::new(&k, &geo, &region_pc(a), &region_pc(b), p, 1e-5, gap, None)
                    .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let a = mk(&mut m, R0, R1, 2e-6);
        let b = mk(&mut m, R0, R1, 1e-6);
        let c = mk(&mut m, R0, L0, 1e-6);
        // same topology in both: the larger gap goes
        assert_eq!(m.can_combine_vertex_definitions(&k, &geo, a, b).unwrap(), 1);
        assert_eq!(m.can_combine_vertex_definitions(&k, &geo, b, a).unwrap(), 2);
        // a region and a loop are not connected
        assert_eq!(m.can_combine_vertex_definitions(&k, &geo, a, c).unwrap(), 0);

        // resolving a proto vertex with both keeps one
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        m.add_vertex_definition(pv, a).unwrap();
        m.add_vertex_definition(pv, b).unwrap();
        m.add_vertex_definition(pv, c).unwrap();
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[b, c]);
        assert!(m.vertex_def(a).is_none());
    }

    /// solidcraft#27975: two vertex definitions on the same topology in both B-reps (with
    /// at least one on a face and no self-loop proto edge at the proto vertex) that were
    /// combined into one proto vertex because their grazing crossing regions overlap
    /// combine during `resolve_proto_vertex` even when their point distance exceeds
    /// `VD_TOL_FACTOR * (t1 + t2)`; without overlapping regions, on `(Edge, Edge)` pairs,
    /// or when a self-loop proto edge joins the proto vertex to itself they remain separate.
    #[test]
    fn combine_vertex_definitions_across_overlapping_crossing_regions() {
        use super::super::p1::DeclaredContact;

        let k = Kernel::default();
        let e0 = H(30, ClassObjectKind::Edge);
        let e1 = H(31, ClassObjectKind::Edge);
        let geo = Geo {
            curves: vec![line([-1.0, -8.0, 16.0], [1.0, -8.0, 16.0])],
            edge_ivl: vec![
                (e0.0, Extent1d::from_min_max(0.0, 1.0), 1e-5, 0),
                (e1.0, Extent1d::from_min_max(0.0, 1.0), 1e-5, 0),
            ],
            ..Geo::default()
        };
        let p1 = Point3::new(-0.0066, -8.0, 16.0);
        let p2 = Point3::new(0.0066, -8.0, 16.0);
        let edge_pc = |e: H| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Edge, Some(e));
            pc.set_t_param(0.5, false);
            pc
        };
        let mk_pair = |m: &mut ProtoTopologyManager<H>,
                       pc1: PointClassification<H>,
                       pc2: PointClassification<H>| {
            let d1 = VertexDefinition::new(&k, &geo, &pc1, &pc2, p1, 1e-5, 1e-6, None).unwrap();
            let d2 = VertexDefinition::new(&k, &geo, &pc1, &pc2, p2, 1e-5, 2e-6, None).unwrap();
            let a = m.insert_vertex_definition(d1).unwrap();
            let b = m.insert_vertex_definition(d2).unwrap();
            let pv = m
                .new_proto_vertex(Point3::new(0.0, -8.0, 16.0), 1e-5)
                .unwrap();
            m.add_proto_vertex(pv);
            m.add_vertex_definition(pv, a).unwrap();
            m.add_vertex_definition(pv, b).unwrap();
            (pv, a, b)
        };
        let note_overlapping = |m: &mut ProtoTopologyManager<H>, pv: ProtoVertexId| {
            m.note_region(
                pv,
                DeclaredContact {
                    a: Point3::new(-0.0166, -8.0, 16.0),
                    b: Point3::new(0.0034, -8.0, 16.0),
                    radius: 1e-5,
                },
            );
            m.note_region(
                pv,
                DeclaredContact {
                    a: Point3::new(-0.0034, -8.0, 16.0),
                    b: Point3::new(0.0166, -8.0, 16.0),
                    radius: 1e-5,
                },
            );
        };

        // Without noted uncertainty regions: 0.0132 > 5 * 2e-5 stays uncombined.
        let mut m0 = manager();
        let (_, a0, b0) = mk_pair(&mut m0, face_pc(F0), edge_pc(e0));
        assert_eq!(
            m0.can_combine_vertex_definitions(&k, &geo, a0, b0).unwrap(),
            0
        );

        // With disjoint regions: still stays uncombined.
        let mut m1 = manager();
        let (pv1, a1, b1) = mk_pair(&mut m1, face_pc(F0), edge_pc(e0));
        m1.note_region(
            pv1,
            DeclaredContact {
                a: Point3::new(-0.008, -8.0, 16.0),
                b: Point3::new(-0.005, -8.0, 16.0),
                radius: 1e-5,
            },
        );
        m1.note_region(
            pv1,
            DeclaredContact {
                a: Point3::new(0.005, -8.0, 16.0),
                b: Point3::new(0.008, -8.0, 16.0),
                radius: 1e-5,
            },
        );
        assert_eq!(
            m1.can_combine_vertex_definitions(&k, &geo, a1, b1).unwrap(),
            0
        );

        // `(Edge, Edge)` pairs stay separate so existing edges / lens strips keep both ends.
        let mut m_ee = manager();
        let (pv_ee, a_ee, b_ee) = mk_pair(&mut m_ee, edge_pc(e0), edge_pc(e1));
        note_overlapping(&mut m_ee, pv_ee);
        assert_eq!(
            m_ee.can_combine_vertex_definitions(&k, &geo, a_ee, b_ee)
                .unwrap(),
            0
        );

        // `(Face, Edge)` with a self-loop proto edge stays separate for `resolve_proto_edge`.
        let mut m_loop = manager();
        let (pv_loop, a_loop, b_loop) = mk_pair(&mut m_loop, face_pc(F0), edge_pc(e0));
        note_overlapping(&mut m_loop, pv_loop);
        let self_pe = m_loop
            .new_proto_edge(
                &k,
                Some(pv_loop),
                Some(pv_loop),
                Extent1d::from_min_max(0.0, 1.0),
            )
            .unwrap();
        m_loop.add_proto_edge(self_pe);
        m_loop
            .proto_vertex_mut(pv_loop)
            .unwrap()
            .add_proto_edge(self_pe);
        assert_eq!(
            m_loop
                .can_combine_vertex_definitions(&k, &geo, a_loop, b_loop)
                .unwrap(),
            0
        );

        // `(Face, Edge)` with overlapping grazing-crossing regions and no self-loop: combines
        // into one definition (keeping the tighter-gap definition `a2`).
        let mut m2 = manager();
        let (pv2, a2, b2) = mk_pair(&mut m2, face_pc(F0), edge_pc(e0));
        note_overlapping(&mut m2, pv2);
        assert_eq!(
            m2.can_combine_vertex_definitions(&k, &geo, a2, b2).unwrap(),
            2
        );
    }

    /// solidcraft#31189: at a corner both operands have (vertices 0 and 1), B-rep 1's edge
    /// `e1` crosses B-rep 2's `e2` 4e-5 along it, past the two tolerances' sum. `e1` is
    /// coincident with `e3`, B-rep 2's other edge at the corner, and `e2` and `e3` are two
    /// lines through it, so the crossing is the corner and goes. With no coincident pair, or
    /// with one whose edge ends elsewhere, it is a crossing of its own and stays; so it does
    /// where faces of `e1` and `e2` are flush, and not where they lie back to back.
    #[test]
    fn a_crossing_beside_a_shared_corner_is_the_corner_only_with_a_coincident_neighbour() {
        let k = Kernel::default();
        let edge = |i| H(i, ClassObjectKind::Edge);
        let (e1, e2, e3, e4, elsewhere) = (edge(30), edge(31), edge(32), edge(33), edge(34));
        let unit = Extent1d::from_min_max(0.0, 1.0);
        let geo = Geo {
            curves: vec![line([0.0, 0.0, 0.0], [-4.0, 0.0, 0.0])],
            edge_ivl: vec![(30, unit, 1e-5, 0), (31, unit, 1e-5, 0)],
            points: vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, -3.5e-6, 0.0),
                Point3::new(-4.0, -0.6, 0.0),
                Point3::new(-4.0, -3.5e-6, 0.0),
            ],
            edge_verts: vec![(30, 0, 2), (31, 1, 3), (32, 2, 1), (33, 0, 3), (34, 2, 3)],
            ..Geo::default()
        };
        let on = |class: PointClassType, o: H| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(class, Some(o));
            pc.set_t_param(0.5, false);
            pc
        };
        let decide_on = |geo: &Geo, pairs: Vec<(H, H)>, swapped: bool| {
            let mut m = manager();
            m.set_coincident_edges(pairs);
            let vertex = |i| on(PointClassType::Vertex, H(i, ClassObjectKind::Vertex));
            let mut define = |pc1: PointClassification<H>, pc2: PointClassification<H>, x: f64| {
                let at = Point3::new(x, -1.75e-6, 0.0);
                let d = VertexDefinition::new(&k, geo, &pc1, &pc2, at, 1e-5, 1e-6, None).unwrap();
                m.insert_vertex_definition(d).unwrap()
            };
            let corner = define(vertex(0), vertex(1), 0.0);
            let crossing = define(
                on(PointClassType::Edge, e1),
                on(PointClassType::Edge, e2),
                -4e-5,
            );
            let pv = m
                .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
                .unwrap();
            m.add_proto_vertex(pv);
            m.add_vertex_definition(pv, corner).unwrap();
            m.add_vertex_definition(pv, crossing).unwrap();
            let (a, b) = if swapped {
                (crossing, corner)
            } else {
                (corner, crossing)
            };
            m.can_combine_vertex_definitions_within(&k, geo, a, b, EXACT_TOL_FACTOR)
                .unwrap()
        };
        let decide = |pairs, swapped| decide_on(&geo, pairs, swapped);
        // the crossing goes, whichever comes first
        assert_eq!(decide(vec![(e1, e3)], false), 2);
        assert_eq!(decide(vec![(e1, e3)], true), 1);
        // the same with the B-reps' roles swapped: `e2` coincident with B-rep 1's `e4`
        assert_eq!(decide(vec![(e4, e2)], false), 2);
        // two edges that only cross, and a coincident edge that ends elsewhere
        assert_eq!(decide(Vec::new(), false), 0);
        assert_eq!(decide(vec![(e1, elsewhere)], false), 0);
        // caps in z = 0: facing one way (flush) the crossing stays, back to back it goes
        for (e2_faces, kept) in [(1.0, 0), (-1.0, 2)] {
            let capped = Geo {
                curves: geo.curves.clone(),
                edge_ivl: geo.edge_ivl.clone(),
                points: geo.points.clone(),
                edge_verts: geo.edge_verts.clone(),
                cap_faces: vec![(30, 1.0), (31, e2_faces)],
                ..Geo::default()
            };
            assert_eq!(decide_on(&capped, vec![(e1, e3)], false), kept);
        }
    }

    /// solidcraft#29332: a self-loop proto edge at a proto vertex whose single vertex
    /// definition lies on a face (at least one side) with at most one other incident proto
    /// edge and ends not proved apart by the vertex's grazing uncertainty regions is absorbed
    /// into that vertex definition instead of splitting into a dangling degree-1 spur; when
    /// two or more other proto edges meet the vertex, without overlapping grazing regions, or
    /// on an `(Edge, Edge)` definition it stays split into two vertex definitions.
    #[test]
    fn grazing_self_loop_absorbs_only_when_unproved_apart_on_face_without_closed_loop() {
        use super::super::p1::DeclaredContact;

        let k = Kernel::default();
        let e0 = H(30, ClassObjectKind::Edge);
        let e1 = H(31, ClassObjectKind::Edge);
        let p0 = Point3::new(-0.000525, 16.1, 12.5);
        let p1 = Point3::new(0.000525, 16.1, 12.5);
        let chord = line([p0.x, p0.y, p0.z], [p1.x, p1.y, p1.z]);
        let ivl = chord.natural_interval();
        let edge_pc = |e: H| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Edge, Some(e));
            pc.set_t_param(0.5, false);
            pc
        };

        let run_case = |pc1: PointClassification<H>,
                        pc2: PointClassification<H>,
                        other_edges: usize,
                        with_grazing: bool|
         -> (bool, usize, bool) {
            let mut geo = Geo {
                curves: vec![line([p0.x, p0.y, p0.z], [p1.x, p1.y, p1.z])],
                edge_ivl: vec![
                    (e0.0, Extent1d::from_min_max(0.0, 1.0), 1e-5, 0),
                    (e1.0, Extent1d::from_min_max(0.0, 1.0), 1e-5, 0),
                ],
                ..Geo::default()
            };
            let mut m = manager();
            let pv = m
                .new_proto_vertex(Point3::new(0.0, 16.1, 12.5), 1e-5)
                .unwrap();
            m.add_proto_vertex(pv);
            let vd = m
                .insert_vertex_definition(
                    VertexDefinition::new(
                        &k,
                        &geo,
                        &pc1,
                        &pc2,
                        Point3::new(0.0, 16.1, 12.5),
                        1e-5,
                        1e-6,
                        None,
                    )
                    .unwrap(),
                )
                .unwrap();
            m.add_vertex_definition(pv, vd).unwrap();
            if with_grazing {
                m.note_region(
                    pv,
                    DeclaredContact {
                        a: Point3::new(-0.005, 16.1, 12.5),
                        b: Point3::new(0.005, 16.1, 12.5),
                        radius: 1e-5,
                    },
                );
            }
            for i in 0..other_edges {
                let far = m
                    .new_proto_vertex(Point3::new(0.0, 16.1, 20.0 + i as f64), 1e-5)
                    .unwrap();
                m.add_proto_vertex(far);
                let other_pe = m.new_proto_edge(&k, Some(pv), Some(far), ivl).unwrap();
                m.add_proto_edge(other_pe);
                m.proto_vertex_mut(pv).unwrap().add_proto_edge(other_pe);
            }
            let pe = m.new_proto_edge(&k, Some(pv), Some(pv), ivl).unwrap();
            m.add_proto_edge(pe);
            m.proto_vertex_mut(pv).unwrap().add_proto_edge(pe);
            let ed = m
                .insert_edge_definition(EdgeDefinition::new(
                    Some(H(0, ClassObjectKind::Curve)),
                    ivl,
                    R0,
                    R1,
                    1e-5,
                    None,
                    None,
                    Some(pe),
                ))
                .unwrap();
            m.add_edge_definition(&k, &mut geo, pe, ed).unwrap();

            let absorbable = m
                .grazing_self_loop_absorbable(&k, &geo, pv, pe, vd, &[ed], p0, p1, 1e-5)
                .unwrap()
                .is_some();
            let res = m.resolve_proto_edge(&k, &mut geo, pe);
            if absorbable {
                res.unwrap();
            } else if let Err(err) = res {
                // `Geo` has no face surfaces or edge curves, so `CreateVertexDefinition`
                // stops at `SmFace::GetSurface` or `SmEdge::GetCurve` when the split branch runs.
                let msg = err.to_string();
                assert!(
                    msg.contains("SmFace::GetSurface") || msg.contains("SmEdge::GetCurve"),
                    "unexpected error on split branch: {msg}"
                );
            }
            let pv_ref = m.proto_vertex(pv).unwrap();
            let pe_ref = m.proto_edge(pe).unwrap();
            if absorbable {
                let tol = m.vertex_def(vd).unwrap().tolerance(&k);
                let half_span = p0.distance(Point3::new(0.0, 16.1, 12.5));
                assert!(
                    tol >= half_span,
                    "absorbed grazing hull must be covered by vertex tolerance: tol={tol} half_span={half_span}"
                );
            }
            (
                absorbable,
                pe_ref.num_edge_definitions(),
                pv_ref.absorbed_proto_edge(),
            )
        };

        // (Face, Edge) + 1 other proto edge + grazing uncertainty region: absorbed.
        assert_eq!(
            run_case(face_pc(F0), edge_pc(e0), 1, true),
            (true, 0, true),
            "grazing face self-loop with one other proto edge must absorb"
        );
        // (Face, Edge) + 2 other proto edges: stays split so a closed loop keeps both ends.
        assert_eq!(
            run_case(face_pc(F0), edge_pc(e0), 2, true),
            (false, 1, false),
            "vertex with two other proto edges must keep both ends"
        );
        // (Face, Edge) without grazing uncertainty region: stays split.
        assert_eq!(
            run_case(face_pc(F0), edge_pc(e0), 1, false),
            (false, 1, false),
            "unmarked sharp crossing must keep both ends"
        );
        // (Edge, Edge) pair even with grazing uncertainty region: stays split.
        assert_eq!(
            run_case(edge_pc(e0), edge_pc(e1), 1, true),
            (false, 1, false),
            "(Edge, Edge) self-loop must keep both ends"
        );
    }

    /// #16637 review: a proto vertex that combines a definition away moves to the average
    /// of those that remain, and its tolerance grows to the measured distance to the
    /// absorbed definition's point, by no estimate (no placement bound is known for it, and
    /// its tolerance is no such bound). Resolved again after another definition is
    /// absorbed and the position moves, the tolerance still covers the first one.
    #[test]
    fn a_resolved_proto_vertex_covers_every_point_it_absorbed() {
        let k = Kernel::default();
        let geo = Geo::default();
        let mut m = manager();
        let p = Point3::new(1.0, 2.0, 3.0);
        let mk = |m: &mut ProtoTopologyManager<H>, at: Point3, a: H, b: H, gap: f64| {
            let vd =
                VertexDefinition::new(&k, &geo, &region_pc(a), &region_pc(b), at, 1e-5, gap, None)
                    .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let far = p + Vec3::new(3e-5, 0.0, 0.0);
        let a = mk(&mut m, far, R0, R1, 2e-6);
        let b = mk(&mut m, p, R0, R1, 1e-6);
        let c = mk(&mut m, p, R0, L0, 1e-6);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for vd in [a, b, c] {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b, c]);
        assert_eq!(v.position(), p);
        let reach = far.distance(p) * (1.0 + gamma(4));
        assert_eq!(
            v.raw_tolerance(),
            reach,
            "the measured distance, no estimate added"
        );

        // `d` takes `b`'s place (the smaller gap), and the survivors' average moves 1e-5.
        let d = mk(&mut m, p + Vec3::new(0.0, 2e-5, 0.0), R0, R1, 5e-7);
        m.add_vertex_definition(pv, d).unwrap();
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[c, d]);
        assert!(v.position().distance(p + Vec3::new(0.0, 1e-5, 0.0)) < 1e-15);
        for at in [far, p] {
            assert!(
                v.position().distance(at) <= v.raw_tolerance(),
                "{at:?} is {:e} from the vertex, its tolerance {:e}",
                v.position().distance(at),
                v.raw_tolerance()
            );
        }
    }

    /// The point of the classification vertices `V0`, `V1` (and `V2`, `V3` at `R_AT`) of
    /// the absorption tests below.
    const P: Point3 = Point3::new(1.0, 2.0, 3.0);
    const FAR: Point3 = Point3::new(1.0 + 3e-5, 2.0, 3.0);
    const Q: Point3 = Point3::new(1.0, 2.0, 3.0 + 4e-5);
    const R_AT: Point3 = Point3::new(1.0, 2.0 - 8e-5, 3.0);

    fn absorb_geo() -> Geo {
        Geo {
            points: vec![Q, Q, R_AT, R_AT],
            ..Geo::default()
        }
    }

    /// A vertex classification of `H(i, Vertex)` (its point `absorb_geo().points[i]`)
    /// whose stored gap is `gap`.
    fn vertex_pc_at(i: usize, gap: f64) -> PointClassification<H> {
        let mut pc = PointClassification::new(1e-5);
        pc.set_class_object(PointClassType::Vertex, Some(H(i, ClassObjectKind::Vertex)));
        pc.set_gap_3d(gap);
        pc
    }

    /// A proto vertex at `P` (tolerance 1e-5) listing vertex definitions on the vertices
    /// `V0` (B-rep 1) and `V1` (B-rep 2), both at `Q`, placed at `FAR` and `P` (in that
    /// order when `far_first`). The one at `FAR` has the larger definition gap (it is
    /// combined away), tolerance `far_tol` and classifications whose stored gap is
    /// `far_pc_gap`; the one at `P` has tolerance `near_tol`. Returns the
    /// manager, the proto vertex and the definitions at `FAR` and `P`, before resolution.
    fn vertex_defs_on_one_vertex(
        k: &Kernel,
        geo: &Geo,
        far_first: bool,
        near_tol: f64,
        far_tol: f64,
        far_vd_gap: f64,
        far_pc_gap: f64,
    ) -> (
        ProtoTopologyManager<H>,
        ProtoVertexId,
        VertexDefId,
        VertexDefId,
    ) {
        let mut m = manager();
        let mut mk = |at: Point3, tol: f64, vd_gap: f64, pc_gap: f64| {
            let vd = VertexDefinition::new(
                k,
                geo,
                &vertex_pc_at(0, pc_gap),
                &vertex_pc_at(1, pc_gap),
                at,
                tol,
                vd_gap,
                None,
            )
            .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let a = mk(FAR, far_tol, far_vd_gap, far_pc_gap);
        let b = mk(P, near_tol, 1e-6, 0.0);
        let pv = m.new_proto_vertex(P, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let order = if far_first { [a, b] } else { [b, a] };
        for vd in order {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        (m, pv, a, b)
    }

    /// Asserts that the proto vertex's tolerance reaches each of `points`.
    fn assert_covers(m: &ProtoTopologyManager<H>, pv: ProtoVertexId, points: &[Point3]) {
        let v = m.proto_vertex(pv).unwrap();
        for &at in points {
            assert!(
                v.position().distance(at) <= v.raw_tolerance(),
                "{at:?} is {:e} from the vertex at {:?}, its tolerance {:e}",
                v.position().distance(at),
                v.position(),
                v.raw_tolerance()
            );
        }
    }

    /// #16638 review: a definition on vertex classifications is combined away. The
    /// tolerance reaches its position and its object point (the vertex's point `Q`), each
    /// computed, and exactly that: the classifications' stored gap (2e-6, not a distance
    /// at their parameters) adds nothing.
    #[test]
    fn an_absorbed_vertex_classification_is_covered_at_its_object_point() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let (mut m, pv, a, b) = vertex_defs_on_one_vertex(&k, &geo, true, 1e-4, 1e-4, 2e-6, 2e-6);
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b]);
        assert_eq!(v.position(), P);
        // `a`'s position and object points; the survivor `b` is at `P` already, so there is
        // no move and its points are not recorded (#17839 review r2)
        assert_eq!(v.absorbed_points(), &[FAR, Q, Q]);
        assert!(!v.absorbed_unbounded());
        assert_eq!(
            v.raw_tolerance(),
            P.distance(Q) * (1.0 + gamma(4)),
            "the computed distance to the object point, no stored gap added"
        );
    }

    /// #16638 review: a classification whose stored gap is NaN still has its object point
    /// covered (the gap is not read), and the vertex is at the survivor.
    #[test]
    fn an_absorbed_classification_with_a_nan_gap_is_still_covered() {
        let k = Kernel::default();
        let geo = absorb_geo();
        // listed second: `b`'s gap is not greater than NaN, so the NaN one goes. Its
        // tolerance (6e-5) holds its object point `Q` (5e-5 from `FAR`), so the definition
        // is consistent (#17839 review r2: an object point outside it would not be covered).
        let (mut m, pv, a, b) =
            vertex_defs_on_one_vertex(&k, &geo, false, 1e-4, 6e-5, f64::NAN, f64::NAN);
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b]);
        assert_eq!(v.position(), P);
        assert_covers(&m, pv, &[FAR, Q]);
        assert_eq!(v.raw_tolerance(), P.distance(Q) * (1.0 + gamma(4)));
    }

    /// #16638 review: an absorbed definition whose object point cannot be computed (its
    /// parameters were unset after it was made) has no bound, so the proto vertex is not
    /// moved: it stays where upstream leaves it, covering the points it has there, and the
    /// resolution still succeeds.
    #[test]
    fn an_unbounded_absorbed_definition_does_not_move_the_vertex() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let (mut m, pv, a, b) = vertex_defs_on_one_vertex(&k, &geo, true, 1e-4, 1e-4, 2e-6, 0.0);
        m.vertex_def_mut(a)
            .unwrap()
            .brep_point_classif_mut(1)
            .unset_parameters();
        let start = P + Vec3::new(0.0, 1e-5, 0.0);
        m.proto_vertex_mut(pv).unwrap().set_position(start);
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b]);
        assert!(v.absorbed_unbounded());
        assert_eq!(v.position(), start, "not moved without a bound");
        assert_covers(&m, pv, &[FAR, Q]);

        // and a later resolution that absorbs a bounded one (the larger gap) does not move
        // it either: the earlier unbounded one still has no bound
        let (pc1, pc2) = (vertex_pc_at(0, 0.0), vertex_pc_at(1, 0.0));
        let c = VertexDefinition::new(&k, &geo, &pc1, &pc2, P, 1e-4, 5e-6, None).unwrap();
        let c = m.insert_vertex_definition(c).unwrap();
        m.add_vertex_definition(pv, c).unwrap();
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b]);
        assert_eq!(v.position(), start);
    }

    /// #17839 review r2: a remaining definition whose object point lies far outside its own
    /// tolerance of its position (here `R_AT`, 8e-5 off with a tolerance of 1e-5: input no
    /// kernel-built definition can have) is not a point it stands for. It is not recorded,
    /// the result is unbounded and the vertex stays; the tolerance reaches only the absorbed
    /// position `FAR`. Before the fix the object point was recorded on a zero move and the
    /// tolerance grew to reach it (the `edge_vertex_defs_huge` golden row, 0.1 -> 9999).
    #[test]
    fn a_survivor_object_point_outside_its_tolerance_does_not_widen_the_vertex() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let mut m = manager();
        let mut mk = |pc2: PointClassification<H>, at: Point3, tol: f64, gap: f64| {
            let vd =
                VertexDefinition::new(&k, &geo, &region_pc(R0), &pc2, at, tol, gap, None).unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let a = mk(region_pc(R1), FAR, 1e-5, 2e-6);
        let b = mk(region_pc(R1), P, 1e-5, 1e-6);
        let c = mk(vertex_pc_at(2, 0.0), P, 1e-5, 1e-6);
        let pv = m.new_proto_vertex(P, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for vd in [a, b, c] {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b, c]);
        assert_eq!(v.position(), P);
        assert!(!v.absorbed_points().contains(&R_AT));
        assert_eq!(
            v.raw_tolerance(),
            P.distance(FAR) * (1.0 + gamma(4)),
            "only the absorbed position is reached, not the inconsistent object point"
        );
    }

    /// #17839 review r2: a distance between finite points that overflows (x = -1e300 to
    /// x = 1e300) does not widen the tolerance to +inf; the point is left uncovered and
    /// marks the absorbed points unbounded, so the vertex does not move later.
    #[test]
    fn an_overflowing_absorbed_distance_marks_the_vertex_unbounded() {
        let mut m = manager();
        let pv = m
            .new_proto_vertex(Point3::new(-1e300, 0.0, 0.0), 1e-5)
            .unwrap();
        let v = m.proto_vertex_mut(pv).unwrap();
        v.absorb(&[Point3::new(1e300, 0.0, 0.0)], true);
        assert!(!v.absorbed_unbounded());
        v.cover_absorbed();
        assert_eq!(v.raw_tolerance(), 1e-5, "not widened");
        assert!(v.absorbed_unbounded());
    }

    /// #17839 review: an absorbed definition placed at an infinite position records only
    /// its finite points (its object points), and no infinite distance widens the
    /// tolerance: it stays finite (before the fix the infinite position was recorded and
    /// the tolerance became +inf).
    #[test]
    fn an_absorbed_definition_at_an_infinite_position_keeps_the_tolerance_finite() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let mut m = manager();
        let mut mk = |at: Point3, vd_gap: f64| {
            let vd = VertexDefinition::new(
                &k,
                &geo,
                &vertex_pc_at(0, 0.0),
                &vertex_pc_at(1, 0.0),
                at,
                1e-4,
                vd_gap,
                None,
            )
            .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        // both at an infinite x: their distance is NaN, which passes the distance check,
        // so `a` (the larger gap) is combined away
        let inf = Point3::new(f64::INFINITY, 2.0, 3.0);
        let a = mk(inf, 2e-6);
        let b = mk(inf, 1e-6);
        let pv = m.new_proto_vertex(P, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for vd in [a, b] {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b]);
        assert!(v.absorbed_unbounded(), "the infinite position has no bound");
        assert!(
            v.absorbed_points().iter().all(|p| finite_point(*p)),
            "only finite points are recorded: {:?}",
            v.absorbed_points()
        );
        assert!(
            v.raw_tolerance().is_finite(),
            "tolerance {:e} at {:?}",
            v.raw_tolerance(),
            v.position()
        );
    }

    /// #16638 review: a proto vertex that absorbed definitions and is then combined with
    /// another (`CombineProtoVertex`, which re-averages the position) keeps covering them.
    #[test]
    fn a_combined_proto_vertex_covers_what_either_absorbed() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let (mut m, pv, _, _) = vertex_defs_on_one_vertex(&k, &geo, true, 1e-4, 1e-4, 2e-6, 0.0);
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert_covers(&m, pv, &[FAR, Q]); // before the combine
        let other_at = P + Vec3::new(0.0, -6e-5, 0.0);
        let e = VertexDefinition::new(
            &k,
            &geo,
            &region_pc(R0),
            &region_pc(L0),
            other_at,
            1e-5,
            1e-6,
            None,
        )
        .unwrap();
        let e = m.insert_vertex_definition(e).unwrap();
        let other = m.new_proto_vertex(other_at, 1e-5).unwrap();
        m.add_proto_vertex(other);
        m.add_vertex_definition(other, e).unwrap();
        m.combine_proto_vertex(pv, other).unwrap();
        let v = m.proto_vertex(pv).unwrap();
        let moved = P + Vec3::new(0.0, -3e-5, 0.0);
        assert!(v.position().distance(moved) < 1e-15);
        assert_covers(&m, pv, &[FAR, Q]);
        let reach = v.position().distance(Q) * (1.0 + gamma(4));
        assert_eq!(
            v.raw_tolerance(),
            reach,
            "the computed distance, no estimate"
        );
    }

    /// #16638 review: a definition added after a resolution (`AddVertexDefinition` from two
    /// classifications, which re-averages the position) leaves the absorbed points covered.
    #[test]
    fn a_definition_added_after_resolution_keeps_absorbed_points_covered() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let (mut m, pv, _, b) = vertex_defs_on_one_vertex(&k, &geo, true, 1e-4, 1e-4, 2e-6, 0.0);
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert_covers(&m, pv, &[FAR, Q]); // before the add
        let (vd, created) = m
            .add_vertex_definition_from_pcs(
                &k,
                &geo,
                pv,
                &mut vertex_pc_at(2, 0.0),
                &mut vertex_pc_at(3, 0.0),
            )
            .unwrap();
        assert!(created);
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b, vd]);
        let moved = P + Vec3::new(0.0, -4e-5, 0.0);
        assert!(v.position().distance(moved) < 1e-15);
        assert_covers(&m, pv, &[FAR, Q]);
    }

    /// #17839 re-review: a crossing that places a definition again after a resolution
    /// (`AddCrossing`, which moves the proto vertex with it) leaves the absorbed points
    /// covered.
    #[test]
    fn a_crossing_after_resolution_keeps_absorbed_points_covered() {
        let k = Kernel::default();
        let geo = Geo {
            vertex_tol: Some(1e-4),
            ..absorb_geo()
        };
        let (mut m, pv, _, _) = vertex_defs_on_one_vertex(&k, &geo, true, 1e-6, 1e-4, 2e-6, 0.0);
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert_covers(&m, pv, &[FAR, Q]); // before the crossing
                                          // the first crossing records its sine; the second, closer one places `b` again
        for sine in [0.5, 1.0] {
            let (pc1, pc2) = (vertex_pc_at(0, 0.0), vertex_pc_at(1, 0.0));
            m.add_crossing(&k, &geo, pv, &pc1, &pc2, sine, None)
                .unwrap();
        }
        let v = m.proto_vertex(pv).unwrap();
        assert!(v.position().distance(P) > 1e-6, "the crossing moved it");
        assert_covers(&m, pv, &[FAR, Q, P]);
    }

    /// The definitions of [`vertex_defs_on_one_vertex`] (`FAR` combined away into `P`),
    /// with a proto edge from the proto vertex along a line that starts at `end`, resolved.
    const F0: H = H(20, ClassObjectKind::Face);
    const F1: H = H(21, ClassObjectKind::Face);

    /// A classification on the face (or region) `f`, its parameters set.
    fn face_pc(f: H) -> PointClassification<H> {
        let mut pc = PointClassification::new(1e-5);
        let class = if f.1 == ClassObjectKind::Region {
            PointClassType::Region
        } else {
            PointClassType::Face
        };
        pc.set_class_object(class, Some(f));
        pc.set_uv_param(Point2::new(0.0, 0.0));
        pc
    }

    /// The vertices `V0`, `V2`, `V4` are used in the face `F0` (B-rep 1) and `V1`, `V3`, `V5`
    /// in `F1` (B-rep 2); `V6` and `V7` in neither.
    fn late_geo() -> Geo {
        Geo {
            vertex_faces: vec![(0, 20), (2, 20), (4, 20), (1, 21), (3, 21), (5, 21)],
            ..Geo::default()
        }
    }

    /// A sibling of the late definition: its offset from `P` along x, its source objects
    /// and its final vertices (`None`: not imprinted).
    type Sibling = (f64, [H; 2], Option<[usize; 2]>);

    /// A proto vertex at `P` listing `siblings` (in that order) and then the late definition
    /// on the faces `F0`, `F1` at `P`, with no final vertices. Returns the manager, the late
    /// definition and the siblings.
    fn late_definition_after(
        k: &Kernel,
        geo: &Geo,
        siblings: &[Sibling],
    ) -> (ProtoTopologyManager<H>, VertexDefId, Vec<VertexDefId>) {
        let mut m = manager();
        let pv = m.new_proto_vertex(P, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let mut ids = Vec::new();
        for &(dx, [t1, t2], finals) in siblings {
            let at = P + Vec3::new(dx, 0.0, 0.0);
            let mut vd =
                VertexDefinition::new(k, geo, &face_pc(t1), &face_pc(t2), at, 1e-5, 1e-6, None)
                    .unwrap();
            if let Some([v1, v2]) = finals {
                vd.set_final_vertex(1, Some(H(v1, ClassObjectKind::Vertex)));
                vd.set_final_vertex(2, Some(H(v2, ClassObjectKind::Vertex)));
            }
            let id = m.insert_vertex_definition(vd).unwrap();
            m.add_vertex_definition(pv, id).unwrap();
            ids.push(id);
        }
        let vd =
            VertexDefinition::new(k, geo, &face_pc(F0), &face_pc(F1), P, 1e-5, 1e-6, None).unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(pv, vd).unwrap();
        (m, vd, ids)
    }

    fn finals(m: &ProtoTopologyManager<H>, vd: VertexDefId) -> [Option<H>; 2] {
        let v = m.vertex_def(vd).unwrap();
        [v.final_vertex(1), v.final_vertex(2)]
    }

    const fn vertex(i: usize) -> H {
        H(i, ClassObjectKind::Vertex)
    }

    /// #21801 review: a late definition on the faces of an imprinted sibling's vertices, within
    /// the combine distance, takes those vertices and keeps its own position, sources and
    /// place at the proto vertex; once it has them it is not combined again.
    #[test]
    fn a_late_definition_takes_an_imprinted_siblings_vertices_on_its_own_topology() {
        let k = Kernel::default();
        let geo = late_geo();
        let (mut m, vd, ids) = late_definition_after(&k, &geo, &[(1e-6, [F0, F1], Some([0, 1]))]);
        assert!(m.combine_with_imprinted(&k, &geo, vd).unwrap());
        assert_eq!(finals(&m, vd), [Some(vertex(0)), Some(vertex(1))]);
        let v = m.vertex_def(vd).unwrap();
        assert_eq!(v.position(), P);
        assert_eq!([v.src_topo(1), v.src_topo(2)], [Some(F0), Some(F1)]);
        let pv = v.proto_vertex().unwrap();
        let sibling = ids.first().copied().unwrap();
        assert_eq!(
            m.proto_vertex(pv).unwrap().vertex_definitions(),
            &[sibling, vd]
        );
        assert_eq!(finals(&m, sibling), [Some(vertex(0)), Some(vertex(1))]);
        assert!(!m.combine_with_imprinted(&k, &geo, vd).unwrap());
        assert_eq!(finals(&m, vd), [Some(vertex(0)), Some(vertex(1))]);
    }

    /// #21801 review: a sibling whose final vertex in either B-rep is off the late
    /// definition's topology, one not imprinted (or imprinted in one B-rep only), one on
    /// topology the late definition is not connected to, and one beyond the combine distance
    /// each leave it to be imprinted as before: no final vertex is set.
    #[test]
    fn a_late_definition_whose_siblings_vertices_are_off_its_topology_is_imprinted() {
        let k = Kernel::default();
        let geo = late_geo();
        let cases: [&[Sibling]; 6] = [
            &[(1e-6, [F0, F1], Some([6, 7]))],
            &[(1e-6, [F0, F1], Some([0, 7]))],
            &[(1e-6, [F0, F1], Some([6, 1]))],
            &[(0.0, [F0, F1], None)],
            &[(1e-6, [R0, R1], Some([0, 1]))],
            &[(1.0, [F0, F1], Some([0, 1]))],
        ];
        for siblings in cases {
            let (mut m, vd, _) = late_definition_after(&k, &geo, siblings);
            assert!(
                !m.combine_with_imprinted(&k, &geo, vd).unwrap(),
                "{siblings:?}"
            );
            assert_eq!(finals(&m, vd), [None, None], "{siblings:?}");
        }
        // imprinted in B-rep 1 only
        let (mut m, vd, ids) = late_definition_after(&k, &geo, &[(1e-6, [F0, F1], None)]);
        let sibling = ids.first().copied().unwrap();
        m.vertex_def_mut(sibling)
            .unwrap()
            .set_final_vertex(1, Some(vertex(0)));
        assert!(!m.combine_with_imprinted(&k, &geo, vd).unwrap());
        assert_eq!(finals(&m, vd), [None, None]);
    }

    /// #21801 review: of the siblings that qualify, the nearest gives its vertices, in
    /// whichever order the proto vertex lists them; a nearer sibling that does not qualify
    /// (off the late definition's topology, or not imprinted) is passed over.
    #[test]
    fn a_late_definition_takes_the_nearest_qualifying_siblings_vertices() {
        let k = Kernel::default();
        let geo = late_geo();
        let siblings: [Sibling; 5] = [
            (3e-5, [F0, F1], Some([2, 3])),
            (5e-6, [F0, F1], Some([6, 7])),
            (1e-5, [F0, F1], Some([0, 1])),
            (2e-5, [F0, F1], Some([4, 5])),
            (0.0, [F0, F1], None),
        ];
        let mut reversed = siblings;
        reversed.reverse();
        for order in [siblings, reversed] {
            let (mut m, vd, _) = late_definition_after(&k, &geo, &order);
            assert!(m.combine_with_imprinted(&k, &geo, vd).unwrap(), "{order:?}");
            assert_eq!(
                finals(&m, vd),
                [Some(vertex(0)), Some(vertex(1))],
                "{order:?}"
            );
        }
    }

    fn resolve_with_an_edge_from(end: Point3) -> (ProtoTopologyManager<H>, ProtoVertexId) {
        let k = Kernel::default();
        let mut geo = absorb_geo();
        let far_end = end + Vec3::new(1e-3, 0.0, 0.0);
        geo.curves.push(line(end.to_array(), far_end.to_array()));
        let (mut m, pv, _, _) = vertex_defs_on_one_vertex(&k, &geo, true, 1e-4, 1e-4, 2e-6, 0.0);
        m.proto_vertex_mut(pv)
            .unwrap()
            .set_position(P + Vec3::new(0.0, 1e-5, 0.0));
        let other = m.new_proto_vertex(far_end, 1e-5).unwrap();
        m.add_proto_vertex(other);
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        let ivl = geo.curves[0].natural_interval();
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);
        m.create_proto_edge(&k, &mut geo, Some(pv), Some(other), &cc, &ci1, &cc, &ci2)
            .unwrap();
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        (m, pv)
    }

    /// #17839 re-review: a curve end at the proto vertex that lies within the absorbed
    /// definition's tolerance of its object point `Q` traces to it, and is covered.
    #[test]
    fn an_attached_curve_end_traced_to_an_absorbed_definition_is_covered() {
        let end = Q + Vec3::new(0.0, 0.0, 2e-6);
        let (m, pv) = resolve_with_an_edge_from(end);
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.position(), P, "moved to the survivor");
        assert!(!v.absorbed_unbounded());
        assert_covers(&m, pv, &[FAR, Q, end]);
    }

    /// #17839 re-review: a curve end at the proto vertex that traces to no definition (it
    /// lies 5e-4 off, beyond every definition's 1e-4 tolerance) has no bound, so the
    /// proto vertex does not move.
    #[test]
    fn an_attached_curve_end_traced_to_no_definition_stops_the_move() {
        let end = P + Vec3::new(0.0, 0.0, 5e-4);
        let (m, pv) = resolve_with_an_edge_from(end);
        let v = m.proto_vertex(pv).unwrap();
        assert!(v.absorbed_unbounded());
        assert_eq!(v.position(), P + Vec3::new(0.0, 1e-5, 0.0), "not moved");
        assert_covers(&m, pv, &[FAR, Q]);
    }

    /// #17839 bot review: a curve end at the proto vertex that traces to a
    /// remaining definition stays covered when the vertex moves. The definitions are
    /// those of `the_move_to_the_survivors_covers_their_object_points` (the vertex moves
    /// from `P` to 4e-5 above it). The end lies 9e-5 below `R_AT`, within the tolerance
    /// 1e-4 of the remaining `s1`'s object point and 2.1e-4 from where the vertex moves:
    /// beyond the 1.2e-4 that reaching `R_AT` gives. Without recording it the moved
    /// vertex did not reach it.
    #[test]
    fn an_attached_curve_end_traced_to_a_remaining_definition_is_covered_after_a_move() {
        let k = Kernel::default();
        let mut geo = absorb_geo();
        let end = R_AT + Vec3::new(0.0, -9e-5, 0.0);
        let far_end = end + Vec3::new(1e-3, 0.0, 0.0);
        geo.curves.push(line(end.to_array(), far_end.to_array()));
        let mut m = manager();
        let s1 = VertexDefinition::new(
            &k,
            &geo,
            &vertex_pc_at(2, 0.0),
            &vertex_pc_at(3, 0.0),
            P,
            1e-4,
            1e-6,
            None,
        )
        .unwrap();
        let s1 = m.insert_vertex_definition(s1).unwrap();
        let mut region_vd = |at: Point3, gap: f64| {
            let vd = VertexDefinition::new(
                &k,
                &geo,
                &region_pc(R0),
                &region_pc(R1),
                at,
                1e-5,
                gap,
                None,
            )
            .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let s2_at = P + Vec3::new(0.0, 8e-5, 0.0);
        let s2 = region_vd(s2_at, 1e-6);
        let a_at = P + Vec3::new(0.0, 6e-5, 0.0);
        let a = region_vd(a_at, 2e-6);
        let pv = m.new_proto_vertex(P, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for vd in [s1, s2, a] {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        let other = m.new_proto_vertex(far_end, 1e-5).unwrap();
        m.add_proto_vertex(other);
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        let ivl = geo.curves[0].natural_interval();
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);
        m.create_proto_edge(&k, &mut geo, Some(pv), Some(other), &cc, &ci1, &cc, &ci2)
            .unwrap();
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[s1, s2]);
        assert!(!v.absorbed_unbounded());
        let moved = P + Vec3::new(0.0, 4e-5, 0.0);
        assert!(v.position().distance(moved) < 1e-15);
        assert_covers(&m, pv, &[a_at, P, s2_at, R_AT, end]);
    }

    /// #17839 re-review: the move to the remaining definitions also covers their own
    /// points. `s1` (on the vertices `V2`, `V3`, at `P`, object point `R_AT` 8e-5 below,
    /// within its tolerance 1e-4)
    /// stays alone; `a` combines into `s2` (both on the regions `R0`, `R1`). The vertex moves
    /// to the average of `s1` and `s2`, which is 1.2e-4 from `R_AT`: much more than the
    /// 2e-5 to what was absorbed.
    #[test]
    fn the_move_to_the_survivors_covers_their_object_points() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let mut m = manager();
        let s1 = VertexDefinition::new(
            &k,
            &geo,
            &vertex_pc_at(2, 0.0),
            &vertex_pc_at(3, 0.0),
            P,
            1e-4,
            1e-6,
            None,
        )
        .unwrap();
        let s1 = m.insert_vertex_definition(s1).unwrap();
        let mut region_vd = |at: Point3, gap: f64| {
            let vd = VertexDefinition::new(
                &k,
                &geo,
                &region_pc(R0),
                &region_pc(R1),
                at,
                1e-5,
                gap,
                None,
            )
            .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let s2_at = P + Vec3::new(0.0, 8e-5, 0.0);
        let s2 = region_vd(s2_at, 1e-6);
        let a_at = P + Vec3::new(0.0, 6e-5, 0.0);
        let a = region_vd(a_at, 2e-6);
        let pv = m.new_proto_vertex(P, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for vd in [s1, s2, a] {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[s1, s2]);
        let moved = P + Vec3::new(0.0, 4e-5, 0.0);
        assert!(v.position().distance(moved) < 1e-15);
        assert_covers(&m, pv, &[a_at, P, s2_at, R_AT]);
        assert_eq!(
            v.raw_tolerance(),
            v.position().distance(R_AT) * (1.0 + gamma(4))
        );
    }

    /// #17839 review r3: an absorbed definition at `FAR` whose object points (both `Q`)
    /// lie 5e-5 off its position, outside its tolerance 1e-5, is inconsistent: no
    /// placement the kernel makes puts a position that far from the segment between its
    /// object points. Its object points are not recorded and the vertex does not move
    /// from where it starts (1e-5 off the survivor). Without the consistency rule the
    /// vertex moved to the survivor and its tolerance grew to reach `Q`.
    #[test]
    fn an_inconsistent_absorbed_definition_does_not_move_the_vertex() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let (mut m, pv, a, b) = vertex_defs_on_one_vertex(&k, &geo, true, 1e-4, 1e-5, 2e-6, 0.0);
        let start = P + Vec3::new(0.0, 1e-5, 0.0);
        m.proto_vertex_mut(pv).unwrap().set_position(start);
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b]);
        assert_eq!(v.position(), start, "not moved");
        assert!(v.absorbed_unbounded());
        assert_eq!(v.absorbed_points(), &[FAR], "only the position is recorded");
        assert_eq!(v.raw_tolerance(), start.distance(FAR) * (1.0 + gamma(4)));
    }

    /// #17839 review r3: as `the_move_to_the_survivors_covers_their_object_points`, but
    /// the survivor `s1` has tolerance 1e-5, so its object point `R_AT` (8e-5 off its
    /// position, both object points at `R_AT`) is inconsistent. The survivors' average is
    /// 4e-5 from the vertex, a real move, which is declined: `R_AT` is not recorded and the
    /// vertex stays at `P`. Without the consistency rule it moved and its tolerance grew to
    /// reach `R_AT` (1.2e-4).
    #[test]
    fn an_inconsistent_survivor_declines_a_real_move() {
        let k = Kernel::default();
        let geo = absorb_geo();
        let mut m = manager();
        let s1 = VertexDefinition::new(
            &k,
            &geo,
            &vertex_pc_at(2, 0.0),
            &vertex_pc_at(3, 0.0),
            P,
            1e-5,
            1e-6,
            None,
        )
        .unwrap();
        let s1 = m.insert_vertex_definition(s1).unwrap();
        let mut region_vd = |at: Point3, gap: f64| {
            let vd = VertexDefinition::new(
                &k,
                &geo,
                &region_pc(R0),
                &region_pc(R1),
                at,
                1e-5,
                gap,
                None,
            )
            .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let s2_at = P + Vec3::new(0.0, 8e-5, 0.0);
        let s2 = region_vd(s2_at, 1e-6);
        let a_at = P + Vec3::new(0.0, 6e-5, 0.0);
        let a = region_vd(a_at, 2e-6);
        let pv = m.new_proto_vertex(P, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for vd in [s1, s2, a] {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[s1, s2]);
        assert_eq!(v.position(), P, "not moved");
        assert!(!v.absorbed_points().contains(&R_AT));
        assert_eq!(v.raw_tolerance(), P.distance(a_at) * (1.0 + gamma(4)));
    }

    /// #17839 review r3: a definition the kernel places midway between two object points
    /// 1e-4 apart (`find_position_from_pcs` with equal gaps) holds them 5e-5 off its
    /// position, beyond its tolerance 1e-5. It is consistent (its position is on the
    /// segment between them), so the vertex still moves from its start, 1e-5 off, to the
    /// survivor, and its tolerance covers both object points. A rule that held each object
    /// point within the tolerance of the position marked it unbounded and kept the vertex
    /// at its start.
    #[test]
    fn a_midpoint_definition_still_moves_the_vertex() {
        let k = Kernel::default();
        let half = Vec3::new(0.0, 0.0, 5e-5);
        let (top, bottom) = (P + half, P - half);
        let geo = Geo {
            points: vec![top, bottom],
            ..Geo::default()
        };
        let mut m = manager();
        let mut mk = |vd_gap: f64| {
            let vd = VertexDefinition::new(
                &k,
                &geo,
                &vertex_pc_at(0, 0.0),
                &vertex_pc_at(1, 0.0),
                P,
                1e-5,
                vd_gap,
                None,
            )
            .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let a = mk(2e-4);
        let b = mk(1e-4);
        let start = P + Vec3::new(0.0, 1e-5, 0.0);
        let pv = m.new_proto_vertex(start, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        for vd in [a, b] {
            m.add_vertex_definition(pv, vd).unwrap();
        }
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert!(m.vertex_def(a).is_none());
        let v = m.proto_vertex(pv).unwrap();
        assert_eq!(v.vertex_definitions(), &[b]);
        assert!(!v.absorbed_unbounded());
        assert_eq!(v.position(), P, "moved to the survivor");
        assert!(v.absorbed_points().contains(&top) && v.absorbed_points().contains(&bottom));
        assert_covers(&m, pv, &[top, bottom]);
        assert_eq!(
            v.raw_tolerance(),
            max2(P.distance(top), P.distance(bottom)) * (1.0 + gamma(4))
        );
    }

    /// A proto edge from a proto vertex back to itself along an open curve 5e-5 long
    /// (longer than twice the 1e-5 tolerance, ends as far apart), the proto vertex
    /// holding one vertex definition with `pc1` and `pc2`, resolved. Returns the
    /// manager, the proto vertex and edge, and what `resolve_proto_edge` returned.
    fn resolve_self_loop(
        pc1: &PointClassification<H>,
        pc2: &PointClassification<H>,
    ) -> (
        ProtoTopologyManager<H>,
        ProtoVertexId,
        ProtoEdgeId,
        Result<Vec<H>>,
    ) {
        resolve_self_loop_along(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]), pc1, pc2)
    }

    /// [`resolve_self_loop`] along `curve`, which starts at the proto vertex.
    fn resolve_self_loop_along(
        curve: Curve,
        pc1: &PointClassification<H>,
        pc2: &PointClassification<H>,
    ) -> (
        ProtoTopologyManager<H>,
        ProtoVertexId,
        ProtoEdgeId,
        Result<Vec<H>>,
    ) {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(curve);
        let c0 = H(0, ClassObjectKind::Curve);
        let mut m = manager();
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let vd = VertexDefinition::new(&k, &geo, pc1, pc2, p, 1e-5, 1e-9, None).unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(pv, vd).unwrap();

        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(c0), false);
        let ivl = geo.curves[0].natural_interval();
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);
        let pe = m
            .create_proto_edge(&k, &mut geo, Some(pv), Some(pv), &cc, &ci1, &cc, &ci2)
            .unwrap();
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 1);
        let deleted = m.resolve_proto_edge(&k, &mut geo, pe);
        (m, pv, pe, deleted)
    }

    fn vertex_pc() -> PointClassification<H> {
        let mut pc = PointClassification::new(1e-5);
        pc.set_class_object(PointClassType::Vertex, Some(H(20, ClassObjectKind::Vertex)));
        pc
    }

    /// upstream: the proto vertex gets a second definition for the curve's end.
    /// These pool stand-ins have no surfaces or vertex records, so
    /// `CreateVertexDefinition` stops (no position found, UB-115; or the unported
    /// `SmVertex::GetPoint`): reaching it shows the split branch ran, edge kept.
    fn assert_split_attempted(pc1: &PointClassification<H>, pc2: &PointClassification<H>) {
        let (m, pv, pe, result) = resolve_self_loop(pc1, pc2);
        let err = result.unwrap_err();
        let msg = err.to_string();
        // `sm_FindPositionFromPCs`'s status, passed on (bcc6f01), where main refused with
        // an internal "no position found"
        assert!(
            msg.contains("neither point classification has its parameters set")
                || msg.contains("SmVertex::GetPoint"),
            "{msg}"
        );
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 1);
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 1);
    }

    #[test]
    fn resolve_self_loop_off_a_vertex_still_splits() {
        assert_split_attempted(&region_pc(R0), &region_pc(R1));
    }

    #[test]
    fn resolve_self_loop_on_a_vertex_is_degenerate() {
        // tangency-labs/solidcore#480: a definition on a vertex in either B-rep is not
        // split (both ends would be that vertex there); the proto edge is dropped
        for (pc1, pc2) in [(vertex_pc(), region_pc(R1)), (region_pc(R0), vertex_pc())] {
            let (m, pv, pe, deleted) = resolve_self_loop(&pc1, &pc2);
            assert_eq!(
                deleted.unwrap().len(),
                1,
                "the definition's curve copy is deleted"
            );
            assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 0);
            assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 1);
        }
    }

    /// WR-214's drop holds only for a curve that stays within its ends' reach of the
    /// vertex: a curve from the vertex that runs 1e-3 out and comes back to 5e-5 from it
    /// is a real intersection, and resolving it is refused, not dropped.
    #[test]
    fn resolve_self_loop_on_a_vertex_leaving_its_reach_is_refused() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let bulge = || {
            Curve::from(BSplineCurve::from_nurb(
                NlCurve::new(
                    vec![
                        CPoint::new(0.0, 0.0, 0.0, NOW),
                        CPoint::new(1e-3, 1e-3, 0.0, NOW),
                        CPoint::new(5e-5, 0.0, 0.0, NOW),
                    ],
                    2,
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
                .unwrap(),
                3,
                false,
            ))
        };
        for (pc1, pc2) in [(vertex_pc(), region_pc(R1)), (region_pc(R0), vertex_pc())] {
            let (mut m, pv, pe, result) = resolve_self_loop_along(bulge(), &pc1, &pc2);
            let err = result.unwrap_err();
            assert_eq!(err.operation(), OP_RESOLVE_PE, "{err}");
            assert_eq!(err.sm_status(), Some(1001), "{err}");
            assert_eq!(err.kind(), crate::error::ErrorKind::Failed, "{err}");
            assert!(!err.is_defect(), "{err}");
            let reach = match err.failure().map(|f| &f.reason) {
                Some(crate::error::Reason::Boolean(BooleanFailure::SelfLoopLeavesReach {
                    reach,
                })) => *reach,
                other => panic!("{other:?}"),
            };
            // the reach covers the far end (5e-5 away), and the bulge, 1e-3 out, leaves it
            assert!(reach > 5e-5 && reach < 1e-3, "{reach:e}");
            // kept for the Boolean, whose resolution only warns on a proto edge's error
            assert_eq!(m.take_self_loop_refusal(), Some(err));
            assert_eq!(m.take_self_loop_refusal(), None);
            assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 1);
            assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 1);
        }
    }

    #[test]
    fn resolve_self_loop_inside_one_vertex_is_absorbed() {
        // tangency-labs/solidcore#1058 (WR-306): both ends of the line find the one vertex
        // definition (tolerance 1e-4), and the 0.01 capture distance makes the proto
        // vertex's containment ball far wider than either line. The 5e-5 line lies within
        // the definition's tolerance, so the proto edge is that vertex (dropped, the proto
        // vertex marked). The 5e-4 line reaches past it: a real curve, which the capture
        // distance alone never absorbs, so upstream's split runs. Below upstream's short
        // test (twice the proto edge's tolerance) the 1e-6 line is dropped either way, and
        // the vertex is marked only when the line lies within the definition's tolerance
        // (1e-4, not 1e-7).
        for (length, vd_tol, dropped, marked) in [
            (5e-5, 1e-4, true, true),
            (5e-4, 1e-4, false, false),
            (1e-6, 1e-4, true, true),
            (1e-6, 1e-7, true, false),
        ] {
            let k = Kernel::default();
            let mut geo = Geo::default();
            geo.curves.push(line([0.0, 0.0, 0.0], [length, 0.0, 0.0]));
            let c0 = H(0, ClassObjectKind::Curve);
            let mut m = manager();
            m.set_capture_distance(0.01);
            let p = Point3::new(0.0, 0.0, 0.0);
            let pv = m.new_proto_vertex(p, 1e-5).unwrap();
            m.add_proto_vertex(pv);
            let (pc1, pc2) = (region_pc(R0), region_pc(R1));
            let vd = VertexDefinition::new(&k, &geo, &pc1, &pc2, p, vd_tol, 1e-9, None).unwrap();
            let vd = m.insert_vertex_definition(vd).unwrap();
            m.add_vertex_definition(pv, vd).unwrap();

            let mut cc = CurveClassification::new(&k);
            cc.set_curve(Some(c0), false);
            let ivl = geo.curves[0].natural_interval();
            let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci1.mid = region_pc(R0);
            let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci2.mid = region_pc(R1);
            let pe = m
                .create_proto_edge(&k, &mut geo, Some(pv), Some(pv), &cc, &ci1, &cc, &ci2)
                .unwrap();
            let pe_tol = m.proto_edge(pe).unwrap().raw_tolerance();
            assert_eq!(
                length >= 2.0 * pe_tol,
                length > 1e-6,
                "{length:e} against upstream's short test ({pe_tol:e})"
            );
            let result = m.resolve_proto_edge(&k, &mut geo, pe);
            assert_eq!(m.proto_vertex(pv).unwrap().absorbed_proto_edge(), marked);
            if dropped {
                assert_eq!(
                    result.unwrap().len(),
                    1,
                    "the definition's curve copy is deleted"
                );
                assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 0);
            } else {
                // the split branch ran (see `assert_split_attempted`)
                assert!(result.is_err());
                assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 1);
            }
        }
    }

    /// The hull bound is met on the whole curve: a line from the vertex is inside a reach
    /// longer than it, not one shorter, and a NaN reach never holds it.
    #[test]
    fn curve_inside_one_vertex_needs_the_whole_hull_within_the_tolerance() {
        let near = line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]);
        let ivl = near.natural_interval();
        let o = Point3::new(0.0, 0.0, 0.0);
        assert!(curve_piece_within(&near, &ivl, o, 1e-4));
        assert!(!curve_piece_within(&near, &ivl, o, 4e-5));
        assert!(!curve_piece_within(&near, &ivl, o, f64::NAN));
    }

    /// WR-306 (#17888 review): a definition that absorbed a self-loop and is then moved by a
    /// later self-loop's split (`set_position(pt0)`) still holds the absorbed curve. The 5e-5
    /// line at the origin is absorbed into the definition (tolerance 1e-4); the second loop,
    /// 1e-3 long from (2e-4, 0, 0), is split and moves the definition there, 2e-4 from the
    /// line's start. The tolerance grows to cover the line's hull from there, so the
    /// certified hull test holds at the new position; a move to a non-finite position is
    /// refused and leaves the definition as it was.
    #[test]
    fn a_split_after_an_absorb_keeps_the_absorbed_curve_covered() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
        geo.curves.push(line([2e-4, 0.0, 0.0], [2e-4, 1e-3, 0.0]));
        geo.points.push(Point3::new(0.0, 0.0, 0.0));
        let mut m = manager();
        m.set_capture_distance(0.01);
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        // a point classification in B-rep 1 gives the split's new definition a position
        let mut pc1 = PointClassification::new(1e-5);
        pc1.set_class_object(PointClassType::Point, Some(H(0, ClassObjectKind::Point)));
        let vd =
            VertexDefinition::new(&k, &geo, &pc1, &region_pc(R1), p, 1e-4, 1e-9, None).unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(pv, vd).unwrap();

        let mut self_loop = |m: &mut ProtoTopologyManager<H>, c: usize| {
            let mut cc = CurveClassification::new(&k);
            cc.set_curve(Some(H(c, ClassObjectKind::Curve)), false);
            let ivl = geo.curves[c].natural_interval();
            let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci1.mid = region_pc(R0);
            let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci2.mid = region_pc(R1);
            let pe = m
                .create_proto_edge(&k, &mut geo, Some(pv), Some(pv), &cc, &ci1, &cc, &ci2)
                .unwrap();
            let deleted = m.resolve_proto_edge(&k, &mut geo, pe);
            (pe, deleted)
        };

        let (absorbed, deleted) = self_loop(&mut m, 0);
        assert_eq!(
            deleted.unwrap().len(),
            1,
            "the absorbed curve's copy is deleted"
        );
        assert_eq!(m.proto_edge(absorbed).unwrap().num_edge_definitions(), 0);
        assert!(m.proto_vertex(pv).unwrap().absorbed_proto_edge());
        assert!(!m.vertex_def(vd).unwrap().absorbed_hull().is_empty());

        let (split, result) = self_loop(&mut m, 1);
        result.unwrap();
        assert_eq!(m.proto_edge(split).unwrap().num_edge_definitions(), 1);
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 2);
        let def = m.vertex_def(vd).unwrap();
        assert_eq!(
            def.position(),
            Point3::new(2e-4, 0.0, 0.0),
            "the split moved it"
        );
        let absorbed_line = &geo.curves[0];
        let ivl = absorbed_line.natural_interval();
        assert!(
            curve_piece_within(absorbed_line, &ivl, def.position(), def.tolerance(&k)),
            "the absorbed line is within {:e} of the moved definition",
            def.tolerance(&k)
        );
        assert!(def.tolerance(&k) > 2e-4 && def.tolerance(&k) < 2.0001e-4);

        let mut moved = def.clone();
        let before = moved.clone();
        let e = moved
            .set_position(&k, Point3::new(f64::NAN, 0.0, 0.0))
            .unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::AbsorbedCurveAtNoFiniteDistance)
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(moved, before, "a refused move changes nothing");
        // a B-rep other than 1 and 2 is the caller's argument, and changes nothing
        let e = moved
            .set_src_topo(3, PointClassType::Vertex, None)
            .unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::BrepSideNotOneOrTwo { which: 3 })
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(moved, before);
    }

    /// WR-306 (#17888 review): a split that would move an absorbing definition so far that
    /// covering its absorbed curve reaches the split's new definition is refused, not grown
    /// into an overlap. The 5e-5 line at the origin is absorbed (tolerance 1e-4); the second
    /// loop, 1e-3 long from (5e-3, 0, 0), would need a tolerance of about 5e-3 at its start,
    /// which reaches its end's new definition 1e-3 away. The refusal is kept for the
    /// Boolean, the definition stays where it was, and the new one is deleted.
    #[test]
    fn a_split_whose_cover_would_reach_the_new_definition_is_refused() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
        geo.curves.push(line([5e-3, 0.0, 0.0], [5e-3, 1e-3, 0.0]));
        geo.points.push(Point3::new(0.0, 0.0, 0.0));
        let mut m = manager();
        m.set_capture_distance(0.01);
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let mut pc1 = PointClassification::new(1e-5);
        pc1.set_class_object(PointClassType::Point, Some(H(0, ClassObjectKind::Point)));
        let vd =
            VertexDefinition::new(&k, &geo, &pc1, &region_pc(R1), p, 1e-4, 1e-9, None).unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(pv, vd).unwrap();
        let mut self_loop = |m: &mut ProtoTopologyManager<H>, c: usize| {
            let mut cc = CurveClassification::new(&k);
            cc.set_curve(Some(H(c, ClassObjectKind::Curve)), false);
            let ivl = geo.curves[c].natural_interval();
            let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci1.mid = region_pc(R0);
            let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci2.mid = region_pc(R1);
            let pe = m
                .create_proto_edge(&k, &mut geo, Some(pv), Some(pv), &cc, &ci1, &cc, &ci2)
                .unwrap();
            m.resolve_proto_edge(&k, &mut geo, pe)
        };
        self_loop(&mut m, 0).unwrap();
        assert!(m.proto_vertex(pv).unwrap().absorbed_proto_edge());
        let next = VertexDefId::from_index(1);
        assert_eq!(vd, VertexDefId::from_index(0));
        assert!(m.vertex_def(next).is_none());

        let err = self_loop(&mut m, 1).unwrap_err();
        assert!(err.to_string().contains("absorbed a curve"), "{err}");
        assert_eq!(err.kind(), crate::error::ErrorKind::Failed, "{err}");
        assert!(!err.is_defect(), "{err}");
        let needed = match err.failure().map(|f| &f.reason) {
            Some(crate::error::Reason::Boolean(BooleanFailure::SelfLoopSplitReachesVertex {
                needed: Some(needed),
            })) => *needed,
            other => panic!("{other:?}"),
        };
        // the tolerance that covers the line at the origin from the loop's start
        assert!((5e-3..5.1e-3).contains(&needed), "{needed:e}");
        assert!(m.take_self_loop_refusal().is_some(), "kept for the Boolean");
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[vd]);
        let def = m.vertex_def(vd).unwrap();
        assert_eq!(def.position(), p, "not moved");
        assert_eq!(def.tolerance(&k), 1e-4, "not grown");
        assert!(m.vertex_def(next).is_none(), "the new one is deleted");
    }

    #[test]
    fn a_split_already_overlapping_before_the_growth_is_not_refused() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
        geo.curves
            .push(line([1.01e-4, 0.0, 0.0], [1.01e-4, 5e-5, 0.0]));
        geo.points.push(Point3::new(0.0, 0.0, 0.0));
        let mut m = manager();
        m.set_capture_distance(0.01);
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let mut pc1 = PointClassification::new(1e-5);
        pc1.set_class_object(PointClassType::Point, Some(H(0, ClassObjectKind::Point)));
        let vd =
            VertexDefinition::new(&k, &geo, &pc1, &region_pc(R1), p, 1e-4, 1e-9, None).unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(pv, vd).unwrap();
        let mut self_loop = |m: &mut ProtoTopologyManager<H>, c: usize| {
            let mut cc = CurveClassification::new(&k);
            cc.set_curve(Some(H(c, ClassObjectKind::Curve)), false);
            let ivl = geo.curves[c].natural_interval();
            let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci1.mid = region_pc(R0);
            let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci2.mid = region_pc(R1);
            let pe = m
                .create_proto_edge(&k, &mut geo, Some(pv), Some(pv), &cc, &ci1, &cc, &ci2)
                .unwrap();
            m.resolve_proto_edge(&k, &mut geo, pe)
        };
        self_loop(&mut m, 0).unwrap();
        assert!(m.proto_vertex(pv).unwrap().absorbed_proto_edge());
        let next = VertexDefId::from_index(1);
        assert_eq!(vd, VertexDefId::from_index(0));
        assert!(m.vertex_def(next).is_none());

        // The new definition at (1.01e-4, 5e-5) is within 2e-4 of the moved one even
        // at the old tolerance, so the growth causes no overlap: split as upstream.
        self_loop(&mut m, 1).unwrap();
        assert!(m.take_self_loop_refusal().is_none());
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 2);
        let def = m.vertex_def(vd).unwrap();
        assert_eq!(def.position(), Point3::new(1.01e-4, 0.0, 0.0));
        assert!(def.tolerance(&k) > 1e-4, "grown to cover the absorbed line");
    }

    /// Makes the self-loop proto edge on `pv` along `geo.curves[c]` and resolves it.
    fn resolve_loop_at(
        k: &Kernel,
        m: &mut ProtoTopologyManager<H>,
        geo: &mut Geo,
        pv: ProtoVertexId,
        c: usize,
    ) -> Result<Vec<H>> {
        let mut cc = CurveClassification::new(k);
        cc.set_curve(Some(H(c, ClassObjectKind::Curve)), false);
        let ivl = geo.curves[c].natural_interval();
        let mut ci1 = CurveInterval::with_interval(k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);
        let pe = m
            .create_proto_edge(k, geo, Some(pv), Some(pv), &cc, &ci1, &cc, &ci2)
            .unwrap();
        m.resolve_proto_edge(k, geo, pe)
    }

    /// #18154 (1): `resolve_vertex_definition` moves a definition between its two object
    /// points through `set_position`, so a self-loop it absorbed stays covered. The 5e-5
    /// line at the origin is absorbed (tolerance 1e-4); the definition's points, 3e-4
    /// apart with equal gaps, put it at (1.5e-4, 0, 0), 1.5e-4 from the line's start: the
    /// tolerance grows to cover the line's certified hull from there.
    #[test]
    fn a_resolved_definition_keeps_its_absorbed_curve_covered() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
        geo.points.push(Point3::new(0.0, 0.0, 0.0));
        geo.points.push(Point3::new(3e-4, 0.0, 0.0));
        let mut m = manager();
        m.set_capture_distance(0.01);
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let point_pc = |i: usize| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Point, Some(H(i, ClassObjectKind::Point)));
            pc.set_gap_3d(1e-5);
            pc
        };
        let vd = VertexDefinition::new(&k, &geo, &point_pc(0), &point_pc(1), p, 1e-4, 1e-9, None)
            .unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(pv, vd).unwrap();

        resolve_loop_at(&k, &mut m, &mut geo, pv, 0).unwrap();
        assert!(m.proto_vertex(pv).unwrap().absorbed_proto_edge());
        assert!(!m.vertex_def(vd).unwrap().absorbed_hull().is_empty());

        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        let def = m.vertex_def(vd).unwrap();
        assert_eq!(
            def.position(),
            Point3::new(1.5e-4, 0.0, 0.0),
            "resolved halfway"
        );
        let absorbed_line = &geo.curves[0];
        let ivl = absorbed_line.natural_interval();
        assert!(
            curve_piece_within(absorbed_line, &ivl, def.position(), def.tolerance(&k)),
            "the absorbed line is within {:e} of the resolved definition",
            def.tolerance(&k)
        );
        assert!(def.tolerance(&k) > 1.5e-4 && def.tolerance(&k) < 1.5001e-4);
    }

    /// #18154 (2): when `resolve_proto_vertex` combines away the definition that absorbed a
    /// self-loop, the one that stays takes over its hull and covers it. `a` absorbs the
    /// 5e-5 line at the origin (tolerance 1e-4); `b`, on the same objects 1.5e-4 away with
    /// the tighter gap, stays. Its tolerance grows to cover the line's certified hull from
    /// where it is, and it holds the hull for a later move.
    #[test]
    fn a_combined_away_absorbing_definition_hands_its_curve_to_the_survivor() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
        let mut m = manager();
        m.set_capture_distance(0.01);
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let mk = |m: &mut ProtoTopologyManager<H>, geo: &Geo, at: Point3, gap: f64| {
            let vd =
                VertexDefinition::new(&k, geo, &region_pc(R0), &region_pc(R1), at, 1e-4, gap, None)
                    .unwrap();
            m.insert_vertex_definition(vd).unwrap()
        };
        let a = mk(&mut m, &geo, p, 2e-6);
        m.add_vertex_definition(pv, a).unwrap();
        resolve_loop_at(&k, &mut m, &mut geo, pv, 0).unwrap();
        let hull = m.vertex_def(a).unwrap().absorbed_hull().to_vec();
        assert!(!hull.is_empty());

        let at = Point3::new(1.5e-4, 0.0, 0.0);
        let b = mk(&mut m, &geo, at, 1e-6);
        m.add_vertex_definition(pv, b).unwrap();
        m.resolve_proto_vertex(&k, &geo, pv).unwrap();
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[b]);
        assert!(m.vertex_def(a).is_none(), "a is combined away");
        let def = m.vertex_def(b).unwrap();
        assert_eq!(def.position(), at);
        let absorbed_line = &geo.curves[0];
        let ivl = absorbed_line.natural_interval();
        assert!(
            curve_piece_within(absorbed_line, &ivl, def.position(), def.tolerance(&k)),
            "the absorbed line is within {:e} of the definition that stays",
            def.tolerance(&k)
        );
        assert!(def.tolerance(&k) > 1.5e-4 && def.tolerance(&k) < 1.5001e-4);
        assert_eq!(def.absorbed_hull(), &hull[..], "b holds a's hull");
    }

    /// #18154 (3): the split's overlap refusal looks at every listed proto vertex's
    /// definitions, not only its own. As in
    /// `a_split_after_an_absorb_keeps_the_absorbed_curve_covered`, the split moves the
    /// absorbing definition to (2e-4, 0, 0), growing it to about 2e-4. A definition of
    /// another proto vertex at (4.5e-4, 0, 0) with tolerance 1e-4, which the old 1e-4 ball
    /// kept clear of (2.5e-4 > 2e-4), would be reached (3e-4 >= 2.5e-4): the split is
    /// refused and nothing moves. One at (6e-4, 0, 0) stays clear (4e-4 > 3e-4), and one at
    /// (2.9e-4, 0, 0) already overlapped (9e-5 <= 2e-4): both split as before.
    #[test]
    fn a_split_whose_cover_would_reach_another_proto_vertex_is_refused() {
        for (x, refused) in [(4.5e-4, true), (6e-4, false), (2.9e-4, false)] {
            let k = Kernel::default();
            let mut geo = Geo::default();
            geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
            geo.curves.push(line([2e-4, 0.0, 0.0], [2e-4, 1e-3, 0.0]));
            geo.points.push(Point3::new(0.0, 0.0, 0.0));
            let mut m = manager();
            m.set_capture_distance(0.01);
            let p = Point3::new(0.0, 0.0, 0.0);
            let pv = m.new_proto_vertex(p, 1e-5).unwrap();
            m.add_proto_vertex(pv);
            let mut pc1 = PointClassification::new(1e-5);
            pc1.set_class_object(PointClassType::Point, Some(H(0, ClassObjectKind::Point)));
            let vd =
                VertexDefinition::new(&k, &geo, &pc1, &region_pc(R1), p, 1e-4, 1e-9, None).unwrap();
            let vd = m.insert_vertex_definition(vd).unwrap();
            m.add_vertex_definition(pv, vd).unwrap();

            let q = Point3::new(x, 0.0, 0.0);
            let pv2 = m.new_proto_vertex(q, 1e-5).unwrap();
            m.add_proto_vertex(pv2);
            let other = VertexDefinition::new(
                &k,
                &geo,
                &region_pc(R0),
                &region_pc(R1),
                q,
                1e-4,
                1e-9,
                None,
            )
            .unwrap();
            let other = m.insert_vertex_definition(other).unwrap();
            m.add_vertex_definition(pv2, other).unwrap();

            resolve_loop_at(&k, &mut m, &mut geo, pv, 0).unwrap();
            assert!(m.proto_vertex(pv).unwrap().absorbed_proto_edge());

            let result = resolve_loop_at(&k, &mut m, &mut geo, pv, 1);
            assert_eq!(m.proto_vertex(pv2).unwrap().vertex_definitions(), &[other]);
            let refusal = m.take_self_loop_refusal();
            let def = m.vertex_def(vd).unwrap();
            if refused {
                let err = result.unwrap_err();
                assert!(err.to_string().contains("absorbed a curve"), "{err}");
                assert!(refusal.is_some(), "kept for the Boolean");
                assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[vd]);
                assert_eq!(def.position(), p, "not moved");
                assert_eq!(def.tolerance(&k), 1e-4, "not grown");
            } else {
                result.unwrap();
                assert!(refusal.is_none(), "{x:e}");
                assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions().len(), 2);
                assert_eq!(def.position(), Point3::new(2e-4, 0.0, 0.0), "{x:e}");
                assert!(def.tolerance(&k) > 2e-4, "{x:e}: grown to cover the line");
            }
        }
    }

    /// A proto vertex at `at` (tolerance 1e-5) holding one definition there with tolerance
    /// `tol`, listed at `m`: a vertex the growth tests below may reach.
    fn another_vertex_at(
        k: &Kernel,
        m: &mut ProtoTopologyManager<H>,
        geo: &Geo,
        at: Point3,
        tol: f64,
    ) -> (ProtoVertexId, VertexDefId) {
        let pv = m.new_proto_vertex(at, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let vd = VertexDefinition::new(k, geo, &region_pc(R0), &region_pc(R1), at, tol, 1e-9, None)
            .unwrap();
        let vd = m.insert_vertex_definition(vd).unwrap();
        m.add_vertex_definition(pv, vd).unwrap();
        (pv, vd)
    }

    /// #18312 (1): `resolve_vertex_definition`'s move may not grow the definition into
    /// another vertex definition that its tolerance before the move kept clear of. As in
    /// `a_resolved_definition_keeps_its_absorbed_curve_covered`, the definition moves to
    /// (1.5e-4, 0, 0) and grows to about 1.5e-4 to cover the absorbed line. A definition of
    /// another proto vertex at (3.8e-4, 0, 0) with tolerance 1e-4 is 2.3e-4 from there:
    /// clear of the old tolerance (2e-4 < 2.3e-4) but reached by the grown one
    /// (2.5e-4 >= 2.3e-4), so the resolution is refused for the Boolean and the definition
    /// is left as it was (`resolve_proto_vertex` passes the definition's status on, as the
    /// fork does; the manager keeps the refusal too). One at (6e-4, 0, 0) stays clear (4.5e-4 > 2.5e-4): the move
    /// goes ahead.
    #[test]
    fn a_resolve_whose_cover_would_reach_another_definition_is_refused() {
        for (x, refused) in [(3.8e-4, true), (6e-4, false)] {
            let k = Kernel::default();
            let mut geo = Geo::default();
            geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
            geo.points.push(Point3::new(0.0, 0.0, 0.0));
            geo.points.push(Point3::new(3e-4, 0.0, 0.0));
            let mut m = manager();
            m.set_capture_distance(0.01);
            let p = Point3::new(0.0, 0.0, 0.0);
            let pv = m.new_proto_vertex(p, 1e-5).unwrap();
            m.add_proto_vertex(pv);
            let point_pc = |i: usize| {
                let mut pc = PointClassification::new(1e-5);
                pc.set_class_object(PointClassType::Point, Some(H(i, ClassObjectKind::Point)));
                pc.set_gap_3d(1e-5);
                pc
            };
            let vd =
                VertexDefinition::new(&k, &geo, &point_pc(0), &point_pc(1), p, 1e-4, 1e-9, None)
                    .unwrap();
            let vd = m.insert_vertex_definition(vd).unwrap();
            m.add_vertex_definition(pv, vd).unwrap();
            let (pv2, other) = another_vertex_at(&k, &mut m, &geo, Point3::new(x, 0.0, 0.0), 1e-4);

            resolve_loop_at(&k, &mut m, &mut geo, pv, 0).unwrap();
            assert!(!m.vertex_def(vd).unwrap().absorbed_hull().is_empty());
            assert_eq!(m.vertex_def(vd).unwrap().tolerance(&k), 1e-4);
            let moved = Point3::new(1.5e-4, 0.0, 0.0);
            let cover = m
                .vertex_def(vd)
                .unwrap()
                .covering_tolerance(&k, moved)
                .unwrap();
            assert!(cover > 1.5e-4 && cover < 1.5001e-4);

            let result = m.resolve_proto_vertex(&k, &geo, pv);
            let refusal = m.take_self_loop_refusal();
            assert_eq!(m.proto_vertex(pv2).unwrap().vertex_definitions(), &[other]);
            let def = m.vertex_def(vd).unwrap();
            if refused {
                let err = refusal.expect("kept for the Boolean");
                assert!(err.to_string().contains("another vertex"), "{err}");
                assert_eq!(err.kind(), crate::error::ErrorKind::Failed, "{err}");
                assert!(!err.is_defect(), "{err}");
                assert_eq!(
                    err.failure().map(|f| &f.reason),
                    Some(&crate::error::Reason::Boolean(
                        BooleanFailure::AbsorbedCoverReachesVertex { needed: cover }
                    )),
                    "{err}"
                );
                assert_eq!(result.unwrap_err(), err);
                assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[vd]);
                assert_eq!(def.position(), p, "not moved");
                assert_eq!(def.tolerance(&k), 1e-4, "not grown");
            } else {
                result.unwrap();
                assert!(refusal.is_none(), "{x:e}");
                assert_eq!(def.position(), moved, "{x:e}");
                assert_eq!(def.tolerance(&k), cover, "{x:e}: grown to cover the line");
            }
        }
    }

    /// #18312 (2): the definition that stays when `resolve_proto_vertex` combines away one
    /// that absorbed a self-loop may not grow into another vertex definition that its own
    /// tolerance kept clear of. As in
    /// `a_combined_away_absorbing_definition_hands_its_curve_to_the_survivor`, `b` at
    /// (1.5e-4, 0, 0) would grow to about 1.5e-4 to cover `a`'s line. A definition of another
    /// proto vertex at (3.8e-4, 0, 0) with tolerance 1e-4 is 2.3e-4 from `b`: clear of `b`'s
    /// tolerance (2e-4 < 2.3e-4), reached by the grown one (2.5e-4 >= 2.3e-4). The combine
    /// is refused for the Boolean, with both definitions kept and `b` not grown. One at
    /// (6e-4, 0, 0) stays clear and `a` is combined away.
    #[test]
    fn a_combine_whose_cover_would_reach_another_definition_is_refused() {
        for (x, refused) in [(3.8e-4, true), (6e-4, false)] {
            let k = Kernel::default();
            let mut geo = Geo::default();
            geo.curves.push(line([0.0, 0.0, 0.0], [5e-5, 0.0, 0.0]));
            let mut m = manager();
            m.set_capture_distance(0.01);
            let p = Point3::new(0.0, 0.0, 0.0);
            let pv = m.new_proto_vertex(p, 1e-5).unwrap();
            m.add_proto_vertex(pv);
            let mk = |m: &mut ProtoTopologyManager<H>, geo: &Geo, at: Point3, gap: f64| {
                let vd = VertexDefinition::new(
                    &k,
                    geo,
                    &region_pc(R0),
                    &region_pc(R1),
                    at,
                    1e-4,
                    gap,
                    None,
                )
                .unwrap();
                m.insert_vertex_definition(vd).unwrap()
            };
            let a = mk(&mut m, &geo, p, 2e-6);
            m.add_vertex_definition(pv, a).unwrap();
            resolve_loop_at(&k, &mut m, &mut geo, pv, 0).unwrap();
            let hull = m.vertex_def(a).unwrap().absorbed_hull().to_vec();
            assert!(!hull.is_empty());

            let at = Point3::new(1.5e-4, 0.0, 0.0);
            let b = mk(&mut m, &geo, at, 1e-6);
            m.add_vertex_definition(pv, b).unwrap();
            let (pv2, other) = another_vertex_at(&k, &mut m, &geo, Point3::new(x, 0.0, 0.0), 1e-4);
            let mut covering = m.vertex_def(b).unwrap().clone();
            covering.take_over_hull(&k, &hull).unwrap();
            let cover = covering.tolerance(&k);
            assert!(cover > 1.5e-4 && cover < 1.5001e-4);

            let result = m.resolve_proto_vertex(&k, &geo, pv);
            let refusal = m.take_self_loop_refusal();
            assert_eq!(m.proto_vertex(pv2).unwrap().vertex_definitions(), &[other]);
            let def = m.vertex_def(b).unwrap();
            assert_eq!(def.position(), at);
            if refused {
                let err = result.unwrap_err();
                assert!(err.to_string().contains("another vertex"), "{err}");
                assert!(refusal.is_some(), "kept for the Boolean");
                assert!(m.vertex_def(a).is_some(), "a is not combined away");
                assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[a, b]);
                assert_eq!(def.tolerance(&k), 1e-4, "not grown");
                assert!(def.absorbed_hull().is_empty(), "a's hull not handed over");
            } else {
                result.unwrap();
                assert!(refusal.is_none(), "{x:e}");
                assert!(m.vertex_def(a).is_none(), "{x:e}: a is combined away");
                assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[b]);
                assert_eq!(def.tolerance(&k), cover, "{x:e}: grown to cover the line");
                assert_eq!(def.absorbed_hull(), &hull[..], "{x:e}: b holds a's hull");
            }
        }
    }

    /// #18312 (3): a proto vertex that combines a definition away (#16637) may not grow its
    /// tolerance into another proto vertex's definition that its tolerance before kept
    /// clear of. As in `a_resolved_proto_vertex_covers_every_point_it_absorbed`, the proto
    /// vertex at `p` (tolerance 1e-5) absorbs `a`, 3e-5 away, and would grow to 3e-5. A
    /// definition of another proto vertex 3.5e-5 from `p` with tolerance 1e-5 is clear of
    /// the old tolerance (2e-5 < 3.5e-5) but reached by the grown one (4e-5 >= 3.5e-5): the
    /// resolution is refused for the Boolean and the proto vertex keeps its position and
    /// tolerance. One 5e-5 away stays clear (4e-5 < 5e-5): the tolerance grows.
    #[test]
    fn a_placement_whose_cover_would_reach_another_definition_is_refused() {
        for (dx, refused) in [(3.5e-5, true), (5e-5, false)] {
            let k = Kernel::default();
            let geo = Geo::default();
            let mut m = manager();
            let p = Point3::new(1.0, 2.0, 3.0);
            let mk = |m: &mut ProtoTopologyManager<H>, at: Point3, a: H, b: H, gap: f64| {
                let vd = VertexDefinition::new(
                    &k,
                    &geo,
                    &region_pc(a),
                    &region_pc(b),
                    at,
                    1e-5,
                    gap,
                    None,
                )
                .unwrap();
                m.insert_vertex_definition(vd).unwrap()
            };
            let far = p + Vec3::new(3e-5, 0.0, 0.0);
            let a = mk(&mut m, far, R0, R1, 2e-6);
            let b = mk(&mut m, p, R0, R1, 1e-6);
            let c = mk(&mut m, p, R0, L0, 1e-6);
            let pv = m.new_proto_vertex(p, 1e-5).unwrap();
            m.add_proto_vertex(pv);
            for vd in [a, b, c] {
                m.add_vertex_definition(pv, vd).unwrap();
            }
            let (pv2, other) =
                another_vertex_at(&k, &mut m, &geo, p - Vec3::new(dx, 0.0, 0.0), 1e-5);

            let result = m.resolve_proto_vertex(&k, &geo, pv);
            let refusal = m.take_self_loop_refusal();
            assert_eq!(m.proto_vertex(pv2).unwrap().vertex_definitions(), &[other]);
            let v = m.proto_vertex(pv).unwrap();
            assert_eq!(v.position(), p);
            if refused {
                let err = result.unwrap_err();
                assert!(err.to_string().contains("another vertex"), "{err}");
                assert!(refusal.is_some(), "kept for the Boolean");
                assert_eq!(v.raw_tolerance(), 1e-5, "not grown");
                assert!(v.absorbed_points().is_empty(), "nothing recorded");
            } else {
                result.unwrap();
                assert!(refusal.is_none(), "{dx:e}");
                assert_eq!(v.vertex_definitions(), &[b, c]);
                assert_eq!(v.raw_tolerance(), far.distance(p) * (1.0 + gamma(4)));
            }
        }
    }

    /// #18312: a distance that overflows (an exact distance above `√MAX`, about 1.34e154)
    /// still decides the growth test. A vertex 2e154 away along each of x and y (its
    /// squared distance overflows) with tolerance 1e154 is reached by a ball grown to 2e154,
    /// not by one grown to 1, and is clear of the ball before.
    #[test]
    fn a_growth_test_whose_distance_overflows_still_decides() {
        let o = Point3::new(0.0, 0.0, 0.0);
        let far = Point3::new(2e154, 2e154, 0.0);
        assert_eq!(o.distance(far), f64::INFINITY);
        assert!(grown_into(o, 1e-4, o, 2e154, far, 1e154));
        assert!(!grown_into(o, 1e-4, o, 1.0, far, 1e154));
        let nan = Point3::new(f64::NAN, 0.0, 0.0);
        assert!(!grown_into(o, 1e-4, o, 2e154, nan, 1.0));
    }

    #[test]
    fn proto_edges_create_add_combine_resolve() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let c0 = H(0, ClassObjectKind::Curve);
        let mut m = manager();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(2.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(v0);
        m.add_proto_vertex(v1);

        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(c0), false);
        let ivl = geo.curves[0].natural_interval();
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);

        let pe = m
            .create_proto_edge(&k, &mut geo, Some(v0), Some(v1), &cc, &ci1, &cc, &ci2)
            .unwrap();
        assert_eq!(m.proto_edges(), &[pe]);
        assert_eq!(m.proto_vertex(v0).unwrap().proto_edges(), &[pe]);
        assert_eq!(geo.curves.len(), 2);
        let eds = m.proto_edge(pe).unwrap().edge_definitions().to_vec();
        assert_eq!(eds.len(), 1);

        // the same interval pair matches; adding it again changes nothing
        assert_eq!(
            m.find_matching_edge_definition(&k, &geo, pe, &cc, &ci1, &ci2)
                .unwrap(),
            Some(eds[0])
        );
        m.add_edge_definition_from_intervals(&k, &mut geo, pe, &cc, &ci1, &cc, &ci2)
            .unwrap();
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 1);

        // another source pair adds a definition; resolving keeps both (not connected)
        let mut ci3 = ci2;
        ci3.mid = region_pc(L0);
        m.add_edge_definition_from_intervals(&k, &mut geo, pe, &cc, &ci1, &cc, &ci3)
            .unwrap();
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 2);
        assert!(m.resolve_proto_edge(&k, &mut geo, pe).unwrap().is_empty());

        // a second proto edge between the same vertices is found and combined
        let pe2 = m
            .create_proto_edge(&k, &mut geo, Some(v1), Some(v0), &cc, &ci1, &cc, &ci2)
            .unwrap();
        let (found, identical) = m
            .find_proto_edge(
                &k,
                &geo,
                Some(v0),
                Some(v1),
                &ci1.mid,
                &ci2.mid,
                Some(c0),
                &ivl,
            )
            .unwrap();
        assert_eq!(found, Some(pe));
        assert!(identical);
        // the other proto edge's coincident proto face moves to pe
        let pf = m.new_proto_face(None, None, &[]).unwrap();
        m.add_proto_face(pf);
        m.relate_coincident_pf(pe2, pf).unwrap();
        m.combine_proto_edge(&k, &mut geo, pe, pe2).unwrap();
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 3);
        assert_eq!(m.proto_face(pf).unwrap().coinc_proto_edges(), &[pe]);
        assert_eq!(m.proto_edge(pe).unwrap().coinc_proto_faces(), &[pf]);
        assert!(m.proto_edge(pe2).unwrap().coinc_proto_faces().is_empty());

        // removing the only definition of an edge deletes it
        let e2 = m.proto_edge(pe2).unwrap().edge_definitions().to_vec();
        assert!(e2.is_empty());
        let pe3 = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
        m.add_proto_edge(pe3);
        // listed at its ends, as `CreateProtoEdge` lists a proto edge: removing it unlists
        // it there, and an end that does not list it is an error (passed on, bcc6f01)
        for v in [v0, v1] {
            m.proto_vertex_mut(v).unwrap().add_proto_edge(pe3);
        }
        let last = *m.proto_edge(pe).unwrap().edge_definitions().last().unwrap();
        m.add_edge_definition(&k, &mut geo, pe3, last).unwrap();
        assert_eq!(m.edge_def(last).unwrap().proto_edge(), Some(pe3));
        m.remove_edge_definition(last, true).unwrap();
        assert!(m.proto_edge(pe3).is_none());
    }

    #[test]
    fn find_or_create_and_create_proto_vertex() {
        let k = Kernel::default();
        let geo = Geo::default();
        let mut m = manager();
        let (pv, created) = m
            .find_or_create_proto_vertex(&k, Point3::new(1.0, 0.0, 0.0))
            .unwrap();
        assert!(created);
        assert_eq!(m.proto_vertices(), &[pv]);
        // the same position finds the existing proto vertex
        assert_eq!(
            m.find_or_create_proto_vertex(&k, Point3::new(1.0, 0.0, 0.0))
                .unwrap(),
            (pv, false)
        );
        assert_eq!(m.proto_vertices(), &[pv]);

        // curves cannot be imprinted
        let mut pc1 = PointClassification::new(1e-5);
        pc1.set_class_object(PointClassType::Curve, Some(H(0, ClassObjectKind::Curve)));
        let mut pc2 = region_pc(R0);
        assert_eq!(
            m.create_proto_vertex(&k, &geo, &mut pc1, &mut pc2).unwrap(),
            None
        );
        // regions have no object point: undefined upstream; `sm_FindPositionFromPCs`'s
        // status, passed on (bcc6f01), names it (main refused with an internal
        // "no position found")
        let mut pc1 = region_pc(R1);
        let e = m
            .create_proto_vertex(&k, &geo, &mut pc1, &mut pc2)
            .unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::ClassificationParametersUnset),
            "{e}"
        );
    }

    #[test]
    fn update_edges_moves_definitions_to_the_new_edge() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let ivl = geo.curves[0].natural_interval();
        let (a, b) = (ivl.min(), ivl.max());
        let mid = ivl.mid();
        let e_old = H(20, ClassObjectKind::Edge);
        let e_new = H(21, ClassObjectKind::Edge);
        geo.edge_ivl
            .push((20, Extent1d::from_min_max(a, mid), 1e-6, 0));
        geo.edge_ivl
            .push((21, Extent1d::from_min_max(mid, b), 1e-6, 0));

        let mut m = manager();
        let mut pc = PointClassification::new(1e-5);
        pc.set_class_object(PointClassType::Edge, Some(e_old));
        pc.set_t_param(ivl.evaluate(0.75), false);
        let calling = m
            .insert_vertex_definition(
                VertexDefinition::new(
                    &k,
                    &geo,
                    &region_pc(R0),
                    &region_pc(R1),
                    Point3::new(1.0, 0.0, 0.0),
                    1e-5,
                    1e-6,
                    None,
                )
                .unwrap(),
            )
            .unwrap();
        let moved = m
            .insert_vertex_definition(
                VertexDefinition::new(
                    &k,
                    &geo,
                    &pc,
                    &region_pc(R1),
                    Point3::new(1.5, 0.0, 0.0),
                    1e-5,
                    1e-6,
                    None,
                )
                .unwrap(),
            )
            .unwrap();
        let pv = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(pv);
        m.add_vertex_definition(pv, calling).unwrap();
        m.add_vertex_definition(pv, moved).unwrap();

        // nothing to do without a split
        m.update_edges(&k, &mut geo, 1, Some(e_old), &[e_old], Some(calling))
            .unwrap();
        let e = m
            .update_edges(&k, &mut geo, 1, Some(e_old), &[e_new, e_new], Some(calling))
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e}");
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::OldEdgeNotAmongSplit)
        );
        m.update_edges(&k, &mut geo, 1, Some(e_old), &[e_old, e_new], Some(calling))
            .unwrap();
        assert_eq!(m.vertex_def(moved).unwrap().src_topo(1), Some(e_new));
    }

    #[test]
    fn edge_definition_split_starts_unowned() {
        // tangency-labs/solidcore#518: SmEdgeDefinition::Split's new EdgeDefinition
        // starts unowned, so adding it to the upper proto edge does not fail attempting
        // to remove it from the original proto edge.
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let c0 = H(0, ClassObjectKind::Curve);
        let mut m = manager();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(2.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(v0);
        m.add_proto_vertex(v1);

        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(c0), false);
        let ivl = geo.curves[0].natural_interval();
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);

        let pe = m
            .create_proto_edge(&k, &mut geo, Some(v0), Some(v1), &cc, &ci1, &cc, &ci2)
            .unwrap();
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 1);

        // Split the proto edge at its midpoint parameter
        let (new_pv, new_pe) = m.proto_edge_split(&k, &mut geo, pe, ivl.mid()).unwrap();
        let new_pe = new_pe.expect("proto edge was split");
        assert!(new_pv.is_some());

        // The lower proto edge retains its edge definition, and the upper proto edge
        // receives the new split edge definition without error.
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 1);
        assert_eq!(m.proto_edge(new_pe).unwrap().num_edge_definitions(), 1);
    }

    /// A split point that classifies on neither B-rep gets no vertex definition: the
    /// classification's failure (upstream ignores it; the port passes it on, as the fork
    /// does) is the split's error, and the definition keeps its curve.
    #[test]
    fn edge_definition_split_without_a_definition_names_its_cause() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let mut m = manager();
        let mut pv = |x: f64| {
            let v = m.new_proto_vertex(Point3::new(x, 0.0, 0.0), 1e-5).unwrap();
            m.add_proto_vertex(v);
            v
        };
        let (v0, v_mid, v1) = (pv(0.0), pv(1.0), pv(2.0));
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        let ivl = geo.curves[0].natural_interval();
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);
        let pe = m
            .create_proto_edge(&k, &mut geo, Some(v0), Some(v1), &cc, &ci1, &cc, &ci2)
            .unwrap();
        let ed = m.proto_edge(pe).unwrap().edge_definitions()[0];
        let before = m.edge_def(ed).unwrap().clone();

        geo.classify_fails = true;
        let e = m
            .edge_definition_split(&k, &mut geo, ed, ivl.mid(), Some(v_mid), None)
            .unwrap_err();
        // the classification's own error (main read the unclassified point and refused
        // with `SplitDefinitionNotAdded`, caused by `ClassificationOffTopology`)
        assert_eq!(e.operation(), "classify", "{e}");
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e}");
        assert!(!e.is_defect(), "{e}");
        assert_eq!(m.edge_def(ed).unwrap(), &before);
        assert!(m
            .proto_vertex(v_mid)
            .unwrap()
            .vertex_definitions()
            .is_empty());
    }

    /// `SmEdgeDefinition::Split` hangs the new upper definition on the upper proto edge
    /// (`AddEdgeDefinition`), which reparameterizes it when that edge's interval is not the
    /// definition's. Upstream's new definition still held the lower one's whole curve
    /// then, untrimmed: the whole line was mapped onto the upper proto edge, so the upper
    /// definition ran from x = 0, not from the split point (and where the lower
    /// definition's curve was the one moved, its trim missed it: `SM_ERR`). Each
    /// definition has its own curve, trimmed before it is added: x = 0 to 0.5 below the
    /// split, 0.5 to 2 above it.
    #[test]
    fn edge_definition_split_moves_only_its_own_curve() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        geo.curves.push(line([0.5, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let mut m = manager();
        let mut pv = |x: f64| {
            let v = m.new_proto_vertex(Point3::new(x, 0.0, 0.0), 1e-5).unwrap();
            m.add_proto_vertex(v);
            v
        };
        let (v0, v_mid, v1) = (pv(0.0), pv(0.5), pv(2.0));
        let mut edge = |c: usize, from, to| {
            let mut cc = CurveClassification::new(&k);
            cc.set_curve(Some(H(c, ClassObjectKind::Curve)), false);
            let ivl = geo.curves[c].natural_interval();
            let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci1.mid = region_pc(R0);
            let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
            ci2.mid = region_pc(R1);
            m.create_proto_edge(&k, &mut geo, Some(from), Some(to), &cc, &ci1, &cc, &ci2)
                .unwrap()
        };
        // the whole line over [0, 1], and the upper proto edge over [0, 1] on its own
        // line from the split point: the split's upper part, [0.25, 1], is not its interval
        let lower = edge(0, v0, v1);
        let upper = edge(1, v_mid, v1);
        let ed = m.proto_edge(lower).unwrap().edge_definitions()[0];

        let split = m.edge_definition_split(&k, &mut geo, ed, 0.25, Some(v_mid), Some(upper));
        let new_ed = split.unwrap().1.expect("the definition was split");
        let ends = |ed| {
            let d = m.edge_def(ed).unwrap();
            let c = geo.curve(d.xsect_curve_3d().unwrap()).unwrap();
            let (ivl, nat) = (d.xsect_interval(), c.natural_interval());
            assert!(nat.min() <= ivl.min() + 1e-12 && ivl.max() <= nat.max() + 1e-12);
            [ivl.min(), ivl.max()].map(|t| c.evaluate_point(&k, t).unwrap().x)
        };
        let near =
            |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12;
        assert!(near(ends(ed), [0.0, 0.5]), "{:?}", ends(ed));
        // upstream mapped the whole untrimmed line onto the upper proto edge: [0, 2]
        assert!(near(ends(new_ed), [0.5, 2.0]), "{:?}", ends(new_ed));
    }

    /// WR-101: the upper split child's interval. A split goes ahead only where an edge
    /// definition splits too, and that definition gives the upper child `[dT, old_max]`;
    /// the proto edge's own upper interval is `[dT, old_max]` too (upstream's pinned
    /// `[dT, dT]` was only left on a child no definition split onto, a split now
    /// refused). With two definitions, one splitting and one refusing (too near its
    /// end for its larger tolerance), the upper child gets
    /// the one that splits and still `[dT, old_max]`; the lower child is `[old_min, dT]`
    /// and keeps both. A split at or within the tolerance of an end is refused.
    #[test]
    fn proto_edge_split_upper_interval_keeps_the_old_max() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let c0 = H(0, ClassObjectKind::Curve);
        let mut m = manager();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(2.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(v0);
        m.add_proto_vertex(v1);

        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(c0), false);
        let ivl = geo.curves[0].natural_interval();
        let (old_min, old_max) = (ivl.min(), ivl.max());
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = region_pc(R0);
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);

        let pe = m
            .create_proto_edge(&k, &mut geo, Some(v0), Some(v1), &cc, &ci1, &cc, &ci2)
            .unwrap();
        let tol = m.proto_edge(pe).unwrap().raw_tolerance();

        // the two refusal guards: at the ends and within the tolerance of them
        for at in [old_min, old_min + tol / 4.0, old_max - tol / 4.0, old_max] {
            assert!(matches!(
                m.proto_edge_split(&k, &mut geo, pe, at),
                Ok((None, None))
            ));
        }

        // Near the end, within 10*tol, the edge definition refuses to split (upstream's
        // `cbiFudge`), so the proto edge does not split either: it would leave an upper
        // child with no definitions.
        let near_end = old_max - 2.0 * tol;
        assert!(matches!(
            m.proto_edge_split(&k, &mut geo, pe, near_end),
            Ok((None, None))
        ));
        assert_eq!(m.proto_edges(), [pe]);
        let whole = m.proto_edge(pe).unwrap().xsect_interval();
        assert_eq!((whole.min(), whole.max()), (old_min, old_max));

        // A second definition, of ten times the tolerance, refuses within 1e-3 of the end.
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let c1 = H(geo.curves.len() - 1, ClassObjectKind::Curve);
        let wide = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(c1),
                ivl,
                R0,
                R1,
                10.0 * tol,
                None,
                None,
                None,
            ))
            .unwrap();
        m.add_edge_definition(&k, &mut geo, pe, wide).unwrap();

        // 2e-4 from the end the first definition splits and the wide one refuses.
        let dt = old_max - 20.0 * tol;
        let (new_pv, new_pe) = m.proto_edge_split(&k, &mut geo, pe, dt).unwrap();
        let new_pe = new_pe.expect("proto edge was split");
        assert!(new_pv.is_some());
        assert_eq!(m.proto_edge(new_pe).unwrap().num_edge_definitions(), 1);
        assert!(!m
            .proto_edge(new_pe)
            .unwrap()
            .edge_definitions()
            .contains(&wide));
        assert_eq!(m.proto_edge(pe).unwrap().num_edge_definitions(), 2);

        let lower = m.proto_edge(pe).unwrap().xsect_interval();
        assert_eq!((lower.min(), lower.max()), (old_min, dt));
        let upper = m.proto_edge(new_pe).unwrap().xsect_interval();
        assert_eq!((upper.min(), upper.max()), (dt, old_max));
    }

    /// WR-533 (the fork's tangency-labs/smlib@f11d0ac): an edge definition along the
    /// whole of an edge that is split in its middle is split there too, each part on its
    /// own piece (upstream keeps the whole definition on the old edge, its midpoint at
    /// the split point).
    #[test]
    fn update_edges_splits_a_definition_across_the_split_point() {
        let k = Kernel::default();
        let mut geo = Geo::default();
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let c0 = H(0, ClassObjectKind::Curve);
        let ivl = geo.curves[0].natural_interval();
        let (a, b, mid) = (ivl.min(), ivl.max(), ivl.mid());
        let e_old = H(20, ClassObjectKind::Edge);
        let e_new = H(21, ClassObjectKind::Edge);
        geo.edge_ivl
            .push((20, Extent1d::from_min_max(a, mid), 1e-6, 0));
        geo.edge_ivl
            .push((21, Extent1d::from_min_max(mid, b), 1e-6, 0));

        let mut m = manager();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(2.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(v0);
        m.add_proto_vertex(v1);

        // the definition along the whole curve, on the old edge in B-rep 1
        let mut cc = CurveClassification::new(&k);
        cc.set_curve(Some(c0), false);
        let mut on_edge = PointClassification::new(1e-5);
        on_edge.set_class_object(PointClassType::Edge, Some(e_old));
        on_edge.set_t_param(mid, false);
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci1.mid = on_edge;
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc));
        ci2.mid = region_pc(R1);
        let pe = m
            .create_proto_edge(&k, &mut geo, Some(v0), Some(v1), &cc, &ci1, &cc, &ci2)
            .unwrap();
        let ed = m.proto_edge(pe).unwrap().edge_definitions()[0];
        assert_eq!(m.edge_def(ed).unwrap().src_topo(1), Some(e_old));

        // the vertex definition that split the edge at (1, 0, 0)
        let calling = m
            .insert_vertex_definition(
                VertexDefinition::new(
                    &k,
                    &geo,
                    &region_pc(R0),
                    &region_pc(R1),
                    Point3::new(1.0, 0.0, 0.0),
                    1e-5,
                    1e-6,
                    None,
                )
                .unwrap(),
            )
            .unwrap();
        let pv = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(pv);
        m.add_vertex_definition(pv, calling).unwrap();

        m.update_edges(&k, &mut geo, 1, Some(e_old), &[e_old, e_new], Some(calling))
            .unwrap();
        let mut on: Vec<Option<H>> = m
            .all_edge_definitions()
            .unwrap()
            .into_iter()
            .map(|d| m.edge_def(d).unwrap().src_topo(1))
            .collect();
        on.sort_by_key(|h| h.map(|h| h.0));
        assert_eq!(on, [Some(e_old), Some(e_new)]);
    }

    /// WR-95 (fixed in v1.0.1 `3fd5b95`): `SmProtoEdge::CombineProtoEdge` walks a copy
    /// of the other proto edge's definitions list so all definitions (including odd-indexed
    /// ones) move into `pe1` and none remain on `pe2`.
    #[test]
    fn wr95_combine_proto_edge_moves_all_definitions() {
        let k = Kernel::default();
        let mut geo = Geo {
            curves: vec![
                line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            ],
            ..Geo::default()
        };
        let mut m = manager();
        let ivl = geo.curves[0].natural_interval();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let pe1 = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();
        let pe2 = m.new_proto_edge(&k, Some(v0), Some(v1), ivl).unwrap();

        let ed0 = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(H(0, ClassObjectKind::Curve)),
                ivl,
                R0,
                R1,
                1e-5,
                None,
                None,
                Some(pe2),
            ))
            .unwrap();
        let ed1 = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(H(1, ClassObjectKind::Curve)),
                ivl,
                R0,
                R1,
                1e-5,
                None,
                None,
                Some(pe2),
            ))
            .unwrap();
        let ed2 = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(H(2, ClassObjectKind::Curve)),
                ivl,
                R0,
                R1,
                1e-5,
                None,
                None,
                Some(pe2),
            ))
            .unwrap();

        m.proto_edge_mut(pe2)
            .unwrap()
            .edge_definitions_mut()
            .push(ed0);
        m.proto_edge_mut(pe2)
            .unwrap()
            .edge_definitions_mut()
            .push(ed1);
        m.proto_edge_mut(pe2)
            .unwrap()
            .edge_definitions_mut()
            .push(ed2);

        m.combine_proto_edge(&k, &mut geo, pe1, pe2).unwrap();

        assert_eq!(
            m.proto_edge(pe1).unwrap().edge_definitions(),
            &[ed0, ed1, ed2]
        );
        assert_eq!(m.proto_edge(pe2).unwrap().edge_definitions(), &[]);
    }

    /// A degree-1 B-spline over `[0, 1]` with 17 control points at uniform knots: the even
    /// ones (the points at `t = i / 8`) are `vertex`, the odd ones `vertex + bump`.
    fn zigzag(vertex: Point3, bump: Vec3) -> Curve {
        use crate::nurbs::b_spline_curve::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };
        let points: Vec<Point3> = (0..17)
            .map(|i| if i % 2 == 0 { vertex } else { vertex + bump })
            .collect();
        let knots: Vec<f64> = (0..17).map(|i| f64::from(i) / 16.0).collect();
        let mut mults = vec![1; 17];
        mults[0] = 2;
        mults[16] = 2;
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &mults,
                knots: &knots,
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        )
    }

    /// WR-619 review: a closed curve on a vertex that is back on it at every one of the nine
    /// parameters the speck test once sampled but leaves the vertex's tolerance in between is
    /// no speck: the enclosure over its control points refuses it, so it is imprinted.
    #[test]
    fn a_curve_leaving_the_vertex_between_samples_is_no_speck() {
        let k = Kernel::default();
        let vertex = Point3::new(1.0, 2.0, 3.0);
        let tol = 1e-5;
        let curve = zigzag(vertex, Vec3::new(0.0, 100.0 * tol, 0.0));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        for i in 0..9 {
            let pt = curve.evaluate_point(&k, f64::from(i) / 8.0).unwrap();
            assert!(pt.distance(vertex) <= tol, "sample {i} is on the vertex");
        }
        let between = curve.evaluate_point(&k, 1.0 / 16.0).unwrap();
        assert!(between.distance(vertex) > 50.0 * tol);
        assert_eq!(speck_on_vertex(&k, &curve, ivl, vertex, tol).unwrap(), None);
    }

    /// A speck whose control points all lie within the tolerance is proved one, and the gap
    /// it reports bounds the curve's distance from the vertex.
    #[test]
    fn a_speck_within_tolerance_is_proved() {
        let k = Kernel::default();
        let vertex = Point3::new(1.0, 2.0, 3.0);
        let tol = 1e-5;
        let curve = zigzag(vertex, Vec3::new(0.0, 0.5 * tol, 0.0));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let (gap, p0, p1) = speck_on_vertex(&k, &curve, ivl, vertex, tol)
            .unwrap()
            .unwrap();
        // the bump is 0.5 tol, give or take the rounding of `vertex + bump`
        assert!(gap >= 0.499 * tol && gap <= 0.51 * tol, "gap {gap}");
        assert!(p0.distance(vertex) <= tol && p1.distance(vertex) <= tol);
        for i in 0..=64 {
            let pt = curve.evaluate_point(&k, f64::from(i) / 64.0).unwrap();
            assert!(pt.distance(vertex) <= gap);
        }
    }

    /// #30355: a short sub-interval of a long B-spline (whose outer span control points sit
    /// millimetres away) is still proved a speck via `Curve::piece_hull_points`.
    #[test]
    fn a_speck_on_a_short_subinterval_of_a_long_bspline_is_proved() {
        use crate::nurbs::b_spline_curve::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };
        let k = Kernel::default();
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(3.0, 1.0, 0.0),
            Point3::new(6.0, -1.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
        ];
        let curve = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 3,
                control_points: &pts,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[4, 4],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let ivl = Extent1d::from_min_max(0.5 - 5e-7, 0.5 + 5e-7);
        let mid = curve.evaluate_point(&k, 0.5).unwrap();
        let tol = 1.5e-5;
        let (gap, p0, p1) = speck_on_vertex(&k, &curve, ivl, mid, tol)
            .unwrap()
            .expect("trimmed sub-curve hull must stay within tol");
        assert!(gap <= tol, "gap {gap}");
        assert!(p0.distance(mid) <= tol && p1.distance(mid) <= tol);
    }

    /// #30355: when an already-imprinted sibling on `(E1, E2_old)` split `E2_old` at `v2`
    /// into `E2_old` and `E2_new`, a late vertex definition on `(F1, E2_new)` (or `(F1, v2)`)
    /// within the combine tolerance takes the sibling's `(v1, v2)` instead of imprinting a
    /// duplicate vertex in `F1`.
    #[test]
    fn a_late_definition_on_a_split_edge_half_takes_its_imprinted_siblings_vertices() {
        let k = Kernel::default();
        let e1 = H(30, ClassObjectKind::Edge);
        let e2_old = H(31, ClassObjectKind::Edge);
        let e2_new = H(32, ClassObjectKind::Edge);
        let v1 = vertex(0);
        let v2 = vertex(1);
        let geo = Geo {
            vertex_faces: vec![(0, 20), (1, 21)],
            edge_faces: vec![(30, 20), (31, 21), (32, 21)],
            edge_verts: vec![(30, 0, 10), (31, 11, 1), (32, 1, 12)],
            ..Geo::default()
        };
        let make_pc = |obj: H| {
            let mut pc = PointClassification::new(1e-5);
            let class = match obj.1 {
                ClassObjectKind::Vertex => PointClassType::Vertex,
                ClassObjectKind::Edge => PointClassType::Edge,
                ClassObjectKind::Face => PointClassType::Face,
                _ => PointClassType::Region,
            };
            pc.set_class_object(class, Some(obj));
            pc.set_t_param(0.5, false);
            pc
        };
        for late_b2 in [e2_new, v2] {
            let mut m = manager();
            let pv = m.new_proto_vertex(P, 1e-5).unwrap();
            m.add_proto_vertex(pv);
            let p1 = make_pc(e1);
            let p2 = make_pc(e2_old);
            let mut sib_vd =
                VertexDefinition::new(&k, &geo, &p1, &p2, P, 1e-5, 1e-6, None).unwrap();
            sib_vd.set_final_vertex(1, Some(v1));
            sib_vd.set_final_vertex(2, Some(v2));
            let sib = m.insert_vertex_definition(sib_vd).unwrap();
            m.add_vertex_definition(pv, sib).unwrap();

            let q = P + Vec3::new(1e-5, 0.0, 0.0);
            let q1 = make_pc(F0);
            let q2 = make_pc(late_b2);
            let late_vd = VertexDefinition::new(&k, &geo, &q1, &q2, q, 1e-5, 1e-6, None).unwrap();
            let late = m.insert_vertex_definition(late_vd).unwrap();
            m.add_vertex_definition(pv, late).unwrap();

            assert!(
                m.combine_with_imprinted(&k, &geo, late).unwrap(),
                "late_b2={late_b2:?}"
            );
            assert_eq!(finals(&m, late), [Some(v1), Some(v2)]);
        }
    }

    #[test]
    fn imprint_vertex_definition_keeps_side2_def_index_in_sync_across_edge_split_and_errors() {
        let mut k = Kernel::default();
        let mut geo = Geo {
            entity_brep: Some(Brep::new()),
            ..Geo::default()
        };
        geo.curves.push(line([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]));
        let ivl = geo.curves[0].natural_interval();
        let (a, b) = (ivl.min(), ivl.max());
        let mid = ivl.mid();
        let e_old = H(20, ClassObjectKind::Edge);
        let e_new = H(21, ClassObjectKind::Edge);
        let v_f1 = H(40, ClassObjectKind::Vertex);
        let v_e2 = H(41, ClassObjectKind::Vertex);
        geo.edge_ivl
            .push((20, Extent1d::from_min_max(a, mid), 1e-6, 0));
        geo.edge_ivl
            .push((21, Extent1d::from_min_max(mid, b), 1e-6, 0));

        // Case 1: side 1 is a Face (so side 1 `update_edges` returns early without draining
        // `vd_pending`), side 2 is `e_old`, and a sibling `vd_sib` also sits on `e_old`.
        // Side 2's merge temporarily overwrites `vd_call.src_topo(2)` to `v_e2` and splits
        // `e_old` into `[e_old, e_new]`, causing `update_edges` to both drain `vd_pending`
        // and compact `vd_by_side.1[e_old]`. Restoring `vd_call` via `set_vertex_def_src_topo`
        // must keep `vd_call` indexed under `e_old`.
        let mut m = manager();
        let mut face_pc = PointClassification::new(1e-5);
        face_pc.set_class_object(PointClassType::Face, Some(F0));
        let mut edge_pc_call = PointClassification::new(1e-5);
        edge_pc_call.set_class_object(PointClassType::Edge, Some(e_old));
        edge_pc_call.set_t_param(mid, false);
        let mut edge_pc_sib = PointClassification::new(1e-5);
        edge_pc_sib.set_class_object(PointClassType::Edge, Some(e_old));
        edge_pc_sib.set_t_param(ivl.evaluate(0.75), false);

        let vd_call = m
            .insert_vertex_definition(
                VertexDefinition::new(
                    &k,
                    &geo,
                    &face_pc,
                    &edge_pc_call,
                    Point3::new(1.0, 0.0, 0.0),
                    1e-5,
                    1e-6,
                    None,
                )
                .unwrap(),
            )
            .unwrap();
        let vd_sib = m
            .insert_vertex_definition(
                VertexDefinition::new(
                    &k,
                    &geo,
                    &face_pc,
                    &edge_pc_sib,
                    Point3::new(1.5, 0.0, 0.0),
                    1e-5,
                    1e-6,
                    None,
                )
                .unwrap(),
            )
            .unwrap();
        let pv = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(pv);
        m.add_vertex_definition(pv, vd_call).unwrap();
        m.add_vertex_definition(pv, vd_sib).unwrap();

        // LIFO merge plan: side 2 runs second, side 1 runs first.
        geo.merge_plan.push((
            Some(v_e2),
            Ok(MergeOutputs {
                new_edges: vec![e_old, e_new],
                new_vertices: vec![v_e2],
            }),
        ));
        geo.merge_plan.push((
            Some(v_f1),
            Ok(MergeOutputs {
                new_edges: vec![],
                new_vertices: vec![v_f1],
            }),
        ));

        m.imprint_vertex_definition(&mut k, &mut geo, vd_call)
            .unwrap();
        assert_eq!(m.vertex_def(vd_call).unwrap().src_topo(2), Some(e_old));
        assert_eq!(m.vertex_def(vd_sib).unwrap().src_topo(2), Some(e_new));
        assert_eq!(
            m.vertex_defs_on_src_topo(&geo, 2, e_old).unwrap(),
            vec![vd_call]
        );
        assert_eq!(
            m.vertex_defs_on_src_topo(&geo, 2, e_new).unwrap(),
            vec![vd_sib]
        );
        assert_eq!(
            m.vertex_defs_on_src_topo(&geo, 1, F0).unwrap(),
            vec![vd_call, vd_sib]
        );

        // Case 2: if `update_edges` fails on side 2 after `merge_point_class_into_brep`
        // overwrote `vd_call.src_topo(2)` to `v_e2`, `vd_dirty` is set so subsequent index
        // queries still see the mutated `src_topo(2) == Some(v_e2)`.
        let v_err = H(42, ClassObjectKind::Vertex);
        geo.merge_plan.push((
            Some(v_err),
            Ok(MergeOutputs {
                new_edges: vec![e_new, e_new],
                new_vertices: vec![v_err],
            }),
        ));
        geo.merge_plan.push((
            Some(v_f1),
            Ok(MergeOutputs {
                new_edges: vec![],
                new_vertices: vec![v_f1],
            }),
        ));
        assert!(m
            .imprint_vertex_definition(&mut k, &mut geo, vd_call)
            .is_err());
        assert_eq!(m.vertex_def(vd_call).unwrap().src_topo(2), Some(v_err));
        assert_eq!(
            m.vertex_defs_on_src_topo(&geo, 2, v_err).unwrap(),
            vec![vd_call]
        );
        assert!(m
            .vertex_defs_on_src_topo(&geo, 2, e_old)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn update_edges_trims_lower_child_sibling_after_split_adds_calling_pv_incidence() {
        let k = Kernel::default();
        let mut geo = Geo {
            entity_brep: Some(Brep::new()),
            ..Geo::default()
        };
        geo.curves.push(line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]));
        geo.curves.push(line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]));
        let c0 = H(0, ClassObjectKind::Curve);
        let c1 = H(1, ClassObjectKind::Curve);
        let ivl = geo.curves[0].natural_interval();
        let (a, b) = (ivl.min(), ivl.max());
        let split_t = a + 0.99 * (b - a);
        let e_old = H(20, ClassObjectKind::Edge);
        let e_new = H(21, ClassObjectKind::Edge);
        geo.edge_ivl
            .push((20, Extent1d::from_min_max(a, split_t), 1e-6, 0));
        geo.edge_ivl
            .push((21, Extent1d::from_min_max(split_t, b), 1e-6, 0));

        let mut m = manager();
        let v0 = m
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 1e-5)
            .unwrap();
        let v1 = m
            .new_proto_vertex(Point3::new(1.0, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(v0);
        m.add_proto_vertex(v1);

        let mut cc0 = CurveClassification::new(&k);
        cc0.set_curve(Some(c0), false);
        let mut on_edge = PointClassification::new(1e-5);
        on_edge.set_class_object(PointClassType::Edge, Some(e_old));
        on_edge.set_t_param(0.5, false);
        let mut ci1 = CurveInterval::with_interval(&k, &ivl, Some(&cc0));
        ci1.mid = on_edge;
        let mut ci2 = CurveInterval::with_interval(&k, &ivl, Some(&cc0));
        ci2.mid = region_pc(R1);
        let pe = m
            .create_proto_edge(&k, &mut geo, Some(v0), Some(v1), &cc0, &ci1, &cc0, &ci2)
            .unwrap();

        // Add a second sibling definition on `pe` whose source is a face (not `e_old`) and
        // whose 10-tol split guard (`10 * 0.002 = 0.02 > 0.01`) keeps it on the lower child
        // `pe` when `pe` splits at `0.99`, where `pe` becomes incident to `calling_pv`.
        let sib = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(c1),
                ivl,
                F0,
                R1,
                0.002,
                None,
                None,
                None,
            ))
            .unwrap();
        m.pe_attach_edge_def(pe, sib).unwrap();

        let calling = m
            .insert_vertex_definition(
                VertexDefinition::new(
                    &k,
                    &geo,
                    &region_pc(R0),
                    &region_pc(R1),
                    Point3::new(0.99, 0.0, 0.0),
                    1e-5,
                    1e-6,
                    None,
                )
                .unwrap(),
            )
            .unwrap();
        let pv = m
            .new_proto_vertex(Point3::new(0.99, 0.0, 0.0), 1e-5)
            .unwrap();
        m.add_proto_vertex(pv);
        m.add_vertex_definition(pv, calling).unwrap();

        let initial = m
            .edge_defs_for_update_edges(&geo, 1, e_old, Some(pv))
            .unwrap();
        assert!(
            !initial.contains(&sib),
            "initial indexed candidates must omit sib before split adds calling_pv incidence"
        );

        m.update_edges(&k, &mut geo, 1, Some(e_old), &[e_old, e_new], Some(calling))
            .unwrap();

        let trimmed = m.edge_def(sib).unwrap().xsect_interval();
        assert!(
            (trimmed.max() - split_t).abs() < 1e-6,
            "lower-child sibling must be trimmed to split_t ({split_t}), got {trimmed:?}"
        );
    }

    /// solidcraft#33617: when a second grazing crossing on the same `(Edge, Edge)` /
    /// `(Edge, Face)` topology lands in an existing proto vertex at a distance whose covering
    /// tolerance reaches `Test #82`'s ceiling (`GROWTH_PAST_RATIO * wide_vertex_limit`),
    /// `add_vertex_definition_from_pcs` creates a distinct vertex definition instead of
    /// silently pinning the proto vertex to the first crossing's position, and `add_crossing`
    /// updates only the closest matching definition.
    #[test]
    fn add_vertex_definition_keeps_distinct_grazing_crossing_beyond_ceiling() {
        let mut k = Kernel::default();
        let box_brep = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-1.0, 0.0, 0.0),
            2.0,
            2.0,
            2.0,
        )
        .unwrap();
        let box_edge = box_brep
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                let Ok((Some(s), Some(t))) =
                    crate::topology::edge::start_end_vertices(&box_brep, e)
                else {
                    return false;
                };
                let (ps, pt) = (
                    box_brep.vertex(s).unwrap().point,
                    box_brep.vertex(t).unwrap().point,
                );
                ps.y.abs() < 1e-9
                    && pt.y.abs() < 1e-9
                    && ps.z.abs() < 1e-9
                    && pt.z.abs() < 1e-9
                    && (ps.x - pt.x).abs() > 1.5
            })
            .unwrap();
        let (ivl, x0, x1) = {
            let box_edge_curve = box_brep.edge(box_edge).unwrap().curve.as_ref().unwrap();
            let ivl = box_edge_curve.natural_interval();
            let p0 = box_edge_curve.evaluate_point(&k, ivl.min()).unwrap();
            let p1 = box_edge_curve.evaluate_point(&k, ivl.max()).unwrap();
            (ivl, p0.x, p1.x)
        };
        let param_for_x = |x: f64| -> f64 {
            let frac = (x - x0) / (x1 - x0);
            ivl.min() + frac * (ivl.max() - ivl.min())
        };
        let e0 = H(30, ClassObjectKind::Edge);
        let e1 = H(31, ClassObjectKind::Edge);
        let geo = Geo {
            curves: vec![line([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
            edge_ivl: vec![(e0.0, ivl, 1e-5, 0), (e1.0, ivl, 1e-5, 0)],
            brep_edge: Some((box_brep, box_edge)),
            ..Geo::default()
        };
        let mut m = manager();
        let edge_pc = |e: H, x: f64| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Edge, Some(e));
            pc.set_t_param(param_for_x(x), false);
            pc
        };

        // First crossing at x = 0.0.
        let mut pc1_a = edge_pc(e0, 0.0);
        let mut pc2_a = edge_pc(e1, 0.0);
        let pv = m
            .create_proto_vertex(&k, &geo, &mut pc1_a, &mut pc2_a)
            .unwrap()
            .unwrap();
        let d1 = m.proto_vertex(pv).unwrap().vertex_definitions()[0];

        // Within wide-vertex ratio limit (dist = 0.004 -> covering tol ~ 0.008 < 0.01): reuses d1.
        let mut pc1_near = edge_pc(e0, 0.004);
        let mut pc2_near = edge_pc(e1, 0.004);
        let (reused, created) = m
            .add_vertex_definition_from_pcs(&k, &geo, pv, &mut pc1_near, &mut pc2_near)
            .unwrap();
        assert!(!created);
        assert_eq!(reused, d1);

        // Past wide-vertex ratio limit (dist = 0.015 -> covering tol ~ 0.03 >= 0.01): creates d2.
        let mut pc1_far = edge_pc(e0, 0.015);
        let mut pc2_far = edge_pc(e1, 0.015 + 1e-7);
        let (d2, created) = m
            .add_vertex_definition_from_pcs(&k, &geo, pv, &mut pc1_far, &mut pc2_far)
            .unwrap();
        assert!(created);
        assert_ne!(d2, d1);
        assert_eq!(m.proto_vertex(pv).unwrap().vertex_definitions(), &[d1, d2]);
        assert!((m.proto_vertex(pv).unwrap().position().x - 0.0075).abs() < 1e-6);

        // A third point near d2 reuses d2, not d1.
        let mut pc1_d2 = edge_pc(e0, 0.0151);
        let mut pc2_d2 = edge_pc(e1, 0.0151);
        let (reused_d2, created_d2) = m
            .add_vertex_definition_from_pcs(&k, &geo, pv, &mut pc1_d2, &mut pc2_d2)
            .unwrap();
        assert!(!created_d2);
        assert_eq!(reused_d2, d2);

        // A point with no parameters has no position to measure: it reuses the first match.
        let unplaced = |e: H| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Edge, Some(e));
            pc
        };
        let (reused_unplaced, created_unplaced) = m
            .add_vertex_definition_from_pcs(&k, &geo, pv, &mut unplaced(e0), &mut unplaced(e1))
            .unwrap();
        assert!(!created_unplaced);
        assert_eq!(reused_unplaced, d1);

        // add_crossing arriving near d2 updates only d2 (first records the grazing sine,
        // then a steeper crossing moves d2 while leaving d1's position untouched).
        let d1_before = m.vertex_def(d1).unwrap().position();
        let pc1_graze = edge_pc(e0, 0.015);
        let pc2_graze = edge_pc(e1, 0.015 + 1e-7);
        let crv0 = H(0, ClassObjectKind::Curve);
        m.add_crossing(
            &k,
            &geo,
            pv,
            &pc1_graze,
            &pc2_graze,
            0.02,
            Some((crv0, (0.015 + 1.0) * 0.5)),
        )
        .unwrap();
        let pc1_cross = edge_pc(e0, 0.0152);
        let pc2_cross = edge_pc(e1, 0.0152);
        m.add_crossing(
            &k,
            &geo,
            pv,
            &pc1_cross,
            &pc2_cross,
            1.0,
            Some((crv0, (0.0152 + 1.0) * 0.5)),
        )
        .unwrap();
        assert_eq!(m.vertex_def(d1).unwrap().position(), d1_before);
        assert!((m.vertex_def(d2).unwrap().position().x - 0.0152).abs() < 1e-12);
    }

    /// solidcraft#35333: a proto vertex and a proto edge made with their definitions before the
    /// first split of a face, and listed after it, are looked at by the face's next split.
    #[test]
    fn definitions_listed_after_the_first_split_are_looked_at() {
        let k = Kernel::default();
        let geo = Geo {
            curves: vec![line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
            entity_brep: Some(Brep::new()),
            ..Geo::default()
        };
        let domain = |low: f64, high: f64| {
            Extent2d::from_points(Point2::new(low, low), Point2::new(high, high))
        };
        let (old, off, over) = (domain(-10.0, 10.0), domain(5.0, 6.0), domain(-1.0, 1.0));
        let mut m = manager();
        let pv = m
            .new_proto_vertex_with_pcs(&k, &geo, &face_pc(F0), &face_pc(F1), Point3::ZERO, 1e-5)
            .unwrap();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let pe = m.new_proto_edge(&k, None, None, ivl).unwrap();
        let ed = m
            .insert_edge_definition(EdgeDefinition::new(
                Some(H(0, ClassObjectKind::Curve)),
                ivl,
                F0,
                F1,
                1e-5,
                None,
                None,
                Some(pe),
            ))
            .unwrap();
        m.proto_edge_mut(pe)
            .unwrap()
            .edge_definitions_mut()
            .push(ed);
        let vds = m.proto_vertex(pv).unwrap().vertex_definitions().to_vec();
        assert_eq!(vds.len(), 1);

        let first = m.definitions_a_split_can_move(&k, &geo, 1, F0, &old, &off);
        assert_eq!(first.unwrap(), (vec![], vec![]));
        m.add_proto_vertex(pv);
        m.add_proto_edge(pe);
        let next = m.definitions_a_split_can_move(&k, &geo, 1, F0, &old, &over);
        assert_eq!(next.unwrap(), (vds, vec![ed]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
