//! camera — the viewfinder, the shutter, the front/back switch and the last
//! shot, as a plain full-window Makepad app (the WM hosts it as an app of
//! its own; on the phone it is an icon on the home screen).

pub use makepad_widgets;
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::{ServiceCall, ToolResult};
use makepad_app_camera::ai;
use makepad_app_camera::view::{CameraAction, CameraView};
use makepad_widgets::*;

app_main!(App, font_assets: [INTER_FONT_ASSET, ROBOTO_FLEX_FONT_ASSET]);

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "Camera"
                window.inner_size: vec2(480, 860)
                pass +: {clear_color: #000}
                body +: {
                    padding: 0
                    spacing: 0
                    camera := CameraView{}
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
    #[rust]
    ai_context: String,
    /// `capture_photo` calls waiting for their shot: the shot and the call id.
    #[rust]
    ai_shots: Vec<(u64, String)>,
}

impl App {
    fn drain_ai_port(&mut self, cx: &mut Cx, event: &Event) {
        let Some(port) = self.ai_port.as_mut() else { return };
        for ev in port.handle_event(cx, event) {
            match ev {
                PortEvent::Registered(_) => {
                    self.ai_context = String::new();
                    self.refresh_ai_context(cx);
                }
                PortEvent::Call(call) => {
                    if let Some(result) = self.ai_answer(cx, &call) {
                        if let Some(port) = self.ai_port.as_ref() {
                            port.reply(result);
                        }
                    }
                }
                PortEvent::Cancel { call_id } => self.ai_shots.retain(|(_, id)| *id != call_id),
                PortEvent::ChatOpen { .. } => {}
                PortEvent::Subscribe { .. } | PortEvent::Unsubscribe { .. } => {}
            }
        }
    }

    /// `None` while a shot is still being written.
    fn ai_answer(&mut self, cx: &mut Cx, call: &ServiceCall) -> Option<ToolResult> {
        let widget = self.ui.widget(cx, ids!(camera));
        let Some(mut camera) = widget.borrow_mut::<CameraView>() else {
            return Some(ToolResult::unavailable(&call.call_id, "the camera is gone"));
        };
        let snapshot = camera.snapshot();
        match ai::parse(call) {
            Err(refused) => Some(refused),
            Ok(ai::Command::State) => Some(ai::state_result(&call.call_id, &snapshot)),
            Ok(ai::Command::ListDevices) => Some(ai::devices_result(&call.call_id, &snapshot)),
            Ok(ai::Command::Capture) => {
                if let Some(why) = ai::cannot_capture(&snapshot) {
                    return Some(ToolResult::unavailable(&call.call_id, why));
                }
                match camera.shoot(cx) {
                    Some(shot) => {
                        self.ai_shots.push((shot, call.call_id.clone()));
                        None
                    }
                    None => Some(ToolResult::failed(&call.call_id, "the shutter did not fire")),
                }
            }
        }
    }

    fn refresh_ai_context(&mut self, cx: &mut Cx) {
        let Some(port) = self.ai_port.as_ref() else { return };
        let widget = self.ui.widget(cx, ids!(camera));
        let Some(camera) = widget.borrow::<CameraView>() else { return };
        let text = ai::context(&camera.snapshot());
        if text != self.ai_context {
            port.set_context(&text);
            self.ai_context = text;
        }
    }
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        makepad_wm_api::set_title(cx, "Camera");
        self.ai_port = AiServicePort::open(cx, ai::manifest());
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let mut changed = false;
        for action in actions {
            let Some(widget_action) = action.as_widget_action() else { continue };
            match widget_action.cast::<CameraAction>() {
                CameraAction::Changed => changed = true,
                CameraAction::Shot { shot, result } => {
                    let Some(at) = self.ai_shots.iter().position(|(s, _)| *s == shot) else { continue };
                    let (_, call_id) = self.ai_shots.remove(at);
                    if let Some(port) = self.ai_port.as_ref() {
                        port.reply(ai::capture_result(&call_id, result));
                    }
                }
                CameraAction::None => {}
            }
        }
        if changed {
            self.refresh_ai_context(cx);
        }
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        makepad_widgets::script_mod(vm);
        makepad_app_camera::view::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        // The window manager asked politely: go now.
        if let Event::Custom(json) = event {
            if let Some(makepad_wm_api::WmEvent::CloseRequested) = makepad_wm_api::WmEvent::parse(json) {
                cx.quit();
                return;
            }
        }
        self.drain_ai_port(cx, event);
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}
