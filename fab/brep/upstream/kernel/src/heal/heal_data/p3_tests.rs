
    use super::*;
    use crate::error::SM_ERR;
    use crate::heal::face_props::Tri;
    use crate::intersect::point_class::{ClassObject, ClassObjectKind};
    use crate::topology::LoopId;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct L(LoopId);
    impl ClassObject for L {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Loop
        }
    }
    impl LoopObject for L {
        fn from_loop(id: LoopId) -> Self {
            Self(id)
        }
    }

    /// A handle naming a vertex or a loop.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum T {
        Vertex(VertexId),
        Loop(LoopId),
    }
    impl ClassObject for T {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Vertex(_) => ClassObjectKind::Vertex,
                Self::Loop(_) => ClassObjectKind::Loop,
            }
        }
    }
    impl LoopObject for T {
        fn from_loop(id: LoopId) -> Self {
            Self::Loop(id)
        }
        fn as_topology(&self) -> Option<EntityRef> {
            match self {
                Self::Vertex(v) => Some(EntityRef::Vertex(*v)),
                Self::Loop(l) => Some(EntityRef::Loop(*l)),
            }
        }
    }

    #[test]
    fn brep_topology_names_the_healed_brep() {
        // `PointClassification::GetBrep` of a vertex point reaches the healed
        // B-rep's (constant) id; the skipped B-rep gives none
        use crate::intersect::point_class::{PointClassType, PointClassification};
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Vec3::new(0.0, 0.0, 0.0),
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        let v = bp1::vertices(&b, None).unwrap()[0];
        let topology = BrepTopology(&b);
        let mut pc = PointClassification::<T>::new(1e-6);
        pc.set_class_object(PointClassType::Vertex, Some(T::Vertex(v)));
        let id = crate::topology::BrepId::from_index(0);
        assert_eq!(pc.brep(&topology, None).unwrap(), Some(id));
        assert_eq!(pc.brep(&topology, Some(id)).unwrap(), None);
        let other = b.clone_standing_for_self().unwrap();
        assert_eq!(ClassGeometry::<T>::brep_id(&topology, &other), None);
    }

    #[test]
    fn catch_up_restores_state_after_failed_callee() {
        let mut k = Kernel::default();
        let mut b = Brep::default();
        // a face whose tolerance SmBrep::SetTolerance raises (SmFace::SetTolerance):
        // B-rep and face tolerances below the estimate
        let f = b
            .add_face_record(crate::topology::Face::new(
                crate::topology::ShellId::from_index(0),
            ))
            .unwrap();
        b.face_mut(f).unwrap().tolerance = 0.0;
        b.set_tolerance(0.0);
        let mut h = HealData::<L>::new();
        h.old_face_cnt = 7;
        h.old_edge_cnt = 8;
        h.old_vertex_cnt = 9;
        h.stop_heal_op = HealerOpType::All;
        h.done_heal_op = HealerOpType::FixTolsizes;
        h.recursion_count = 3;
        // Even a null add entry enters native catch-up. Fix_TolSizes still sets the
        // B-rep and face tolerances, despite empty target arrays.
        h.update_target_lists(&mut k, &mut b, &[], &[None], HealerOpType::All)
            .unwrap();
        assert_eq!((b.tolerance(), b.face(f).unwrap().tolerance), (1e-5, 1e-5));
        assert_eq!(
            (h.old_face_cnt, h.old_edge_cnt, h.old_vertex_cnt),
            (7, 8, 9)
        );
        assert_eq!(
            (h.stop_heal_op, h.done_heal_op),
            (HealerOpType::All, HealerOpType::FixTolsizes)
        );
        assert_eq!(h.recursion_count, 3);
        // A catch-up through Fix_InfiniteRegions fails on this region-less B-rep and
        // restores the same state.
        h.done_heal_op = HealerOpType::FixInfiniteRegions;
        let e = h
            .update_target_lists(&mut k, &mut b, &[], &[None], HealerOpType::All)
            .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }));
        assert_eq!(
            (h.old_face_cnt, h.old_edge_cnt, h.old_vertex_cnt),
            (7, 8, 9)
        );
        assert_eq!(
            (h.stop_heal_op, h.done_heal_op),
            (HealerOpType::All, HealerOpType::FixInfiniteRegions)
        );
        assert_eq!(h.recursion_count, 3);
        // Both nested and outer mark locks are released on a failed pass.
        let mut lock = MarkLock::new(std::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        assert_eq!(lock.mark_type(), crate::geom::context::MarkType::Mark);
        lock.release(std::slice::from_mut(&mut k.context)).unwrap();
    }

    #[test]
    fn recursion_limit_handles_extreme_counts_without_overflow() {
        for depth in [MAX_TARGET_UPDATE_DEPTH, u64::MAX] {
            let mut h = HealData::<L>::new();
            h.recursion_count = depth;
            let r = h.update_target_lists(
                &mut Kernel::default(),
                &mut Brep::default(),
                &[],
                &[None],
                HealerOpType::None,
            );
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
            assert_eq!(h.recursion_count, depth);
        }
    }

    #[test]
    fn additions_skip_null_stale_and_unrelated_topology() {
        let mut k = Kernel::default();
        let mut b = Brep::default();
        let v = b
            .add_vertex_record(crate::topology::Vertex::default())
            .unwrap();
        let mut h = HealData::<L>::new();
        h.done_heal_op = HealerOpType::None;
        h.update_target_lists(
            &mut k,
            &mut b,
            &[],
            &[
                None,
                Some(EntityRef::Vertex(VertexId::from_index(u32::MAX))),
                Some(EntityRef::Vertex(v)),
            ],
            HealerOpType::All,
        )
        .unwrap();
        assert_eq!(h.tgt_vertices, vec![v]);
        assert_eq!(h.tgt_vertex_props.len(), 1);
        assert_eq!(
            h.vertex_props.get(h.tgt_vertex_props[0]).unwrap().vertex,
            None
        );
        assert_eq!(h.recursion_count, 0);
    }

    #[test]
    fn removal_frees_props_and_cleans_problem_lists() {
        let mut b = Brep::default();
        let v = b
            .add_vertex_record(crate::topology::Vertex::default())
            .unwrap();
        let mut h = HealData::<L>::with_targets(&[v], &[], &[]);
        let id = h.tgt_vertex_props[0];
        h.vertex_props.get_mut(id).unwrap().vertex = Some(v);
        h.bad_vertex_props_small_zone_tol_3d
            .add(&mut h.vertex_props, id, true)
            .unwrap();
        h.update_target_lists(
            &mut Kernel::default(),
            &mut b,
            &[EntityRef::Vertex(v)],
            &[],
            HealerOpType::All,
        )
        .unwrap();
        assert!(h.tgt_vertices.is_empty());
        assert!(h.tgt_vertex_props.is_empty());
        assert!(h.bad_vertex_props_small_zone_tol_3d.is_empty());
        assert!(h.vertex_props.get(id).is_none());
    }

    #[test]
    fn coincident_snapshot_skips_self_pairs_and_retired_props() {
        let mut h = HealData::<L>::new();
        let a = h.vertex_props.alloc(VertexProps::new());
        let d = h.vertex_props.alloc(VertexProps::new());
        h.tgt_vertex_props.push(a);
        h.bad_vertex_props_coin_vertices.base.prob_array = vec![a, a, a, d];
        h.fix_coin_vertices(
            &mut Kernel::default(),
            &mut Brep::default(),
            HealerOpType::FixCoinVertices,
        )
        .unwrap();
    }

    #[test]
    fn false_problem_flags_do_not_trigger_topology_mutations() {
        let mut b = Brep::default();
        let e = b
            .add_edge_record(crate::topology::Edge::new([VertexId::from_index(0); 2]))
            .unwrap();
        let mut h = HealData::<L>::new();
        let mut p = EdgeProps::new();
        p.edge = Some(e);
        p.bad_degen_edge = Tri::False;
        let id = h.edge_props.alloc(p);
        h.bad_edge_props_degen_edges.prob_array.push(id);
        h.fix_degen_edges(&mut Kernel::default(), &mut b, HealerOpType::FixDegenEdges)
            .unwrap();
    }
    #[test]
    fn null_faces_are_skipped_in_all_live_member_guarded_repairs() {
        let mut k = Kernel::default();
        let mut b = Brep::default();
        let mut h = HealData::<L>::new();
        let id = h.face_props.alloc(FacePropsEntry::new());
        h.tgt_face_props.push(id);
        h.bad_face_props_degen_faces
            .add(&mut h.face_props, id, true)
            .unwrap();
        h.bad_face_props_crossed_seam
            .add(&mut h.face_props, id, true)
            .unwrap();
        h.bad_face_props_missing_seam
            .add(&mut h.face_props, id, true)
            .unwrap();
        h.fix_degen_faces(&mut k, &mut b, HealerOpType::FixDegenFaces)
            .unwrap();
        let mut lock = MarkLock::new(std::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        // The seam loop skips the null face; the tried-outcome pass over every target
        // then reads its mark, which upstream dereferences.
        let r = h.fix_split_edges_at_seam(
            &mut k,
            &mut b,
            &mut Marks::default(),
            &lock,
            HealerOpType::FixSplitedgeAtseam,
        );
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        lock.release(std::slice::from_mut(&mut k.context)).unwrap();
        h.fix_split_face_at_seams(&mut k, &mut b, HealerOpType::FixSplitfaceAtseams)
            .unwrap();
        assert_eq!(
            h.face_props.props(id).unwrap().props.bad_crossed_seam,
            Tri::True
        );
    }

    #[test]
    fn neither_direction_still_updates_crossed_seam_flags_in_native_order() {
        let mut k = Kernel::default();
        let mut b = Brep::default();
        let f = b
            .add_face_record(crate::topology::Face::new(
                crate::topology::ShellId::from_index(0),
            ))
            .unwrap();
        let mut h = HealData::<L>::with_targets(&[], &[], &[f]);
        let id = h.tgt_face_props[0];
        let p = &mut h.face_props.props_mut(id).unwrap().props;
        p.face = Some(f);
        p.bad_crossed_seam_dir = SurfParamType::Neither;
        p.bad_missing_seam = Tri::False;
        p.bad_near_miss_seam = Tri::False;
        h.bad_face_props_crossed_seam
            .add(&mut h.face_props, id, true)
            .unwrap();
        let mut lock = MarkLock::new(std::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        h.fix_split_edges_at_seam(
            &mut k,
            &mut b,
            &mut Marks::default(),
            &lock,
            HealerOpType::FixSplitedgeAtseam,
        )
        .unwrap();
        lock.release(std::slice::from_mut(&mut k.context)).unwrap();
        let p = &h.face_props.props(id).unwrap().props;
        assert_eq!(p.bad_crossed_seam_dir, SurfParamType::Neither);
        assert_eq!(p.bad_crossed_seam, Tri::False);
        // No direction ran, so the face was never marked and gets no tried outcome.
        assert_eq!(p.been_through_split_edges_at_seam, TriedLinkType::None);
        assert!(h
            .ran_face_props_split_edges_at_seam
            .base
            .prob_array
            .is_empty());
    }

    #[test]
    fn requested_disabled_steps_record_their_boundary_without_running_later_steps() {
        // Fix_BackPointers: Cache_EdgeProps does not run.
        let mut h = HealData::<L>::with_targets(&[], &[EdgeId::from_index(5)], &[]);
        h.heal_targets(
            &mut Kernel::default(),
            &mut Brep::default(),
            HealerOpType::FixBackpointers,
            false,
        )
        .unwrap();
        assert_eq!(h.done_heal_op, HealerOpType::FixBackpointers);
        // Fix_BadLoops: Make_UVTrimCurves does not run.
        let mut h = HealData::<L>::new();
        h.done_heal_op = HealerOpType::FixSplitfaceAtseams;
        let mut k = Kernel::default();
        let mut b = Brep::default();
        let mut lock = MarkLock::new(std::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        h.heal_targets_with(
            &mut k,
            &mut b,
            &mut Marks::default(),
            &lock,
            HealerOpType::FixBadloops,
            false,
        )
        .unwrap();
        lock.release(std::slice::from_mut(&mut k.context)).unwrap();
        assert_eq!(h.done_heal_op, HealerOpType::FixBadloops);
    }

    #[test]
    fn missing_edge_has_native_sm_err_status() {
        let mut h = HealData::<L>::new();
        let id = h.edge_props.alloc(EdgeProps::new());
        h.bad_edge_props_degen_edges.prob_array.push(id);
        assert!(matches!(
            h.fix_degen_edges(
                &mut Kernel::default(),
                &mut Brep::default(),
                HealerOpType::FixDegenEdges
            ),
            Err(e) if e.upstream_status() == Some(SM_ERR)
                && e.is_defect()
                && matches!(e.heal_failure(), Some(HealFailure::Defect { .. }))
        ));
    }

    /// The wire chain A--B--C without curves (`topology::brep::p3`'s test fixture).
    fn wire_chain() -> (Brep, [VertexId; 3], [EdgeId; 2]) {
        crate::topology::brep::p3::test_support::wire_chain(false)
    }

    /// The healer's `SqueezeEdge` completes on an ordinary wire chain: its tracked
    /// edit seeds every object's `SmTopology` record, so `SM_NO_MERGE_IN_BREP` (which
    /// reads both vertices') succeeds, and the tracker reports the edit
    /// (`SmTopologyChangeCallback::Execute`).
    #[test]
    fn healer_squeeze_of_a_wire_chain_completes_under_its_tracker() {
        let (mut b, [a, bv, _], [e0, e1]) = wire_chain();
        let mut k = Kernel::default();
        let changes = squeeze_edge(&mut k, &mut b, e0, a).unwrap();
        // StopTracking's RecordDependencies adds the survivor's remaining edge to both
        // lists (a wire has no faces)
        assert_eq!(
            changes.removed,
            vec![
                EntityRef::Edge(e0),
                EntityRef::Vertex(a),
                EntityRef::Vertex(bv),
                EntityRef::Edge(e1)
            ]
        );
        assert_eq!(
            changes.added,
            vec![Some(EntityRef::Vertex(a)), Some(EntityRef::Edge(e1))]
        );
        // the squeezed edge and the deleted vertex are gone with their records (upstream
        // deletes them); the deleted vertex's other use (of the second edge) moved to the
        // survivor
        assert!(b.edge(e0).is_err());
        assert!(b.vertex(bv).is_err());
        assert_eq!(b.vertex(a).unwrap().vertexuses.len(), 1);
    }

    /// A tracked edit nested in a lent edit is refused before anything changes
    /// (`topology::brep::p3::with_lent_context`), and tracks nothing; once the outer
    /// lend is over, a tracked edit runs.
    #[test]
    fn nested_tracked_edits_are_refused() {
        use crate::topology::brep::p3 as brep_p3;
        let (mut b, [a, _, _], [e0, _]) = wire_chain();
        let mut k = Kernel::default();
        let r = brep_p3::with_kernel_callbacks(&mut k, &mut b, |k, b, _| {
            let (r, changes) =
                tracked_edit(k, b, |k, b, env| brep_p3::squeeze_edge(k, b, env, e0, a));
            assert!(changes.removed.is_empty() && changes.added.is_empty());
            r
        });
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        assert!(!b.edge(e0).unwrap().edgeuses.is_empty());
        assert!(squeeze_edge(&mut k, &mut b, e0, a).is_ok());
    }

    /// The A--B--C chain of [`wire_chain`] shrunk within its tolerance, with line curves and
    /// AB's uses reversed (its first edge use at B, so `GetVertex`, the vertex
    /// `FixDegenEdges` keeps on the tie of tolerances, is B), a kernel with a recording user
    /// callback, and healers queueing AB and BC.
    #[allow(clippy::type_complexity)]
    fn two_healer_setup() -> (
        Brep,
        Kernel,
        std::sync::Arc<std::sync::Mutex<Vec<ObjectKey>>>,
        HealData<L>,
        HealData<L>,
    ) {
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::geom::context::{NotifyCallback, GEOMETRY_KEY_BASE};
        use crate::geom::object::{NotifyOperation, ObjectRef};
        use crate::heal::face_props::Tri;
        use crate::heal::heal_data::p2::EdgeProps;
        use crate::topology::VertexuseId;
        use std::sync::{Arc, Mutex};

        #[derive(Debug)]
        struct Rec(Arc<Mutex<Vec<ObjectKey>>>);
        impl NotifyCallback for Rec {
            fn execute(
                &mut self,
                _operation: NotifyOperation,
                caller: ObjectRef,
                data1: Option<ObjectRef>,
                data2: Option<ObjectRef>,
                data3: Option<ObjectRef>,
            ) -> Result<()> {
                let mut seen = self.0.lock().unwrap();
                for x in [Some(caller), data1, data2, data3].into_iter().flatten() {
                    if x.key.0 >= GEOMETRY_KEY_BASE {
                        seen.push(x.key);
                    }
                }
                Ok(())
            }
        }
        fn queue(e: EdgeId) -> HealData<L> {
            let mut h = HealData::<L>::new();
            let mut p = EdgeProps::for_edge(e, u64::from(e.index()));
            p.bad_degen_edge = Tri::True;
            let id = h.edge_props.alloc(p);
            h.bad_edge_props_degen_edges.prob_array = vec![id];
            h
        }

        let (mut b, [a, bv, c], [e0, e1]) = wire_chain();
        // reverse AB: edge use 0 (SAME) at B, edge use 1 at A
        let (vu0, vu1) = (VertexuseId::from_index(0), VertexuseId::from_index(1));
        b.vertexuse_mut(vu0).unwrap().vertex = Some(bv);
        b.vertexuse_mut(vu1).unwrap().vertex = Some(a);
        b.vertex_mut(a).unwrap().vertexuses = vec![vu1];
        b.vertex_mut(bv).unwrap().vertexuses = vec![vu0, VertexuseId::from_index(2)];
        b.edge_mut(e0).unwrap().vertices = [bv, a];
        assert_eq!(edge::start_end_vertices(&b, e0).unwrap().0, Some(bv));
        // the chain 1e-7 long between vertices, within the 1e-6 tolerance of its edges: both
        // edges are degenerate, so the certified squeeze takes them
        for (v, x) in [(a, 0.0), (bv, 1e-7), (c, 2e-7)] {
            b.vertex_mut(v).unwrap().point = crate::math::Vec3::new(x, 0.0, 0.0);
        }
        for (e, p, q) in [(e0, bv, a), (e1, bv, c)] {
            let (pp, qq) = (b.vertex(p).unwrap().point, b.vertex(q).unwrap().point);
            b.edge_mut(e).unwrap().curve = Some(Curve::from(Line::from_points(pp, qq, 3)));
        }
        let mut k = Kernel::default();
        let seen = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(Rec(Arc::clone(&seen)))));
        (b, k, seen, queue(e0), queue(e1))
    }

    /// The two edits' curve keys, as the callback saw them.
    fn keys_of_two_edits(
        seen: &std::sync::Mutex<Vec<ObjectKey>>,
        first_len: usize,
    ) -> (Vec<ObjectKey>, Vec<ObjectKey>) {
        let all = seen.lock().unwrap().clone();
        (all[..first_len].to_vec(), all[first_len..].to_vec())
    }

    /// Curve identities outlive every healer: through the public `fix_degen_edges`, H1
    /// squeezing AB while keeping B (refused with `SM_ERR` after its removal
    /// notification, both curves still live), then a fresh H2 squeezing BC (keeping B,
    /// succeeds), notify the two curves under distinct keys.
    #[test]
    fn curve_identities_survive_a_fresh_healer() {
        let (mut b, mut k, seen, mut h1, mut h2) = two_healer_setup();
        let r1 = h1.fix_degen_edges(&mut k, &mut b, HealerOpType::FixDegenEdges);
        assert!(
            matches!(&r1, Err(e) if e.upstream_status() == Some(SM_ERR)),
            "{r1:?}"
        );
        let first = seen.lock().unwrap().len();
        h2.fix_degen_edges(&mut k, &mut b, HealerOpType::FixDegenEdges)
            .unwrap();
        let (one, two) = keys_of_two_edits(&seen, first);
        assert!(!one.is_empty() && !two.is_empty());
        assert!(two.iter().all(|x| !one.contains(x)), "{one:?} {two:?}");
    }

    /// The same with a clone of H1 made before H1's edit (re-queued on BC): cloned
    /// healer state cannot restart the identities either.
    #[test]
    fn curve_identities_survive_a_cloned_healer() {
        let (mut b, mut k, seen, mut h1, h2) = two_healer_setup();
        let mut h1_clone = h1.clone();
        h1_clone.edge_props = h2.edge_props.clone();
        h1_clone.bad_edge_props_degen_edges = h2.bad_edge_props_degen_edges.clone();
        let r1 = h1.fix_degen_edges(&mut k, &mut b, HealerOpType::FixDegenEdges);
        assert!(
            matches!(&r1, Err(e) if e.upstream_status() == Some(SM_ERR)),
            "{r1:?}"
        );
        let first = seen.lock().unwrap().len();
        h1_clone
            .fix_degen_edges(&mut k, &mut b, HealerOpType::FixDegenEdges)
            .unwrap();
        let (one, two) = keys_of_two_edits(&seen, first);
        assert!(!one.is_empty() && !two.is_empty());
        assert!(two.iter().all(|x| !one.contains(x)), "{one:?} {two:?}");
    }

    #[test]
    fn aliased_glue_preserves_a_preexisting_tracker_without_invented_changes() {
        use crate::geom::context::NotifyCallback;
        use crate::topology::topology::TopologyChangeCallback;
        let mut k = Kernel::default();
        let mut b = Brep::new();
        k.context
            .set_sys_notify_callback(Some(Box::new(TopologyChangeCallback::new(27))));
        // Native GlueVertices compares identities before using the pointer.
        let v = VertexId::from_index(0);
        let changes = glue_vertices(&mut k, &mut b, v, v).unwrap();
        assert!(changes.removed.is_empty() && changes.added.is_empty());
        let callback = k
            .context
            .sys_notify_callback()
            .and_then(NotifyCallback::as_any)
            .and_then(|a| a.downcast_ref::<TopologyChangeCallback>())
            .unwrap();
        assert_eq!(callback.tracker(), 27);
        assert!(callback.lists().notify_events.is_empty());
    }

    /// WR-17: an edit that replaces the capture's tracker with another one is refused,
    /// and the replacing tracker stays installed; its lists are not taken as the edit's.
    #[test]
    fn capture_refuses_a_replaced_tracker_and_leaves_it_installed() {
        use crate::geom::context::NotifyCallback;
        use crate::topology::topology::TopologyChangeCallback;
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let r = capture_changes(&mut k, &mut b, |k, _| {
            k.context
                .set_sys_notify_callback(Some(Box::new(TopologyChangeCallback::new(5))));
            Ok(())
        });
        let err = r.err();
        assert!(
            matches!(err, Some(SolidError::InvalidInput { .. })),
            "{err:?}"
        );
        let callback = k
            .context
            .sys_notify_callback()
            .and_then(NotifyCallback::as_any)
            .and_then(|a| a.downcast_ref::<TopologyChangeCallback>())
            .unwrap();
        assert_eq!(callback.tracker(), 5);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
