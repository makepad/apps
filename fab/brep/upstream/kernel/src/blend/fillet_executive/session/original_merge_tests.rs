
    use super::*;
    use crate::geom::context::MarkType;
    use crate::math::Point3;

    #[test]
    fn actual_box_merge_copies_real_e_users_and_keeps_managed_body_alive() {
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
        let mut output = OriginalSurfaceDeletion::default();
        session
            .with_filleting_context(&mut k, |session, k| {
                session.create_fillet_brep(k, None)?;
                session.shrink_fillet_faces(k)?;
                session.insert_fillet_intersection_topology(k)?;
                assert!(session.executive.topo_edges.is_empty());
                let Some(FilletObject::Attribute(e)) = session.executive.edge_attribute else {
                    panic!("missing actual E");
                };
                let source_edges = p1::edges(session.intermediate_brep().unwrap(), None)?;
                let source_users: Vec<_> = source_edges
                    .iter()
                    .map(|edge| {
                        session
                            .intermediate_identity(EntityRef::Edge(*edge))
                            .unwrap()
                            .key
                    })
                    .collect();
                assert_eq!(session.attributes().users(e)?, source_users);
                let editing = session.target().editing_enabled();
                session.trim_delete_and_merge_fillet_faces(k, &mut output)?;
                assert_eq!(session.target().editing_enabled(), editing);
                assert_eq!(session.target().key(), key);
                assert_eq!(p1::vertices(session.target(), None)?.len(), 14);
                let target_edges = p1::edges(session.target(), None)?;
                assert_eq!(target_edges.len(), 19);
                let target_faces = p1::faces(session.target(), None)?;
                assert_eq!(target_faces.len(), 7);
                assert_eq!(
                    p1::vertices(session.intermediate_brep().unwrap(), None)?.len(),
                    4
                );
                assert_eq!(
                    p1::edges(session.intermediate_brep().unwrap(), None)?.len(),
                    4
                );
                let source_face = p1::faces(session.intermediate_brep().unwrap(), None)?[0];
                let target_face = *target_faces.last().unwrap();
                let source = session
                    .intermediate_brep()
                    .unwrap()
                    .face(source_face)?
                    .surface
                    .as_ref()
                    .unwrap();
                let copied = session
                    .target()
                    .face(target_face)?
                    .surface
                    .as_ref()
                    .unwrap();
                assert_eq!(source.type_code(), 15012);
                assert_eq!(copied.type_code(), 15012);
                assert!(!std::ptr::eq(source, copied));
                assert_eq!(
                    source.owner(),
                    Some(session.intermediate_identity(EntityRef::Face(source_face))?)
                );
                assert_eq!(
                    copied.owner(),
                    Some(session.target_identity(EntityRef::Face(target_face)))
                );
                let mut expected = source_users;
                expected.extend(
                    target_edges
                        .iter()
                        .skip(15)
                        .map(|edge| session.target_identity(EntityRef::Edge(*edge)).key),
                );
                assert_eq!(session.attributes().users(e)?, expected);
                assert_eq!(
                    session.objects.merge_attributes.as_deref(),
                    Some([].as_slice())
                );
                assert_eq!(
                    session.executive.intersector.primary_brep(),
                    Some(FilletObject::Body(FilletBody::Target))
                );
                assert_eq!(
                    session.executive.intersector.other_brep(),
                    Some(FilletObject::IntermediateBrep)
                );
                for mark in [MarkType::Mark, MarkType::Mark2, MarkType::Mark3] {
                    assert!(!k.context.is_mark_locked(mark));
                }
                let epoch = k.context.current_mark(MarkType::Mark);
                assert!(session
                    .trim_delete_and_merge_fillet_faces(k, &mut output)
                    .is_err());
                assert_eq!(k.context.current_mark(MarkType::Mark), epoch);
                assert_eq!(session.attributes().users(e)?, expected);
                Ok(())
            })
            .unwrap();
        assert!(!k.context.doing_boolean());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
