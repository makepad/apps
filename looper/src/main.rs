pub use makepad_widgets;
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::{ServiceCall, ToolResult};
use makepad_app_looper::{
    ai,
    state::{state_path, State},
    view::{LooperAction, LooperView},
    wants_mute,
};
use makepad_widgets::*;
use std::fs;
use std::path::Path;

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "Looper"
                window.inner_size: vec2(960, 540)
                show_caption_bar: false
                chrome: WindowChrome.None
                drag: WindowDrag.Window
                double_click: WindowDoubleClick.Fullscreen
                pass +: { clear_color: #x000000 }
                body +: { looper := LooperView{} }
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    clients_shown: Option<bool>,
    #[rust]
    state: State,
    #[rust]
    dirty: bool,
    #[rust]
    save_timer: Timer,
    #[rust]
    ai_port: Option<AiServicePort>,
    #[rust]
    ai_context: String,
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
                    let result = self.ai_answer(cx, &call);
                    if let Some(port) = self.ai_port.as_ref() {
                        port.reply(result);
                    }
                }
                PortEvent::Cancel { .. } | PortEvent::ChatOpen { .. } => {}
                PortEvent::Subscribe { .. } | PortEvent::Unsubscribe { .. } => {}
            }
        }
    }

    fn ai_answer(&mut self, cx: &mut Cx, call: &ServiceCall) -> ToolResult {
        let widget = self.ui.widget(cx, ids!(looper));
        let Some(mut view) = widget.borrow_mut::<LooperView>() else {
            return ToolResult::unavailable(&call.call_id, "the looper is gone");
        };
        let mut now = view.snapshot(cx);
        match ai::parse(call, &now) {
            Err(refused) => return refused,
            Ok(ai::Command::State) => {}
            Ok(ai::Command::Play(playing)) => {
                view.set_playing(cx, playing);
                now.playing = playing;
            }
            Ok(ai::Command::Sound { percent, muted }) => {
                view.choose_sound(cx, percent.map(|p| p / 100.0), muted);
                now.volume_pct = percent.map_or(now.volume_pct, |p| p.round() as i32);
                now.muted = muted.unwrap_or(now.muted);
            }
        }
        // The platform player answers later: report what was asked of it.
        ai::state_result(&call.call_id, &now)
    }

    /// Told only when the clip or its play state changes.
    fn refresh_ai_context(&mut self, cx: &mut Cx) {
        let Some(port) = self.ai_port.as_ref() else { return };
        let widget = self.ui.widget(cx, ids!(looper));
        let Some(view) = widget.borrow::<LooperView>() else { return };
        let text = ai::context(&view.snapshot(cx));
        if text != self.ai_context {
            port.set_context(&text);
            self.ai_context = text;
        }
    }

    fn mark_dirty(&mut self, cx: &mut Cx) {
        self.dirty = true;
        if self.save_timer.is_empty() {
            self.save_timer = cx.start_timeout(1.0);
        }
    }

    fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let Some(path) = state_path() else {
            log!("looper: cannot save state: no app data directory");
            return;
        };
        let dir = path.parent().expect("state.txt is inside the looper data directory");
        match fs::create_dir_all(dir).and_then(|()| fs::write(&path, self.state.serialize())) {
            Ok(()) => self.dirty = false,
            Err(err) => log!("looper: cannot save state: {err}"),
        }
    }
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        self.state = state_path().and_then(|path| fs::read_to_string(path).ok())
            .map(|text| State::parse(&text)).unwrap_or_default();
        if let (Some((x, y)), Some((w, h))) = (self.state.position, self.state.size) {
            self.ui.window(cx, ids!(main_window)).configure_window(
                cx, dvec2(w, h), dvec2(x, y), self.state.fullscreen, "Looper".into(),
            );
        }
        self.ai_port = AiServicePort::open(cx, ai::manifest());
        let argv: Vec<String> = std::env::args().skip(1).collect();
        if let Some(mut looper) = self.ui.widget(cx, ids!(looper)).borrow_mut::<LooperView>() {
            looper.set_last_played(self.state.path.clone());
            looper.set_volume(cx, self.state.volume, self.state.muted);
            if wants_mute(&argv, |key| std::env::var(key).ok()) {
                looper.force_mute(cx);
            }
            if let Some(path) = argv.iter().find(|arg| !arg.starts_with("--")) {
                let path = Path::new(path);
                // A later launch may have a different working directory.
                let absolute = if path.is_relative() && path.is_file() {
                    std::env::current_dir().ok().map(|dir| dir.join(path))
                } else {
                    None
                };
                looper.open(cx, absolute.as_deref().unwrap_or(path));
            } else if let Some(path) = self.state.path.as_deref().filter(|path| path.is_file()) {
                looper.open(cx, path);
            }
        }
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let window = self.ui.window(cx, ids!(main_window));
        for action in actions {
            let Some(action) = action.as_widget_action() else { continue };
            match action.cast() {
                LooperAction::ToggleFullscreen => window.toggle_fullscreen(cx),
                LooperAction::LeaveFullscreenOrQuit => {
                    if window.is_fullscreen(cx) {
                        window.restore(cx);
                    } else {
                        cx.quit();
                    }
                }
                LooperAction::Changed { path, volume, muted } => {
                    if self.state.path != path || self.state.volume != volume || self.state.muted != muted {
                        self.state.path = path;
                        self.state.volume = volume;
                        self.state.muted = muted;
                        self.mark_dirty(cx);
                    }
                }
                LooperAction::None => {}
            }
        }
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        makepad_widgets::script_mod(vm);
        makepad_app_looper::view::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        self.drain_ai_port(cx, event);
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
        // Playback reports arrive as actions, a key or click toggle as its
        // release, the decode error on its own.
        if matches!(event, Event::Actions(_) | Event::KeyUp(_) | Event::MouseUp(_) | Event::VideoDecodingError(_)) {
            self.refresh_ai_context(cx);
        }

        if self.save_timer.is_event(event).is_some() {
            self.save_timer = Timer::empty();
            self.save();
        } else if matches!(event, Event::Shutdown) {
            self.save();
        }

        let looper = self.ui.widget(cx, ids!(looper));
        let Some(mut view) = looper.borrow_mut::<LooperView>() else { return };
        let window = self.ui.window(cx, ids!(main_window));
        if let Event::WindowGeomChange(change) = event {
            if window.window_id() == Some(change.window_id) {
                let geom = &change.new_geom;
                let next = self.state.with_geom(
                    (geom.position.x, geom.position.y),
                    (geom.inner_size.x, geom.inner_size.y),
                    geom.is_fullscreen,
                );
                if next != self.state {
                    self.state = next;
                    self.mark_dirty(cx);
                }
                view.set_fullscreen(cx, geom.is_fullscreen);
            }
        }
        let shown = view.controls_shown(cx);
        if self.clients_shown != Some(shown) {
            let clients = view.drag_clients(cx);
            window.set_drag_clients(cx, clients);
            self.clients_shown = Some(shown);
        }
    }
}
