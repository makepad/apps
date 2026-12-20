//! finance — personal finance on Makepad, as a plain full-window app: one
//! window that is a desktop app when it is wide and a phone app when it is
//! narrow.
//!
//! The ledger, budgets, reports, charts and CSV import all live in the
//! library crate (`makepad_app_finance`), around one root widget
//! ([`makepad_app_finance::view::Finance`]); this binary is just a `Window`
//! around it, plus the one thing only a checkout-relative run needs: the
//! standalone database path. Run from the repo root and the file lives at
//! `local/finance/finance.db` — a first run fills it with a generated
//! household so there is something to click. The same crate's module
//! (`makepad_app_finance::module`) seats the same root in-process, one
//! instance per isolate, with the database under the shared makepad home
//! instead (see `Finance::set_db_path`).

pub use makepad_widgets;

use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_app_finance::{ai, chart, theme, view};
use makepad_widgets::*;

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.inner_size: vec2(1440, 900)
                pass.clear_color: vec4(0.051, 0.067, 0.09, 1.0)
                body +: {
                    finance := Finance{}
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
    /// Last summary sent as volatile context, so unchanged events stay quiet.
    #[rust]
    ai_context: String,
}

impl App {
    fn refresh_ai_context(&mut self, cx: &mut Cx) {
        let Some(port) = self.ai_port.as_ref() else { return };
        let finance = self.ui.widget(cx, ids!(finance));
        let Some(view) = finance.borrow::<view::Finance>() else { return };
        let text = view.ai_summary();
        if text != self.ai_context {
            port.set_context(&text);
            self.ai_context = text;
        }
    }

    fn drain_ai_port(&mut self, cx: &mut Cx, event: &Event) {
        let events = match self.ai_port.as_mut() {
            Some(port) => port.handle_event(cx, event),
            None => return,
        };
        for ev in events {
            match ev {
                PortEvent::Registered(_) => {
                    self.ai_context.clear();
                    self.refresh_ai_context(cx);
                }
                PortEvent::Call(call) => {
                    let result = self
                        .ui
                        .widget(cx, ids!(finance))
                        .borrow::<view::Finance>()
                        .map(|view| view.ai_answer(&call))
                        .unwrap_or_else(|| makepad_ai_services::wire::ToolResult::unavailable(&call.call_id, "finance is gone"));
                    if let Some(port) = self.ai_port.as_ref() {
                        port.reply(result);
                    }
                }
                PortEvent::Cancel { .. } | PortEvent::ChatOpen { .. } => {}
                PortEvent::Subscribe { .. } | PortEvent::Unsubscribe { .. } => {}
            }
        }
    }
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        // Only the standalone window, run from a checkout, uses this path;
        // every other host (the module) keeps `Finance`'s own default —
        // the makepad home's `finance/finance.db` — set in `module.rs`.
        if let Some(mut finance) = self.ui.widget(cx, ids!(finance)).borrow_mut::<view::Finance>() {
            finance.set_db_path(std::path::PathBuf::from("local/finance/finance.db"));
        }
        self.ai_port = AiServicePort::open(cx, ai::manifest());
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        crate::makepad_widgets::script_mod(vm);
        theme::install(vm);
        chart::script_mod(vm);
        view::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        self.drain_ai_port(cx, event);
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
        // The summary walks the ledger, so it is rebuilt only after input
        // or a finished background job, not on every draw or pointer move.
        if matches!(event, Event::Actions(_) | Event::Signal) {
            self.refresh_ai_context(cx);
        }
    }
}

#[cfg(test)]
mod desktop_style_tests {
    include!("../../../../widgets/tests/support/app_style.rs");
}
