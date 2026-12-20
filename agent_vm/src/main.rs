//! agent_vm: a coding agent in a hardware-isolated Linux micro-VM, in a
//! window. The panel itself is `AgentVmWidget` (src/widget.rs).

pub use makepad_widgets;
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::ToolResult;
use makepad_app_agent_vm::{ai, widget::AgentVmWidget};
use makepad_widgets::*;

app_main!(
    App,
    font_assets: [
        "makepad_widgets/resources/jetbrains_mono_variable.ttf",
        "makepad_widgets/resources/fa-solid-900.ttf",
        "makepad_widgets/resources/NotoColorEmoji.ttf",
        INTER_FONT_ASSET,
    ]
);

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.inner_size: vec2(1280, 800)
                window.title: "Agent VM"
                body +: {
                    agent_vm := AgentVmWidget{}
                }
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    ai_port: Option<AiServicePort>,
    /// the context last published to the assistant
    #[rust]
    ai_context: String,
}

impl App {
    fn drain_ai_port(&mut self, cx: &mut Cx, event: &Event) {
        let events = match self.ai_port.as_mut() {
            Some(port) => port.handle_event(cx, event),
            None => return,
        };
        let widget = self.ui.widget(cx, ids!(agent_vm));
        for event in events {
            match event {
                PortEvent::Registered(_) => self.ai_context.clear(),
                PortEvent::Call(call) => {
                    let facts = widget.borrow::<AgentVmWidget>().and_then(|w| w.ai_facts());
                    let (result, action) = match facts {
                        Some(facts) => ai::answer(&call, &facts),
                        None => (ToolResult::unavailable(&call.call_id, "the window is not ready"), None),
                    };
                    if let (Some(action), Some(mut widget)) = (action, widget.borrow_mut::<AgentVmWidget>()) {
                        widget.ai_press(cx, action);
                    }
                    if let Some(port) = self.ai_port.as_ref() {
                        port.reply(result);
                    }
                }
                PortEvent::Cancel { .. } | PortEvent::ChatOpen { .. } => {}
                PortEvent::Subscribe { .. } | PortEvent::Unsubscribe { .. } => {}
            }
        }
        // the VM worker signals its changes
        if !matches!(event, Event::Signal | Event::Actions(_)) {
            return;
        }
        if let Some(facts) = widget.borrow::<AgentVmWidget>().and_then(|w| w.ai_facts()) {
            let context = ai::context_line(&facts);
            if context != self.ai_context {
                if let Some(port) = self.ai_port.as_ref() {
                    port.set_context(&context);
                }
                self.ai_context = context;
            }
        }
    }
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        self.ai_port = AiServicePort::open(cx, ai::manifest());
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        crate::makepad_widgets::script_mod(vm);
        makepad_app_agent_vm::term_view::script_mod(vm);
        makepad_app_agent_vm::widget::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
        self.drain_ai_port(cx, event);
    }
}
