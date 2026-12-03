
    use super::*;
    use crate::math::Point3;

    #[test]
    fn actual_box_selection_uses_retained_mates_and_releases_marks() {
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0., 0., 0.),
            10.,
            20.,
            30.,
        )
        .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        session
            .with_filleting_context(&mut k, |session, k| {
                session.create_fillet_brep(k, None)?;
                session.shrink_fillet_faces(k)?;
                session.insert_fillet_intersection_topology(k)?;
                let editing = session.target().editing_enabled();
                let mut selected = OriginalSurfaceSelection::default();
                session.select_original_fillet_surfaces(k, &mut selected)?;
                assert_eq!(session.target().editing_enabled(), editing);
                let fillet_faces = p1::faces(session.intermediate_brep().unwrap(), None)?;
                let target_faces = p1::faces(session.target(), None)?;
                let kept_labels: Vec<_> = selected
                    .kept
                    .iter()
                    .map(|face| {
                        fillet_faces
                            .iter()
                            .position(|candidate| candidate == face)
                            .unwrap()
                    })
                    .collect();
                let deleted_labels: Vec<_> = selected
                    .deleted
                    .iter()
                    .map(|face| {
                        target_faces
                            .iter()
                            .position(|candidate| candidate == face)
                            .unwrap()
                    })
                    .collect();
                // Native same-input owning traversal, not raw arena indices.
                assert_eq!(kept_labels, [0]);
                assert_eq!(deleted_labels, [3, 4, 7, 5]);
                for face in &selected.kept {
                    session.intermediate_brep().unwrap().face(*face)?;
                }
                for face in &selected.deleted {
                    session.target().face(*face)?;
                }
                for mark in [MarkType::Mark, MarkType::Mark2, MarkType::Mark3] {
                    assert!(!k.context.is_mark_locked(mark));
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn scoped_error_retains_body_qualified_marks_and_unlocks() {
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0., 0., 0.),
            1.,
            1.,
            1.,
        )
        .unwrap();
        let mut fillet = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(2., 0., 0.),
            1.,
            1.,
            1.,
        )
        .unwrap();
        crate::topology::brep::p3::notify_serial(&mut k.context, &mut fillet).unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session.objects.intermediate = Some(fillet);
        let target_face = session.objects.target.faces().ids().next().unwrap();
        let existing_key =
            topology_ref(session.objects.target_serial, EntityRef::Face(target_face)).key;
        let existing = session
            .objects
            .notification_records
            .or_default(existing_key);
        existing.set_user_index1(73);
        existing.mark(Some(&k.context), MarkType::Mark2);
        let prior_mark = existing.get_mark(MarkType::Mark2);
        let mut captured = None;
        let result: Result<()> =
            session.with_original_trim_marks(&mut k, |session, k, locks, serial| {
                let mark = locks[0].mark_type();
                assert!(k.context.is_mark_locked(mark));
                let face = session.objects.target.faces().ids().next().unwrap();
                session.objects.intermediate.as_ref().unwrap().face(face)?;
                let mut marks = TrimMarks {
                    records: &mut session.objects.notification_records,
                    fillet_serial: serial,
                    target_serial: session.objects.target_serial,
                };
                marks.mark(k, TrimOriginalBody::Fillet, Entity::Face(face), mark);
                assert!(!marks.is_marked(k, TrimOriginalBody::Target, Entity::Face(face), mark));
                captured = Some((
                    marks.key(TrimOriginalBody::Fillet, Entity::Face(face)),
                    mark,
                ));
                Err(invalid("defined continuation failure"))
            });
        assert!(result.is_err());
        let (key, mark) = captured.unwrap();
        assert!(!k.context.is_mark_locked(mark));
        assert!(session.objects.notification_records[&key].is_marked(&k.context, mark));
        let retained = &session.objects.notification_records[&existing_key];
        assert_eq!(retained.user_index1(), 73);
        assert_eq!(retained.get_mark(MarkType::Mark2), prior_mark);
    }
    #[test]
    fn foreign_context_rejects_before_lock_or_mark_mutation() {
        let mut k = Kernel::default();
        let mut foreign = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0., 0., 0.),
            1.,
            1.,
            1.,
        )
        .unwrap();
        let mut fillet = crate::primitive::api_primitives::create_box(
            &mut foreign,
            Point3::new(2., 0., 0.),
            1.,
            1.,
            1.,
        )
        .unwrap();
        crate::topology::brep::p3::notify_serial(&mut foreign.context, &mut fillet).unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session.objects.intermediate = Some(fillet);
        let count = session.objects.notification_records.len();
        let editing = session.target().editing_enabled();
        let mut selected = OriginalSurfaceSelection::default();
        assert!(session
            .select_original_fillet_surfaces(&mut k, &mut selected)
            .is_err());
        assert_eq!(session.objects.notification_records.len(), count);
        assert_eq!(session.target().editing_enabled(), editing);
        assert!(selected.kept.is_empty() && selected.deleted.is_empty());
        for mark in [MarkType::Mark, MarkType::Mark2, MarkType::Mark3] {
            assert!(!k.context.is_mark_locked(mark));
        }
    }
    #[test]
    fn qualified_deletion_list_keeps_equal_face_ids_and_error_prefix() {
        use crate::topology::Brep;
        struct RefuseDeletion<'a> {
            managed: &'a Brep,
            mark: MarkType,
        }
        impl OriginalSurfaceDeletionAccess<FilletObject> for RefuseDeletion<'_> {
            fn original_managed_faces(&self, body: FilletObject) -> Result<Vec<FilletObject>> {
                assert_eq!(body, FilletObject::IntermediateBrep);
                Ok(p1::faces(self.managed, None)?
                    .into_iter()
                    .map(|face| FilletObject::IntermediateTopology(EntityRef::Face(face)))
                    .collect())
            }
            fn original_delete_faces(
                &mut self,
                k: &mut Kernel,
                _: &mut crate::boolean::topology_intersector::p1::TopologyIntersector<FilletObject>,
                _: &[FilletObject],
            ) -> Result<()> {
                assert!(k.context.is_mark_locked(self.mark));
                Err(invalid("defined deletion callback refusal"))
            }
        }
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0., 0., 0.),
            1.,
            1.,
            1.,
        )
        .unwrap();
        let mut managed = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(2., 0., 0.),
            1.,
            1.,
            1.,
        )
        .unwrap();
        crate::topology::brep::p3::notify_serial(&mut k.context, &mut managed).unwrap();
        let target_face = p1::faces(&target, None).unwrap()[0];
        let managed_faces = p1::faces(&managed, None).unwrap();
        assert_eq!(target_face, managed_faces[0]);
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session.objects.intermediate = Some(managed);
        let kept: Vec<_> = managed_faces
            .iter()
            .skip(1)
            .map(|face| FilletObject::IntermediateTopology(EntityRef::Face(*face)))
            .collect();
        let original = FilletObject::Topology(FilletBody::Target, EntityRef::Face(target_face));
        let other = FilletObject::IntermediateTopology(EntityRef::Face(managed_faces[0]));
        let mut deleted = vec![original];
        let mut mark = None;
        let result = session.with_original_trim_marks(&mut k, |session, k, locks, _| {
            let actual_mark = locks[0].mark_type();
            mark = Some(actual_mark);
            session.executive.delete_original_surface_faces(
                k,
                &mut RefuseDeletion {
                    managed: session.objects.intermediate.as_ref().unwrap(),
                    mark: actual_mark,
                },
                FilletObject::IntermediateBrep,
                &kept,
                &mut deleted,
            )
        });
        assert!(result.is_err());
        assert_eq!(deleted, [original, other]);
        assert!(!k.context.is_mark_locked(mark.unwrap()));
        assert_eq!(p1::faces(session.target(), None).unwrap().len(), 6);
        assert_eq!(
            p1::faces(session.intermediate_brep().unwrap(), None)
                .unwrap()
                .len(),
            6
        );
    }
    #[test]
    fn actual_box_deletion_retains_issued_callbacks_and_releases_mark_scope() {
        use crate::geom::{
            context::NotifyCallback,
            object::{NotifyOperation, ObjectRef},
        };
        use std::sync::{Arc, Mutex};
        #[derive(Debug)]
        struct Capture(Arc<Mutex<Vec<ObjectRef>>>);
        impl NotifyCallback for Capture {
            fn execute(
                &mut self,
                _: NotifyOperation,
                caller: ObjectRef,
                one: Option<ObjectRef>,
                two: Option<ObjectRef>,
                three: Option<ObjectRef>,
            ) -> Result<()> {
                let mut calls = self.0.lock().unwrap();
                calls.push(caller);
                calls.extend([one, two, three].into_iter().flatten());
                Ok(())
            }
        }
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0., 0., 0.),
            10.,
            20.,
            30.,
        )
        .unwrap();
        let edge = target.edges().ids().next().unwrap();
        let key = target.key();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[edge], 0.5, 1, 1, 1.)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut output = OriginalSurfaceDeletion::default();
        let expected =
            session.target_identity(EntityRef::Brep(crate::topology::BrepId::from_index(0)));
        session
            .with_filleting_context(&mut k, |session, k| {
                session.create_fillet_brep(k, None)?;
                session.shrink_fillet_faces(k)?;
                session.insert_fillet_intersection_topology(k)?;
                let faces_before = p1::faces(session.target(), None)?;
                let editing = session.target().editing_enabled();
                let outer_epoch = k.context.current_mark(MarkType::Mark);
                let nested_epoch = k.context.current_mark(MarkType::Mark2);
                k.context
                    .set_user_notify_callback(Some(Box::new(Capture(Arc::clone(&calls)))));
                let result = session.trim_and_delete_original_fillet_faces(k, &mut output);
                assert_eq!(session.target().editing_enabled(), editing);
                result?;
                assert_eq!(output.kept.len(), 1);
                assert_eq!(output.deleted.len(), 4);
                for object in &output.deleted {
                    let FilletObject::Topology(FilletBody::Target, EntityRef::Face(face)) = object
                    else {
                        panic!("unexpected deletion role");
                    };
                    assert!(faces_before.contains(face));
                    // The existing safe arena retains unlinked records; native
                    // body membership is the owning face list, not arena lookup.
                    assert!(!p1::faces(session.target(), None)?.contains(face));
                }
                assert_eq!(p1::vertices(session.target(), None)?.len(), 10);
                assert_eq!(p1::edges(session.target(), None)?.len(), 15);
                assert_eq!(p1::faces(session.target(), None)?.len(), 6);
                assert_eq!(k.context.current_mark(MarkType::Mark) - outer_epoch, 2);
                assert_eq!(k.context.current_mark(MarkType::Mark2) - nested_epoch, 28);
                assert!(!session.executive.intersector.topology_deleted);
                assert_eq!(
                    p1::faces(session.intermediate_brep().unwrap(), None)?.len(),
                    1
                );
                assert_eq!(session.target().key(), key);
                for mark in [MarkType::Mark, MarkType::Mark2, MarkType::Mark3] {
                    assert!(!k.context.is_mark_locked(mark));
                }
                Ok(())
            })
            .unwrap();
        let calls = calls.lock().unwrap();
        let bodies: Vec<_> = calls
            .iter()
            .filter(|object| object.type_code == expected.type_code)
            .collect();
        assert!(!bodies.is_empty());
        assert!(bodies.iter().all(|object| **object == expected));
        assert!(!k.context.doing_boolean());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
