
    use super::*;
    use crate::geom::tol::USE_DEFAULT;
    use crate::math::Vec3;
    use crate::topology::brep::p3::{new_brep, topology_ref};
    use crate::SolidError;

    #[test]
    fn real_marker_copy_and_editing_are_scoped_on_all_results() {
        for enable_editing in [false, true] {
            for status in 0..3 {
                let mut k = Kernel::default();
                let mut target = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
                let shell = target.add_shell().unwrap();
                let first = target.add_face(shell).unwrap();
                let split = target.add_face(shell).unwrap();
                let serial = target.notify_serial().unwrap();
                target.set_editing_enabled(false);
                let mut attributes = AttributeStore::new();
                let unrelated = attributes
                    .insert(Attribute::new(55, Behavior::StandaloneReference))
                    .unwrap();
                attributes
                    .add_attribute(topology_ref(serial, EntityRef::Face(first)).key, unrelated)
                    .unwrap();
                let mut retained = None;
                let result = with_face_marker(
                    &mut attributes,
                    &mut target,
                    first,
                    if enable_editing { 777 } else { 778 },
                    enable_editing,
                    |attributes, target, marker| {
                        assert_eq!(target.editing_enabled(), enable_editing);
                        retained = Some(marker.attribute());
                        let copied = topology_ref(serial, EntityRef::Face(split));
                        attributes.copy(
                            marker.attribute(),
                            marker.original_face().key,
                            copied.key,
                        )?;
                        assert_eq!(
                            attributes.users(marker.attribute())?,
                            vec![marker.original_face().key, copied.key]
                        );
                        target.face_mut(first)?.tolerance = 0.125;
                        match status {
                            0 => Ok(()),
                            1 => Err(SolidError::sm_err("actual scope body")),
                            _ => Err(SolidError::unported(
                                "actual scope dependency",
                                "boolean.topology_intersector_p3",
                            )),
                        }
                    },
                );
                assert_eq!(result.is_ok(), status == 0);
                assert!(!target.editing_enabled());
                assert_eq!(target.face(first).unwrap().tolerance, 0.125);
                assert!(attributes.get(retained.unwrap()).is_none());
                assert_eq!(
                    attributes.attributes(topology_ref(serial, EntityRef::Face(first)).key),
                    vec![unrelated]
                );
                assert!(attributes
                    .attributes(topology_ref(serial, EntityRef::Face(split)).key)
                    .is_empty());
            }
        }
    }

    #[test]
    fn marker_users_that_are_not_base_faces_are_skipped() {
        let mut k = Kernel::default();
        let mut target = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let shell = target.add_shell().unwrap();
        let face = target.add_face(shell).unwrap();
        let vertex = target.add_vertex(Vec3::new(0., 0., 0.)).unwrap();
        let serial = target.notify_serial().unwrap();
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let pseudo_shell = pseudo.brep_mut().add_shell().unwrap();
        let pseudo_face = pseudo.brep_mut().add_face(pseudo_shell).unwrap();
        let pseudo_serial = pseudo.brep().notify_serial().unwrap();
        let attributes = AttributeStore::new();
        let access =
            TargetTopologyChanges::new(serial, &mut target, &mut pseudo, &attributes, &[], &[])
                .unwrap();
        let key = |serial, entity| topology_ref(serial, entity).key;
        assert_eq!(
            access
                .change_face(key(serial, EntityRef::Face(face)))
                .unwrap(),
            Some(FilletObject::Topology(
                FilletBody::Target,
                EntityRef::Face(face)
            ))
        );
        // `SM_CAST_PTR(SmFace, ..)` is NULL for other topology of the base B-rep, and
        // a destroyed face is no user upstream.
        for user in [
            key(serial, EntityRef::Vertex(vertex)),
            key(serial, EntityRef::Shell(shell)),
            key(serial, EntityRef::Face(FaceId::from_index(99))),
            ObjectKey(7),
        ] {
            assert_eq!(access.change_face(user).unwrap(), None);
        }
        // A face of another B-rep cannot carry the base face's marker.
        let error = access
            .change_face(key(pseudo_serial, EntityRef::Face(pseudo_face)))
            .unwrap_err();
        assert!(!error.is_unported());
    }

    #[test]
    fn actual_intersector_and_edge_users_keep_body_identity() {
        let mut k = Kernel::default();
        let mut target = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let a = target.add_vertex(Vec3::new(0., 0., 0.)).unwrap();
        let b = target.add_vertex(Vec3::new(1., 0., 0.)).unwrap();
        let target_edge = target.add_edge(a, b).unwrap();
        let mut session = FilletSession::new(&mut k, &mut target).unwrap();
        let mut intermediate = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let a = intermediate.add_vertex(Vec3::new(0., 1., 0.)).unwrap();
        let b = intermediate.add_vertex(Vec3::new(1., 1., 0.)).unwrap();
        let edge = intermediate.add_edge(a, b).unwrap();
        let other = intermediate.add_edge(b, a).unwrap();
        assert_eq!(target_edge, edge);
        session.objects.intermediate = Some(intermediate);
        {
            let state = session.insertion_state().unwrap();
            state.intersector.topology_deleted = true;
            let target_key = topology_ref(state.target_serial, EntityRef::Edge(target_edge)).key;
            let actual = topology_ref(
                state.intermediate.notify_serial().unwrap(),
                EntityRef::Edge(edge),
            )
            .key;
            assert_ne!(target_key, actual);
            state
                .attributes
                .add_attribute(target_key, state.edge_attribute)
                .unwrap();
            state
                .attributes
                .add_attribute(actual, state.edge_attribute)
                .unwrap();
            assert_eq!(
                edge_attribute_users(state.attributes, state.edge_attribute, state.intermediate)
                    .unwrap(),
                vec![edge]
            );
            assert!(has_edge_attribute(
                state.attributes,
                state.edge_attribute,
                state.intermediate,
                edge,
            )
            .unwrap());
            assert!(!has_edge_attribute(
                state.attributes,
                state.edge_attribute,
                state.intermediate,
                other,
            )
            .unwrap());
        }
        assert!(session.executive.intersector.topology_deleted);
        let result: Result<()> = session.with_insertion_geometry(&mut k, |_, ti, _| {
            ti.ignore_tangency = true;
            Err(SolidError::sm_err("actual component failure"))
        });
        assert!(result.is_err());
        assert!(session.executive.intersector.ignore_tangency);
        // Returning the real lease leaves the original Context usable.
        let mut slot = crate::geom::context::IdentitySlot::new();
        assert!(k.context.geometry_key(&mut slot).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
