
    use super::super::p1::proto::{EdgeDefinition, ProtoGeometry, ProtoTopology, VertexDefinition};
    use super::*;
    use crate::curve::line::Line;
    use crate::error::SM_ERR;
    use crate::geom::extent2d::Extent2d;
    use crate::intersect::point_class::PointClassType;
    use crate::math::{det, Point2, Point3};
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
        /// Optional override `(v, edges)` for `vertex_common_edges` and `other_vtx`
        /// returned by `edge_other_vertex` (for closed-loop edge tests).
        closed_loop: Option<(H, Vec<H>)>,
        /// The points `brep_point_3d_classify` was asked about: vertex `1000 + i` is at
        /// `points[i]`.
        points: Vec<Point3>,
        /// The face of each use of any edge.
        use_faces: Vec<Option<H>>,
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
                closed_loop: None,
                points: Vec::new(),
                use_faces: Vec::new(),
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
            // the vertices `brep_point_3d_classify` made, at the points it was asked about
            if let Some(&p) = vertex.0.checked_sub(1000).and_then(|i| self.points.get(i)) {
                return Some(p);
            }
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
            Ok(self.use_faces.clone())
        }
        fn edge_start_vertex(&self, _edge: H) -> Result<Option<H>> {
            Ok(Some(vtx(0)))
        }
        fn edge_other_vertex(&self, _edge: H, vertex: Option<H>) -> Result<Option<H>> {
            if self.closed_loop.is_some() {
                return Ok(vertex);
            }
            Ok(Some(if self.squeezed.is_empty() {
                vtx(1)
            } else {
                vtx(0)
            }))
        }
        fn vertex_point(&self, vertex: H) -> Result<Point3> {
            if let Some(&p) = vertex.0.checked_sub(1000).and_then(|i| self.points.get(i)) {
                return Ok(p);
            }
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
        /// Edge `10 + i` is on curve `i`, every other one on curve 0.
        fn edge_curve(&self, edge: H) -> Option<Option<H>> {
            let i = edge.0.saturating_sub(10);
            Some(Some(H(i, ClassObjectKind::Curve)))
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
            if let Some((v, ref edges)) = self.closed_loop {
                if (v1, v2) == (v, v) {
                    return Ok(edges.clone());
                }
            }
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
            point: Point3,
            tolerance: f64,
            _boundary_intersections: bool,
        ) -> Result<PointClassification<H>> {
            // a vertex of its own at each point classified (where a split puts one)
            self.points.push(point);
            let mut pc = PointClassification::new(tolerance);
            pc.set_class_object(PointClassType::Vertex, Some(vtx(999 + self.points.len())));
            Ok(pc)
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

    /// Two edges cross at 30 degrees (tangency-labs/solidcraft#32231), known along either to
    /// `1e-5 / sin 30 = 2e-5`: whichever edge's own curve ends an interval there, the region
    /// reaches that far, as where no curve does. The own curve counted as crossing its edge
    /// gave the capture distance. It still does where the curve is in a face of the other
    /// B-rep, or both edges are on it: nothing there says at what angle the edge is crossed.
    #[test]
    fn an_edge_s_own_curve_does_not_cross_it_where_it_crosses_another_edge() {
        let k = Kernel::default();
        let mut pool = Pool::new();
        let p = Point3::new(5.0, 0.0, 0.0);
        let (sin, cos) = det::sin_cos(30.0_f64.to_radians());
        let d = Vec3::new(cos, sin, 0.0);
        pool.curves
            .push(Curve::from(Line::from_points(p - d, p + d, 3)));
        let on_edge = |i: usize| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(PointClassType::Edge, Some(edg(10 + i)));
            pc.set_t_param(0.5, false);
            pc
        };
        let mut on_face = PointClassification::new(1e-5);
        on_face.set_class_object(PointClassType::Face, Some(H(60, ClassObjectKind::Face)));
        let limit = 1e-2;
        let half = |own: Option<usize>, pc1: &PointClassification<H>, pc2: &_| {
            let crossing = own.map(|i| (H(i, ClassObjectKind::Curve), 0.5));
            let region = crossing_region(
                &k,
                &pool,
                crossing,
                None,
                [Along::No; 2],
                pc1,
                pc2,
                p,
                1e-5,
                limit,
            )
            .unwrap();
            0.5 * (region.b - region.a).length()
        };
        for own in [None, Some(0), Some(1)] {
            let found = half(own, &on_edge(0), &on_edge(1));
            assert!((2e-5..2.001e-5).contains(&found), "{own:?}: {found}");
        }
        for found in [
            half(Some(0), &on_edge(0), &on_face),
            half(Some(1), &on_face, &on_edge(1)),
            half(None, &on_edge(0), &on_face),
            half(Some(0), &on_edge(0), &on_edge(0)),
        ] {
            assert!((found - limit).abs() < 1e-12, "{found}");
        }
    }

    /// A sheet's edge run along up to an edge of the other B-rep's face
    /// (tangency-labs/solidcraft#38217): the piece inside that face does not cross the edge it
    /// lies along, and the piece outside it is told apart. A piece outside that ends on no
    /// edge, one whose middle is on another edge, and one along an edge between two faces are
    /// not known to run along it.
    #[test]
    fn a_run_along_a_sheet_s_edge_is_told_apart_inside_and_outside_the_other_face() {
        let pc = |class: PointClassType, o: Option<H>| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(class, o);
            pc
        };
        let (sheet, next) = (H(60, ClassObjectKind::Face), H(61, ClassObjectKind::Face));
        let (own, other) = (
            pc(PointClassType::Edge, Some(edg(10))),
            pc(PointClassType::Edge, Some(edg(11))),
        );
        let inside = pc(PointClassType::Face, Some(next));
        let outside = pc(PointClassType::Unknown, None);
        let mut pool = Pool::new();
        pool.use_faces = vec![Some(sheet); 2];
        for (mid, other_end, other_mid, along) in [
            (&own, &other, &inside, Along::Edge),
            (&own, &other, &outside, Along::Outside),
            (&own, &inside, &outside, Along::No),
            (&own, &other, &other, Along::No),
            (&other, &other, &outside, Along::No),
        ] {
            assert_eq!(
                runs_along_seam(&pool, &own, mid, other_end, other_mid).unwrap(),
                along,
                "{mid:?} {other_end:?} {other_mid:?}"
            );
        }
        pool.use_faces = vec![Some(sheet), Some(next)];
        assert_eq!(
            runs_along_seam(&pool, &own, &own, &other, &outside).unwrap(),
            Along::No
        );
    }

    /// The end of a run along a line outside the other sheet, whose edge is a circle of radius
    /// `r` = 0.08 that the line cuts a cap of depth `d` off (tangency-labs/solidcraft#38217). The
    /// two cross at the angle `acos(1 - d / r)`, twice, `2 h` apart, `h = sqrt(2 r d - d^2)`.
    ///
    /// At `d = r` they cross squarely, known to the tolerance 1e-5: a copy of the line, whose
    /// piece outside counted as crossing the line itself, gave the capture distance.
    ///
    /// At `d` = 1.8e-5 the tangents prove no reach: the circle turns parallel to the line before
    /// it is twice the tolerance off it. The line's own curve is told from its copy: by the chords
    /// the crossing is known short of `h`, so the two crossings are two points, as where the run
    /// is not known to lie along the line (tangency-labs/solidcraft#32231). The copy has the
    /// tangents alone and keeps the capture distance, along the line.
    #[test]
    fn a_run_outside_the_other_sheet_ends_where_its_edge_crosses_the_other_edge() {
        let k = Kernel::default();
        let (r, tol, limit) = (0.08_f64, 1e-5_f64, 5e-3_f64);
        // half the region's length and its direction, for the run on curve `run`
        let region = |d: f64, run: usize, along: Along| {
            let h = (2.0 * r * d - d * d).sqrt();
            let line = || {
                Curve::from(Line::from_points(
                    Point3::new(-0.17, r - d, 0.0),
                    Point3::new(0.17, r - d, 0.0),
                    3,
                ))
            };
            let circle = crate::curve::ellipse::Ellipse::new(
                &k,
                Point3::new(0.0, 0.0, 0.0),
                // (its seam off both crossings)
                Vec3::new(0.6, 0.8, 0.0),
                Vec3::new(-0.8, 0.6, 0.0),
                Extent1d::from_min_max(0.0, 360.0),
                r,
                r,
                &crate::curve::ellipse::EllipseOptions::default(),
            )
            .unwrap();
            let mut pool = Pool::new();
            // (edge 10 on the line, edge 11 on the circle, and the line's copy)
            pool.curves = vec![line(), Curve::from(circle), line()];
            let p = Point3::new(-h, r - d, 0.0);
            let on = |i: usize| {
                let ivl = pool.curves[i].natural_interval();
                let t = pool.curves[i]
                    .drop_point(&k, &ivl, p, None, 1e-9, None, SolverOperation::Minimize)
                    .unwrap()
                    .parameter;
                let mut pc = PointClassification::new(tol);
                pc.set_class_object(PointClassType::Edge, Some(edg(10 + i)));
                pc.set_t_param(t, false);
                pc
            };
            let (pc1, pc2) = (on(0), on(1));
            let crossing = Some((H(run, ClassObjectKind::Curve), pc1.t_param()));
            let along = [along, Along::No];
            let c = crossing_region(&k, &pool, crossing, None, along, &pc1, &pc2, p, tol, limit)
                .unwrap();
            let half = (c.b - c.a) * 0.5;
            (half.length(), half / half.length())
        };
        let (own, copy) = (0, 2);
        for run in [own, copy] {
            let (reach, _) = region(r, run, Along::Outside);
            assert!((tol..1.1 * tol).contains(&reach), "{run}: {reach}");
        }
        let d = 1.8e-5;
        let h = (2.0 * r * d - d * d).sqrt();
        let (reach, dir) = region(d, own, Along::Outside);
        assert!((tol..h - tol).contains(&reach), "{reach} against {h}");
        assert_eq!((reach, dir), region(d, own, Along::No));
        let (reach, dir) = region(d, copy, Along::Outside);
        assert!((reach - limit).abs() < 1e-12, "{reach}");
        assert!(dir.cross(Vec3::X).length() < 1e-12, "{dir:?}");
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

    #[test]
    fn glue_closed_loop_edge_on_one_brep_keeps_second_vd_and_vertex_mate() {
        struct VertexMate(Option<(H, H)>);
        impl Mates<H> for VertexMate {
            fn other_mate(&self, brep_entity: H) -> Option<H> {
                let (a, b) = self.0?;
                if brep_entity == a {
                    Some(b)
                } else if brep_entity == b {
                    Some(a)
                } else {
                    None
                }
            }
            fn remove_relationship(&mut self, brep_entity: H, other_entity: H) -> Result<()> {
                if self.other_mate(brep_entity) == Some(other_entity) {
                    self.0 = None;
                    Ok(())
                } else {
                    Err(SolidError::topology(
                        "test::remove_relationship",
                        TopologyFailure::NotAMatedPair,
                    ))
                }
            }
        }

        let mut k = Kernel::default();
        let mut pool = Pool::with_length(1e-6);
        pool.closed_loop = Some((vtx(0), vec![edg(0)]));
        let b = H(100, ClassObjectKind::Other);
        let e = Brep::new();
        let mut m = ProtoTopologyManager::new(&k, (b, &e), (b, &e), b, 1e-5, 1e-3, -1.0).unwrap();
        let p = Point3::new(0.0, 0.0, 0.0);
        let pv = m.new_proto_vertex(p, 1e-5).unwrap();
        m.add_proto_vertex(pv);
        let r = H(50, ClassObjectKind::Region);
        for (v1, v2) in [(vtx(0), vtx(2)), (vtx(0), vtx(3))] {
            let mut vd =
                VertexDefinition::new(&k, &pool, &region_pc(r), &region_pc(r), p, 1e-5, 1e-6, None)
                    .unwrap();
            vd.set_final_vertex(1, Some(v1));
            vd.set_final_vertex(2, Some(v2));
            let id = m.insert_vertex_definition(vd).unwrap();
            m.add_vertex_definition(pv, id).unwrap();
        }
        let mut mates = VertexMate(Some((vtx(0), vtx(2))));
        m.glue_coincident_brep_vertices(&mut k, &mut pool, &mut mates)
            .unwrap();
        assert_eq!(pool.deleted, vec![edg(0)]);
        assert!(pool.squeezed.is_empty());
        assert!(pool.glued.is_empty());
        assert_eq!(
            m.proto_vertex(pv).unwrap().vertex_definitions().len(),
            2,
            "vd2 must survive while B-rep 2 vertices remain distinct"
        );
        assert_eq!(
            mates.0,
            Some((vtx(0), vtx(2))),
            "mate of surviving vertex vtx(0) must remain intact"
        );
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

    /// A polyline that crosses a line at `x = 2`, then runs along it from `x = 5` to `x = 7`
    /// and leaves it. The crossing is the first solution: it splits the line, which keeps
    /// `0..2` and hands `2..10` to a new proto edge, and the polyline likewise. The overlap
    /// is the next solution, past both splits. It is split out of and combined with the
    /// pieces that hold it: one proto edge from `x = 5` to `x = 7` carrying both definitions.
    /// Taken against the shortened edges, the overlap lay past their ends and the pair was
    /// refused ("two proto edges overlap along less than their definitions can split"), and
    /// a point past a split was left unsplit.
    #[test]
    fn solutions_past_a_split_go_to_the_piece_that_holds_them() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let k = Kernel::default();
        let mut pool = Pool::new();
        let corners = [
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(7.0, 0.0, 0.0),
            Vec3::new(8.0, 1.0, 0.0),
        ];
        let mut legs: Vec<BSplineCurve> = corners
            .windows(2)
            .map(|w| BSplineCurve::create_line_segment(3, w[0], w[1]).unwrap())
            .collect();
        pool.curves.push(Curve::from(
            BSplineCurve::create_by_joining(&mut legs, None).unwrap(),
        ));
        let (b1, b2) = (
            H(100, ClassObjectKind::Other),
            H(101, ClassObjectKind::Other),
        );
        let (e1, e2) = (Brep::new(), Brep::new());
        let mut m =
            ProtoTopologyManager::new(&k, (b1, &e1), (b2, &e2), b1, 1e-5, 1e-3, -1.0).unwrap();
        let mut edge = |m: &mut ProtoTopologyManager<H>, ci: usize, from: Vec3, to: Vec3| {
            let ivl = pool.curves[ci].natural_interval();
            let s = m.new_proto_vertex(from, 1e-5).unwrap();
            let t = m.new_proto_vertex(to, 1e-5).unwrap();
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
            pe
        };
        let line = edge(
            &mut m,
            0,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
        );
        let poly = edge(&mut m, 1, corners[0], corners[4]);

        m.split_intersecting_proto_edges(&k, &mut pool, line, poly)
            .unwrap();

        let ends = |m: &ProtoTopologyManager<H>, pe: ProtoEdgeId| {
            let p = m.proto_edge(pe).unwrap();
            let at = |v: Option<ProtoVertexId>| m.proto_vertex(v.unwrap()).unwrap().position();
            (at(p.start_proto_vertex()), at(p.end_proto_vertex()))
        };
        let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-6;
        // the line is cut at the crossing and at both ends of the overlap
        let mut cuts: Vec<f64> = m
            .proto_edges()
            .iter()
            .flat_map(|&pe| {
                let (s, t) = ends(&m, pe);
                [s, t]
            })
            .filter(|p| p.y.abs() < 1e-9)
            .map(|p| p.x)
            .collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        assert_eq!(cuts.len(), 5, "{cuts:?}");
        for (x, want) in cuts.iter().zip([0.0, 2.0, 5.0, 7.0, 10.0]) {
            assert!((x - want).abs() < 1e-6, "{cuts:?}");
        }
        // one proto edge stands for the overlap, carrying both curves' definitions
        let overlap: Vec<ProtoEdgeId> = m
            .proto_edges()
            .iter()
            .copied()
            .filter(|&pe| {
                let (s, t) = ends(&m, pe);
                (near(s, corners[2]) && near(t, corners[3]))
                    || (near(s, corners[3]) && near(t, corners[2]))
            })
            .collect();
        assert_eq!(overlap.len(), 1, "{:?}", m.proto_edges());
        assert_eq!(
            m.proto_edge(overlap[0]).unwrap().edge_definitions().len(),
            2
        );
    }

    /// A polyline that crosses a line twice, at `x = 2` and at `x = 4` (a zigzag from
    /// (1, -1) up through (3, 1) and down to (5, -1)). The first crossing splits both edges,
    /// each keeping the piece before it and handing the rest to a new proto edge; the second
    /// lies past that split, on the new pieces. It is split there too: the line is cut at
    /// 0, 2, 4 and 10, each crossing is an end of two pieces of the line and two of the
    /// polyline, and there are six pieces. Taken against the shortened edges, the second crossing lay past their
    /// ends and was left unsplit, so neither edge had an end at `x = 4`.
    #[test]
    fn a_second_crossing_past_a_split_splits_both_edges() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let k = Kernel::default();
        let mut pool = Pool::new();
        let corners = [
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::new(5.0, -1.0, 0.0),
        ];
        let mut legs: Vec<BSplineCurve> = corners
            .windows(2)
            .map(|w| BSplineCurve::create_line_segment(3, w[0], w[1]).unwrap())
            .collect();
        pool.curves.push(Curve::from(
            BSplineCurve::create_by_joining(&mut legs, None).unwrap(),
        ));
        let (b1, b2) = (
            H(100, ClassObjectKind::Other),
            H(101, ClassObjectKind::Other),
        );
        let (e1, e2) = (Brep::new(), Brep::new());
        let mut m =
            ProtoTopologyManager::new(&k, (b1, &e1), (b2, &e2), b1, 1e-5, 1e-3, -1.0).unwrap();
        let mut edge = |m: &mut ProtoTopologyManager<H>, ci: usize, from: Vec3, to: Vec3| {
            let ivl = pool.curves[ci].natural_interval();
            let s = m.new_proto_vertex(from, 1e-5).unwrap();
            let t = m.new_proto_vertex(to, 1e-5).unwrap();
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
            pe
        };
        let line = edge(
            &mut m,
            0,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
        );
        let poly = edge(&mut m, 1, corners[0], corners[2]);

        m.split_intersecting_proto_edges(&k, &mut pool, line, poly)
            .unwrap();

        let ends = |m: &ProtoTopologyManager<H>, pe: ProtoEdgeId| {
            let p = m.proto_edge(pe).unwrap();
            let at = |v: Option<ProtoVertexId>| m.proto_vertex(v.unwrap()).unwrap().position();
            (at(p.start_proto_vertex()), at(p.end_proto_vertex()))
        };
        // the pieces whose two ends lie on the x axis: the line's, and the polyline's middle
        let mut cuts: Vec<f64> = m
            .proto_edges()
            .iter()
            .map(|&pe| ends(&m, pe))
            .filter(|(s, t)| s.y.abs() < 1e-9 && t.y.abs() < 1e-9)
            .flat_map(|(s, t)| [s.x, t.x])
            .collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        assert_eq!(cuts.len(), 4, "{cuts:?}");
        for (x, want) in cuts.iter().zip([0.0, 2.0, 4.0, 10.0]) {
            assert!((x - want).abs() < 1e-6, "{cuts:?}");
        }
        // each crossing is an end of four pieces, two of the line and two of the polyline
        // (the polyline's middle piece runs from one crossing to the other)
        for x in [2.0, 4.0] {
            let at = Vec3::new(x, 0.0, 0.0);
            let ends_there: usize = m
                .proto_edges()
                .iter()
                .map(|&pe| {
                    let (s, t) = ends(&m, pe);
                    usize::from(s.distance(at) < 1e-6) + usize::from(t.distance(at) < 1e-6)
                })
                .sum();
            assert_eq!(ends_there, 4, "x = {x}: {:?}", m.proto_edges());
        }
        assert_eq!(m.proto_edges().len(), 6, "{:?}", m.proto_edges());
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
