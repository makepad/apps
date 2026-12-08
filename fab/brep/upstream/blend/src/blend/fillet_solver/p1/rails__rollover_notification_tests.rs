
    use super::*;
    use crate::blend::fillet_geom::p1::{FilletBrep, FilletGeom, FilletGeomType, FilletVertex};
    use crate::blend::fillet_solver::p1::split_rail;
    use crate::geom::attribute::{AttributeStore, ObjectKey};
    use crate::geom::context::{Context as NotifyContext, NotifyCallback};
    use crate::geom::object::NotifyOperation;
    use crate::kernel::Kernel;
    use crate::math::Vec3;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone, PartialEq)]
    struct Event {
        system: bool,
        pub caller: ObjectRef,
        pub data: [Option<ObjectRef>; 3],
        observed_owner: Option<ObjectRef>,
    }
    #[derive(Debug)]
    struct Callback {
        system: bool,
        events: Arc<Mutex<Vec<Event>>>,
        owners: BTreeMap<ObjectKey, Option<ObjectRef>>,
    }
    impl NotifyCallback for Callback {
        fn execute(
            &mut self,
            operation: NotifyOperation,
            caller: ObjectRef,
            data1: Option<ObjectRef>,
            data2: Option<ObjectRef>,
            data3: Option<ObjectRef>,
        ) -> Result<()> {
            assert_eq!(operation, NotifyOperation::ChangeOwner);
            self.events.lock().unwrap().push(Event {
                system: self.system,
                caller,
                data: [data1, data2, data3],
                observed_owner: *self.owners.get(&caller.key).unwrap(),
            });
            // Native ignores callback failures, including dependency statuses.
            Err(SolidError::unported("test callback", "test"))
        }
        fn owner_link(&mut self, object: ObjectKey, owner: Option<ObjectRef>) {
            self.owners.insert(object, owner);
        }
    }

    fn rail(k: &mut Kernel) -> (FilletBrep, FilletGeomId, EdgeId, ObjectRef) {
        let mut fb = FilletBrep::new();
        k.context
            .brep_serial(fb.brep_mut().notify_identity_slot())
            .unwrap();
        let vertices = [Vec3::ZERO, Vec3::X].map(|point| {
            let v = fb.brep_mut().add_vertex(point).unwrap();
            fb.insert_fillet_vertex(v, FilletVertex::new(k, None));
            v
        });
        let edge = fb
            .make_fillet_edge(Some(vertices[0]), Some(vertices[1]), None)
            .unwrap();
        let serial = fb.brep().notify_serial().unwrap();
        let owner = crate::topology::brep::p3::topology_ref(serial, EntityRef::Edge(edge));
        let mut curve = Curve::from(crate::curve::line::Line::from_points(
            Vec3::ZERO,
            Vec3::X,
            3,
        ));
        curve.set_owner(Some(owner), None);
        let original = ObjectRef {
            type_code: curve.type_code(),
            key: k
                .context
                .geometry_key(curve.notify_identity_slot())
                .unwrap(),
        };
        fb.brep_mut().edge_mut(edge).unwrap().curve = Some(curve);
        fb.brep_mut().edge_mut(edge).unwrap().tolerance = 0.125;
        let geom = fb.add_geom(FilletGeom::new(k, None, FilletGeomType::Default).unwrap());
        (fb, geom, edge, original)
    }

    #[test]
    fn retained_scope_registers_fresh_body_and_preserves_error_prefix_without_foreign_rebinding() {
        let mut k = Kernel::default();
        k.context.set_doing_boolean(true);
        let mut pseudo = FilletBrep::new();
        assert_eq!(pseudo.brep().notify_serial(), None);
        let mut attributes = AttributeStore::default();
        let result: Result<()> = RetainedRailOwnership::with_context(
            &mut k,
            &mut pseudo,
            &mut attributes,
            |k, pseudo, ownership| {
                assert!(k.context.doing_boolean());
                assert!(ownership.context.doing_boolean());
                pseudo.brep_mut().add_vertex(Vec3::X)?;
                Err(SolidError::invalid_input(
                    "scope control",
                    "after actual write",
                ))
            },
        );
        assert!(result.is_err());
        assert_eq!(pseudo.brep().vertices().len(), 1);
        let serial = pseudo.brep().notify_serial().unwrap();
        assert_eq!(
            k.context
                .issued_brep_serial(pseudo.brep().notify_identity()),
            Some(serial)
        );
        assert!(k.context.doing_boolean());
        let mut foreign = Kernel::default();
        let mut foreign_body = FilletBrep::new();
        RetainedRailOwnership::with_context(
            &mut foreign,
            &mut foreign_body,
            &mut attributes,
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(foreign_body.brep().notify_serial(), Some(serial));
        let mut entered = false;
        assert!(RetainedRailOwnership::with_context(
            &mut foreign,
            &mut pseudo,
            &mut attributes,
            |_, _, _| {
                entered = true;
                Ok(())
            }
        )
        .is_err());
        assert!(!entered);
        assert_eq!(pseudo.brep().notify_serial(), Some(serial));
        assert_eq!(pseudo.brep().vertices().len(), 1);
        assert_eq!(
            k.context
                .issued_brep_serial(pseudo.brep().notify_identity()),
            Some(serial)
        );
    }

    #[test]
    fn rollover_split_notifies_actual_copy_before_owner_and_keeps_callback_failures_ignored() {
        let mut k = Kernel::default();
        let (mut fb, geom, old_edge, original) = rail(&mut k);
        let events = Arc::new(Mutex::new(Vec::new()));
        for system in [false, true] {
            let callback = Some(Box::new(Callback {
                system,
                events: events.clone(),
                owners: BTreeMap::new(),
            }) as Box<dyn NotifyCallback>);
            if system {
                k.context.set_sys_notify_callback(callback);
            } else {
                k.context.set_user_notify_callback(callback);
            }
        }
        let mut attributes = AttributeStore::default();
        let (_, new_edge) = NotifyContext::with_notification_context(&mut k, |k, context| {
            let mut ownership =
                RetainedRailOwnership::new(fb.brep(), &mut attributes, context).unwrap();
            split_rail(k, &mut fb, &mut ownership, geom, old_edge)
        })
        .unwrap()
        .unwrap();
        let installed = fb.brep().edge(new_edge).unwrap().curve.as_ref().unwrap();
        let actual = ObjectRef {
            type_code: installed.type_code(),
            key: installed.notify_key().unwrap(),
        };
        assert_ne!(actual, original);
        let owner = crate::topology::brep::p3::topology_ref(
            fb.brep().notify_serial().unwrap(),
            EntityRef::Edge(new_edge),
        );
        // Virtual Curve::copy constructs a fresh, unowned wrapper.
        let old_owner = None;
        assert_eq!(
            *events.lock().unwrap(),
            vec![
                Event {
                    system: false,
                    caller: actual,
                    data: [Some(owner), None, old_owner],
                    observed_owner: old_owner
                },
                Event {
                    system: true,
                    caller: actual,
                    data: [Some(owner), None, old_owner],
                    observed_owner: old_owner
                },
            ]
        );
        assert_eq!(installed.owner(), Some(owner));
        assert_eq!(fb.brep().edge(new_edge).unwrap().tolerance, 0.125);
        assert!(k.context.user_notify_callback().is_some());
        assert!(k.context.sys_notify_callback().is_some());
    }

    #[test]
    fn rollover_identity_refusal_retains_installed_copy_and_prior_topology_without_late_tolerance()
    {
        let mut k = Kernel::default();
        let (mut fb, geom, old_edge, _) = rail(&mut k);
        let old_vertices = fb.brep().vertices().len();
        let old_edges = fb.edge_list().len();
        let mut attributes = AttributeStore::default();
        let error = NotifyContext::with_notification_context(&mut k, |k, context| {
            let mut ownership =
                RetainedRailOwnership::new(fb.brep(), &mut attributes, context).unwrap();
            // A real active identity lease refuses issuance at the actual install.
            let lease = ownership.context.lend_notify().unwrap();
            let result = split_rail(k, &mut fb, &mut ownership, geom, old_edge);
            ownership.context.install_lease(lease);
            result
        })
        .unwrap()
        .unwrap_err();
        assert!(matches!(error, SolidError::InvalidInput { .. }));
        assert_eq!(fb.brep().vertices().len(), old_vertices + 1);
        assert_eq!(fb.edge_list().len(), old_edges + 1);
        let new_edge = *fb.edge_list().last().unwrap();
        let installed = fb.brep().edge(new_edge).unwrap();
        assert!(installed.curve.is_some());
        assert_eq!(installed.tolerance, 0.0);
        assert_eq!(installed.curve.as_ref().unwrap().owner(), None);
    }

    #[test]
    fn rollover_refuses_foreign_domain_even_with_equal_numeric_serial() {
        let mut k = Kernel::default();
        let (fb, _, _, _) = rail(&mut k);
        let mut foreign = Kernel::default();
        let mut other = Brep::new();
        foreign
            .context
            .brep_serial(other.notify_identity_slot())
            .unwrap();
        assert_eq!(fb.brep().notify_serial(), other.notify_serial());
        let mut attributes = AttributeStore::default();
        assert!(
            RetainedRailOwnership::new(fb.brep(), &mut attributes, &mut foreign.context).is_err()
        );
        assert!(attributes.attributes(ObjectKey(0)).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
