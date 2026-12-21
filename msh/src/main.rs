//! The standalone msh window: a `Window` around `MshView{}`.

pub use makepad_widgets;
use makepad_app_msh::MshView;
use makepad_widgets::*;

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "Makepad Shell"
                window.inner_size: vec2(1040, 760)
                pass.clear_color: mod.theme.color_bg_app
                body +: {
                    padding: 0 spacing: 0
                    msh := MshView{}
                }
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        makepad_wm_api::set_title(cx, "Makepad Shell");
        if let Some(mut view) = self.ui.widget(cx, ids!(msh)).borrow_mut::<MshView>() {
            view.ensure_started(cx);
        }
    }

    fn handle_actions(&mut self, _cx: &mut Cx, _actions: &Actions) {}
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        makepad_widgets::script_mod(vm);
        makepad_app_msh::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if let Event::Custom(json) = event {
            if let Some(makepad_wm_api::WmEvent::CloseRequested) = makepad_wm_api::WmEvent::parse(json) {
                if let Some(mut view) = self.ui.widget(cx, ids!(msh)).borrow_mut::<MshView>() {
                    view.shutdown(cx);
                }
                cx.quit();
                return;
            }
        }
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}

#[cfg(test)]
mod desktop_style_tests {
    include!("../../../../widgets/tests/support/app_style.rs");
}
