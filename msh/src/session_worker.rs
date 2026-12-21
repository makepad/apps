//! One persistent thread owns the shell session. The UI sends over a bounded
//! channel without ever blocking, results come back prepared for drawing, and
//! a UI signal wakes the drain.

use crate::providers::{
    devhub,
    guest::{
        command::unknown_head,
        pipe::PipeFs,
        shell::{Call, GuestShell, Live, Outcome},
        Fallback, GuestVmProvider,
    },
    mpfs::MpfsProvider,
};
use crate::render::Content;
use makepad_msh_core::{
    Block, CancelToken, FsProvider, LocalFsProvider, MshValue, ParseDiag, Session,
};
use makepad_msh_splash::SplashEngine;
use makepad_widgets::{
    log, Cx,
    makepad_platform::thread::{SignalToUI, ThreadOptions},
};
use std::{
    collections::{BTreeSet, VecDeque},
    path::PathBuf,
    sync::{
        atomic::AtomicBool,
        mpsc::{sync_channel, Receiver, SyncSender, TryRecvError, TrySendError},
        Arc,
    },
};

pub struct Request {
    pub ticket: u64,
    pub source: String,
    pub cancel: CancelToken,
}

/// What completion, breadcrumbs and `msh.state` read without touching disk.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub cwd: PathBuf,
    pub home: PathBuf,
    pub provider: String,
    pub names: Vec<String>,
    pub blocks: Vec<u64>,
    pub fields: Vec<String>,
    pub bindings: Vec<String>,
    pub jobs: Vec<u64>,
    pub vm_fallback: Fallback,
}

/// One block, sealed or still running, with its renderer input.
pub struct Output {
    pub block: Arc<Block>,
    /// The command as history records it (redacted when sensitive).
    pub source: String,
    pub content: Content,
    /// The guest directory, for a run in the Linux VM.
    pub place: Option<String>,
}

pub enum Update {
    Ready(Arc<Context>),
    Done {
        ticket: u64,
        outputs: Vec<Output>,
        rejected: Option<ParseDiag>,
        context: Arc<Context>,
    },
    /// A background run has finished.
    Job { output: Output, context: Arc<Context> },
    /// Output of a run in the VM that is still going.
    Live { ticket: u64, live: Live },
    /// The submission started a terminal.
    Terminal { ticket: u64, title: String, cwd: String, full: bool, context: Arc<Context> },
    /// An unknown command that `line` would run in the VM.
    Offer { ticket: u64, line: String, context: Arc<Context> },
}

pub struct SessionWorker {
    requests: SyncSender<Request>,
    updates: Receiver<Update>,
    backlog: VecDeque<Request>,
}

impl SessionWorker {
    pub fn spawn(cx: &mut Cx, start: PathBuf, home: PathBuf, vm: Option<GuestVmProvider>) -> Option<Self> {
        let (requests, inbox) = sync_channel(16);
        let (outbox, updates) = sync_channel(64);
        let options = ThreadOptions { name: Some("msh-session".into()), ..Default::default() };
        match cx.thread_spawner().spawn_worker(options, move || run(start, home, vm, inbox, outbox)) {
            Ok(worker) => worker.detach(),
            Err(error) => {
                log!("msh: session worker unavailable: {error:?}");
                return None;
            }
        }
        Some(Self { requests, updates, backlog: VecDeque::new() })
    }

    pub fn submit(&mut self, request: Request) {
        self.backlog.push_back(request);
        self.flush();
    }

    fn flush(&mut self) {
        while let Some(request) = self.backlog.pop_front() {
            match self.requests.try_send(request) {
                Ok(()) => {}
                Err(TrySendError::Full(request)) | Err(TrySendError::Disconnected(request)) => {
                    self.backlog.push_front(request);
                    break;
                }
            }
        }
    }

    pub fn poll(&mut self) -> Option<Update> {
        let update = self.updates.try_recv().ok();
        self.flush();
        update
    }
}

fn run(
    start: PathBuf,
    home: PathBuf,
    vm: Option<GuestVmProvider>,
    inbox: Receiver<Request>,
    outbox: SyncSender<Update>,
) {
    let pipes = Arc::new(PipeFs::new(Arc::new(LocalFsProvider::new())));
    let fs: Arc<dyn FsProvider> = pipes.clone();
    let splash = Arc::new(SplashEngine::new());
    let mut session = Session::new(fs.clone(), start).with_splash(splash.clone());
    session.set_home(home.clone());
    let mut guest = GuestShell::new(vm, pipes, splash.clone());
    let mut mpfs = MpfsProvider::default();
    let mut bindings = BTreeSet::new();
    let live_outbox = outbox.clone();
    let send = |update: Update| {
        let ok = outbox.send(update).is_ok();
        SignalToUI::set_ui_signal();
        ok
    };
    if !send(Update::Ready(context(&session, &fs, &home, &[], &bindings, guest.fallback))) {
        return;
    }
    let mut fields = Vec::new();
    loop {
        let jobs: Vec<u64> = session.job_ids().collect();
        let request = if jobs.is_empty() {
            match inbox.recv() {
                Ok(request) => request,
                Err(_) => return,
            }
        } else {
            match inbox.try_recv() {
                Ok(request) => request,
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {
                    for id in jobs {
                        if !session.advance(id) {
                            let Ok(block) = session.block(id) else { continue };
                            let output = output(&session, block);
                            let context = context(&session, &fs, &home, &fields, &bindings, guest.fallback);
                            if !send(Update::Job { output, context }) {
                                return;
                            }
                        }
                    }
                    continue;
                }
            }
        };
        let ticket = request.ticket;
        let provider = devhub::run(&request.source, &request.cancel, Some(splash.as_ref()))
            .or_else(|| mpfs.run(&request.source, &request.cancel, Some(splash.as_ref()), session.cwd(), &home));
        if let Some(block) = provider {
            let content = Content::prepare(&block);
            let outputs = vec![Output { block, source: request.source, content, place: None }];
            let context = context(&session, &fs, &home, &fields, &bindings, guest.fallback);
            if !send(Update::Done { ticket, outputs, rejected: None, context }) {
                return;
            }
            continue;
        }
        let outbox = live_outbox.clone();
        let call = Call {
            ticket,
            source: &request.source,
            cancel: &request.cancel,
            home: &home,
            live: Arc::new(move |live| {
                if outbox.send(Update::Live { ticket, live }).is_ok() {
                    SignalToUI::set_ui_signal();
                }
            }),
        };
        if let Some(outcome) = guest.run(&mut session, &call) {
            let context = context(&session, &fs, &home, &fields, &bindings, guest.fallback);
            let update = match outcome {
                Outcome::Block { block, place } => {
                    let content = Content::prepare(&block);
                    let output = Output { block, source: request.source.clone(), content, place };
                    Update::Done { ticket, outputs: vec![output], rejected: None, context }
                }
                Outcome::Terminal { title, cwd, full } => Update::Terminal { ticket, title, cwd, full, context },
                Outcome::Offer(line) => Update::Offer { ticket, line, context },
            };
            if !send(update) {
                return;
            }
            continue;
        }
        let (outputs, rejected) = match session.submit(&request.source, &request.cancel) {
            Ok(blocks) => {
                if let Some(name) = binding_name(&request.source) {
                    bindings.insert(name);
                }
                let outputs: Vec<Output> = blocks.into_iter().map(|b| output(&session, b)).collect();
                if let Some(columns) = outputs.iter().rev().find_map(|o| o.content.columns()) {
                    fields = columns;
                }
                (outputs, None)
            }
            Err(mut diag) => {
                if let Some(head) = unknown_head(&request.source, Some(splash.as_ref())) {
                    diag.message.push_str(&format!(" (try `@linux {head}`)"));
                }
                (Vec::new(), Some(diag))
            }
        };
        let context = context(&session, &fs, &home, &fields, &bindings, guest.fallback);
        if !send(Update::Done { ticket: request.ticket, outputs, rejected, context }) {
            return;
        }
    }
}

fn output(session: &Session, block: Arc<Block>) -> Output {
    let id = block.run.block;
    let source = session.history().iter().rev().find(|h| h.id == id)
        .map_or_else(String::new, |h| h.source.clone());
    let content = Content::prepare(&block);
    Output { block, source, content, place: None }
}

/// The name a `let name = ...` submission binds.
fn binding_name(source: &str) -> Option<String> {
    let rest = source.trim_start().strip_prefix("let ")?;
    let (name, _) = rest.split_once('=')?;
    let name = name.trim();
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')).then(|| name.to_owned())
}

fn context(
    session: &Session,
    fs: &Arc<dyn FsProvider>,
    home: &std::path::Path,
    fields: &[String],
    bindings: &BTreeSet<String>,
    vm_fallback: Fallback,
) -> Arc<Context> {
    let cwd = session.cwd().to_path_buf();
    let mut names: Vec<String> = fs.list_dir(&cwd, false, &AtomicBool::new(false))
        .map(|entries| entries.into_iter().map(|e| {
            let mut name = e.path.display_name;
            if e.kind == "dir" {
                name.push('/');
            }
            name
        }).collect())
        .unwrap_or_default();
    names.sort();
    Arc::new(Context {
        cwd,
        home: home.to_path_buf(),
        provider: fs.label().to_owned(),
        names,
        blocks: session.store.serials().collect(),
        fields: fields.to_vec(),
        bindings: bindings.iter().cloned().collect(),
        jobs: session.job_ids().collect(),
        vm_fallback,
    })
}

/// The text of a scalar or structured value the way a terminal would print it.
pub fn value_text(value: &MshValue) -> String {
    makepad_msh_core::formats::to("text", value)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_else(|error| error)
}
