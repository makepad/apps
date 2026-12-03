
    use super::*;
    use crate::geom::{attribute::TagData, context::MarkType, extent3d::Extent3d};
    use crate::kernel::Kernel;
    use crate::sweep::topology_sweep::access::{SweepMergeId, SweepScene};
    use crate::sweep::trans_sweep_geometry::TranslationalSweepGeometry;
    use crate::topology::{Brep, BrepId, EdgeId, FaceId, Region, RegionId, ShellId};

    /// A caller can record, through the public `set_same`, a same-dimension image of
    /// another kind than its original; updating the targets refuses it as the caller's
    /// input (`SweepImageOfOtherKind`, status `SM_ERR`), not as a kernel defect.
    #[test]
    fn a_recorded_image_of_another_kind_is_refused_as_input() {
        use crate::error::sweep::{SweepFailure, SweptKind};
        use crate::error::{ErrorKind, SM_ERR};
        use crate::topology::VertexId;
        let b = BrepId::from_index(0);
        let v0 = VertexId::from_index(0);
        let e0 = EdgeId::from_index(0);
        let mut sweep = TopologySweep::default();
        sweep.set_same(Some(E::Vertex(b, v0)), Some(E::Edge(b, e0)));
        let mut targets = SweepTargets {
            vertices_same: Some(vec![Some((b, v0))]),
            ..SweepTargets::default()
        };
        let err = targets.update(&sweep).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidInput, "{err}");
        assert_eq!(err.upstream_status(), Some(SM_ERR));
        assert_eq!(
            err.sweep_failure(),
            Some(&SweepFailure::SweepImageOfOtherKind {
                image: crate::error::EntityRef::Edge(e0),
                expected: SweptKind::Vertex,
                found: SweptKind::Edge,
            })
        );
        // the same record read by a sweep routine's image lookup
        let err = mapped_vertex(sweep.get_to_same(Some(E::Vertex(b, v0)))).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidInput, "{err}");
        assert_eq!(err.upstream_status(), Some(SM_ERR));
    }

    #[derive(Default)]
    struct Access {
        records: crate::topology::topology::NotifyRecords,
        attributes: crate::geom::attribute::AttributeStore,
        kernel: Kernel,
        breps: Vec<Brep>,
        deleted: Vec<BrepId>,
        deleted_merges: usize,
        marked: bool,
        collect_marks: bool,
        mutable_calls: usize,
        fail_mutable_call: Option<usize>,
        complete_whole: bool,
        wire_queries: usize,
        merge_source: Option<BrepId>,
        silhouette_calls: usize,
    }
    impl Access {
        fn new() -> Self {
            let mut access = Self::default();
            access.new_brep(BrepId::from_index(0)).unwrap();
            access
        }
    }
    fn service_object(
        brep: BrepId,
        entity: crate::error::EntityRef,
    ) -> crate::geom::object::ObjectRef {
        use crate::error::EntityRef as R;
        use crate::geom::assert_array::labels;
        let (type_code, index) = match entity {
            R::Brep(id) => (labels::BREP_TYPE, id.index()),
            R::Region(id) => (labels::REGION_TYPE, id.index()),
            R::Shell(id) => (labels::SHELL_TYPE, id.index()),
            R::Face(id) => (labels::FACE_TYPE, id.index()),
            R::Loop(id) => (labels::LOOP_TYPE, id.index()),
            R::Edge(id) => (labels::EDGE_TYPE, id.index()),
            R::Vertex(id) => (labels::VERTEX_TYPE, id.index()),
            R::Faceuse(id) => (labels::FACEUSE_TYPE, id.index()),
            R::Loopuse(id) => (labels::LOOPUSE_TYPE, id.index()),
            R::Edgeuse(id) => (labels::EDGEUSE_TYPE, id.index()),
            R::Vertexuse(id) => (labels::VERTEXUSE_TYPE, id.index()),
        };
        crate::geom::object::ObjectRef {
            type_code,
            key: crate::geom::attribute::ObjectKey(
                1_000_000
                    + u64::from(brep.index()) * 100_000
                    + (type_code as u64) * 1000
                    + u64::from(index),
            ),
        }
    }
    impl SweepAccess for Access {
        fn brep(&self, id: BrepId) -> Result<&Brep> {
            self.breps
                .get(id.index() as usize)
                .ok_or(SolidError::sm_err(OP))
        }
        fn brep_mut(&mut self, id: BrepId) -> Result<&mut Brep> {
            self.breps
                .get_mut(id.index() as usize)
                .ok_or(SolidError::sm_err(OP))
        }
        fn kernel(&self, _: BrepId) -> Result<&Kernel> {
            Ok(&self.kernel)
        }
        fn kernel_mut(&mut self, _: BrepId) -> Result<&mut Kernel> {
            self.mutable_calls += 1;
            if Some(self.mutable_calls) == self.fail_mutable_call {
                return Err(SolidError::sm_err(OP));
            }
            Ok(&mut self.kernel)
        }
        fn with_brep_mut<T>(
            &mut self,
            id: BrepId,
            body: impl FnOnce(
                &mut Kernel,
                &mut Brep,
                &dyn Fn(FaceId) -> crate::geom::object::ObjectRef,
                &mut edge::NotifyEnv<'_>,
            ) -> Result<T>,
        ) -> Result<T> {
            let brep = self
                .breps
                .get_mut(id.index() as usize)
                .ok_or_else(|| SolidError::null_pointer("sweep test model"))?;
            let face_objects =
                |face: FaceId| service_object(id, crate::error::EntityRef::Face(face));
            let key_of = |entity| service_object(id, entity);
            let mut env = edge::NotifyEnv {
                records: &mut self.records,
                attributes: &mut self.attributes,
                context: None,
                key_of: &key_of,
            };
            body(&mut self.kernel, brep, &face_objects, &mut env)
        }
        fn with_breps_mut<T>(
            &mut self,
            source: BrepId,
            destination: BrepId,
            body: impl FnOnce(
                &mut Kernel,
                &mut Brep,
                &mut Brep,
                &dyn Fn(crate::EntityRef) -> crate::geom::object::ObjectRef,
                &dyn Fn(FaceId) -> crate::geom::object::ObjectRef,
                Option<&mut crate::geom::context::Context>,
                &mut edge::NotifyEnv<'_>,
            ) -> Result<T>,
        ) -> Result<T> {
            let si = source.index() as usize;
            let di = destination.index() as usize;
            if si == di {
                return Err(SolidError::invalid_input(
                    "sweep test model",
                    "aliased B-reps",
                ));
            }
            let (left, right) = self
                .breps
                .split_at_mut_checked(si.max(di))
                .ok_or_else(|| SolidError::null_pointer("sweep test model"))?;
            let (src, dst) = if si < di {
                (left.get_mut(si), right.first_mut())
            } else {
                (right.first_mut(), left.get_mut(di))
            };
            let src = src.ok_or_else(|| SolidError::null_pointer("sweep test model"))?;
            let dst = dst.ok_or_else(|| SolidError::null_pointer("sweep test model"))?;
            let face_objects =
                |face: FaceId| service_object(destination, crate::error::EntityRef::Face(face));
            let key_of = |entity| service_object(destination, entity);
            let mut env = edge::NotifyEnv {
                records: &mut self.records,
                attributes: &mut self.attributes,
                context: None,
                key_of: &key_of,
            };
            body(
                &mut self.kernel,
                src,
                dst,
                &|e| service_object(source, e),
                &face_objects,
                None,
                &mut env,
            )
        }
        fn with_brep_notifications<T>(
            &mut self,
            id: BrepId,
            body: impl FnOnce(&mut Brep, &mut edge::NotifyEnv<'_>) -> Result<T>,
        ) -> Result<T> {
            let brep = self
                .breps
                .get_mut(id.index() as usize)
                .ok_or_else(|| SolidError::null_pointer("sweep test model"))?;
            let key_of = |entity| service_object(id, entity);
            let mut env = edge::NotifyEnv {
                records: &mut self.records,
                attributes: &mut self.attributes,
                context: Some(&mut self.kernel.context),
                key_of: &key_of,
            };
            body(brep, &mut env)
        }
        fn retain_hcr(&mut self, _: BrepId, _: crate::blend::hcr::Hcr) -> Result<BrepId> {
            Err(SolidError::invalid_input(
                "sweep test model",
                "fixture has no retained HCR service",
            ))
        }
        fn hcr_session(&self, _: BrepId) -> Result<&crate::blend::hcr::Hcr> {
            Err(SolidError::invalid_input(
                "sweep test model",
                "fixture has no retained HCR service",
            ))
        }
        fn new_brep(&mut self, _: BrepId) -> Result<BrepId> {
            let id = BrepId::from_index(self.breps.len() as u32);
            let mut brep = Brep::new();
            let region = brep.add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })?;
            brep.set_infinite_region(Some(region));
            self.breps.push(brep);
            Ok(id)
        }
        fn delete_brep(&mut self, id: BrepId) {
            self.deleted.push(id);
        }
        fn tag(&self, _: E) -> Result<Option<TagData>> {
            Ok(None)
        }
        fn add_tag(&mut self, _: E, _: TagData) -> Result<()> {
            Ok(())
        }
        fn curve_tag(&self, _: EdgeRef) -> Result<Option<TagData>> {
            Ok(None)
        }
        fn set_editing(&mut self, _: BrepId, _: bool) -> Result<bool> {
            Ok(false)
        }
        fn delete_merge(&mut self, _: SweepMergeId) {
            self.deleted_merges += 1;
        }
        fn new_merge(
            &mut self,
            _: BrepId,
            _: BrepId,
            source: BrepId,
            _: f64,
            _: f64,
        ) -> Result<SweepMergeId> {
            self.merge_source = Some(source);
            Ok(SweepMergeId(0))
        }
        fn merge_operands(&self, _: SweepMergeId) -> Result<(BrepId, BrepId)> {
            Err(SolidError::invalid_input(
                OP,
                "fixture has no retained merge",
            ))
        }
        fn merge_relations(
            &mut self,
            _: SweepMergeId,
        ) -> Result<&mut crate::boolean::topology_intersector::p1::Relations> {
            Err(SolidError::invalid_input(
                OP,
                "fixture has no retained merge",
            ))
        }
        fn piecewise_merge(&mut self, _: SweepMergeId, _: bool, _: bool) -> Result<BrepId> {
            Err(SolidError::invalid_input(
                OP,
                "fixture has no piecewise service",
            ))
        }
        fn lock_mark(&mut self, _: BrepId, _: i32) -> Result<MarkType> {
            Ok(MarkType::Mark)
        }
        fn unlock_mark(&mut self, _: BrepId, _: MarkType) -> Result<()> {
            Ok(())
        }
        fn is_marked(&self, _: E, _: MarkType) -> Result<bool> {
            Ok(self.marked)
        }
        fn mark(&mut self, _: E, _: MarkType) -> Result<()> {
            self.marked = true;
            Ok(())
        }
        fn collect_faces(
            &mut self,
            face: FaceRef,
            _: MarkType,
            faces: &mut Vec<FaceId>,
        ) -> Result<()> {
            self.marked = self.collect_marks;
            faces.push(face.1);
            // Upstream ignores soft errors, but retains partial outputs/marks.
            Err(SolidError::sm_err(OP))
        }
        fn infinite_region(&mut self, _: BrepId) -> Result<RegionId> {
            Ok(RegionId::from_index(0))
        }
        fn bounding_box(&mut self, _: BrepId, output: &mut Extent3d) -> Result<()> {
            *output = Extent3d::from_point(Point3::X);
            Ok(())
        }
        fn region_shells(&mut self, _: RegionRef) -> Result<Vec<ShellId>> {
            Ok(Vec::new())
        }
        fn faces(&mut self, _: BrepId) -> Result<Vec<FaceId>> {
            Ok(Vec::new())
        }
        fn remove_faces(&mut self, _: BrepId, _: &[FaceId]) -> Result<()> {
            Ok(())
        }
        fn hcr(
            &mut self,
            brep: BrepId,
            _: crate::geom::axis2_placement::Axis2Placement,
            _: f64,
            _: f64,
            _: bool,
            _: bool,
            _: bool,
        ) -> Result<SweepScene> {
            Ok(SweepScene {
                brep: self.new_brep(brep)?,
            })
        }
        fn wire_edges(&mut self, brep: BrepId) -> Result<Vec<EdgeId>> {
            assert!(!self.deleted.contains(&brep), "access to deleted B-rep");
            let edges = if self.wire_queries == 0 {
                vec![EdgeId::from_index(0)]
            } else {
                Vec::new()
            };
            self.wire_queries += 1;
            Ok(edges)
        }
        fn copy_edges(&mut self, _: BrepId, _: &[EdgeId], _: BrepId) -> Result<Vec<EdgeId>> {
            if self.complete_whole {
                Ok(Vec::new())
            } else {
                Err(SolidError::Unported {
                    unit: "topology.brep_p5",
                    upstream: "SmBrep::CreateWireEdgeFromCurve",
                })
            }
        }
        fn copy_vertices(
            &mut self,
            _: BrepId,
            _: &[crate::topology::VertexId],
            _: BrepId,
        ) -> Result<Vec<crate::topology::VertexId>> {
            Ok(Vec::new())
        }
        fn remove_all_topology(&mut self, _: BrepId) -> Result<()> {
            Ok(())
        }
        fn copy_faces(
            &mut self,
            _: BrepId,
            _: &[FaceId],
            _: BrepId,
            _: SweepMergeId,
            mates: &mut crate::sweep::topology_sweep::access::BTreeEdgeMap,
        ) -> Result<()> {
            mates.insert(EdgeId::from_index(0), EdgeId::from_index(0));
            Ok(())
        }
        fn transform(
            &mut self,
            _: BrepId,
            _: crate::geom::axis2_placement::Axis2Placement,
        ) -> Result<()> {
            Ok(())
        }
        fn silhouette_edges(&mut self, _: BrepId) -> Result<Vec<EdgeId>> {
            self.silhouette_calls += 1;
            Ok(if self.silhouette_calls > 1 {
                vec![EdgeId::from_index(0)]
            } else {
                Vec::new()
            })
        }
        fn union(&mut self, _: SweepMergeId) -> Result<BrepId> {
            let source = self.merge_source.take().unwrap();
            assert!(
                !self.deleted.contains(&source),
                "source deleted before union"
            );
            self.delete_brep(source);
            Ok(BrepId::from_index(0))
        }
        fn shell_vertices(&mut self, _: BrepId) -> Result<Vec<crate::topology::VertexId>> {
            Ok(Vec::new())
        }
    }
    fn geometry() -> SweepGeometry {
        SweepGeometry::Translation(TranslationalSweepGeometry::new(Point3::Z))
    }
    #[test]
    fn error_releases_scene_and_wire_breps_and_restores_shared_context() {
        let mut access = Access::new();
        let mut sweep = TopologySweep::default();
        let result = sweep.do_sweep(
            &mut access,
            &geometry(),
            Some(BrepId::from_index(0)),
            None,
            &mut SweepTargets::default(),
        );
        assert!(matches!(
            result,
            Err(SolidError::Unported {
                unit: "topology.brep_p5",
                ..
            })
        ));
        assert_eq!(
            access.deleted,
            vec![BrepId::from_index(1), BrepId::from_index(2)]
        );
        assert!(!access.kernel.context.doing_boolean());
    }
    #[test]
    fn failed_second_context_guard_restores_first() {
        let mut access = Access::new();
        access.fail_mutable_call = Some(2);
        let result = TopologySweep::default().do_sweep(
            &mut access,
            &geometry(),
            Some(BrepId::from_index(0)),
            None,
            &mut SweepTargets::default(),
        );
        assert!(result.is_err());
        assert!(!access.kernel.context.doing_boolean());
    }
    #[test]
    fn extreme_repetitions_fail_before_allocating_or_mutating_context() {
        let mut access = Access::new();
        let mut sweep = TopologySweep {
            repetitions: u64::MAX,
            ..TopologySweep::default()
        };
        let result = sweep.do_sweep(
            &mut access,
            &geometry(),
            Some(BrepId::from_index(0)),
            None,
            &mut SweepTargets {
                vertices_same: Some(Vec::new()),
                ..SweepTargets::default()
            },
        );
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
        assert_eq!(access.breps.len(), 1);
        assert_eq!(access.mutable_calls, 0);
    }
    #[test]
    fn a_failed_collect_is_returned_so_no_unmarked_face_is_retried() {
        // fork c8f6a31 (`SmTopologySweep.cpp`, `SER( sTT.CollectFaces( pStartFace, .. ) )`):
        // the collect's failure is returned, marked or not, where upstream ignored it and
        // could retry an unmarked face forever
        let mut access = Access::new();
        let mut backs = Vec::new();
        let face = (BrepId::from_index(0), FaceId::from_index(0));
        for marks in [false, true] {
            access.collect_marks = marks;
            let e =
                TopologySweep::collect_back_faces(&mut access, face, MarkType::Mark, &mut backs)
                    .unwrap_err();
            assert_eq!(e.sm_status(), Some(1001), "marks {marks}: {e:?}");
            assert!(backs.is_empty(), "marks {marks}");
        }
    }
    #[test]
    fn consuming_union_is_not_deleted_twice_or_reused_on_next_repetition() {
        let mut access = Access::new();
        access.complete_whole = true;
        let mut sweep = TopologySweep {
            do_stitching: false,
            repetitions: 2,
            ..TopologySweep::default()
        };
        sweep.set_higher(
            Some(e((BrepId::from_index(0), EdgeId::from_index(0)))),
            Some(f((BrepId::from_index(0), FaceId::from_index(0)))),
        );
        let rotation = SweepGeometry::Rotation(
            crate::sweep::rotational_sweep_geometry::RotationalSweepGeometry::new(
                Point3::ZERO,
                Point3::Z,
                180.0,
                1e-5,
            ),
        );
        sweep
            .do_sweep(
                &mut access,
                &rotation,
                Some(BrepId::from_index(0)),
                None,
                &mut SweepTargets::default(),
            )
            .unwrap();
        assert_eq!(
            access.deleted,
            vec![
                BrepId::from_index(1),
                BrepId::from_index(2),
                BrepId::from_index(3)
            ]
        );
        assert!(!access.kernel.context.doing_boolean());
    }
    #[test]
    fn tolerance_helpers_apply_zone_conversion_in_the_entity_context() {
        use crate::topology::{Edge, Edgeuse, Vertex, Vertexuse};
        for (input, expected) in [
            (-0.25, 0.25),
            (crate::geom::tol::USE_DEFAULT, 0.125),
            (0.03125, 0.03125),
        ] {
            let mut access = Access::new();
            access.kernel.tolerances.zone_tol_3d = 0.125;
            let b = BrepId::from_index(0);
            let brep = access.brep_mut(b).unwrap();
            let v1 = brep.add_vertex_record(Vertex::default()).unwrap();
            let v2 = brep.add_vertex_record(Vertex::default()).unwrap();
            let v3 = brep.add_vertex_record(Vertex::default()).unwrap();
            let vu1 = brep
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(v1),
                    ..Vertexuse::default()
                })
                .unwrap();
            let vu2 = brep
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(v2),
                    ..Vertexuse::default()
                })
                .unwrap();
            let e = EdgeId::from_index(0);
            let eu1 = brep
                .add_edgeuse_record(Edgeuse {
                    edge: Some(e),
                    vertexuse: Some(vu1),
                    ..Edgeuse::default()
                })
                .unwrap();
            let eu2 = brep
                .add_edgeuse_record(Edgeuse {
                    edge: Some(e),
                    vertexuse: Some(vu2),
                    ..Edgeuse::default()
                })
                .unwrap();
            brep.add_edge_record(Edge {
                vertices: [v1, v2],
                edgeuses: vec![eu1, eu2],
                tolerance: 0.0,
                ..Edge::new([v1, v2])
            })
            .unwrap();
            set_edge_tolerance(&mut access, (b, e), input).unwrap();
            set_vertex_tolerance(&mut access, (b, v3), input).unwrap();
            let brep = access.brep(b).unwrap();
            assert_eq!(brep.edge(e).unwrap().tolerance, expected);
            for vertex in [v1, v2, v3] {
                assert_eq!(brep.vertex(vertex).unwrap().tolerance, expected);
            }
        }
    }
    #[test]
    fn merge_notifications_are_released_after_an_error() {
        let mut access = Access::new();
        let b = BrepId::from_index(0);
        let result: Result<()> =
            access.with_merge(b, b, b, 1e-5, 0.1, |_, _| Err(SolidError::sm_err(OP)));
        assert!(result.is_err());
        assert_eq!(access.deleted_merges, 1);
    }
    #[test]
    fn stitch_default_calls_port_and_restores_caller_state() {
        let mut access = Access::new();
        let owner = BrepId::from_index(0);
        let mut sweep = TopologySweep::new(super::super::TopologySweepOptions::default());
        for editing in [false, true] {
            for doing_boolean in [false, true] {
                access.brep_mut(owner).unwrap().set_editing_enabled(editing);
                access.kernel.context.set_doing_boolean(doing_boolean);
                let result = access.stitch(owner, &mut sweep, 0.125, false);
                // query.brep (CalculateBoundingBox) is ported: the stitch completes.
                assert!(result.is_ok(), "stitch result: {result:?}");
                assert_eq!(access.brep(owner).unwrap().editing_enabled(), editing);
                assert_eq!(access.kernel.context.doing_boolean(), doing_boolean);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
