
    use super::*;
    use crate::curve::line::Line;
    use crate::math::Point3;
    use crate::Kernel;

    #[test]
    fn independent_context_numeric_identity_collision_does_not_alias_live_objects() {
        let mut a = Kernel::default();
        let mut b = Kernel::default();
        let mut first = InsertionCurves::default();
        let mut second = InsertionCurves::default();
        let curve = || {
            Curve::from(Line::from_points(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                3,
            ))
        };
        let one = first.insert(&mut a.context, curve()).unwrap();
        let two = second.insert(&mut b.context, curve()).unwrap();
        assert_eq!(one.slot, two.slot);
        assert_eq!(one.identity, two.identity);
        assert_ne!(one.instance, two.instance);
        assert!(first.get(two).is_none());
        assert!(second.get(one).is_none());
        assert!(first.get(one).is_some());
        assert!(second.get(two).is_some());
        // Growing the owner vector must not invalidate an existing live object.
        for _ in 0..64 {
            first.insert(&mut a.context, curve()).unwrap();
        }
        assert!(first.get(one).is_some());
    }

    #[test]
    fn destroyed_temporary_curve_notifies_clears_attributes_and_stops_resolving() {
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::geom::context::NotifyCallback;
        use std::sync::{Arc, Mutex};
        #[derive(Debug)]
        struct Capture(Arc<Mutex<Vec<(NotifyOperation, ObjectRef)>>>);
        impl NotifyCallback for Capture {
            fn execute(
                &mut self,
                op: NotifyOperation,
                caller: ObjectRef,
                _one: Option<ObjectRef>,
                _two: Option<ObjectRef>,
                _three: Option<ObjectRef>,
            ) -> Result<()> {
                self.0.lock().unwrap().push((op, caller));
                Ok(())
            }
        }
        let mut k = Kernel::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(Capture(events.clone()))));
        let mut store = InsertionCurves::default();
        let mut attributes = AttributeStore::default();
        let line = |x: f64| {
            Curve::from(Line::from_points(
                Point3::new(x, 0.0, 0.0),
                Point3::new(x + 1.0, 0.0, 0.0),
                3,
            ))
        };
        let kept = store.insert(&mut k.context, line(0.0)).unwrap();
        let temporary = store.insert(&mut k.context, line(5.0)).unwrap();
        let attribute = attributes
            .insert(Attribute::long(7, 1, Behavior::StandaloneCopy))
            .unwrap();
        attributes
            .add_attribute(temporary.identity.key, attribute)
            .unwrap();
        store
            .destroy(&mut k.context, &mut attributes, temporary)
            .unwrap();
        // ~SmCurve: Notify(SM_NO_DESTRUCTION, this, NULL, NULL) reaches the context.
        assert!(events
            .lock()
            .unwrap()
            .contains(&(NotifyOperation::Destruction, temporary.identity)));
        // ~SmAObject: ClearAttributes.
        assert!(attributes.attributes(temporary.identity.key).is_empty());
        assert!(store.get(temporary).is_none());
        assert!(store.checked(temporary).is_err());
        assert!(store
            .destroy(&mut k.context, &mut attributes, temporary)
            .is_err());
        // The other copy and later insertions keep their own slots.
        assert!(store.get(kept).is_some());
        let later = store.insert(&mut k.context, line(9.0)).unwrap();
        assert_ne!(later.slot, temporary.slot);
        assert_eq!(store.live().count(), 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
