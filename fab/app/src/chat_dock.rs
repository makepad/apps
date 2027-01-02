//! Fab's native AI chat coordinator: connects the `fab.*` service ports, conversation turn
//! tracking, undo/layout buttons, viewport annotation marks, voice dictation, and F10 / `/ai`
//! requests directly to `FabShell`'s floating chat (`FabAiFloat`) — completely detached from
//! `makepad_app_shell`'s external splitter drawer.

use makepad_ai_services::engine::{ModelImage, ServiceRegistry};
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::state::{EngineState, Entry, LineFate, ToolStatus};
use makepad_ai_services::wire::{CallOrigin, ServiceManifest, TaskCard, ToolResult};
use makepad_ai_services::{Suggestion, Target};
use makepad_app_aichat::attach::Source;
use makepad_app_aichat::{AiChatPanel, AiChatPanelAction, MarksUi, TurnActions, TurnButton, VoiceUi};
use makepad_strict_json::Value;
use makepad_widgets::ai_slot::AiSlotRequests;
use makepad_widgets::*;
use picture::{Pixels, Waiting};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub mod picture {
    use makepad_widgets::*;

    pub const EDGE: usize = 1024;
    pub const GRAB_WAIT: f64 = 1.5;

    #[derive(Clone)]
    pub struct Pixels {
        pub width: usize,
        pub height: usize,
        pub rgba: Vec<u8>,
    }

    impl Pixels {
        pub fn fit(&self, edge: usize) -> Pixels {
            if self.width <= edge && self.height <= edge {
                return self.clone();
            }
            let scale = edge as f64 / self.width.max(self.height) as f64;
            let (w, h) = (((self.width as f64 * scale).round() as usize).max(1), ((self.height as f64 * scale).round() as usize).max(1));
            let mut rgba = vec![0u8; w * h * 4];
            for y in 0..h {
                let (y0, y1) = (y * self.height / h, ((y + 1) * self.height / h).max(y * self.height / h + 1).min(self.height));
                for x in 0..w {
                    let (x0, x1) = (x * self.width / w, ((x + 1) * self.width / w).max(x * self.width / w + 1).min(self.width));
                    let mut sum = [0u32; 4];
                    for sy in y0..y1 {
                        let row = sy * self.width * 4;
                        for sx in x0..x1 {
                            let p = &self.rgba[row + sx * 4..row + sx * 4 + 4];
                            for c in 0..4 {
                                sum[c] += p[c] as u32;
                            }
                        }
                    }
                    let n = ((y1 - y0) * (x1 - x0)).max(1) as u32;
                    let at = (y * w + x) * 4;
                    for c in 0..4 {
                        rgba[at + c] = (sum[c] / n) as u8;
                    }
                }
            }
            Pixels { width: w, height: h, rgba }
        }

        pub fn png(&self) -> Result<Vec<u8>, String> {
            Cx::encode_rgba_as_png(self.width as u32, self.height as u32, &self.rgba)
        }
    }

    fn grab(cx: &mut Cx, texture: &Texture) -> Result<ReadbackTicket, ReadbackError> {
        texture.read_back(cx, ReadbackRequest::default())
    }

    pub fn grabbed(cx: &mut Cx, ticket: ReadbackTicket) -> Option<Result<Pixels, String>> {
        let result = cx.try_take_texture_readbacks_for(&[ticket]).into_iter().next()?;
        Some(result.data.map_err(|error| format!("{error:?}")).map(|data| {
            let mut rgba = data[..result.width * result.height * 4].to_vec();
            for px in rgba.chunks_exact_mut(4) {
                px[3] = 255;
            }
            Pixels { width: result.width, height: result.height, rgba }
        }))
    }

    pub struct Waiting {
        pub ticket: Option<ReadbackTicket>,
        asking: Option<Texture>,
        wait_logged: bool,
        pub since: f64,
        pub failed: Option<String>,
    }

    impl Waiting {
        pub fn new(cx: &mut Cx, texture: Option<Texture>) -> Waiting {
            let failed = texture.is_none().then(|| "the viewer shows no picture yet".into());
            let mut waiting = Waiting { ticket: None, asking: texture, wait_logged: false, since: Cx::time_now(), failed };
            waiting.ask(cx);
            waiting
        }

        fn ask(&mut self, cx: &mut Cx) {
            let Some(texture) = &self.asking else { return };
            match grab(cx, texture) {
                Ok(ticket) => {
                    self.wait_logged = false;
                    self.asking = None;
                    self.ticket = Some(ticket);
                    self.since = Cx::time_now();
                }
                Err(ReadbackError::Backpressure) => {
                    if !self.wait_logged {
                        log!("chat: context readback request limit reached; picture for the turn waits");
                        self.wait_logged = true;
                    }
                    cx.new_next_frame();
                }
                Err(error) => {
                    self.asking = None;
                    self.failed = Some(format!("the picture could not be read ({error:?})"));
                }
            }
        }

        pub fn poll(&mut self, cx: &mut Cx) -> Option<Result<Pixels, String>> {
            self.ask(cx);
            if let Some(why) = &self.failed {
                return Some(Err(why.clone()));
            }
            let ticket = self.ticket?;
            if let Some(result) = grabbed(cx, ticket) {
                self.ticket = None;
                return Some(result);
            }
            if Cx::time_now() - self.since > GRAB_WAIT {
                cx.cancel_texture_readback(ticket);
                self.ticket = None;
                return Some(Err("the picture took too long to read".into()));
            }
            cx.new_next_frame();
            None
        }
    }
}

const LOOK_EVERY: f64 = 0.1;
const ALIVE_EVERY: f64 = 5.0;
const PROGRESS_EVERY: f64 = 0.25;

struct Inflight {
    port: usize,
    call_id: String,
    id: u64,
    last_alive: f64,
    last_sent: Option<(String, u16, Option<TaskCard>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatOut {
    Note(String),
    Propose { app: String, tool: String, prefill: String },
    Say(String),
    SayTracked { receipt: u64, words: String },
    /// Send a tracked prompt to the resident AI engine without unfolding the chat.
    SayTrackedQuiet { receipt: u64, words: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatSaid {
    Queued,
    Started(u64),
    Cancelled,
    Stopped,
    Failed,
    Refused(&'static str),
}

static NEXT_RECEIPT: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub struct ChatOutbox(Vec<ChatOut>);

impl ChatOutbox {
    #[allow(dead_code)]
    pub fn note(&mut self, line: String) {
        self.0.push(ChatOut::Note(line));
    }

    #[allow(dead_code)]
    pub fn propose(&mut self, app: &str, tool: &str, prefill: &Value) {
        self.0.push(ChatOut::Propose { app: app.to_string(), tool: tool.to_string(), prefill: prefill.to_json() });
    }

    #[allow(dead_code)]
    pub fn say(&mut self, words: String) {
        self.0.push(ChatOut::Say(words));
    }

    pub fn say_tracked(&mut self, words: String) -> u64 {
        let receipt = NEXT_RECEIPT.fetch_add(1, Ordering::Relaxed);
        self.0.push(ChatOut::SayTracked { receipt, words });
        receipt
    }

    pub fn say_tracked_quiet(&mut self, words: String) -> u64 {
        let receipt = NEXT_RECEIPT.fetch_add(1, Ordering::Relaxed);
        self.0.push(ChatOut::SayTrackedQuiet { receipt, words });
        receipt
    }

    pub fn take(&mut self) -> Vec<ChatOut> {
        std::mem::take(&mut self.0)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Default)]
struct Look {
    grab: Option<(Waiting, String, String)>,
    attached: Option<String>,
    refused: Option<String>,
    lines: usize,
}

#[derive(Default)]
enum MarksFlow {
    #[default]
    Idle,
    Reading(Waiting),
    Text(Option<Pixels>),
}

#[derive(Default)]
pub struct ChatDock {
    marks: MarksFlow,
    panel: Option<WidgetRef>,
    linked: bool,
    promised: bool,
    drawn: bool,
    in_draw: bool,
    kept: bool,
    ports: Vec<AiServicePort>,
    inflight: Vec<Inflight>,
    timer: Timer,
    timer_due: f64,
    outbox: ChatOutbox,
    suggestions: Vec<Suggestion>,
    checked: f64,
    looked: f64,
    open: bool,
    look: Look,
    turn: u64,
    turn_calls: Vec<(u64, String)>,
    turn_actions: Vec<(u64, Vec<TurnButton>)>,
    turn_actions_changed: bool,
    log_read: usize,
    tracked: Vec<Tracked>,
    active_tracked: Option<(u64, u64)>,
}

struct Tracked {
    line: u64,
    receipt: u64,
    queued: bool,
}

enum Heard {
    Turn(u64),
    Said(u64, ChatSaid),
}

impl ChatDock {
    #[allow(dead_code)]
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn refresh(&mut self) {
        self.checked = 0.0;
    }

    pub fn set_turn_actions(&mut self, turn: u64, actions: Vec<TurnButton>) {
        match self.turn_actions.binary_search_by_key(&turn, |(turn, _)| *turn) {
            Ok(at) if self.turn_actions[at].1 == actions => return,
            Ok(at) if actions.is_empty() => { self.turn_actions.remove(at); }
            Ok(at) => self.turn_actions[at].1 = actions,
            Err(_) if actions.is_empty() => return,
            Err(at) => self.turn_actions.insert(at, (turn, actions)),
        }
        self.turn_actions_changed = true;
    }

    pub fn has_turn(&self, turn: u64) -> bool {
        self.turn_calls.binary_search_by_key(&turn, |(turn, _)| *turn).is_ok()
    }

    pub fn outbox(&mut self) -> &mut ChatOutbox {
        &mut self.outbox
    }

    pub fn handle_event(&mut self, event: &Event) {
        if self.timer.is_event(event).is_some() {
            self.timer = Timer::default();
        }
        self.in_draw = matches!(event, Event::Draw(_));
        self.drawn |= self.in_draw;
    }

    fn read_log(&mut self, state: &EngineState) -> Vec<Heard> {
        let log = &state.line_log;
        let mut heard = Vec::new();
        let mut started = false;
        for fate in &log[self.log_read..] {
            match *fate {
                LineFate::Started(line) => {
                    self.turn += 1;
                    started = true;
                    self.active_tracked = None;
                    heard.push(Heard::Turn(self.turn));
                    if let Some(at) = self.tracked.iter().position(|t| t.line == line) {
                        let receipt = self.tracked.remove(at).receipt;
                        self.active_tracked = Some((line, receipt));
                        heard.push(Heard::Said(receipt, ChatSaid::Started(self.turn)));
                    }
                }
                LineFate::Dropped(line) => {
                    if let Some(at) = self.tracked.iter().position(|t| t.line == line) {
                        heard.push(Heard::Said(self.tracked.remove(at).receipt, ChatSaid::Cancelled));
                    }
                }
                LineFate::Stopped(line) => {
                    if let Some((_, receipt)) = self.active_tracked.take_if(|(active, _)| *active == line) {
                        heard.push(Heard::Said(receipt, ChatSaid::Stopped));
                    }
                }
                LineFate::Failed(line) => {
                    if let Some((_, receipt)) = self.active_tracked.take_if(|(active, _)| *active == line) {
                        heard.push(Heard::Said(receipt, ChatSaid::Failed));
                    }
                }
            }
        }
        self.log_read = log.len();
        for tracked in self.tracked.iter_mut().filter(|t| !t.queued) {
            tracked.queued = true;
            heard.push(Heard::Said(tracked.receipt, ChatSaid::Queued));
        }
        if started {
            let (turn_calls, turn_actions) = (&mut self.turn_calls, &mut self.turn_actions);
            let mut changed = false;
            turn_calls.retain(|(turn, call_id)| {
                if state.tool(call_id).is_some() {
                    return true;
                }
                if let Ok(at) = turn_actions.binary_search_by_key(turn, |(turn, _)| *turn) {
                    turn_actions.remove(at);
                }
                changed = true;
                false
            });
            self.turn_actions_changed |= changed;
        }
        heard
    }

    /// Resolve the resident `AiChatPanel` inside `FabShell`'s floating chat.
    pub fn panel(&mut self, cx: &mut Cx, window: &WidgetRef) -> Option<WidgetRef> {
        if let Some(panel) = &self.panel {
            if !panel.is_empty() {
                return Some(panel.clone());
            }
            self.panel = None;
        }
        let shell = window.widget(cx, ids!(shell));
        let panel = shell.borrow::<fab::ui::shell::FabShell>().and_then(|s| s.ai_panel(cx))?;
        self.panel = Some(panel.clone());
        Some(panel)
    }
}

pub struct ChatPicture {
    pub texture: Option<Texture>,
    pub label: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatCaller {
    Turn(u64),
    #[default]
    Outside,
}

impl ChatCaller {
    pub fn from_origin(origin: CallOrigin, turn: u64) -> Self {
        match origin {
            CallOrigin::Conversation => Self::Turn(turn),
            CallOrigin::Remote => Self::Outside,
        }
    }

    pub fn turn(self) -> Option<u64> {
        match self {
            Self::Turn(turn) => Some(turn),
            Self::Outside => None,
        }
    }
}

pub enum VoiceSays {
    Text(String),
    Notice(String),
}

pub trait ChatHost {
    fn chat_dock(&mut self) -> &mut ChatDock;
    fn chat_window(&self) -> WidgetRef;
    fn chat_is_open(&self) -> bool;
    fn chat_set_open(&mut self, cx: &mut Cx, open: bool);
    fn chat_services(&mut self) -> Vec<ServiceManifest>;
    fn chat_call(&mut self, cx: &mut Cx, tool: &str, args: Value) -> u64;
    fn chat_turn_call(&mut self, cx: &mut Cx, tool: &str, args: Value, _caller: ChatCaller) -> u64 {
        self.chat_call(cx, tool, args)
    }
    fn chat_refused(&mut self, _cx: &mut Cx, _tool: &str, _call_id: &str, _raw_args: &str, _reason: &str, _caller: ChatCaller) {}
    fn chat_turn_started(&mut self, _cx: &mut Cx, _turn: u64) {}
    fn chat_said(&mut self, _cx: &mut Cx, _receipt: u64, _said: ChatSaid) {}
    /// Whether a call waits for the person's answer.
    fn chat_waits(&mut self, _cx: &mut Cx, _waits: bool) {}
    fn chat_turn_action(&mut self, _cx: &mut Cx, _turn: u64, _id: &str) {}
    fn chat_answer(&mut self, call_id: &str, id: u64) -> Option<ToolResult>;
    fn chat_progress(&self, id: u64) -> Option<(String, u16)>;
    fn chat_task(&self, _id: u64) -> Option<TaskCard> {
        None
    }
    fn chat_task_action(&mut self, _cx: &mut Cx, _action: &str) {}
    fn chat_target(&mut self, cx: &mut Cx) -> (Target, Vec<Suggestion>);
    fn chat_look(&mut self, _cx: &mut Cx) -> Option<String> {
        None
    }
    fn chat_picture(&mut self, _cx: &mut Cx) -> ChatPicture {
        ChatPicture { texture: None, label: String::new() }
    }
    fn chat_marks(&mut self, _cx: &mut Cx) -> Option<MarksUi> {
        None
    }
    fn chat_marker(&mut self, _cx: &mut Cx, _on: bool) {}
    fn chat_marks_clear(&mut self, _cx: &mut Cx) {}
    fn chat_marks_capture(&mut self, _cx: &mut Cx) -> Option<Texture> {
        None
    }
    fn chat_marks_picture(&mut self, _cx: &mut Cx, _pixels: Option<&mut Pixels>) {}
    fn chat_marks_text(&mut self, _cx: &mut Cx) -> Option<Result<(), String>> {
        Some(Ok(()))
    }
    fn chat_marks_sent(&mut self, _cx: &mut Cx, _line: usize) {}
    fn chat_shown(&mut self, _cx: &mut Cx) {}
    fn chat_attachment_removed(&mut self, _cx: &mut Cx, _id: &str) {}
    fn chat_attachment_hovered(&mut self, _cx: &mut Cx, _id: Option<&str>) {}
    fn chat_cancel(&mut self, _cx: &mut Cx, _id: u64) {}
    fn chat_voice(&mut self, _cx: &mut Cx) -> VoiceUi {
        VoiceUi::Hidden
    }
    fn chat_voice_toggled(&mut self, _cx: &mut Cx) {}
    fn chat_voice_says(&mut self, _cx: &mut Cx) -> Vec<VoiceSays> {
        Vec::new()
    }
}

/// Unfold or fold the floating chat.
pub fn set_open<H: ChatHost>(host: &mut H, cx: &mut Cx, open: bool) {
    host.chat_set_open(cx, open);
    let shown = host.chat_is_open();
    let dock = host.chat_dock();
    dock.open = shown;
    cx.global::<AiSlotRequests>().is_open = shown;
    if shown {
        dock.checked = 0.0;
    }
    host.chat_shown(cx);
    cx.redraw_all();
}

pub fn toggle<H: ChatHost>(host: &mut H, cx: &mut Cx) {
    let open = !host.chat_is_open();
    set_open(host, cx, open);
}

pub fn take_requests<H: ChatHost>(host: &mut H, cx: &mut Cx) {
    let requests = cx.global::<AiSlotRequests>();
    let open = requests.open.take();
    let say = std::mem::take(&mut requests.say);
    let answers = std::mem::take(&mut requests.confirm);
    if let Some(open) = open {
        set_open(host, cx, open);
    }
    if !answers.is_empty() {
        let window = host.chat_window();
        if let Some(panel) = host.chat_dock().panel(cx, &window) {
            if let Some(mut panel) = panel.borrow_mut::<AiChatPanel>() {
                for how in &answers {
                    panel.answer_cards(cx, how);
                }
            }
        }
    }
    if !say.is_empty() {
        set_open(host, cx, true);
        let window = host.chat_window();
        if let Some(panel) = host.chat_dock().panel(cx, &window) {
            if let Some(mut panel) = panel.borrow_mut::<AiChatPanel>() {
                for line in say {
                    panel.say(cx, line);
                }
            }
        }
    }
}

pub fn handle_actions<H: ChatHost>(host: &mut H, cx: &mut Cx, actions: &Actions) {
    for action in actions {
        if let Some(widget_action) = action.as_widget_action() {
            match widget_action.cast() {
                AiChatPanelAction::Close => set_open(host, cx, false),
                AiChatPanelAction::AttachmentRemoved(id) => {
                    host.chat_attachment_removed(cx, &id);
                    host.chat_dock().checked = 0.0;
                    cx.redraw_all();
                }
                AiChatPanelAction::AttachmentHovered(id) => host.chat_attachment_hovered(cx, id.as_deref()),
                AiChatPanelAction::TaskAction { action, .. } => host.chat_task_action(cx, &action),
                AiChatPanelAction::TurnAction { turn, id } => host.chat_turn_action(cx, turn, &id),
                AiChatPanelAction::VoiceToggled => host.chat_voice_toggled(cx),
                AiChatPanelAction::Annotate(on) => host.chat_marker(cx, on),
                AiChatPanelAction::MarksCleared => host.chat_marks_clear(cx),
                AiChatPanelAction::MarksWanted => {
                    let texture = host.chat_marks_capture(cx);
                    host.chat_dock().marks = MarksFlow::Reading(Waiting::new(cx, texture));
                    cx.new_next_frame();
                }
                _ => {}
            }
        }
    }
}

pub fn retarget<H: ChatHost>(host: &mut H, cx: &mut Cx) -> Option<WidgetRef> {
    let window = host.chat_window();
    let panel = host.chat_dock().panel(cx, &window)?;
    let (target, _) = host.chat_target(cx);
    if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
        chat.set_target(cx, Some(target));
    }
    host.chat_dock().checked = 0.0;
    Some(panel)
}

pub fn pump<H: ChatHost>(host: &mut H, cx: &mut Cx) {
    link(host, cx);
    // Keep Window's external F10 overlay permanently detached: the chat is the shell's own.
    if !cx.global::<AiSlotRequests>().docked {
        cx.global::<AiSlotRequests>().docked = true;
    }
    let window = host.chat_window();
    let Some(panel) = host.chat_dock().panel(cx, &window) else {
        run_calls(host, cx);
        return;
    };
    if !host.chat_dock().kept {
        host.chat_dock().kept = true;
        let (target, _) = host.chat_target(cx);
        if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
            chat.keep_chat(&target.app);
        }
    }
    take_requests(host, cx);
    follow_log(host, cx, &panel);
    let voice = host.chat_voice(cx);
    let says = host.chat_voice_says(cx);
    if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
        chat.set_voice(cx, voice);
        // Folded, the chat does not draw: its pill shows the microphone from here.
        let bar = chat.widget(cx, ids!(composer.composer_bar));
        bar.widget(cx, ids!(mic_tip)).set_visible(cx, matches!(voice, VoiceUi::Idle | VoiceUi::Busy));
        bar.widget(cx, ids!(mic_live_tip)).set_visible(cx, voice == VoiceUi::Listening);
        for say in says {
            match say {
                VoiceSays::Text(text) => chat.dictate(cx, &text),
                VoiceSays::Notice(text) => chat.notify(cx, text),
            }
        }
    }
    run_calls(host, cx);
    let dock = host.chat_dock();
    if dock.turn_actions_changed {
        if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
            let actions = dock.turn_actions.iter().filter_map(|(turn, actions)| {
                let at = dock.turn_calls.binary_search_by_key(turn, |(turn, _)| *turn).ok()?;
                Some(TurnActions { turn: *turn, call_id: dock.turn_calls[at].1.clone(), actions: actions.clone() })
            }).collect();
            chat.set_turn_actions(cx, actions);
            dock.turn_actions_changed = false;
        }
    }
    drain_outbox(host, cx, &panel);
    // `UiState::ai_open` is the single source of truth for whether the chat is unfolded.
    let shown = host.chat_is_open();
    if shown != host.chat_dock().open {
        let dock = host.chat_dock();
        dock.open = shown;
        dock.checked = 0.0;
        cx.global::<AiSlotRequests>().is_open = shown;
        host.chat_shown(cx);
    }
    // (the marker's button is on the pill too, before the chat was ever unfolded)
    pump_marks(host, cx, &panel);
    // Folded, the chat still says on its pill what the next line would be about; one never yet
    // unfolded has no engine to tell.
    if !shown && panel.borrow::<AiChatPanel>().is_none_or(|chat| chat.state().is_none()) {
        return;
    }
    let now = cx.seconds_since_app_start();
    if now - host.chat_dock().checked >= LOOK_EVERY {
        host.chat_dock().checked = now;
        let (target, suggestions) = host.chat_target(cx);
        if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
            if chat.state().and_then(|state| state.target.as_ref()) != Some(&target) {
                chat.set_target(cx, Some(target));
            }
            let dock = host.chat_dock();
            if dock.suggestions != suggestions {
                chat.set_suggestions(cx, suggestions.clone());
                dock.suggestions = suggestions;
            }
        }
    }
    let dock = host.chat_dock();
    if shown && (dock.look.grab.is_some() || now - dock.looked >= LOOK_EVERY) {
        dock.looked = now;
        pump_look(host, cx, &panel);
    }
}

fn pump_marks<H: ChatHost>(host: &mut H, cx: &mut Cx, panel: &WidgetRef) {
    if let Some(ui) = host.chat_marks(cx) {
        if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
            chat.set_marks(cx, ui);
            // the line itself says the marks (`fab::ui::ai_mentions`)
            chat.widget(cx, ids!(marks_row)).set_visible(cx, false);
        }
    }
    match std::mem::take(&mut host.chat_dock().marks) {
        MarksFlow::Idle => {}
        MarksFlow::Reading(mut waiting) => match waiting.poll(cx) {
            None => host.chat_dock().marks = MarksFlow::Reading(waiting),
            Some(result) => {
                let mut pixels = match result {
                    Ok(pixels) => Some(pixels.fit(picture::EDGE)),
                    Err(why) => {
                        log!("chat: no picture for the marks: {why}");
                        None
                    }
                };
                host.chat_marks_picture(cx, pixels.as_mut());
                host.chat_dock().marks = MarksFlow::Text(pixels);
                cx.new_next_frame();
            }
        },
        MarksFlow::Text(pixels) => match host.chat_marks_text(cx) {
            None => {
                host.chat_dock().marks = MarksFlow::Text(pixels);
                cx.new_next_frame();
            }
            Some(result) => {
                if let Err(why) = result {
                    log!("chat: the marks' text: {why}");
                }
                let lines = panel.borrow::<AiChatPanel>()
                    .and_then(|chat| chat.state().map(|state| state.entries.iter().filter(|entry| matches!(entry, Entry::User { .. })).count()))
                    .unwrap_or(0);
                retarget(host, cx);
                host.chat_marks_sent(cx, lines + 1);
                let source = pixels.map(|p| Source::Rgba { name: "marks.png".into(), width: p.width, height: p.height, rgba: Arc::new(p.rgba) });
                if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
                    chat.release_marks(cx, source);
                }
            }
        },
    }
}

fn link<H: ChatHost>(host: &mut H, cx: &mut Cx) {
    let dock = host.chat_dock();
    if dock.linked {
        return;
    }
    let registry = ServiceRegistry::process();
    if !dock.promised {
        dock.promised = true;
        registry.expect();
    }
    if !dock.drawn || dock.in_draw {
        if dock.in_draw {
            let _ = cx.new_next_frame();
        }
        return;
    }
    dock.linked = true;
    let manifests = host.chat_services();
    for manifest in manifests {
        let id = manifest.id.clone();
        match AiServicePort::in_process(manifest) {
            Ok((port, link)) => match registry.register(link, "this window", None) {
                Ok(_) => host.chat_dock().ports.push(port),
                Err(error) => error!("chat: the registry would not take {id}: {error}"),
            },
            Err(error) => error!("chat: the {id} service: {error}"),
        }
    }
    registry.expected();
}

fn run_calls<H: ChatHost>(host: &mut H, cx: &mut Cx) {
    let now = cx.seconds_since_app_start();
    let turn = host.chat_dock().turn.max(1);
    for index in 0..host.chat_dock().ports.len() {
        let events = host.chat_dock().ports[index].handle_event(cx, &Event::Signal);
        for event in events {
            let call = match event {
                PortEvent::Call(call) => call,
                PortEvent::Cancel { call_id } => {
                    let flights = &mut host.chat_dock().inflight;
                    if let Some(i) = flights.iter().position(|f| f.port == index && f.call_id == call_id) {
                        let id = flights.remove(i).id;
                        host.chat_cancel(cx, id);
                    }
                    continue;
                }
                _ => continue,
            };
            let caller = ChatCaller::from_origin(call.origin, turn);
            match makepad_strict_json::parse(call.args.as_bytes()) {
                Ok(args) => {
                    let dock = host.chat_dock();
                    if caller == ChatCaller::Turn(turn) && !dock.has_turn(turn) {
                        dock.turn_calls.push((turn, call.call_id.clone()));
                        if dock.turn_actions.binary_search_by_key(&turn, |(turn, _)| *turn).is_ok() {
                            dock.turn_actions_changed = true;
                        }
                    }
                    let id = host.chat_turn_call(cx, &call.tool, args, caller);
                    host.chat_dock().inflight.push(Inflight { port: index, call_id: call.call_id, id, last_alive: now, last_sent: None });
                }
                Err(error) => {
                    let reason = format!("the arguments do not parse: {error}");
                    host.chat_refused(cx, &call.tool, &call.call_id, &call.args, &reason, caller);
                    host.chat_dock().ports[index].reply(ToolResult::refused(&call.call_id, reason));
                }
            }
        }
    }
    if host.chat_dock().inflight.is_empty() {
        let dock = host.chat_dock();
        cx.stop_timer(dock.timer);
        dock.timer = Timer::default();
        return;
    }
    let mut waiting = Vec::new();
    let mut has_task = false;
    for mut flight in std::mem::take(&mut host.chat_dock().inflight) {
        match host.chat_answer(&flight.call_id, flight.id) {
            Some(reply) => host.chat_dock().ports[flight.port].reply(reply),
            None => {
                let (note, permille) = host.chat_progress(flight.id).unwrap_or_else(|| ("running".to_string(), 0));
                let task = host.chat_task(flight.id);
                has_task |= task.is_some();
                let reading = (note, permille, task);
                if now - flight.last_alive >= ALIVE_EVERY
                    || (flight.last_sent.as_ref() != Some(&reading)
                        && (flight.last_sent.is_none() || now - flight.last_alive >= PROGRESS_EVERY))
                {
                    flight.last_alive = now;
                    host.chat_dock().ports[flight.port].progress_task(&flight.call_id, &reading.0, reading.1, reading.2.clone());
                    flight.last_sent = Some(reading);
                }
                waiting.push(flight);
            }
        }
    }
    let dock = host.chat_dock();
    if waiting.is_empty() {
        cx.stop_timer(dock.timer);
        dock.timer = Timer::default();
    } else {
        let interval = if has_task { PROGRESS_EVERY } else { ALIVE_EVERY / 2.0 };
        let due = now + interval;
        if dock.timer.is_empty() || dock.timer_due > due {
            cx.stop_timer(dock.timer);
            dock.timer = cx.start_timeout(interval);
            dock.timer_due = due;
        }
    }
    dock.inflight = waiting;
}

fn follow_log<H: ChatHost>(host: &mut H, cx: &mut Cx, panel: &WidgetRef) {
    let (heard, waits) = {
        let Some(chat) = panel.borrow::<AiChatPanel>() else { return };
        let Some(state) = chat.state() else { return };
        let waits = state.status.is_busy() && state.entries.iter().rev().take_while(|e| !matches!(e, Entry::User { .. }))
            .any(|e| matches!(e, Entry::Tool(t) if matches!(t.status, ToolStatus::Confirm)));
        (host.chat_dock().read_log(state), waits)
    };
    tell(host, cx, heard);
    host.chat_waits(cx, waits);
}

fn tell<H: ChatHost>(host: &mut H, cx: &mut Cx, heard: Vec<Heard>) {
    for heard in heard {
        match heard {
            Heard::Turn(turn) => host.chat_turn_started(cx, turn),
            Heard::Said(receipt, said) => host.chat_said(cx, receipt, said),
        }
    }
}

fn drain_outbox<H: ChatHost>(host: &mut H, cx: &mut Cx, panel: &WidgetRef) {
    if host.chat_dock().outbox.is_empty() {
        return;
    }
    for out in host.chat_dock().outbox.take() {
        match out {
            ChatOut::Note(line) => {
                if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
                    chat.announce(cx, &line);
                }
            }
            ChatOut::Propose { app, tool, prefill } => {
                set_open(host, cx, true);
                if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
                    chat.propose(cx, &app, &tool, &prefill);
                }
            }
            ChatOut::Say(line) => {
                set_open(host, cx, true);
                if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
                    chat.say(cx, line);
                }
            }
            ChatOut::SayTracked { receipt, words } => {
                set_open(host, cx, true);
                let sent = panel.borrow_mut::<AiChatPanel>().map(|mut chat| chat.send_exact(cx, &words));
                match sent.unwrap_or(Err("No AI model is connected")) {
                    Ok(line) => host.chat_dock().tracked.push(Tracked { line, receipt, queued: false }),
                    Err(why) => host.chat_said(cx, receipt, ChatSaid::Refused(why)),
                }
            }
            ChatOut::SayTrackedQuiet { receipt, words } => {
                let _ = retarget(host, cx);
                let sent = panel.borrow_mut::<AiChatPanel>().map(|mut chat| chat.send_exact(cx, &words));
                match sent.unwrap_or(Err("No AI model is connected")) {
                    Ok(line) => host.chat_dock().tracked.push(Tracked { line, receipt, queued: false }),
                    Err(why) => host.chat_said(cx, receipt, ChatSaid::Refused(why)),
                }
            }
        }
    }
    follow_log(host, cx, panel);
}

fn pump_look<H: ChatHost>(host: &mut H, cx: &mut Cx, panel: &WidgetRef) {
    let key = host.chat_look(cx);
    let lines = panel.borrow::<AiChatPanel>()
        .and_then(|chat| chat.state().map(|state| state.entries.iter().filter(|entry| matches!(entry, Entry::User { .. })).count()))
        .unwrap_or(0);
    let dock = host.chat_dock();
    let line_sent = lines != dock.look.lines;
    if line_sent || key.is_none() {
        if let Some(ticket) = dock.look.grab.take().and_then(|(waiting, _, _)| waiting.ticket) {
            cx.cancel_texture_readback(ticket);
        }
    }
    if !line_sent && dock.look.attached.is_some() && key.is_none() {
        if let Some(mut chat) = panel.borrow_mut::<AiChatPanel>() {
            let _ = chat.set_next_line_picture(None);
        }
        dock.look.attached = None;
    }
    if line_sent {
        dock.look.lines = lines;
        dock.look.attached = None;
    }
    if let Some((waiting, look, label)) = dock.look.grab.as_mut() {
        let Some(frame) = waiting.poll(cx) else { return };
        let (look, label) = (look.clone(), label.clone());
        dock.look.grab = None;
        let image = frame.and_then(|pixels: Pixels| pixels.fit(picture::EDGE).png());
        match image {
            Ok(png) => {
                let sent = panel.borrow_mut::<AiChatPanel>().map(|mut chat| chat.set_next_line_picture(Some(ModelImage { label, png: Arc::from(png) })));
                if matches!(sent, Some(Err(_))) {
                    dock.look.refused = Some(look.clone());
                }
                dock.look.attached = Some(look);
            }
            Err(why) => {
                log!("chat: no picture for the model: {why}");
                dock.look.refused = Some(look);
            }
        }
        return;
    }
    let Some(key) = key else { return };
    let typing = panel.borrow::<AiChatPanel>().is_some_and(|chat| chat.has_draft_text(cx));
    if !typing || dock.look.attached.as_ref() == Some(&key) || dock.look.refused.as_ref() == Some(&key) {
        return;
    }
    let picture = host.chat_picture(cx);
    host.chat_dock().look.grab = Some((Waiting::new(cx, picture.texture), key, picture.label));
}
