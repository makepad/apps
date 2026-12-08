
    use super::*;
    use crate::curve::curve::Curve;
    use crate::geom::attribute::TagData;
    use crate::geom::context::NotifyCallback;
    use crate::math::Vec3;
    use crate::sweep::topology_sweep::SweepEntity;
    use std::sync::{Arc, Mutex};

    type Events = Arc<Mutex<Vec<(NotifyOperation, ObjectRef, Option<ObjectRef>)>>>;
    #[derive(Debug)]
    struct Log(Events);
    impl NotifyCallback for Log {
        fn execute(
            &mut self,
            operation: NotifyOperation,
            caller: ObjectRef,
            first: Option<ObjectRef>,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
        ) -> Result<()> {
            self.0.lock().unwrap().push((operation, caller, first));
            Ok(())
        }
    }

    fn models(shared: bool) -> (SweepStore<'static>, BrepId, BrepId, Events, Events) {
        let mut store = SweepStore::owned();
        let source_events = Arc::new(Mutex::new(Vec::new()));
        let dest_events = if shared {
            source_events.clone()
        } else {
            Arc::new(Mutex::new(Vec::new()))
        };
        let mut source_kernel = Kernel::default();
        source_kernel
            .context
            .set_user_notify_callback(Some(Box::new(Log(source_events.clone()))));
        let source_context = store.insert_kernel(source_kernel).unwrap();
        let dest_context = if shared {
            source_context
        } else {
            let mut k = Kernel::default();
            k.context
                .set_user_notify_callback(Some(Box::new(Log(dest_events.clone()))));
            store.insert_kernel(k).unwrap()
        };
        let source = store.create_brep(source_context).unwrap();
        let dest = store.create_brep(dest_context).unwrap();
        (store, source, dest, source_events, dest_events)
    }

    fn point(store: &mut SweepStore, body: BrepId, at: Vec3) -> crate::topology::VertexId {
        let region = store.infinite_region(body).unwrap();
        store.make_shell_vertex((body, region), at).unwrap().1 .1
    }

    #[test]
    fn copying_vertices_keeps_reference_attributes_and_notifies_the_source_context() {
        for shared in [false, true] {
            let (mut store, source, dest, source_events, dest_events) = models(shared);
            let vertex = point(&mut store, source, Vec3::new(1., 2., 3.));
            point(&mut store, dest, Vec3::new(9., 9., 9.));
            let source_key = store.object_ref(source, EntityRef::Vertex(vertex)).unwrap();
            let attribute = store
                .attributes_mut(source)
                .unwrap()
                .insert(Attribute::tag(
                    ids::TAG,
                    TagData {
                        primary_id: 19,
                        ..Default::default()
                    },
                    Behavior::Reference,
                ))
                .unwrap();
            store
                .attributes_mut(source)
                .unwrap()
                .add_attribute(source_key.key, attribute)
                .unwrap();
            source_events.lock().unwrap().clear();
            dest_events.lock().unwrap().clear();
            let copies = store.copy_vertices(source, &[vertex], dest).unwrap();
            assert_eq!(copies.len(), 1);
            let copy = copies[0];
            assert_eq!(
                store.brep(dest).unwrap().vertex(copy).unwrap().point,
                Vec3::new(1., 2., 3.)
            );
            let dest_key = store.object_ref(dest, EntityRef::Vertex(copy)).unwrap();
            assert_ne!(source_key, dest_key);
            assert_eq!(
                store
                    .attributes(dest)
                    .unwrap()
                    .find_attribute(dest_key.key, ids::TAG),
                Some(attribute)
            );
            assert_eq!(
                store.attributes(source).unwrap().users(attribute).unwrap(),
                vec![source_key.key, dest_key.key]
            );
            assert!(source_events.lock().unwrap().contains(&(
                NotifyOperation::Copy,
                source_key,
                Some(dest_key)
            )));
            if !shared {
                assert!(!dest_events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(op, _, _)| *op == NotifyOperation::Copy));
            }
            assert!(store
                .kernel(source)
                .unwrap()
                .context
                .user_notify_callback()
                .is_some());
            assert!(store
                .kernel(dest)
                .unwrap()
                .context
                .user_notify_callback()
                .is_some());
            store.remove_brep(source).unwrap();
            assert_eq!(
                store.attributes(dest).unwrap().users(attribute).unwrap(),
                vec![dest_key.key]
            );
        }
    }

    #[test]
    fn merging_a_body_copies_topology_without_consuming_the_source() {
        for shared in [false, true] {
            let (mut store, source, dest, source_events, _) = models(shared);
            let vertex = point(&mut store, source, Vec3::new(1., 2., 3.));
            store
                .add_tag(
                    SweepEntity::Vertex(source, vertex),
                    TagData {
                        primary_id: 31,
                        ..Default::default()
                    },
                )
                .unwrap();
            store.merge_brep(dest, source).unwrap();
            assert_eq!(store.brep(source).unwrap().vertices().len(), 1);
            let dest_vertices = bp::vertices(store.brep(dest).unwrap(), None).unwrap();
            assert_eq!(dest_vertices.len(), 1);
            assert_eq!(
                store
                    .tag(SweepEntity::Vertex(dest, dest_vertices[0]))
                    .unwrap()
                    .unwrap()
                    .primary_id,
                31
            );
            assert!(source_events
                .lock()
                .unwrap()
                .iter()
                .any(|(op, caller, _)| *op == NotifyOperation::Copy
                    && *caller == store.object_ref(source, EntityRef::Vertex(vertex)).unwrap()));
            assert!(store.contains_brep(source));
        }
    }

    #[test]
    fn merge_constructor_context_can_differ_from_the_primary_body_context() {
        let (mut store, source, dest, _, _) = models(false);
        let id = store.new_merge(source, dest, source, 0.1, 0.2).unwrap();
        assert_eq!(store.merge_operands(id).unwrap(), (dest, source));
        assert_eq!(
            store.merges[id.0 as usize].as_ref().unwrap().context,
            store.context_of(dest).unwrap()
        );
        store
            .copy_faces(source, &[], dest, id, &mut BTreeMap::new())
            .unwrap();
        store.delete_merge(id);
        assert!(store.contains_brep(source));
        assert!(store.contains_brep(dest));
        assert!(store.take_cleanup_errors().is_empty());
    }

    #[test]
    fn merge_lifetime_checks_aliases_and_released_handles() {
        let (mut store, source, dest, _, _) = models(false);
        assert!(store.new_merge(dest, dest, dest, 0.1, 0.2).is_err());
        let id = store.new_merge(dest, dest, source, 0.1, 0.2).unwrap();
        assert_eq!(store.merge_operands(id).unwrap(), (dest, source));
        assert!(store
            .copy_faces(dest, &[], source, id, &mut BTreeMap::new())
            .is_err());
        store
            .copy_faces(source, &[], dest, id, &mut BTreeMap::new())
            .unwrap();
        store.delete_merge(id);
        assert!(store.merge_operands(id).is_err());
        let next = store.new_merge(dest, dest, source, 0.1, 0.2).unwrap();
        assert_ne!(next, id);
        store.delete_brep(source);
        assert!(store.piecewise_merge(next, true, true).is_err());
        assert!(store.contains_brep(dest));
    }

    #[test]
    fn empty_piecewise_merge_keeps_both_operands_and_releases_marks() {
        for shared in [false, true] {
            let (mut store, source, dest, _, _) = models(shared);
            let result = store
                .with_merge(dest, dest, source, 0.1, 0.2, |store, id| {
                    store.piecewise_merge(id, true, true)
                })
                .unwrap();
            assert_eq!(result, dest);
            assert!(store.contains_brep(source));
            assert!(store.contains_brep(dest));
            assert!(store.merges.iter().all(Option::is_none));
        }
    }

    #[test]
    fn empty_union_runs_the_native_engine() {
        let (mut store, source, dest, _, _) = models(false);
        let id = store.new_merge(dest, dest, source, 0.1, 0.2).unwrap();
        assert_eq!(store.union(id).unwrap(), dest);
        assert!(store.contains_brep(dest));
        assert_eq!(store.brep(dest).unwrap().vertices().len(), 0);
        store.delete_merge(id);
        assert!(store.merges.iter().all(Option::is_none));
    }
    #[test]
    fn face_copy_keeps_the_canonical_edge_mates_and_constructs_native_topology() {
        use crate::curve::line::Line;
        use crate::geom::extent2d::Extent2d;
        use crate::surface::{plane::Plane, surface::Surface};
        let (mut store, source, dest, _, _) = models(false);
        let points = [Vec3::ZERO, Vec3::X, Vec3::new(1., 1., 0.), Vec3::Y];
        let region = store.infinite_region(source).unwrap();
        let vertices: Vec<_> = points
            .iter()
            .map(|p| point(&mut store, source, *p))
            .collect();
        let mut edgeuses = Vec::new();
        for i in 0..4 {
            let curve = Curve::from(
                Line::create_line_segment(3, points[i], points[(i + 1) % 4], None).unwrap(),
            );
            let interval = curve.natural_interval();
            let edge = store
                .make_wire_edge(
                    (source, region),
                    (source, vertices[i]),
                    (source, vertices[(i + 1) % 4]),
                    curve,
                    interval,
                    crate::nurbs::b_spline_surface_n_lib::p2::OrientType::Same,
                )
                .unwrap();
            edgeuses.push(
                crate::topology::edgeuse::p1::primary_edgeuse(store.brep(source).unwrap(), edge.1)
                    .unwrap()
                    .unwrap(),
            );
        }
        // Existing face input: assemble its arena links because MakeFaceTopology's
        // constructor tail is not ported. The copy must use the real MergeEdge port.
        let face = store
            .with_brep_mut(source, |_, b, face_keys, _| {
                use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
                use crate::topology::shell::{ShellMembers, ShellType};
                use crate::topology::{EdgeuseOwner, Faceuse, LoopEdge, Loopuse, LoopuseStart};
                let shell = crate::topology::edgeuse::p1::shell(b, edgeuses[0])?.unwrap();
                let face = b.add_face(shell)?;
                let mut surface = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
                surface.set_owner(Some(face_keys(face)));
                b.face_mut(face)?.surface = Some(surface);
                b.face_mut(face)?.uv_domain = Extent2d::from_bounds(0., 0., 1., 1.);
                let first = b.add_faceuse_record(Faceuse {
                    face: Some(face),
                    shell: Some(shell),
                    orientation: OrientType::Same,
                    ..Default::default()
                })?;
                let second = b.add_faceuse_record(Faceuse {
                    face: Some(face),
                    shell: Some(shell),
                    orientation: OrientType::Opposite,
                    mate: Some(first),
                    ..Default::default()
                })?;
                b.faceuse_mut(first)?.mate = Some(second);
                b.face_mut(face)?.faceuse = Some(first);
                let loop_edges = edgeuses
                    .iter()
                    .map(|eu| LoopEdge {
                        edge: b.edgeuse(*eu).unwrap().edge.unwrap(),
                        forward: true,
                    })
                    .collect();
                let loop_id = b.add_loop(face, loop_edges)?;
                let lu1 = b.add_loopuse_record(Loopuse {
                    faceuse: Some(first),
                    loop_: Some(loop_id),
                    orientation: OrientType::Same,
                    ..Default::default()
                })?;
                let lu2 = b.add_loopuse_record(Loopuse {
                    faceuse: Some(second),
                    loop_: Some(loop_id),
                    orientation: OrientType::Same,
                    mate: Some(lu1),
                    ..Default::default()
                })?;
                b.loopuse_mut(lu1)?.mate = Some(lu2);
                b.loop_mut(loop_id)?.loopuse = Some(lu1);
                b.faceuse_mut(first)?.loopuses.push(lu1);
                b.faceuse_mut(second)?.loopuses.push(lu2);
                let opposite: Vec<_> = edgeuses
                    .iter()
                    .rev()
                    .map(|eu| crate::topology::edgeuse::p1::mate(b, *eu).unwrap().unwrap())
                    .collect();
                for (lu, uses) in [(lu1, &edgeuses), (lu2, &opposite)] {
                    b.loopuse_mut(lu)?.start = LoopuseStart::Edgeuse(uses.first().copied());
                    for (i, eu) in uses.iter().enumerate() {
                        let record = b.edgeuse_mut(*eu)?;
                        record.owner = EdgeuseOwner::Loopuse(Some(lu));
                        record.ccw = Some(uses[(i + 1) % uses.len()]);
                        record.cw = Some(uses[(i + uses.len() - 1) % uses.len()]);
                    }
                }
                b.shell_mut(shell)?.shell_type = ShellType::Faceuse;
                b.shell_mut(shell)?.members = ShellMembers::Faceuses(vec![first, second]);
                Ok(face)
            })
            .unwrap();
        let merge = store.new_merge(dest, dest, source, 0.01, 0.1).unwrap();
        let mut mates = BTreeMap::new();
        let result = store.copy_faces(source, &[face], dest, merge, &mut mates);
        result.unwrap();
        assert_eq!(store.brep(dest).unwrap().faces().len(), 1);
        assert_eq!(store.brep(dest).unwrap().vertices().len(), 4);
        assert_eq!(mates.len(), 4);
        assert_eq!(store.brep(dest).unwrap().edges().len(), 4);
        for (from, to) in &mates {
            assert_eq!(
                store.brep(source).unwrap().edge(*from).unwrap().interval,
                store.brep(dest).unwrap().edge(*to).unwrap().interval
            );
        }
        assert!(store.contains_brep(source));
        store.delete_merge(merge);
    }
    #[test]
    fn scoped_merge_releases_native_temporary_bodies_on_error() {
        let (mut store, source, dest, _, _) = models(false);
        let mut temporary = None;
        let result: Result<()> = store.with_merge(dest, dest, source, 0.1, 0.2, |store, id| {
            store.run_merge(id, |k, driver| {
                temporary = Some(driver.new_face_brep(k, dest)?);
                Err(SolidError::sm_err("injected after native body allocation"))
            })
        });
        assert!(result.is_err());
        let temporary = temporary.unwrap();
        assert!(!store.contains_brep(temporary));
        assert!(store.contains_brep(source));
        assert!(store.contains_brep(dest));
        assert!(store.merges.iter().all(Option::is_none));
        assert!(store.take_cleanup_errors().is_empty());
        assert_ne!(store.new_brep(dest).unwrap(), temporary);
    }

    #[test]
    fn changing_operands_does_not_reuse_marks_from_another_body() {
        use crate::geom::context::ALL_MARKS;
        use crate::topology::topology_traverser::Entity;
        let (mut store, source, dest, _, _) = models(true);
        let original = point(&mut store, source, Vec3::ZERO);
        let replacement = store.new_brep(dest).unwrap();
        let replacement_vertex = point(&mut store, replacement, Vec3::X);
        assert_eq!(original, replacement_vertex, "arena indices can coincide");
        let mark = store.lock_mark(dest, ALL_MARKS).unwrap();
        store
            .with_merge(dest, dest, source, 0.1, 0.2, |store, id| {
                store.run_merge(id, |k, driver| {
                    driver
                        .session
                        .state
                        .other_marks
                        .mark(k, Entity::Vertex(original), mark);
                    assert!(driver.session.state.other_marks.is_marked(
                        k,
                        Entity::Vertex(original),
                        mark
                    ));
                    driver.set_operands(Some(dest), Some(replacement));
                    assert!(!driver.session.state.other_marks.is_marked(
                        k,
                        Entity::Vertex(replacement_vertex),
                        mark
                    ));
                    Ok(())
                })
            })
            .unwrap();
        store.unlock_mark(dest, mark).unwrap();
    }
    #[test]
    fn unwinding_a_merge_scope_releases_its_retained_temporary() {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let (mut store, source, dest, _, _) = models(false);
        let mut temporary = None;
        let panic = catch_unwind(AssertUnwindSafe(|| {
            let _: Result<()> = store.with_merge(dest, dest, source, 0.1, 0.2, |store, id| {
                store.run_merge(id, |k, driver| {
                    temporary = Some(driver.new_face_brep(k, dest)?);
                    panic!("injected caller panic after native allocation");
                })
            });
        }));
        assert!(panic.is_err());
        assert!(!store.contains_brep(temporary.unwrap()));
        assert!(store.contains_brep(source));
        assert!(store.contains_brep(dest));
        assert!(store.merges.iter().all(Option::is_none));
        assert!(store.take_cleanup_errors().is_empty());
    }
    #[derive(Debug)]
    struct PanicOnPreEdit;
    impl NotifyCallback for PanicOnPreEdit {
        fn execute(
            &mut self,
            operation: NotifyOperation,
            _: ObjectRef,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
        ) -> Result<()> {
            assert_ne!(
                operation,
                NotifyOperation::PreEdit,
                "injected caller callback panic"
            );
            Ok(())
        }
    }
    #[test]
    fn unwinding_a_boolean_returns_bodies_records_and_callbacks_to_the_store() {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let (mut store, source, dest, _, _) = models(false);
        let sv = point(&mut store, source, Vec3::new(10_000., 0., 0.));
        let dv = point(&mut store, dest, Vec3::new(10_001., 0., 0.));
        let merge = store.new_merge(dest, dest, source, 0.01, 0.1).unwrap();
        store
            .kernel_mut(dest)
            .unwrap()
            .context
            .set_user_notify_callback(Some(Box::new(PanicOnPreEdit)));
        let panic = catch_unwind(AssertUnwindSafe(|| {
            let _ = store.union(merge);
        }));
        assert!(panic.is_err());
        assert_eq!(
            store.brep(source).unwrap().vertex(sv).unwrap().point,
            Vec3::new(10_000., 0., 0.)
        );
        assert_eq!(
            store.brep(dest).unwrap().vertex(dv).unwrap().point,
            Vec3::new(10_001., 0., 0.)
        );
        assert!(store
            .kernel(dest)
            .unwrap()
            .context
            .user_notify_callback()
            .is_some());
        assert_eq!(store.merge_operands(merge).unwrap(), (dest, source));
        assert!(store.take_cleanup_errors().is_empty());
        store.delete_merge(merge);
    }

    #[test]
    fn a_merge_whose_other_body_was_consumed_refuses_further_calls_as_input() {
        use crate::boolean::merge::p3::PiecewiseAccess;
        use crate::error::{ErrorKind, SM_ERR_NULL_POINTER};
        let (mut store, source, dest, _, _) = models(true);
        let merge = store.new_merge(dest, dest, source, 0.1, 0.2).unwrap();
        // what a successful union leaves: the other body is gone from the session
        store
            .run_merge(merge, |_, driver| {
                driver.set_operands(Some(dest), None);
                Ok(())
            })
            .unwrap();
        for e in [
            store.merge_operands(merge).unwrap_err(),
            store.union(merge).unwrap_err(),
        ] {
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
            assert!(!e.is_defect(), "{e}");
            assert!(e.to_string().contains(CONSUMED_OTHER), "{e}");
            assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER), "{e}");
        }
        store.delete_merge(merge);
    }

    #[test]
    fn only_pairs_of_the_next_merge_operands_are_registered() {
        let [dest, face_brep, other] = [0, 1, 2].map(BrepId::from_index);
        // (final-result surface, new face B-rep surface): the next Merge can find it
        assert!(next_merge_pair(dest, Some(face_brep), dest, face_brep));
        // a user naming the original other's surface, a reversed pair, a pair on one
        // body, or no primary: upstream registers these but never matches them
        assert!(!next_merge_pair(dest, Some(face_brep), dest, other));
        assert!(!next_merge_pair(dest, Some(face_brep), other, face_brep));
        assert!(!next_merge_pair(dest, Some(face_brep), face_brep, dest));
        assert!(!next_merge_pair(dest, Some(dest), dest, dest));
        assert!(!next_merge_pair(dest, None, dest, face_brep));
    }

    #[test]
    fn registering_a_pair_outside_the_operands_succeeds_without_an_entry() {
        use crate::boolean::merge::p3::PiecewiseAccess;
        use crate::geom::extent2d::Extent2d;
        use crate::surface::plane::Plane;
        use crate::topology::{Face, ShellId};
        let (mut store, source, dest, _, _) = models(true);
        let third = store.new_brep(dest).unwrap();
        let face_of = |store: &mut SweepStore, body| {
            let face = store
                .brep_mut(body)
                .unwrap()
                .add_face_record(Face {
                    surface: Some(Plane::from_normal(Vec3::ZERO, Vec3::Z).into()),
                    uv_domain: Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                    ..Face::new(ShellId::from_index(0))
                })
                .unwrap();
            store.object_ref(body, EntityRef::Face(face)).unwrap()
        };
        let in_dest = face_of(&mut store, dest);
        let in_third = face_of(&mut store, third);
        store
            .with_merge(dest, dest, source, 0.1, 0.2, |store, id| {
                store.run_merge(id, |_, driver| {
                    // the session's primary is the destination itself: no pair of the
                    // next merge: both calls succeed (upstream registers them too)
                    driver.register_empty_ssi(in_dest, in_third)?;
                    driver.register_empty_ssi(in_third, in_dest)?;
                    Ok(())
                })
            })
            .unwrap();
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
