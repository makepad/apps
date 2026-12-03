
    use super::*;
    use crate::geom::context::NotifyCallback;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct Event {
        pub(crate) callback: &'static str,
        pub(crate) operation: NotifyOperation,
        pub(crate) caller: ObjectRef,
        pub(crate) data: [Option<ObjectRef>; 3],
    }

    #[derive(Debug)]
    struct Callback {
        name: &'static str,
        events: Arc<Mutex<Vec<Event>>>,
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
            self.events.lock().unwrap().push(Event {
                callback: self.name,
                operation,
                caller,
                data: [data1, data2, data3],
            });
            Ok(())
        }

        fn as_any(&self) -> Option<&dyn core::any::Any> {
            Some(self)
        }
    }

    pub(crate) fn install(context: &mut Context) -> Arc<Mutex<Vec<Event>>> {
        let events = Arc::new(Mutex::new(Vec::new()));
        context.set_user_notify_callback(Some(Box::new(Callback {
            name: "user",
            events: Arc::clone(&events),
        })));
        context.set_sys_notify_callback(Some(Box::new(Callback {
            name: "system",
            events: Arc::clone(&events),
        })));
        events
    }

    pub(crate) fn assert_installed(context: &Context, events: &Arc<Mutex<Vec<Event>>>) {
        for (name, callback) in [
            ("user", context.user_notify_callback()),
            ("system", context.sys_notify_callback()),
        ] {
            let callback = callback
                .unwrap()
                .as_any()
                .unwrap()
                .downcast_ref::<Callback>()
                .unwrap();
            assert_eq!(callback.name, name);
            assert!(Arc::ptr_eq(&callback.events, events));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
