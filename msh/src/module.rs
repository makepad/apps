//! msh as a module: the app the window manager seats in a tile in-process.

use crate::app::MshView;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_app_module::*;
use makepad_widgets::*;

pub struct MshModule;

/// The one linked instance of the module description: immutable, no state.
pub static MSH_MODULE: MshModule = MshModule;

pub fn service_manifest() -> ServiceManifest {
    ServiceManifest::new(
        "msh",
        "Makepad Shell",
        "The shell. Read its working directory and last result, or put a command in the prompt for the person to review. It never runs a command on your behalf.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The working directory, running job ids and the last block's id, status, command and summary.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "draft",
        "Fill the prompt with an editable command. It is not executed; the person presses Enter or edits it.",
        r#"{"type":"object","properties":{"command":{"type":"string"}},"required":["command"]}"#,
        Risk::Act,
    ))
}

impl AppModule for MshModule {
    fn id(&self) -> &'static str {
        "msh"
    }

    fn label(&self) -> &'static str {
        "Makepad Shell"
    }

    fn register(&self, vm: &mut ScriptVm) {
        crate::script_mod(vm);
    }

    fn open_schema(&self) -> OpenSchema {
        OpenSchema::new(1)
    }

    fn create(&self, vm: &mut ScriptVm, _open: ValidatedOpen, _handles: InstanceHandles) -> InstanceParts {
        let value = script_eval!(vm, {
            use mod.widgets.*
            MshView {}
        });
        let root = WidgetRef::script_from_value(vm, value);
        let shutdown_root = root.clone();
        InstanceParts {
            root: root.clone(),
            executor: Box::new(MshExecutor { root }),
            shutdown: Box::new(move |vm| {
                if let Some(mut view) = shutdown_root.borrow_mut::<MshView>() {
                    view.shutdown(vm.cx_mut());
                }
            }),
        }
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &["clipboard"]
    }
}

struct MshExecutor {
    root: WidgetRef,
}

impl ServiceExecutor for MshExecutor {
    fn manifest(&self) -> ServiceManifest {
        service_manifest()
    }

    fn execute(&mut self, cx: &mut Cx, call: &ServiceCall) -> ExecOutcome {
        match self.root.borrow_mut::<MshView>() {
            Some(mut view) => view.ai_execute(cx, call),
            None => ExecOutcome::Done(ToolResult::unavailable(&call.call_id, "the shell is gone")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_module_describes_itself_and_only_reads_or_drafts() {
        assert_eq!((MSH_MODULE.id(), MSH_MODULE.label()), ("msh", "Makepad Shell"));
        assert!(MSH_MODULE.open_schema().empty_open().is_ok());
        let tools: Vec<(String, Risk)> = service_manifest().tools.into_iter().map(|t| (t.name, t.risk)).collect();
        assert_eq!(tools, [("state".to_owned(), Risk::Read), ("draft".to_owned(), Risk::Act)]);
    }
}
