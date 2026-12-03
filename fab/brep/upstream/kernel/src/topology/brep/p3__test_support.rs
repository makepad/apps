
    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::geom::extent1d::Extent1d;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::topology::shell::{ShellMembers, ShellType};
    use crate::topology::{
        Brep, Edge, EdgeId, Edgeuse, EdgeuseId, EdgeuseOwner, Region, Shell, Vertex, VertexId,
        Vertexuse, VertexuseId, VertexuseOwner,
    };

    /// A wire chain A--B--C (edge uses `2i` / `2i+1` of edge `i` at `v_i` / `v_{i+1}`) in
    /// one wire shell of the infinite region, with line curves when `curves`.
    pub(crate) fn wire_chain(curves: bool) -> (Brep, [VertexId; 3], [EdgeId; 2]) {
        let mut b = Brep::new();
        let r = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        b.set_infinite_region_record(Some(r));
        let s = b
            .add_shell_record(Shell {
                region: Some(r),
                shell_type: ShellType::Wire,
                members: ShellMembers::Edgeuse(EdgeuseId::from_index(0)),
                ..Shell::default()
            })
            .unwrap();
        b.region_mut(r).unwrap().shells.push(s);
        let v: Vec<VertexId> = (0..3)
            .map(|i| {
                b.add_vertex_record(Vertex {
                    point: crate::math::Vec3::new(f64::from(i), 0.0, 0.0),
                    tolerance: 1e-6,
                    ..Vertex::default()
                })
                .unwrap()
            })
            .collect();
        let mut es = Vec::new();
        for i in 0..2u32 {
            let (p, q) = (v[i as usize], v[i as usize + 1]);
            let curve = curves.then(|| {
                let (pp, qq) = (b.vertex(p).unwrap().point, b.vertex(q).unwrap().point);
                Curve::from(Line::from_points(pp, qq, 3))
            });
            es.push(
                b.add_edge_record(Edge {
                    vertices: [p, q],
                    edgeuses: vec![
                        EdgeuseId::from_index(2 * i),
                        EdgeuseId::from_index(2 * i + 1),
                    ],
                    interval: Extent1d::from_min_max(0.0, 1.0),
                    tolerance: 1e-6,
                    curve,
                })
                .unwrap(),
            );
        }
        for i in 0..4u32 {
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i / 2)),
                owner: EdgeuseOwner::Shell(Some(s)),
                vertexuse: Some(VertexuseId::from_index(i)),
                orientation: if i % 2 == 0 {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                },
                ..Edgeuse::default()
            })
            .unwrap();
        }
        for (i, &vx) in [v[0], v[1], v[1], v[2]].iter().enumerate() {
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(vx),
                    owner: VertexuseOwner::Edgeuse(Some(EdgeuseId::from_index(i as u32))),
                    ..Vertexuse::default()
                })
                .unwrap();
            b.vertex_mut(vx).unwrap().vertexuses.push(vu);
        }
        (b, [v[0], v[1], v[2]], [es[0], es[1]])
    }

    #[test]
    fn delete_faces_batch_splits_shell_into_disconnected_components() {
        use super::{delete_faces_batch, p1, FaceId, Kernel, Point3};
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b.set_editing_enabled(true);

        // Delete the four side faces of a box (those whose normal is not +/-Z), leaving
        // top and bottom faces disconnected from each other.
        let side_faces: Vec<FaceId> = p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| {
                let bb = crate::query::api_queries::face_bounding_box(&k, &b, f, true).unwrap();
                (bb.max.z - bb.min.z).abs() > 1.0
            })
            .collect();
        assert_eq!(side_faces.len(), 4);

        let (del_edges, del_verts) = {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            delete_faces_batch(&mut k, &mut b, &mut env, &side_faces, None).unwrap()
        };
        assert_eq!(del_edges.len(), 4);
        assert!(del_verts.is_empty());
        assert_eq!(p1::faces(&b, None).unwrap().len(), 2);
        assert_eq!(p1::edges(&b, None).unwrap().len(), 8);
        assert_eq!(p1::vertices(&b, None).unwrap().len(), 8);
        assert_eq!(p1::regions(&b, None).unwrap().len(), 1);
        assert_eq!(p1::shells(&mut k, &b, None).unwrap().len(), 2);

        b.refresh_cached_topology();
        b.use_arena_naming().unwrap();
        let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
            .unwrap()
            .lines();
        assert!(lines.is_empty(), "{lines:?}");
    }

    #[test]
    fn delete_faces_batch_keep_wires_preserves_requested_wire_edge() {
        use super::{delete_faces_batch, edge, p1, FaceId, Kernel, Point3};
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b.set_editing_enabled(true);

        let side_faces: Vec<FaceId> = p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| {
                let bb = crate::query::api_queries::face_bounding_box(&k, &b, f, true).unwrap();
                (bb.max.z - bb.min.z).abs() > 1.0
            })
            .collect();
        // Pick one vertical edge connecting the top and bottom faces to preserve as a wire.
        let vertical_edge = p1::edges(&b, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let bb = crate::query::api_queries::edge_bounding_box(&k, &b, e, true).unwrap();
                (bb.max.z - bb.min.z).abs() > 1.0
            })
            .unwrap();

        let (del_edges, del_verts) = {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            delete_faces_batch(
                &mut k,
                &mut b,
                &mut env,
                &side_faces,
                Some(&[vertical_edge]),
            )
            .unwrap()
        };
        assert_eq!(del_edges.len(), 3);
        assert!(del_verts.is_empty());
        assert!(edge::is_wire(&b, vertical_edge).unwrap());
        // The preserved wire joins top and bottom into a single connected shell.
        assert_eq!(p1::shells(&mut k, &b, None).unwrap().len(), 1);
    }

    #[test]
    fn delete_faces_batch_all_faces_destroys_empty_shell() {
        use super::{delete_faces_batch, p1, Kernel, Point3};
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b.set_editing_enabled(true);

        let all_faces = p1::faces(&b, None).unwrap();
        let (del_edges, del_verts) = {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            delete_faces_batch(&mut k, &mut b, &mut env, &all_faces, None).unwrap()
        };
        assert_eq!(del_edges.len(), 12);
        assert_eq!(del_verts.len(), 8);
        assert!(p1::faces(&b, None).unwrap().is_empty());
        assert!(p1::edges(&b, None).unwrap().is_empty());
        assert!(p1::vertices(&b, None).unwrap().is_empty());
        assert!(p1::shells(&mut k, &b, None).unwrap().is_empty());
        assert_eq!(p1::regions(&b, None).unwrap().len(), 1);
    }

    #[test]
    fn delete_faces_batch_merges_multiple_regions_in_one_batch() {
        use super::{delete_faces_batch, p1, Kernel, Point3};
        use crate::boolean::api_brep::boolean_difference;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let mut k = Kernel::default();
        let outer = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let cavity = create_box(&mut k, Point3::new(5.0, 5.0, 5.0), 10.0, 10.0, 10.0).unwrap();
        let mut b = boolean_difference(&mut k, outer, cavity).unwrap();
        assert_eq!(p1::regions(&b, None).unwrap().len(), 3);
        b.set_editing_enabled(true);

        // Delete one outer face and one cavity face in the same batch: triggers two
        // region merges in one batch and leaves two disconnected open shells in the
        // single infinite region.
        let faces = p1::faces(&b, None).unwrap();
        let outer_face = *faces
            .iter()
            .find(|&&f| {
                let bb = crate::query::api_queries::face_bounding_box(&k, &b, f, true).unwrap();
                bb.max.x > 19.0 && bb.min.x > 19.0
            })
            .unwrap();
        let cavity_face = *faces
            .iter()
            .find(|&&f| {
                let bb = crate::query::api_queries::face_bounding_box(&k, &b, f, true).unwrap();
                (bb.max.x - 15.0).abs() < 1e-6 && (bb.min.x - 15.0).abs() < 1e-6
            })
            .unwrap();

        let (del_edges, del_verts) = {
            let mut state = ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            delete_faces_batch(&mut k, &mut b, &mut env, &[outer_face, cavity_face], None).unwrap()
        };
        assert!(del_edges.is_empty());
        assert!(del_verts.is_empty());
        assert_eq!(p1::faces(&b, None).unwrap().len(), 10);
        assert_eq!(p1::regions(&b, None).unwrap().len(), 1);
        assert_eq!(p1::shells(&mut k, &b, None).unwrap().len(), 2);

        b.refresh_cached_topology();
        b.use_arena_naming().unwrap();
        let lines = check_brep(&mut k, &mut b, CheckLevel::Level2)
            .unwrap()
            .lines();
        assert!(lines.is_empty(), "{lines:?}");
    }

    #[test]
    fn delete_faces_batch_rejects_missing_or_duplicate_face_without_edits() {
        use super::{delete_faces_batch, p1, FaceId, Kernel, Point3, SolidError, TopologyFailure};
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b.set_editing_enabled(true);
        let faces = p1::faces(&b, None).unwrap();
        let live = faces[0];
        let missing = FaceId::from_index(9999);

        for invalid_batch in [vec![live, missing], vec![live, live]] {
            let err = {
                let mut state = ArenaNotifyState::new(&b);
                let mut env = state.env(None);
                delete_faces_batch(&mut k, &mut b, &mut env, &invalid_batch, None)
            }
            .unwrap_err();
            assert_eq!(
                err,
                SolidError::topology(super::OP, TopologyFailure::NotInBrep),
                "unexpected error: {err:?}"
            );
            // Every face and its face uses must still be intact and resolvable.
            assert_eq!(p1::faces(&b, None).unwrap().len(), 6);
            assert!(b.face(live).is_ok());
            assert_eq!(p1::edges(&b, None).unwrap().len(), 12);
            assert_eq!(p1::vertices(&b, None).unwrap().len(), 8);
        }
    }

    #[test]
    fn delete_faces_batch_compacts_edge_list_when_wire_edgeuse_destroy_is_cancelled() {
        use super::{delete_faces_batch, p1, FaceId, Kernel, Point3, Result, SolidError};
        use crate::error::EntityRef;
        use crate::geom::attribute::{
            ids, Attribute, AttributeHandlers, AttributeView, Behavior, ObjectKey, Placement,
        };
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::loopuse::notify_ref;
        use std::collections::BTreeSet;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        #[derive(Clone, Debug)]
        struct CancelWireEdgeuse {
            edge_keys: BTreeSet<ObjectKey>,
            saw_wire_edge: Arc<AtomicBool>,
        }
        impl PartialEq for CancelWireEdgeuse {
            fn eq(&self, other: &Self) -> bool {
                self.edge_keys == other.edge_keys
                    && Arc::ptr_eq(&self.saw_wire_edge, &other.saw_wire_edge)
            }
        }
        impl AttributeHandlers for CancelWireEdgeuse {
            fn destruction(
                &self,
                _view: &AttributeView<'_>,
                deleted: ObjectKey,
            ) -> Result<Vec<Placement>> {
                if self.edge_keys.contains(&deleted) {
                    self.saw_wire_edge.store(true, Ordering::SeqCst);
                } else if self.saw_wire_edge.load(Ordering::SeqCst) {
                    return Err(SolidError::cancelled("test::cancel_wire_edgeuse"));
                }
                Ok(Vec::new())
            }
        }

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b.set_editing_enabled(true);
        let side_faces: Vec<FaceId> = p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| {
                let bb = crate::query::api_queries::face_bounding_box(&k, &b, f, true).unwrap();
                (bb.max.z - bb.min.z).abs() > 1.0
            })
            .collect();
        assert_eq!(side_faces.len(), 4);

        let saw_wire_edge = Arc::new(AtomicBool::new(false));
        let mut state = ArenaNotifyState::new(&b);
        let edge_keys: BTreeSet<ObjectKey> = p1::edges(&b, None)
            .unwrap()
            .into_iter()
            .map(|e| notify_ref(EntityRef::Edge(e)).key)
            .collect();
        let attr_handle = state
            .attributes
            .insert(Attribute::application(
                ids::USER_1,
                Behavior::Reference,
                CancelWireEdgeuse {
                    edge_keys: edge_keys.clone(),
                    saw_wire_edge: Arc::clone(&saw_wire_edge),
                },
            ))
            .unwrap();
        for key in edge_keys {
            state.attributes.add_attribute(key, attr_handle).unwrap();
        }
        for (eu, _) in b.edgeuses().iter() {
            state
                .attributes
                .add_attribute(notify_ref(EntityRef::Edgeuse(eu)).key, attr_handle)
                .unwrap();
        }

        let err = {
            let mut env = state.env(None);
            delete_faces_batch(&mut k, &mut b, &mut env, &side_faces, None)
        }
        .unwrap_err();
        assert!(err.is_cancelled(), "expected Cancelled, got {err:?}");
        assert!(saw_wire_edge.load(Ordering::SeqCst));
        // Every edge still listed in `edge_list` must resolve in the arena (the deleted
        // wire edge was compacted out even on the error exit).
        for e in p1::edges(&b, None).unwrap() {
            assert!(b.edge(e).is_ok(), "dangling edge {e:?} left in edge_list");
        }
        assert_eq!(p1::edges(&b, None).unwrap().len(), 11);
        // No surviving edge use may still point to a deleted edge, vertex use, or mate.
        for (eu, rec) in b.edgeuses().iter() {
            if let Some(e) = rec.edge {
                assert!(
                    b.edge(e).is_ok(),
                    "surviving edgeuse {eu:?} points to deleted edge {e:?}"
                );
            }
            if let Some(vu) = rec.vertexuse {
                assert!(
                    b.vertexuse(vu).is_ok(),
                    "surviving edgeuse {eu:?} points to deleted vertexuse {vu:?}"
                );
            }
            for neighbor in [rec.ccw, rec.cw].into_iter().flatten() {
                assert!(
                    b.edgeuse(neighbor).is_ok(),
                    "surviving edgeuse {eu:?} points to deleted neighbor {neighbor:?}"
                );
            }
        }
    }

    #[test]
    fn delete_faces_batch_compacts_face_list_when_face_destroy_is_cancelled() {
        use super::{delete_faces_batch, p1, Kernel, Point3, Result, SolidError};
        use crate::error::EntityRef;
        use crate::geom::attribute::{
            ids, Attribute, AttributeHandlers, AttributeView, Behavior, ObjectKey, Placement,
        };
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::loopuse::notify_ref;

        #[derive(Clone, Debug, PartialEq)]
        struct CancelFaceDestroy;
        impl AttributeHandlers for CancelFaceDestroy {
            fn destruction(
                &self,
                _view: &AttributeView<'_>,
                _deleted: ObjectKey,
            ) -> Result<Vec<Placement>> {
                Err(SolidError::cancelled("test::cancel_face_destroy"))
            }
        }

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b.set_editing_enabled(true);
        let faces = p1::faces(&b, None).unwrap();
        let target = faces[0];
        let next_face = faces[1];

        let mut state = ArenaNotifyState::new(&b);
        let h = state
            .attributes
            .insert(Attribute::application(
                ids::USER_1,
                Behavior::Reference,
                CancelFaceDestroy,
            ))
            .unwrap();
        state
            .attributes
            .add_attribute(notify_ref(EntityRef::Face(target)).key, h)
            .unwrap();

        let err = {
            let mut env = state.env(None);
            delete_faces_batch(&mut k, &mut b, &mut env, &[target, next_face], None)
        }
        .unwrap_err();
        assert!(err.is_cancelled(), "expected Cancelled, got {err:?}");
        // The cancelled face had its face uses removed, so its record and `face_list`
        // entry must both be gone; all remaining listed faces must resolve with live uses.
        assert!(b.face(target).is_err());
        let surviving = p1::faces(&b, None).unwrap();
        assert_eq!(surviving.len(), 5);
        assert!(!surviving.contains(&target));
        for f in surviving {
            let rec = b.face(f).unwrap();
            let fu = rec.faceuse.expect("surviving face must have a faceuse");
            assert!(b.faceuse(fu).is_ok());
        }
    }

    #[test]
    fn delete_faces_batch_matches_wire_split_shell_faceuse_order() {
        use super::{delete_face, delete_faces_batch, p1, DeleteFaceOptions, Kernel, Point3};
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p4::{delete_edge, delete_vertex, DeleteEnv};
        use crate::topology::edge;
        use crate::topology::face::p4 as face4;
        use crate::topology::integrity::derived_shell_faces;
        use crate::topology::shell::ShellMembers;
        use crate::topology::topology_traverser::{face_edges, Marks};
        use crate::topology::vertex;

        // Build two identical boxes and delete three faces meeting at one corner so the
        // resulting dangling wire chain splits off the surviving solid shell during wire
        // deletion. Batch deletion must leave the same shell face-use order and cached
        // `Shell::faces` as the per-entity loop.
        let mut k_batch = Kernel::default();
        let mut b_batch = create_box(&mut k_batch, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b_batch.set_editing_enabled(true);

        let mut k_loop = Kernel::default();
        let mut b_loop = create_box(&mut k_loop, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        b_loop.set_editing_enabled(true);

        let del_batch: Vec<_> = p1::faces(&b_batch, None)
            .unwrap()
            .into_iter()
            .take(3)
            .collect();
        let del_loop: Vec<_> = p1::faces(&b_loop, None)
            .unwrap()
            .into_iter()
            .take(3)
            .collect();

        {
            let mut state = ArenaNotifyState::new(&b_batch);
            let mut env = state.env(None);
            delete_faces_batch(&mut k_batch, &mut b_batch, &mut env, &del_batch, None).unwrap();
        }
        {
            let mut state = ArenaNotifyState::new(&b_loop);
            let mut env = state.env(None);
            let mut marks = Marks::default();
            let mut edges = Vec::new();
            let mut verts = Vec::new();
            for &f in &del_loop {
                for e in face_edges(&b_loop, f).unwrap() {
                    if !edges.contains(&e) {
                        edges.push(e);
                    }
                }
                for v in face4::vertices(&b_loop, f, None, false, None).unwrap() {
                    if !verts.contains(&v) {
                        verts.push(v);
                    }
                }
                delete_face(
                    &mut k_loop,
                    &mut b_loop,
                    &mut env,
                    &mut marks,
                    f,
                    DeleteFaceOptions::default(),
                )
                .unwrap();
            }
            for e in edges {
                if edge::is_wire(&b_loop, e).unwrap() {
                    let mut del = DeleteEnv::from_notify(&mut env);
                    delete_edge(&mut k_loop, &mut b_loop, &mut del, e, None).unwrap();
                }
            }
            for v in verts {
                if vertex::is_shell_vertex(&b_loop, v).unwrap() {
                    let mut del = DeleteEnv::from_notify(&mut env);
                    delete_vertex(&mut k_loop, &mut b_loop, &mut del, v).unwrap();
                }
            }
        }

        let batch_shells = p1::shells(&mut k_batch, &b_batch, None).unwrap();
        let loop_shells = p1::shells(&mut k_loop, &b_loop, None).unwrap();
        assert_eq!(batch_shells.len(), loop_shells.len());
        assert_eq!(batch_shells.len(), 1);

        let batch_fus = match &b_batch.shell(batch_shells[0]).unwrap().members {
            ShellMembers::Faceuses(list) => list.clone(),
            other => panic!("expected face-use shell, got {other:?}"),
        };
        let loop_fus = match &b_loop.shell(loop_shells[0]).unwrap().members {
            ShellMembers::Faceuses(list) => list.clone(),
            other => panic!("expected face-use shell, got {other:?}"),
        };
        assert_eq!(batch_fus, loop_fus);
        assert_eq!(
            b_batch.shell(batch_shells[0]).unwrap().faces,
            derived_shell_faces(&b_batch, batch_shells[0]).unwrap()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
