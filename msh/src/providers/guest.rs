//! The Linux VM beside the shell.
//!
//! [`GuestVmProvider`] is a handle to one thread that owns the attached
//! [`GuestVmTransport`], the running execs and the terminals. It waits on one
//! mailbox: commands from the session worker and the UI, and the transport's
//! wake-ups. Nothing polls, and msh never boots a VM itself: a host attaches
//! a running session.

pub mod command;
pub mod mock;
pub mod pipe;
pub mod shell;
pub mod transport;

pub use command::{Fallback, RunSpec, VmCommand};
pub use transport::{GuestVmTransport, HostSessionTransport};

use makepad_agent_vm::{
    cow_workspace::Workspace,
    exec_client::{ExecEvent, ExecPort, ExecRequest},
    path_map::{PathError, WorkspacePathMapper},
    proto::{SIGINT, STREAM_PROXY_BASE},
    supervisor::{HostEvent, SendError, SpawnRequest},
};
use makepad_msh_core::CancelToken;
use makepad_terminal_core::{Cell, TermKeyCode, Terminal};
use makepad_widgets::{
    log, Cx,
    makepad_platform::thread::{SignalToUI, ThreadOptions},
};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, Receiver, Sender, SyncSender, TrySendError},
        Arc,
    },
};

/// The terminal size before the band reports its own.
pub const PTY_COLS: u16 = 80;
pub const PTY_ROWS: u16 = 16;
/// Terminal stream ids, between the fixed streams and the proxy's.
const PTY_FIRST: u32 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VmState {
    #[default]
    Stopped,
    Running,
    Disconnected,
}

impl VmState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Running => "running",
            Self::Disconnected => "disconnected",
        }
    }
}

#[derive(Clone, Default)]
pub struct VmInfo {
    pub state: VmState,
    /// The host directory shown as `/workspace`.
    pub host_workspace: Option<PathBuf>,
    pub active_execs: usize,
    pub aios: bool,
    pub review: Option<Arc<Workspace>>,
}

/// What a running exec reports to the reader of its pipe.
#[derive(Debug)]
pub enum PipeEvent {
    Out(Vec<u8>),
    Err(Vec<u8>),
    Exit { code: i32, signal: i32 },
    Refused(String),
    /// The transport ended first; how the program ended is unknown.
    Lost,
    Interrupted,
}

/// The visible terminal at one moment.
#[derive(Clone, Default)]
pub struct PtySnapshot {
    pub cols: usize,
    pub rows: Vec<Vec<Cell>>,
    /// Column and row, when the program shows its cursor.
    pub cursor: Option<(usize, usize)>,
    /// The program asked for pasted text to be bracketed.
    pub bracketed_paste: bool,
}

impl PtySnapshot {
    pub fn text(&self) -> String {
        let mut out: String = self.rows.iter().map(|row| row_text(row) + "\n").collect();
        out.truncate(out.trim_end_matches('\n').len());
        out
    }
}

fn row_text(row: &[Cell]) -> String {
    let text: String = row.iter()
        .filter(|cell| !cell.flags.has(makepad_terminal_core::CellFlags::WIDE_TAIL))
        .map(|cell| cell.codepoint)
        .collect();
    text.trim_end_matches([' ', '\0']).to_owned()
}

/// What the UI hears from the VM thread.
pub enum VmUpdate {
    State(VmState),
    Pty { ticket: u64, snapshot: Arc<PtySnapshot> },
    /// The terminal ended; `text` is everything it showed. `status` is `None`
    /// when the VM disconnected first.
    PtyEnd { ticket: u64, status: Option<i32>, text: Arc<[u8]> },
}

/// A key or text for a terminal.
#[derive(Clone, Debug)]
pub enum PtyInput {
    Key { code: TermKeyCode, shift: bool, control: bool, alt: bool },
    Text(String),
    Paste(String),
}

pub enum VmMsg {
    /// The transport has events.
    Wake,
    Attach(Box<dyn GuestVmTransport>),
    Detach,
    Info(SyncSender<VmInfo>),
    Mount(PathBuf, SyncSender<Result<(), String>>),
    Exec {
        ticket: u64,
        request: ExecRequest,
        cancel: CancelToken,
        events: Sender<PipeEvent>,
        reply: SyncSender<Result<u32, String>>,
    },
    Credit { stream_id: u32, port: ExecPort, bytes: u32 },
    /// Nothing more of this exec is wanted.
    Close { stream_id: u32 },
    /// Ctrl+C on the submission `ticket`.
    Cancel { ticket: u64 },
    Spawn { ticket: u64, request: SpawnRequest, reply: SyncSender<Result<(), String>> },
    Input { ticket: u64, input: PtyInput },
    Resize { ticket: u64, cols: u16, rows: u16 },
    Signal { ticket: u64, signum: i32 },
}

/// A handle to the VM thread. [`send`](Self::send) may wait and is for worker
/// threads; the UI uses [`VmPort`].
#[derive(Clone)]
pub struct GuestVmProvider {
    inbox: SyncSender<VmMsg>,
    closed: Arc<AtomicBool>,
}

impl GuestVmProvider {
    pub fn spawn(cx: &mut Cx) -> Option<(Self, Receiver<VmUpdate>)> {
        let (inbox, messages) = sync_channel(64);
        let (outbox, updates) = sync_channel(64);
        let closed = Arc::new(AtomicBool::new(false));
        let closing = closed.clone();
        let options = ThreadOptions { name: Some("msh-vm".into()), ..Default::default() };
        match cx.thread_spawner().spawn_worker(options, move || VmHost::new(outbox).run(messages, &closing)) {
            Ok(worker) => worker.detach(),
            Err(error) => {
                log!("msh: VM worker unavailable: {error:?}");
                return None;
            }
        }
        Some((Self { inbox, closed }, updates))
    }

    /// The thread ends at its next message, dropping the attached session.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// What a transport calls when it has events. It never blocks: a full
    /// mailbox already has a message that drains the transport.
    pub fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let inbox = self.inbox.clone();
        Arc::new(move || {
            let _ = inbox.try_send(VmMsg::Wake);
        })
    }

    pub fn send(&self, message: VmMsg) -> bool {
        self.inbox.send(message).is_ok()
    }

    pub fn attach(&self, transport: Box<dyn GuestVmTransport>) -> bool {
        self.send(VmMsg::Attach(transport))
    }

    pub fn info(&self) -> VmInfo {
        let (reply, answer) = sync_channel(1);
        self.send(VmMsg::Info(reply));
        answer.recv().unwrap_or_default()
    }
}

/// The UI's non-blocking side of the VM thread: what does not fit waits.
pub struct VmPort {
    pub provider: GuestVmProvider,
    backlog: VecDeque<VmMsg>,
}

impl VmPort {
    pub fn new(provider: GuestVmProvider) -> Self {
        Self { provider, backlog: VecDeque::new() }
    }

    pub fn send(&mut self, message: VmMsg) {
        self.backlog.push_back(message);
        self.flush();
    }

    pub fn flush(&mut self) {
        while let Some(message) = self.backlog.pop_front() {
            if let Err(TrySendError::Full(message)) = self.provider.inbox.try_send(message) {
                self.backlog.push_front(message);
                break;
            }
        }
    }
}

struct Exec {
    ticket: u64,
    /// `None` once nobody reads the pipe.
    pipe: Option<Sender<PipeEvent>>,
    /// Credit by port that has yet to go to the guest.
    owed: [u32; 2],
}

struct Pty {
    stream_id: u32,
    terminal: Terminal,
    input: Vec<u8>,
    dirty: bool,
}

struct VmHost {
    outbox: SyncSender<VmUpdate>,
    transport: Option<Box<dyn GuestVmTransport>>,
    state: VmState,
    mount: Option<PathBuf>,
    execs: HashMap<u32, Exec>,
    ptys: HashMap<u64, Pty>,
    next_pty: u32,
}

impl VmHost {
    fn new(outbox: SyncSender<VmUpdate>) -> Self {
        Self {
            outbox, transport: None, state: VmState::Stopped, mount: None,
            execs: HashMap::new(), ptys: HashMap::new(), next_pty: PTY_FIRST,
        }
    }

    fn run(mut self, messages: Receiver<VmMsg>, closed: &AtomicBool) {
        while let Ok(message) = messages.recv() {
            if closed.load(Ordering::Acquire) {
                return;
            }
            self.handle(message);
            self.pump();
            self.publish();
        }
    }

    fn update(&self, update: VmUpdate) {
        if self.outbox.send(update).is_ok() {
            SignalToUI::set_ui_signal();
        }
    }

    fn set_state(&mut self, state: VmState) {
        if self.state != state {
            self.state = state;
            self.update(VmUpdate::State(state));
        }
    }

    fn host_workspace(&self) -> Option<PathBuf> {
        let attached = self.transport.as_ref().and_then(|t| t.host_workspace());
        attached.map(Path::to_path_buf).or_else(|| self.mount.clone())
    }

    fn handle(&mut self, message: VmMsg) {
        match message {
            VmMsg::Wake => {}
            VmMsg::Attach(transport) => {
                self.lose();
                self.transport = Some(transport);
                self.set_state(VmState::Running);
            }
            VmMsg::Detach => {
                self.lose();
                self.transport = None;
                self.set_state(VmState::Stopped);
            }
            VmMsg::Info(reply) => {
                // A transport that just dropped is reported as such.
                self.pump();
                let _ = reply.send(VmInfo {
                    state: self.state,
                    host_workspace: self.host_workspace(),
                    active_execs: self.execs.len(),
                    aios: self.transport.as_ref().is_some_and(|t| t.aios_bridge_attached()),
                    review: self.transport.as_ref().and_then(|t| t.review()),
                });
            }
            VmMsg::Mount(dir, reply) => {
                let _ = reply.send(self.set_mount(dir));
            }
            VmMsg::Exec { ticket, request, cancel, events, reply } => {
                let _ = reply.send(self.open(ticket, request, cancel, events));
            }
            VmMsg::Credit { stream_id, port, bytes } => {
                if let Some(exec) = self.execs.get_mut(&stream_id) {
                    let owed = &mut exec.owed[port as usize];
                    *owed = owed.saturating_add(bytes);
                }
            }
            VmMsg::Close { stream_id } => self.close(stream_id),
            VmMsg::Cancel { ticket } => {
                let ids: Vec<u32> = self.execs.iter()
                    .filter(|(_, e)| e.ticket == ticket && e.pipe.is_some())
                    .map(|(&id, _)| id)
                    .collect();
                for stream_id in ids {
                    if let Some(pipe) = self.execs.get_mut(&stream_id).and_then(|e| e.pipe.take()) {
                        let _ = pipe.send(PipeEvent::Interrupted);
                    }
                    self.close(stream_id);
                }
            }
            VmMsg::Spawn { ticket, request, reply } => {
                let _ = reply.send(self.spawn_pty(ticket, request));
            }
            VmMsg::Input { ticket, input } => {
                if let Some(pty) = self.ptys.get_mut(&ticket) {
                    match input {
                        PtyInput::Key { code, shift, control, alt } => {
                            if let Some(bytes) = pty.terminal.encode_key(code, "", shift, control, alt) {
                                pty.input.extend(bytes);
                            }
                        }
                        PtyInput::Text(text) => pty.input.extend(text.into_bytes()),
                        PtyInput::Paste(text) => {
                            let bracket = pty.terminal.modes.bracketed_paste;
                            if bracket {
                                pty.input.extend(b"\x1b[200~");
                            }
                            // Escapes in pasted text could close the bracket.
                            pty.input.extend(text.replace('\x1b', "").replace("\r\n", "\r").replace('\n', "\r").into_bytes());
                            if bracket {
                                pty.input.extend(b"\x1b[201~");
                            }
                        }
                    }
                }
            }
            VmMsg::Resize { ticket, cols, rows } => {
                if let (Some(pty), Some(transport)) = (self.ptys.get_mut(&ticket), self.transport.as_mut()) {
                    pty.terminal.resize(usize::from(cols), usize::from(rows));
                    pty.dirty = true;
                    if let Err(error) = transport.pty_resize(pty.stream_id, cols, rows) {
                        log!("msh: terminal resize not sent: {error:?}");
                    }
                }
            }
            VmMsg::Signal { ticket, signum } => {
                if let (Some(pty), Some(transport)) = (self.ptys.get(&ticket), self.transport.as_mut()) {
                    if let Err(error) = transport.pty_signal(pty.stream_id, signum) {
                        log!("msh: signal not sent: {error:?}");
                    }
                }
            }
        }
    }

    fn set_mount(&mut self, dir: PathBuf) -> Result<(), String> {
        let mapper = WorkspacePathMapper::new(&dir).map_err(|e| mount_error(&dir, e))?;
        if let Some(shared) = self.transport.as_ref().and_then(|t| t.host_workspace()) {
            let same = WorkspacePathMapper::new(shared).is_ok_and(|m| m.host_root() == mapper.host_root());
            if !same {
                return Err(format!(
                    "the running VM already has {} at /workspace; it cannot be changed from here",
                    shared.display()
                ));
            }
        }
        self.mount = Some(dir);
        Ok(())
    }

    fn open(&mut self, ticket: u64, request: ExecRequest, cancel: CancelToken, events: Sender<PipeEvent>) -> Result<u32, String> {
        if cancel.cancelled() {
            return Err("interrupted".into());
        }
        let transport = self.transport.as_mut().filter(|t| t.connected()).ok_or_else(stopped)?;
        let stream_id = transport.open_exec(&request).map_err(send_error)?;
        self.execs.insert(stream_id, Exec { ticket, pipe: Some(events), owed: [0; 2] });
        Ok(stream_id)
    }

    /// Interrupts an exec nobody reads any more; its end is still awaited.
    fn close(&mut self, stream_id: u32) {
        let (Some(exec), Some(transport)) = (self.execs.get_mut(&stream_id), self.transport.as_mut()) else { return };
        exec.pipe = None;
        exec.owed = [0; 2];
        for result in [transport.exec_signal(stream_id, SIGINT), transport.exec_discard(stream_id)] {
            if let Err(error) = result {
                log!("msh: exec not stopped: {error:?}");
            }
        }
    }

    fn spawn_pty(&mut self, ticket: u64, request: SpawnRequest) -> Result<(), String> {
        let transport = self.transport.as_mut().filter(|t| t.connected()).ok_or_else(stopped)?;
        let mut stream_id = self.next_pty;
        while self.ptys.values().any(|p| p.stream_id == stream_id) {
            stream_id = if stream_id + 1 < STREAM_PROXY_BASE { stream_id + 1 } else { PTY_FIRST };
            if stream_id == self.next_pty {
                return Err("every terminal stream of this VM is in use".into());
            }
        }
        transport.spawn_pty(stream_id, &request).map_err(send_error)?;
        self.next_pty = if stream_id + 1 < STREAM_PROXY_BASE { stream_id + 1 } else { PTY_FIRST };
        let terminal = Terminal::new(usize::from(request.cols), usize::from(request.rows));
        self.ptys.insert(ticket, Pty { stream_id, terminal, input: Vec::new(), dirty: true });
        Ok(())
    }

    /// Everything still running is lost with the transport.
    fn lose(&mut self) {
        for (_, exec) in self.execs.drain() {
            if let Some(pipe) = exec.pipe {
                let _ = pipe.send(PipeEvent::Lost);
            }
        }
        let tickets: Vec<u64> = self.ptys.keys().copied().collect();
        for ticket in tickets {
            self.end_pty(ticket, None);
        }
    }

    fn end_pty(&mut self, ticket: u64, status: Option<i32>) {
        let Some(pty) = self.ptys.remove(&ticket) else { return };
        let screen = pty.terminal.screen();
        let history = screen.scrollback().iter().map(|row| row_text(row));
        let shown = (0..screen.rows()).filter_map(|y| screen.row_slice_virtual(screen.scrollback_len() + y)).map(row_text);
        let mut text: String = history.chain(shown).map(|line| line + "\n").collect();
        text.truncate(text.trim_end_matches('\n').len());
        self.update(VmUpdate::PtyEnd { ticket, status, text: text.into_bytes().into() });
    }

    fn pump(&mut self) {
        let Some(mut transport) = self.transport.take() else { return };
        while let Some(event) = transport.exec_event() {
            self.exec_event(event);
        }
        while let Some(event) = transport.pty_event() {
            match event {
                HostEvent::PtyOut { stream_id, data } => {
                    if let Some(pty) = self.ptys.values_mut().find(|p| p.stream_id == stream_id) {
                        pty.terminal.process_bytes(&data);
                        let reply = pty.terminal.take_outbound();
                        pty.input.extend(reply);
                        pty.dirty = true;
                    }
                }
                HostEvent::Exit { stream_id, code, signal } => {
                    let ticket = self.ptys.iter().find(|(_, p)| p.stream_id == stream_id).map(|(&t, _)| t);
                    if let Some(ticket) = ticket {
                        self.end_pty(ticket, Some(exit_status(code, signal)));
                    }
                }
                HostEvent::Pong { .. } | HostEvent::Surface | HostEvent::Closed { .. } => {}
            }
        }
        for (&stream_id, exec) in &mut self.execs {
            for port in [ExecPort::Stdout, ExecPort::Stderr] {
                let owed = &mut exec.owed[port as usize];
                if *owed > 0 && transport.exec_credit(stream_id, port, *owed) != Err(SendError::Full) {
                    *owed = 0;
                }
            }
        }
        // Granting credit may have produced events at once.
        while let Some(event) = transport.exec_event() {
            self.exec_event(event);
        }
        for pty in self.ptys.values_mut().filter(|p| !p.input.is_empty()) {
            // `Full` keeps the bytes for the next wake-up.
            if transport.pty_input(pty.stream_id, &pty.input) != Err(SendError::Full) {
                pty.input.clear();
            }
        }
        let connected = transport.connected();
        self.transport = Some(transport);
        if !connected && self.state == VmState::Running {
            self.lose();
            self.set_state(VmState::Disconnected);
        }
    }

    fn exec_event(&mut self, event: ExecEvent) {
        match event {
            ExecEvent::Started { .. } | ExecEvent::Eof { .. } => {}
            ExecEvent::Output { stream_id, port, data } => {
                if let Some(pipe) = self.execs.get(&stream_id).and_then(|e| e.pipe.as_ref()) {
                    let _ = pipe.send(match port {
                        ExecPort::Stdout => PipeEvent::Out(data),
                        ExecPort::Stderr => PipeEvent::Err(data),
                    });
                }
            }
            ExecEvent::Refused { stream_id, reason } => self.finish(stream_id, PipeEvent::Refused(reason)),
            ExecEvent::Exit { stream_id, code, signal } => self.finish(stream_id, PipeEvent::Exit { code, signal }),
            ExecEvent::Unknown { stream_id } => self.finish(stream_id, PipeEvent::Lost),
        }
    }

    fn finish(&mut self, stream_id: u32, end: PipeEvent) {
        if let Some(pipe) = self.execs.remove(&stream_id).and_then(|e| e.pipe) {
            let _ = pipe.send(end);
        }
    }

    fn publish(&mut self) {
        let mut updates = Vec::new();
        for (&ticket, pty) in self.ptys.iter_mut().filter(|(_, p)| p.dirty) {
            pty.dirty = false;
            let terminal = &pty.terminal;
            let screen = terminal.screen();
            let first = screen.scrollback_len();
            let rows = (0..screen.rows())
                .filter_map(|y| screen.row_slice_virtual(first + y).map(<[Cell]>::to_vec))
                .collect();
            let cursor = terminal.modes.cursor_visible.then(|| (terminal.cursor().x, terminal.cursor().y));
            let snapshot = PtySnapshot {
                cols: terminal.cols(), rows, cursor, bracketed_paste: terminal.modes.bracketed_paste,
            };
            updates.push(VmUpdate::Pty { ticket, snapshot: Arc::new(snapshot) });
        }
        for update in updates {
            self.update(update);
        }
    }
}

/// The status a shell reports for how a program ended.
pub fn exit_status(code: i32, signal: i32) -> i32 {
    if signal != 0 { 128 + signal } else { code }
}

pub fn stopped() -> String {
    "VM stopped: no Linux VM session is attached".into()
}

fn send_error(error: SendError) -> String {
    match error {
        SendError::Full => "the VM is busy; try again".into(),
        SendError::Closed => "VM disconnected".into(),
        SendError::TooLarge => "the command is too large for the VM protocol".into(),
    }
}

fn mount_error(dir: &Path, error: PathError) -> String {
    format!("cannot mount {}: {error}", dir.display())
}
