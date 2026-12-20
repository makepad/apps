//! notes as a module: the window manager seats one isolate, one NotesView.

use crate::{
    model::{NoteId, NotesDocument},
    storage::{checkpoint, Draft, SaveMachine, RECOVERY_KEY},
    view::{acknowledge, NotesView},
};
use makepad_widgets::makepad_platform::storage::StorageHandle;
use std::collections::HashMap;
use makepad_ai_services::wire::{ServiceCall, ServiceManifest};
use makepad_app_module::*;
use makepad_widgets::widget_async::{current_splash_vm_id, with_isolate};
use makepad_widgets::*;

pub struct NotesModule;

/// The one linked instance of the module description: immutable, no state.
pub static NOTES_MODULE: NotesModule = NotesModule;

impl AppModule for NotesModule {
    fn id(&self) -> &'static str {
        "notes"
    }

    fn label(&self) -> &'static str {
        "Notes"
    }

    fn register(&self, vm: &mut ScriptVm) {
        crate::script_mod(vm);
    }

    fn open_schema(&self) -> OpenSchema {
        OpenSchema::new(1)
    }

    fn create(&self, vm: &mut ScriptVm, _open: ValidatedOpen, handles: InstanceHandles) -> InstanceParts {
        let value = script_eval!(vm, {
            use mod.widgets.*
            NotesView {}
        });
        let root = WidgetRef::script_from_value(vm, value);
        if let Some(mut view) = root.borrow_mut::<NotesView>() {
            view.set_storage(handles.storage);
        }
        let shutdown_root = root.clone();
        let vm_id = vm.with_cx_mut(current_splash_vm_id);
        InstanceParts {
            root: root.clone(),
            executor: Box::new(NotesExecutor { root, vm_id }),
            shutdown: Box::new(move |vm| {
                if let Some(mut view) = shutdown_root.borrow_mut::<NotesView>() {
                    view.shutdown(vm.cx_mut());
                }
            }),
        }
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &["storage"]
    }
}

// A module loses its isolate as soon as shutdown returns. Retain only
// Rust data until storage has acknowledged the final revision. Failed
// writes and rejected drafts stay recoverable by the same namespace.
pub(crate) struct PendingClose {
    pub storage: StorageHandle,
    pub doc: NotesDocument,
    pub save: SaveMachine,
    pub drafts: HashMap<NoteId, Draft>,
    pub has_recovery: bool,
}

#[derive(Default)]
struct PendingSaves(HashMap<String, PendingClose>);

pub(crate) fn suspend(cx: &mut Cx, pending: PendingClose) {
    if !cx.has_global::<PendingSaves>() {
        cx.event_hooks.push(on_storage);
    }
    cx.global::<PendingSaves>().0.insert(pending.storage.namespace().into(), pending);
}

pub(crate) fn resume(cx: &mut Cx, namespace: &str) -> Option<PendingClose> {
    if !cx.has_global::<PendingSaves>() { return None; }
    cx.get_global::<PendingSaves>().0.remove(namespace)
}

pub(crate) fn preserve_at_exit(
    cx: &mut Cx,
    storage: &StorageHandle,
    doc: &NotesDocument,
    drafts: &HashMap<NoteId, Draft>,
) {
    match checkpoint(doc, drafts) {
        Ok(bytes) => { storage.set(cx, RECOVERY_KEY, bytes); }
        Err(_) => error!("Notes could not encode the recovery snapshot"),
    }
}

fn on_storage(cx: &mut Cx, event: &Event) {
    if matches!(event, Event::Shutdown) {
        for item in std::mem::take(&mut cx.get_global::<PendingSaves>().0).into_values() {
            preserve_at_exit(cx, &item.storage, &item.doc, &item.drafts);
        }
        return;
    }
    let Event::Storage(responses) = event else { return };
    for response in responses {
        let Some(mut pending) = resume(cx, &response.namespace) else { continue };
        acknowledge(cx, &pending.storage, &pending.doc, &mut pending.save, response);
        if !pending.save.is_saved() || !pending.drafts.is_empty() {
            suspend(cx, pending);
        } else if pending.has_recovery {
            pending.storage.delete(cx, RECOVERY_KEY);
        }
    }
}

struct NotesExecutor {
    root: WidgetRef,
    vm_id: SplashVmId,
}

impl ServiceExecutor for NotesExecutor {
    fn manifest(&self) -> ServiceManifest {
        crate::ai::manifest()
    }

    fn execute(&mut self, cx: &mut Cx, call: &ServiceCall) -> ExecOutcome {
        let result = self
            .root
            .borrow_mut::<NotesView>()
            .map(|mut view| with_isolate(cx, self.vm_id, |cx| view.ai_answer(cx, call)))
            .unwrap_or_else(|| makepad_ai_services::wire::ToolResult::unavailable(&call.call_id, "the notes app is gone"));
        ExecOutcome::Done(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_module_describes_itself_and_opens_empty() {
        let m = &NOTES_MODULE;
        assert_eq!(m.id(), "notes");
        assert_eq!(m.label(), "Notes");
        assert!(m.capabilities().contains(&"storage"));
        let schema = m.open_schema();
        assert_eq!(schema.version, 1);
        assert!(schema.empty_open().is_ok(), "no argument is required");
        assert!(
            schema.validate(r#"{"folder":"notes"}"#, &[]).is_err(),
            "the schema takes no arguments at all"
        );
    }

    #[test]
    fn the_module_mints_its_root_in_a_fresh_isolate() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        cx.with_vm(makepad_widgets::script_mod);
        let vm_id = cx.alloc_splash_vm_with_grants(HostGrants::LOCAL_RESOURCES, None);
        let storage = cx.storage("notes.test");
        let (replies, _upstream) = ReplySink::pair();
        let handles = InstanceHandles {
            scope: InstanceScope::new(1, 1),
            storage,
            viewport: Viewport { size: dvec2(320.0, 200.0) },
            replies,
        };
        let open = NOTES_MODULE.open_schema().empty_open().unwrap();
        let InstanceParts { root, executor, shutdown } = cx.with_script_vm_id(vm_id, |vm| {
            NOTES_MODULE.register(vm);
            let parts = NOTES_MODULE.create(vm, open, handles);
            assert!(vm.take_errors().is_empty(), "the isolate evaluated the view without errors");
            parts
        });
        assert!(root.borrow::<NotesView>().is_some(), "the root is a NotesView");

        let storage_b = cx.storage("notes.test.b");
        let (replies_b, _upstream_b) = ReplySink::pair();
        let handles_b = InstanceHandles {
            scope: InstanceScope::new(1, 2),
            storage: storage_b,
            viewport: Viewport { size: dvec2(320.0, 200.0) },
            replies: replies_b,
        };
        let open_b = NOTES_MODULE.open_schema().empty_open().unwrap();
        let InstanceParts { root: root_b, executor: executor_b, shutdown: shutdown_b } =
            cx.with_script_vm_id(vm_id, |vm| {
                let parts = NOTES_MODULE.create(vm, open_b, handles_b);
                assert!(vm.take_errors().is_empty(), "the second root evaluated without errors");
                parts
            });

        {
            let mut a = root.borrow_mut::<NotesView>().unwrap();
            a.set_query_text("alpha".to_string());
        }
        {
            let b = root_b.borrow::<NotesView>().unwrap();
            assert!(b.query().is_empty(), "two roots do not share mutable state");
        }
        {
            let a = root.borrow::<NotesView>().unwrap();
            assert_eq!(a.query(), "alpha");
        }

        cx.with_script_vm_id(vm_id, |vm| shutdown(vm));
        cx.with_script_vm_id(vm_id, |vm| shutdown_b(vm));
        drop(root);
        drop(root_b);
        drop(executor);
        drop(executor_b);
        cx.free_splash_vm(vm_id);
    }
}
