//! `MshView`: header, banded scrollback, prompt and the Quick Look sheet.

use crate::{
    prompt::{quote, MshPrompt, PromptAction},
    providers::guest::{
        shell::{Live, STATUS_UNKNOWN},
        GuestVmProvider, PtyInput, PtySnapshot, VmMsg, VmPort, VmState, VmUpdate, PTY_COLS, PTY_ROWS,
    },
    render::{
        plain::TextPages,
        preview_band::Previews,
        pty_band::{self, PtyState, PtyView},
        Act, BandAction, BandData, Content, MshBand, Target,
    },
    scrollback::{Band, Entry, Scrollback, Shared, Status},
    session_worker::{Context, Request, SessionWorker, Update},
    theme::MshPalette,
};
use makepad_ai_services::wire::{ServiceCall, ToolResult};
use makepad_app_module::ExecOutcome;
use makepad_file_preview::{QuickLookAction, QuickLookSheetWidgetExt};
use makepad_micro_serde::*;
use makepad_msh_core::{CancelToken, HostRequest, View as BlockView};
use makepad_widgets::*;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{mpsc::Receiver, Arc},
};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.MshViewBase = #(MshView::register_widget(vm))
    mod.widgets.MshView = set_type_default() do mod.widgets.MshViewBase{
        width: Fill
        height: Fill
        flow: Overlay

        column := View{
            width: Fill
            height: Fill
            flow: Down
            header := View{
                width: Fill
                height: 36
                flow: Right
                spacing: 10
                padding: Inset{left: 14 right: 14}
                align: Align{y: 0.5}
                title := Label{
                    text: "Makepad Shell"
                    padding: 0
                    draw_text +: {color: theme.color_text text_style: theme.font_bold{font_size: 10.5}}
                }
                filler := View{width: Fill height: 1}
                status := Label{
                    text: ""
                    padding: 0
                    draw_text +: {color: theme.color_text_meta text_style: theme.font_regular{font_size: 9.0}}
                }
            }
            list := PortalList{
                width: Fill
                height: Fill
                auto_tail: true
                drag_scrolling: false
                Band := MshBand{}
                PreviewBand := View{
                    width: Fill
                    height: 360
                    padding: Inset{left: 14 right: 10 top: 4 bottom: 4}
                    pane := QuickLookPane{enable_playback: false}
                }
            }
            prompt := MshPrompt{}
        }
        full_layer := View{
            visible: false
            width: Fill
            height: Fill
            new_batch: true
            term := MshBand{height: Fill}
        }
        sheet_layer := View{
            width: Fill
            height: Fill
            new_batch: true
            sheet := QuickLookSheet{}
        }
    }
}

#[derive(Default, SerJson)]
struct BlockState {
    id: u64,
    status: i32,
    command: String,
    summary: String,
}

#[derive(SerJson)]
struct State {
    cwd: String,
    active_jobs: Vec<u64>,
    last_block: Option<BlockState>,
    vm_state: String,
    vm_fallback: String,
}

#[derive(DeJson)]
struct Draft {
    command: String,
}

#[derive(Script, Widget)]
pub struct MshView {
    #[deref]
    view: View,
    /// Where keys go while rows are selected; the prompt has its own.
    #[live]
    draw_focus: DrawQuad,
    #[rust]
    palette: MshPalette,
    #[rust]
    worker: Option<SessionWorker>,
    #[rust]
    context: Arc<Context>,
    #[rust]
    back: Scrollback,
    #[rust]
    shared: Option<Shared>,
    #[rust]
    previews: Previews,
    #[rust]
    cancels: HashMap<u64, CancelToken>,
    #[rust]
    ticket: u64,
    /// Entries of background runs, by block serial.
    #[rust]
    background: HashMap<u64, u64>,
    /// The entry the keyboard acts on.
    #[rust]
    active: Option<u64>,
    #[rust]
    sheet_open: bool,
    #[rust]
    vm: Option<VmPort>,
    #[rust]
    vm_updates: Option<Receiver<VmUpdate>>,
    #[rust]
    vm_state: VmState,
    /// The entry whose terminal takes the keys.
    #[rust]
    pty_focus: Option<u64>,
    /// The entry whose terminal fills the window.
    #[rust]
    full_pty: Option<u64>,
    /// The cell grid last asked of each terminal.
    #[rust]
    pty_sizes: HashMap<u64, (u16, u16)>,
}

impl ScriptHook for MshView {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, _apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        self.palette = MshPalette::for_vm(vm);
    }
}

fn start_directory() -> (PathBuf, PathBuf) {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("/home"), PathBuf::from);
    let start = std::env::current_dir().ok()
        .filter(|d| d.parent().is_some())
        .unwrap_or_else(|| home.clone());
    (start, home)
}

impl MshView {
    pub fn ensure_started(&mut self, cx: &mut Cx) {
        if self.worker.is_some() {
            return;
        }
        let (start, home) = start_directory();
        self.shared = Some(Shared::new(cx));
        let provider = GuestVmProvider::spawn(cx).map(|(provider, updates)| {
            self.vm = Some(VmPort::new(provider.clone()));
            self.vm_updates = Some(updates);
            provider
        });
        self.worker = SessionWorker::spawn(cx, start, home, provider);
        if let Some(mut prompt) = self.prompt(cx).borrow_mut::<MshPrompt>() {
            prompt.focus(cx);
        }
    }

    pub fn shutdown(&mut self, _cx: &mut Cx) {
        for (&ticket, token) in &self.cancels {
            token.cancel();
            if let Some(vm) = &mut self.vm {
                vm.send(VmMsg::Cancel { ticket });
            }
        }
        self.cancels.clear();
        self.worker = None;
        if let Some(mut vm) = self.vm.take() {
            vm.provider.close();
            vm.send(VmMsg::Wake);
        }
        self.vm_updates = None;
    }

    /// The VM side of this shell, for a host that has a Linux VM session to
    /// attach to it.
    pub fn guest_vm(&mut self, cx: &mut Cx) -> Option<GuestVmProvider> {
        self.ensure_started(cx);
        self.vm.as_ref().map(|vm| vm.provider.clone())
    }

    pub fn vm_state(&self) -> VmState {
        self.vm_state
    }

    pub fn sheet_open(&self) -> bool {
        self.sheet_open
    }

    pub fn scrollback(&self) -> &Scrollback {
        &self.back
    }

    /// Show a finished block, as the worker's results are shown.
    pub fn push_output(&mut self, cx: &mut Cx, command: &str, output: crate::session_worker::Output) -> u64 {
        if self.shared.is_none() {
            self.shared = Some(Shared::new(cx));
        }
        let key = self.back.push(command.to_owned(), self.context.cwd.clone());
        self.apply(cx, key, output);
        key
    }

    pub fn prompt_line(&self, cx: &mut Cx) -> String {
        self.prompt(cx).borrow::<MshPrompt>().map_or_else(String::new, |p| p.editor.text().to_owned())
    }

    fn prompt(&self, cx: &mut Cx) -> WidgetRef {
        self.view.widget(cx, ids!(column.prompt))
    }

    fn draft(&mut self, cx: &mut Cx, text: &str) {
        if let Some(mut prompt) = self.prompt(cx).borrow_mut::<MshPrompt>() {
            prompt.draft(cx, text);
        }
    }

    /// Run a line as if the prompt had submitted it.
    pub fn submit(&mut self, cx: &mut Cx, source: String) {
        if source.trim().is_empty() {
            return;
        }
        self.ensure_started(cx);
        self.ticket += 1;
        let cancel = CancelToken::new();
        self.cancels.insert(self.ticket, cancel.clone());
        let key = self.back.push(source.clone(), self.context.cwd.clone());
        let ticket = self.ticket;
        self.back.update(key, |e| e.ticket = Some(ticket));
        if let Some(worker) = &mut self.worker {
            worker.submit(Request { ticket, source, cancel });
        } else {
            self.back.update(key, |e| {
                e.status = Status::Done(1);
                e.error = "the session worker could not start".into();
            });
        }
        self.view.portal_list(cx, ids!(column.list)).set_tail_range(true);
        self.redraw_all(cx);
    }

    fn interrupt(&mut self) {
        // Oldest first is what is running now; the rest are queued behind it.
        if let Some(ticket) = self.cancels.keys().min().copied() {
            self.cancels[&ticket].cancel();
            if let Some(vm) = &mut self.vm {
                vm.send(VmMsg::Cancel { ticket });
            }
        }
    }

    fn redraw_all(&mut self, cx: &mut Cx) {
        let running = self.cancels.len() + self.background.len();
        let text = match running {
            0 => String::new(),
            1 => "1 running · Ctrl+C stops".into(),
            n => format!("{n} running"),
        };
        self.view.label(cx, ids!(column.header.status)).set_text(cx, &text);
        self.view.redraw(cx);
    }

    fn set_context(&mut self, cx: &mut Cx, context: Arc<Context>) {
        if context.cwd != self.context.cwd {
            makepad_wm_api::set_cwd(cx, &context.cwd);
        }
        self.context = context.clone();
        if let Some(mut prompt) = self.prompt(cx).borrow_mut::<MshPrompt>() {
            prompt.set_context(cx, context);
        }
    }

    /// The entry of the submission `ticket`, waiting or showing a terminal.
    fn key_of(&self, ticket: u64) -> Option<u64> {
        self.back.entries().iter().rev()
            .find(|e| e.ticket == Some(ticket) || e.pty == Some(ticket))
            .map(|e| e.key)
    }

    fn live(&mut self, cx: &mut Cx, ticket: u64, live: Live) {
        let Some(key) = self.key_of(ticket) else { return };
        self.back.update(key, |e| match live {
            Live::Started { cwd } => e.vm_cwd = Some(cwd),
            Live::Out(data) => e.stream.get_or_insert_with(Default::default).borrow_mut().push(&data),
            Live::Err(data) => e.stderr.get_or_insert_with(Default::default).borrow_mut().push(&data),
        });
        self.view.redraw(cx);
    }

    /// The terminal started for `ticket`: its band takes over the entry.
    fn terminal(&mut self, cx: &mut Cx, ticket: u64, title: String, cwd: String, full: bool) {
        self.cancels.remove(&ticket);
        let Some(key) = self.key_of(ticket) else { return };
        let running = self.back.update(key, |e| {
            e.ticket = None;
            e.pty = Some(ticket);
            e.vm_cwd = Some(cwd.clone());
            let (snapshot, state) = match &e.content {
                Content::Pty(pty) => (pty.snapshot.clone(), pty.state.clone()),
                _ => (Arc::new(PtySnapshot::default()), PtyState::Running),
            };
            let running = matches!(state, PtyState::Running);
            e.content = Content::Pty(Arc::new(PtyView { title, cwd, snapshot, state }));
            running
        });
        if running == Some(true) {
            self.pty_focus = Some(key);
            self.full_pty = full.then_some(key);
            cx.set_key_focus(self.draw_focus.area());
        }
    }

    fn vm_update(&mut self, cx: &mut Cx, update: VmUpdate) {
        match update {
            VmUpdate::State(state) => self.vm_state = state,
            VmUpdate::Pty { ticket, snapshot } => {
                let Some(key) = self.key_of(ticket) else { return };
                self.back.update(key, |e| {
                    e.pty = Some(ticket);
                    e.ticket = None;
                    let (title, cwd) = match &e.content {
                        Content::Pty(pty) => (pty.title.clone(), pty.cwd.clone()),
                        _ => (e.command.clone(), String::new()),
                    };
                    e.content = Content::Pty(Arc::new(PtyView { title, cwd, snapshot, state: PtyState::Running }));
                });
            }
            VmUpdate::PtyEnd { ticket, status, text } => {
                let Some(key) = self.key_of(ticket) else { return };
                self.back.update(key, |e| {
                    let (title, cwd, snapshot) = match &e.content {
                        Content::Pty(pty) => (pty.title.clone(), pty.cwd.clone(), pty.snapshot.clone()),
                        _ => (e.command.clone(), String::new(), Arc::default()),
                    };
                    let text = TextPages::new(text);
                    let state = match status {
                        Some(code) => PtyState::Exited(code, text),
                        None => PtyState::Disconnected(text),
                    };
                    e.pty = Some(ticket);
                    e.ticket = None;
                    e.status = Status::Done(status.unwrap_or(STATUS_UNKNOWN));
                    if status.is_none() {
                        e.error = "Unknown (VM disconnected)".into();
                    }
                    e.set_content(Content::Pty(Arc::new(PtyView { title, cwd, snapshot, state })));
                });
                self.pty_sizes.remove(&key);
                if self.full_pty == Some(key) {
                    self.full_pty = None;
                }
                if self.pty_focus == Some(key) {
                    self.pty_focus = None;
                    if let Some(mut prompt) = self.prompt(cx).borrow_mut::<MshPrompt>() {
                        prompt.focus(cx);
                    }
                }
            }
        }
    }

    /// Ask a terminal for the grid its band has room for, once per change.
    fn fit_terminal(&mut self, (key, cols, rows): (u64, u16, u16)) {
        let Some(entry) = self.back.get(key) else { return };
        let Some(ticket) = entry.pty else { return };
        let last = self.pty_sizes.get(&key).copied().unwrap_or((PTY_COLS, PTY_ROWS));
        if last != (cols, rows) {
            self.pty_sizes.insert(key, (cols, rows));
            if let Some(vm) = &mut self.vm {
                vm.send(VmMsg::Resize { ticket, cols, rows });
            }
        }
    }

    /// The running terminal that has the keys, by its ticket.
    fn typing_into(&self) -> Option<u64> {
        let entry = self.back.get(self.pty_focus?)?;
        match &entry.content {
            Content::Pty(pty) if matches!(pty.state, PtyState::Running) => entry.pty,
            _ => None,
        }
    }

    fn type_into(&mut self, ticket: u64, input: PtyInput) {
        if let Some(vm) = &mut self.vm {
            vm.send(VmMsg::Input { ticket, input });
        }
    }

    fn pty_key(&mut self, ticket: u64, key: KeyEvent) {
        let KeyModifiers { shift, control, alt, logo, .. } = key.modifiers;
        // The platform's own chords: copy and paste arrive as their own events.
        if logo {
            return;
        }
        if let Some(code) = pty_band::special_key(key.key_code) {
            self.type_into(ticket, PtyInput::Key { code, shift, control, alt });
        } else if control {
            let letter = key.key_code.to_char(false).filter(char::is_ascii_lowercase);
            if let Some(letter) = letter {
                let byte = (letter as u8 - b'a' + 1) as char;
                self.type_into(ticket, PtyInput::Text(byte.to_string()));
            }
        }
    }

    fn drain(&mut self, cx: &mut Cx) {
        if let Some(vm) = &mut self.vm {
            vm.flush();
        }
        while let Some(update) = self.worker.as_mut().and_then(SessionWorker::poll) {
            match update {
                Update::Ready(context) => self.set_context(cx, context),
                Update::Done { ticket, outputs, rejected, context } => {
                    self.finish(cx, ticket, outputs, rejected);
                    self.set_context(cx, context);
                }
                Update::Live { ticket, live } => self.live(cx, ticket, live),
                Update::Terminal { ticket, title, cwd, full, context } => {
                    self.terminal(cx, ticket, title, cwd, full);
                    self.set_context(cx, context);
                }
                Update::Offer { ticket, line, context } => {
                    self.cancels.remove(&ticket);
                    if let Some(key) = self.key_of(ticket) {
                        self.back.update(key, |e| {
                            e.ticket = None;
                            e.status = Status::Done(127);
                            e.set_content(Content::Offer(line.into()));
                        });
                    }
                    self.set_context(cx, context);
                }
                Update::Job { output, context } => {
                    let serial = output.block.run.block.serial;
                    if let Some(key) = self.background.remove(&serial) {
                        self.apply(cx, key, output);
                    }
                    self.set_context(cx, context);
                }
            }
            self.redraw_all(cx);
        }
        while let Some(update) = self.vm_updates.as_ref().and_then(|u| u.try_recv().ok()) {
            self.vm_update(cx, update);
            self.view.redraw(cx);
        }
        let mut changed = false;
        if let Some(shared) = &mut self.shared {
            changed |= shared.images.drain(cx);
            changed |= shared.thumbs.drain(cx);
        }
        if changed {
            self.view.redraw(cx);
        }
    }

    fn finish(
        &mut self,
        cx: &mut Cx,
        ticket: u64,
        outputs: Vec<crate::session_worker::Output>,
        rejected: Option<makepad_msh_core::ParseDiag>,
    ) {
        self.cancels.remove(&ticket);
        let Some(pending) = self.back.entries().iter().find(|e| e.ticket == Some(ticket)) else { return };
        let (mut key, command, cwd) = (pending.key, pending.command.clone(), pending.cwd.clone());
        if let Some(diag) = rejected {
            self.back.update(key, |e| {
                e.ticket = None;
                e.status = Status::Done(2);
                e.error = diagnostic(&e.command, diag.span.start, &diag.message);
            });
            return;
        }
        let many = outputs.len() > 1;
        if outputs.is_empty() {
            self.back.update(key, |e| {
                e.ticket = None;
                e.status = Status::Done(0);
            });
        }
        for (i, output) in outputs.into_iter().enumerate() {
            if i > 0 {
                key = self.back.push(command.clone(), cwd.clone());
            }
            if many && !output.source.is_empty() {
                let source = output.source.clone();
                self.back.update(key, |e| e.command = source);
            }
            self.apply(cx, key, output);
        }
    }

    fn apply(&mut self, cx: &mut Cx, key: u64, output: crate::session_worker::Output) {
        let block = output.block;
        let serial = block.run.block.serial;
        let requests = block.requests.clone();
        let place = output.place;
        self.back.update(key, |e| {
            e.ticket = None;
            // Serial 0: the session holds no block for it.
            e.serial = (serial != 0).then_some(serial);
            e.vm_cwd = place.or(e.vm_cwd.take());
            e.status = if block.sealed { Status::Done(block.status) } else { Status::Running };
            e.error = block.err.trim_end().to_owned();
            e.view.grid = block.view == BlockView::Grid;
            e.view.long = matches!(block.view, BlockView::Long | BlockView::Table | BlockView::Tree);
            e.set_content(output.content);
        });
        if !block.sealed {
            self.background.insert(serial, key);
        }
        for request in requests {
            match request {
                HostRequest::Cwd(_) => {}
                HostRequest::Open(path) => {
                    if !makepad_wm_api::open(cx, &path.path) {
                        self.back.update(key, |e| e.error = "no application could open this".into());
                    }
                }
                HostRequest::Reveal(path) => {
                    if !makepad_wm_api::reveal(cx, &path.path) {
                        self.back.update(key, |e| e.error = "reveal needs the window manager".into());
                    }
                }
                HostRequest::Clear => self.clear(cx),
            }
        }
    }

    fn clear(&mut self, cx: &mut Cx) {
        self.back.clear();
        self.previews.clear();
        self.active = None;
        self.pty_focus = self.pty_focus.filter(|&key| self.back.get(key).is_some());
        self.full_pty = self.full_pty.filter(|&key| self.back.get(key).is_some());
        if let Some(shared) = &mut self.shared {
            shared.images.resident.clear();
            shared.thumbs.cancel();
        }
        self.close_sheet(cx);
        self.redraw_all(cx);
    }

    fn open_sheet(&mut self, cx: &mut Cx, path: &std::path::Path) {
        // Heavy media goes to the host's viewer when there is one.
        if makepad_wm_api::preview_viewer_for(path).is_some() && makepad_wm_api::preview(cx, path) {
            return;
        }
        self.view.quick_look_sheet(cx, ids!(sheet_layer.sheet)).set_path(cx, path);
        self.sheet_open = true;
        self.view.redraw(cx);
    }

    fn close_sheet(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut self.sheet_open) {
            self.view.quick_look_sheet(cx, ids!(sheet_layer.sheet)).close(cx);
            self.view.redraw(cx);
        }
    }

    /// The path under the keyboard cursor.
    fn cursor_path(&self) -> Option<PathBuf> {
        let entry = self.back.get(self.active?)?;
        entry.row_path(entry.selection.cursor?)
    }

    /// Open a row: enter a directory, open a file.
    fn activate(&mut self, cx: &mut Cx, key: u64, position: usize) {
        let Some(entry) = self.back.get(key) else { return };
        let Some(rows) = entry.rows() else { return };
        let Some(&index) = entry.order.get(position) else { return };
        let Some(path) = rows.path(index) else { return };
        let dir = matches!(rows.value(index, "kind"), Some(makepad_msh_core::MshValue::Text(k)) if k.as_ref() == "dir");
        let path = path.path.clone();
        if dir {
            if let Some(path) = path.to_str() {
                let line = format!("cd {}", quote(path));
                self.submit(cx, line);
            }
        } else {
            makepad_wm_api::open(cx, &path);
        }
    }

    fn act(&mut self, cx: &mut Cx, key: u64, band: Band, act: Act) {
        let Some(entry) = self.back.get(key).cloned() else { return };
        match act {
            Act::Copy => cx.copy_to_clipboard(&entry.copy_text()),
            Act::Plain => {
                self.back.update(key, Entry::toggle_plain);
            }
            Act::Pin => {
                self.back.update(key, |e| e.view.pinned = !e.view.pinned);
            }
            Act::Split => {
                self.back.update(key, |e| e.view.split = !e.view.split);
            }
            Act::Grid => {
                self.back.update(key, |e| e.view.grid = !e.view.grid);
            }
            Act::Filter => {
                self.back.update(key, |e| e.view.filtering = !e.view.filtering);
                self.active = Some(key);
                cx.set_key_focus(self.draw_focus.area());
            }
            Act::Reuse => {
                let line = if band == Band::TableHead { view_command(&entry) } else { entry.command.clone() };
                self.draft(cx, &line);
            }
            Act::Interrupt => {
                if let (Some(ticket), Some(vm)) = (entry.pty, &mut self.vm) {
                    vm.send(VmMsg::Signal { ticket, signum: makepad_agent_vm::proto::SIGINT });
                }
            }
            Act::Pop | Act::Back => {
                self.full_pty = (act == Act::Pop).then_some(key);
                self.pty_focus = Some(key);
                cx.set_key_focus(self.draw_focus.area());
            }
            Act::RunInVm => {
                if let Content::Offer(line) = &entry.content {
                    self.submit(cx, line.to_string());
                }
            }
            Act::Expand => {
                if let Some(path) = entry.preview_path() {
                    self.open_sheet(cx, &path);
                }
            }
            Act::Fit | Act::Actual => {
                self.back.update(key, |e| {
                    e.view.zoom = if act == Act::Fit { 0.0 } else { 1.0 };
                    e.view.pan = DVec2::default();
                });
            }
        }
        self.view.redraw(cx);
    }

    /// What a press or drag on a band does.
    pub fn band_action(&mut self, cx: &mut Cx, action: BandAction) {
        match action {
            BandAction::Press { key, band, target, modifiers, taps } => match target {
                Target::Row(position) => {
                    if self.active != Some(key) {
                        if let Some(old) = self.active.replace(key) {
                            self.back.update(old, |e| e.selection.clear());
                        }
                    }
                    cx.set_key_focus(self.draw_focus.area());
                    self.pty_focus = None;
                    let toggle = modifiers.logo || modifiers.control;
                    // A press on a selected row may start dragging all of them.
                    let keep = !toggle && !modifiers.shift && taps < 2
                        && self.back.get(key).is_some_and(|e| {
                            e.selection.len() > 1 && e.order.get(position).is_some_and(|i| e.selection.contains(*i))
                        });
                    if !keep {
                        self.back.update(key, |e| {
                            let order = e.order.clone();
                            e.selection.click(&order, position, toggle, modifiers.shift);
                        });
                    }
                    if taps == 2 {
                        self.activate(cx, key, position);
                    } else if self.sheet_open {
                        if let Some(path) = self.cursor_path() {
                            self.open_sheet(cx, &path);
                        }
                    }
                    self.view.redraw(cx);
                }
                Target::SortColumn(column) => {
                    self.back.update(key, |e| {
                        e.view.sort = match e.view.sort {
                            Some((c, false)) if c == column => Some((column, true)),
                            Some((c, true)) if c == column => None,
                            _ => Some((column, false)),
                        };
                        e.reorder();
                    });
                    self.view.redraw(cx);
                }
                Target::Act(act) => self.act(cx, key, band, act),
                Target::Terminal => {
                    self.pty_focus = Some(key);
                    cx.set_key_focus(self.draw_focus.area());
                    self.view.redraw(cx);
                }
                Target::Image | Target::Export | Target::Chart | Target::PtyGrip => {}
            },
            BandAction::Zoom { key, factor } => {
                self.back.update(key, |e| {
                    let from = if e.view.zoom > 0.0 { e.view.zoom } else { 1.0 };
                    e.view.zoom = (from * factor).clamp(0.02, 64.0);
                });
                self.view.redraw(cx);
            }
            BandAction::Pan { key, delta } => {
                self.back.update(key, |e| e.view.pan += delta);
                self.view.redraw(cx);
            }
            BandAction::Height { key, delta } => {
                self.back.update(key, |e| {
                    e.view.pty_height = pty_band::height(pty_band::height(e.view.pty_height) + delta);
                });
                self.view.redraw(cx);
            }
            BandAction::None => {}
        }
    }

    /// Keys while rows have the focus.
    fn list_key(&mut self, cx: &mut Cx, key: KeyEvent) {
        let Some(active) = self.active else { return };
        let Some(entry) = self.back.get(active) else { return };
        let columns = if entry.view.grid && entry.entry_table() { entry.cols as isize } else { 1 };
        let filtering = entry.view.filtering;
        let shift = key.modifiers.shift;
        let step = match key.key_code {
            KeyCode::ArrowUp => -columns,
            KeyCode::ArrowDown => columns,
            KeyCode::ArrowLeft => -1,
            KeyCode::ArrowRight => 1,
            _ => 0,
        };
        if step != 0 {
            self.back.update(active, |e| {
                let order = e.order.clone();
                e.selection.step(&order, step, shift);
            });
            if self.sheet_open {
                if let Some(path) = self.cursor_path() {
                    self.open_sheet(cx, &path);
                }
            }
        } else {
            match key.key_code {
                KeyCode::Backspace if filtering => {
                    self.back.update(active, |e| {
                        e.view.filter.pop();
                        e.reorder();
                    });
                }
                KeyCode::Space if !filtering => {
                    if let Some(path) = self.cursor_path() {
                        self.open_sheet(cx, &path);
                    }
                }
                KeyCode::ReturnKey if filtering => {
                    self.back.update(active, |e| e.view.filtering = false);
                }
                KeyCode::ReturnKey => {
                    if let Some(position) = self.back.get(active).and_then(|e| e.selection.cursor) {
                        self.activate(cx, active, position);
                    }
                }
                KeyCode::Escape => {
                    self.back.update(active, |e| {
                        e.view.filtering = false;
                        e.view.filter.clear();
                        e.selection.clear();
                        e.reorder();
                    });
                    if let Some(mut prompt) = self.prompt(cx).borrow_mut::<MshPrompt>() {
                        prompt.focus(cx);
                    }
                }
                _ => {}
            }
        }
        self.view.redraw(cx);
    }

    pub fn ai_execute(&mut self, cx: &mut Cx, call: &ServiceCall) -> ExecOutcome {
        self.ensure_started(cx);
        let id = &call.call_id;
        ExecOutcome::Done(match call.tool.as_str() {
            "state" => {
                // A VM block without a `$N` reports id 0.
                let last = self.back.entries().iter().rev().find_map(|e| Some(BlockState {
                    id: e.serial.or(e.vm_cwd.as_ref().map(|_| 0))?,
                    status: match e.status {
                        Status::Done(code) => code,
                        Status::Running => -1,
                    },
                    command: e.command.clone(),
                    summary: e.summary(),
                }));
                let mut jobs: Vec<u64> = self.cancels.keys().copied().collect();
                jobs.extend(&self.context.jobs);
                jobs.sort_unstable();
                let state = State {
                    cwd: self.context.cwd.to_string_lossy().into_owned(),
                    active_jobs: jobs,
                    last_block: last,
                    vm_state: self.vm_state.name().to_owned(),
                    vm_fallback: self.context.vm_fallback.name().to_owned(),
                };
                ToolResult::ok(id, state.serialize_json(), "read the shell state")
            }
            "draft" => match Draft::deserialize_json(&call.args) {
                Ok(draft) => {
                    self.draft(cx, &draft.command);
                    ToolResult::ok(id, "drafted; the person decides whether to run it", "drafted a command")
                }
                Err(_) => ToolResult::failed(id, "draft needs a string argument `command`"),
            },
            other => ToolResult::unavailable(id, format!("msh has no tool `{other}`")),
        })
    }
}

/// `$N | sort .column desc` for the table as currently viewed.
pub fn view_command(entry: &Entry) -> String {
    let Some(serial) = entry.serial else { return entry.command.clone() };
    let mut line = format!("${serial}");
    let Content::Table(rows) = &entry.content else { return line };
    if !entry.view.filter.is_empty() {
        line.push_str(&format!(" | grep {}", quote(&entry.view.filter)));
    }
    if let Some((column, descending)) = entry.view.sort {
        if let Some(name) = rows.batch.columns.get(column) {
            line.push_str(&format!(" | sort .{name}{}", if descending { " desc" } else { "" }));
        }
    }
    line
}

fn diagnostic(source: &str, at: usize, message: &str) -> String {
    let at = at.min(source.len());
    let start = source.get(..at).and_then(|s| s.rfind('\n')).map_or(0, |i| i + 1);
    let line = source.get(start..).unwrap_or("").lines().next().unwrap_or("");
    let column = source.get(start..at).map_or(0, |s| s.chars().count());
    format!("{line}\n{}^ {message}", " ".repeat(column))
}

impl Widget for MshView {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if matches!(event, Event::Shutdown) {
            self.shutdown(cx);
            return;
        }
        if matches!(event, Event::Startup) {
            self.ensure_started(cx);
        }
        if matches!(event, Event::Signal) {
            self.drain(cx);
        }
        // The sheet owns these keys while it is up, so they do not reopen it.
        if let Event::KeyDown(key) = event {
            if self.sheet_open && matches!(key.key_code, KeyCode::Escape | KeyCode::Space) {
                self.close_sheet(cx);
                return;
            }
        }
        match event.hits(cx, self.draw_focus.area()) {
            Hit::KeyDown(key) if self.typing_into().is_some() => {
                if let Some(ticket) = self.typing_into() {
                    self.pty_key(ticket, key);
                }
            }
            Hit::KeyDown(key) => {
                let had_sheet = self.sheet_open;
                self.list_key(cx, key);
                // The sheet must not see the key that opened it: Space closes it.
                if !had_sheet && self.sheet_open {
                    return;
                }
            }
            Hit::TextInput(input) if self.typing_into().is_some() => {
                if let Some(ticket) = self.typing_into() {
                    if input.was_paste {
                        self.type_into(ticket, PtyInput::Paste(input.input.clone()));
                    } else {
                        let text: String = input.input.chars().filter(|c| !c.is_control()).collect();
                        if !text.is_empty() {
                            self.type_into(ticket, PtyInput::Text(text));
                        }
                    }
                }
            }
            Hit::TextInput(input) => {
                if let Some(active) = self.active {
                    let text: String = input.input.chars().filter(|c| !c.is_control()).collect();
                    let changed = self.back.update(active, |e| {
                        if e.view.filtering {
                            e.view.filter.push_str(&text);
                            e.reorder();
                        }
                        e.view.filtering
                    });
                    if changed == Some(true) {
                        self.view.redraw(cx);
                    }
                }
            }
            Hit::TextCopy(copy) => {
                if let Some(entry) = self.pty_focus.or(self.active).and_then(|key| self.back.get(key)) {
                    *copy.response.borrow_mut() = Some(entry.copy_text());
                }
            }
            _ => {}
        }
        let actions = cx.capture_actions(|cx| self.view.handle_event(cx, event, scope));
        for action in &actions {
            if let Some(action) = action.as_widget_action() {
                self.band_action(cx, action.cast::<BandAction>());
                match action.cast::<PromptAction>() {
                    PromptAction::Submit(line) => self.submit(cx, line),
                    PromptAction::Interrupt => self.interrupt(),
                    PromptAction::ClearScreen => self.clear(cx),
                    PromptAction::None => {}
                }
                if action.cast::<QuickLookAction>() == QuickLookAction::Closed {
                    self.sheet_open = false;
                    self.previews.forget(action.widget_uid);
                    self.view.redraw(cx);
                }
                if let QuickLookAction::Open(path) = action.cast::<QuickLookAction>() {
                    makepad_wm_api::open(cx, &path);
                }
            }
        }
        cx.extend_actions(actions);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.peek_walk_turtle(walk);
        self.draw_focus.draw_abs(cx, Rect { pos: rect.pos, size: dvec2(0.0, 0.0) });
        let cols = ((rect.size.x - 34.0) / crate::render::entries::TILE).floor().max(1.0) as usize;
        self.back.set_cols(cols);
        let full = self.full_pty.and_then(|key| self.back.get(key).cloned())
            .filter(|e| e.band(e.band_count() - 1) == Some(Band::Pty));
        self.view.widget(cx, ids!(column)).set_visible(cx, full.is_none());
        let layer = self.view.widget(cx, ids!(full_layer));
        layer.set_visible(cx, full.is_some());
        let term = self.view.widget(cx, ids!(full_layer.term));
        let showing = full.is_some();
        if let Some(entry) = full {
            if let Some(mut widget) = term.borrow_mut::<MshBand>() {
                widget.set_data(BandData { entry, band: Band::Pty, palette: self.palette, active: false, full: true });
            }
        }
        let mut fit = Vec::new();
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let list = step.as_portal_list();
            let Some(mut list) = list.borrow_mut() else { continue };
            let Some(shared) = self.shared.as_mut() else { continue };
            list.set_item_range(cx, 0, self.back.len());
            while let Some(index) = list.next_visible_item(cx) {
                let Some((entry, band)) = self.back.band_at(index) else { continue };
                if band == Band::Preview {
                    let Some(path) = entry.preview_path() else { continue };
                    let item = list.item(cx, index, id!(PreviewBand));
                    self.previews.show(cx, &item, &path);
                    item.draw_all(cx, &mut Scope::empty());
                } else {
                    let item = list.item(cx, index, id!(Band));
                    if let Some(mut widget) = item.borrow_mut::<MshBand>() {
                        widget.set_data(BandData {
                            entry: entry.clone(),
                            band,
                            palette: self.palette,
                            active: self.active == Some(entry.key),
                            full: false,
                        });
                    }
                    item.draw_all(cx, &mut Scope::with_data(shared));
                    fit.extend(item.borrow_mut::<MshBand>().and_then(|mut w| w.take_pty_size()));
                }
            }
            // Whatever this frame did not draw is cold: free its textures.
            shared.images.resident.end_frame();
        }
        if showing {
            fit.extend(term.borrow_mut::<MshBand>().and_then(|mut w| w.take_pty_size()));
        }
        for size in fit {
            self.fit_terminal(size);
        }
        // Text input, not only keys, goes to a focused terminal.
        if self.typing_into().is_some() && cx.cx.has_key_focus(self.draw_focus.area()) {
            cx.cx.show_text_ime(self.draw_focus.area(), rect.size * 0.5);
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_cancels_active_and_queued_requests() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut shell = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::script_mod(vm);
            MshView::script_new(vm)
        });
        let active = CancelToken::new();
        let queued = CancelToken::new();
        shell.cancels.insert(1, active.clone());
        shell.cancels.insert(2, queued.clone());
        shell.handle_event(&mut cx, &Event::Shutdown, &mut Scope::empty());
        assert!(active.cancelled() && queued.cancelled());
        assert!(shell.cancels.is_empty());
        shell.shutdown(&mut cx);
    }
}
