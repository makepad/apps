//! `vm`, `@linux` and the fallback as the session worker runs them. Their
//! results are blocks like any other; a piped or plain run goes through the
//! msh session, so its output has a `$N`.

use super::{
    command::{self, Fallback, RunSpec, VmCommand, USAGE},
    pipe::{lock, Ending, PipeFs, PipeReader, SharedEnding},
    GuestVmProvider, VmInfo, VmMsg, VmState, PTY_COLS, PTY_ROWS,
};
use makepad_agent_vm::{
    cow_workspace::DiffKind,
    exec_client::{ExecPort, ExecRequest},
    path_map::{WorkspacePathMapper, GUEST_ROOT},
    supervisor::SpawnRequest,
};
use makepad_msh_core::{
    Block, BlockId, CancelToken, MshValue, Row, RowId, RunId, Session, SplashFrontEnd, StreamStats, TableBatch,
    View,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, sync_channel},
        Arc, Mutex,
    },
};

/// The status of a run whose end nobody saw.
pub const STATUS_UNKNOWN: i32 = -2;
/// Exec output the guest may send ahead of the pipeline.
const CREDIT: u32 = 64 * 1024;

/// Output of a run still going.
pub enum Live {
    /// The run has a guest directory: the block's place.
    Started { cwd: String },
    Out(Vec<u8>),
    Err(Vec<u8>),
}

/// What a `vm` line came to.
pub enum Outcome {
    /// A finished block; `place` is the guest directory of a run.
    Block { block: Arc<Block>, place: Option<String> },
    /// A terminal was started; its band takes over the entry.
    Terminal { title: String, cwd: String, full: bool },
    /// An unknown command the person may send to the VM.
    Offer(String),
}

pub struct GuestShell {
    pub provider: Option<GuestVmProvider>,
    pub fallback: Fallback,
    fs: Arc<PipeFs>,
    splash: Arc<dyn SplashFrontEnd>,
}

/// One submission's surroundings.
pub struct Call<'a> {
    pub ticket: u64,
    pub source: &'a str,
    pub cancel: &'a CancelToken,
    pub home: &'a Path,
    /// Where output goes while the run is still going. May wait.
    pub live: Arc<dyn Fn(Live) + Send + Sync>,
}

impl GuestShell {
    pub fn new(provider: Option<GuestVmProvider>, fs: Arc<PipeFs>, splash: Arc<dyn SplashFrontEnd>) -> Self {
        Self { provider, fallback: Fallback::Off, fs, splash }
    }

    /// The lines this shell answers itself; `None` leaves the line to msh.
    pub fn run(&mut self, session: &mut Session, call: &Call) -> Option<Outcome> {
        let engine = Some(self.splash.as_ref());
        let parsed = match command::parse(call.source, engine) {
            Some(parsed) => parsed,
            None => {
                let head = command::unknown_head(call.source, engine)?;
                match self.fallback {
                    Fallback::Off => return None,
                    Fallback::Ask => return Some(Outcome::Offer(format!("@linux {}", call.source.trim()))),
                    Fallback::Auto => command::forwarded(call.source, engine)
                        .map(VmCommand::Run)
                        .map_err(|e| format!("{head}: {e}")),
                }
            }
        };
        Some(match parsed.and_then(|command| self.command(session, call, command)) {
            Ok(outcome) => outcome,
            Err(error) => {
                let status = if call.cancel.cancelled() { 130 } else { 1 };
                failed(error, status)
            }
        })
    }

    fn info(&self) -> VmInfo {
        self.provider.as_ref().map(GuestVmProvider::info).unwrap_or_default()
    }

    fn command(&mut self, session: &mut Session, call: &Call, command: VmCommand) -> Result<Outcome, String> {
        Ok(match command {
            VmCommand::Status => table(self.status()),
            VmCommand::Fallback(mode) => {
                if let Some(mode) = mode {
                    self.fallback = mode;
                }
                value(MshValue::text(format!("vm.fallback = {}\n", self.fallback.name())))
            }
            VmCommand::Mount(dir) => {
                if let Some(dir) = dir {
                    let dir = resolve(&dir, session.cwd(), call.home);
                    let provider = self.provider.as_ref().ok_or_else(super::stopped)?;
                    let (reply, answer) = sync_channel(1);
                    provider.send(VmMsg::Mount(dir, reply));
                    answer.recv().map_err(|_| "the VM worker is gone".to_owned())??;
                }
                value(MshValue::text(match self.info().host_workspace {
                    Some(host) => format!("{} <-> {GUEST_ROOT}\n", host.display()),
                    None => "nothing is mounted; `vm mount <dir>` names the workspace\n".into(),
                }))
            }
            VmCommand::Diff => self.diff()?,
            VmCommand::Open => {
                let run = RunSpec { pty: true, argv: vec!["/bin/sh".into(), "-l".into()], ..RunSpec::default() };
                self.terminal(session, call, run, true)?
            }
            VmCommand::Run(run) if run.pty => self.terminal(session, call, run, false)?,
            VmCommand::Run(run) => self.piped(session, call, run)?,
        })
    }

    fn status(&self) -> TableBatch {
        let info = self.info();
        let mut rows = vec![
            ("state", MshValue::text(info.state.name())),
            ("guest_workspace", MshValue::text(GUEST_ROOT)),
            ("host_workspace", match &info.host_workspace {
                Some(path) => MshValue::text(path.to_string_lossy().into_owned()),
                None => MshValue::Null,
            }),
            ("active_exec_streams", MshValue::U64(info.active_execs as u64)),
            ("aios_bridge_attached", MshValue::Bool(info.aios)),
            ("fallback_mode", MshValue::text(self.fallback.name())),
        ];
        if info.state != VmState::Running {
            rows.push(("hint", MshValue::text("attach a Linux VM session to use `vm run` and `@linux`")));
        }
        pairs(["field", "value"], rows.into_iter().map(|(k, v)| (MshValue::text(k), v)))
    }

    fn diff(&self) -> Result<Outcome, String> {
        let info = self.info();
        if info.state != VmState::Running {
            return Err(super::stopped());
        }
        let workspace = info.review.ok_or("this VM session has no copy-on-write workspace to review")?;
        let summary = workspace.diff().map_err(|e| format!("cannot read the workspace changes: {e:?}"))?;
        if summary.is_empty() {
            return Ok(value(MshValue::text("no changes in the guest workspace\n")));
        }
        Ok(table(pairs(["change", "path"], summary.entries.iter().map(|entry| {
            let kind = match entry.kind {
                DiffKind::Added => "added",
                DiffKind::Modified => "modified",
                DiffKind::Deleted => "deleted",
            };
            (MshValue::text(kind), MshValue::text(entry.path.to_string_lossy().into_owned()))
        }))))
    }

    /// The running VM and the guest directory the run starts in.
    fn start_in(&self, session: &Session, call: &Call, run: &RunSpec) -> Result<(GuestVmProvider, String), String> {
        let info = self.info();
        let provider = match (&self.provider, info.state) {
            (Some(provider), VmState::Running) => provider.clone(),
            (_, VmState::Disconnected) => return Err("VM disconnected".into()),
            _ => return Err(super::stopped()),
        };
        let root = info.host_workspace.ok_or("no workspace is mounted; run `vm mount <dir>`")?;
        let mapper = WorkspacePathMapper::new(&root).map_err(|e| format!("workspace {}: {e}", root.display()))?;
        let cwd = match &run.cwd {
            Some(dir) if Path::new(dir).starts_with(GUEST_ROOT) || Path::new(dir).starts_with("/secrets") => {
                let host = mapper.to_host(dir).map_err(|e| format!("--cwd {dir}: {e}"))?;
                mapper.to_guest(&host).map_err(|e| format!("--cwd {dir}: {e}"))?
            }
            other => {
                let host = other.as_ref().map_or_else(
                    || session.cwd().to_path_buf(),
                    |dir| resolve(dir, session.cwd(), call.home),
                );
                mapper.to_guest(&host).map_err(|e| format!(
                    "{} is not mounted in the Linux VM ({e}); run `vm mount <dir>` or pass --cwd {GUEST_ROOT}",
                    host.display()
                ))?
            }
        };
        Ok((provider, cwd))
    }

    fn terminal(&self, session: &Session, call: &Call, run: RunSpec, full: bool) -> Result<Outcome, String> {
        let (provider, cwd) = self.start_in(session, call, &run)?;
        let mut env = vec![("TERM".to_owned(), "xterm-256color".to_owned())];
        env.extend(run.env);
        let mut argv = run.argv.into_iter();
        let bin = argv.next().ok_or(USAGE)?;
        let args: Vec<String> = argv.collect();
        let title = std::iter::once(bin.as_str()).chain(args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
        let request = SpawnRequest { bin, args, env, cwd: cwd.clone(), cols: PTY_COLS, rows: PTY_ROWS };
        let (reply, answer) = sync_channel(1);
        provider.send(VmMsg::Spawn { ticket: call.ticket, request, reply });
        answer.recv().map_err(|_| "the VM worker is gone".to_owned())??;
        Ok(Outcome::Terminal { title, cwd, full })
    }

    /// A run on pipes: the msh pipeline after it (or `cat`) reads its stdout.
    fn piped(&self, session: &mut Session, call: &Call, run: RunSpec) -> Result<Outcome, String> {
        let (provider, cwd) = self.start_in(session, call, &run)?;
        // The whole line is admitted before the guest runs anything.
        makepad_msh_core::parse(&run.downstream(&PipeFs::name(0)), Some(self.splash.as_ref()))
            .map_err(|diag| diag.message)?;
        let request = ExecRequest {
            argv: run.argv.clone(), cwd: cwd.clone(), env: run.env.clone(),
            stdin_open: false, stdout_credit: CREDIT, stderr_credit: CREDIT,
        };
        let (events, incoming) = channel();
        let (reply, answer) = sync_channel(1);
        provider.send(VmMsg::Exec {
            ticket: call.ticket, request, cancel: call.cancel.clone(), events, reply,
        });
        let stream_id = answer.recv().map_err(|_| "the VM worker is gone".to_owned())??;
        (call.live)(Live::Started { cwd: cwd.clone() });

        let ending = SharedEnding::default();
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let (live, collected, plain) = (call.live.clone(), stderr.clone(), run.stages.is_empty());
        self.fs.offer(stream_id, Box::new(PipeReader {
            provider, stream_id, events: incoming, cancel: call.cancel.clone(), ending: ending.clone(),
            tee: Box::new(move |port, data| match port {
                // Piped output is shown only once the pipeline has had it.
                ExecPort::Stdout => if plain { live(Live::Out(data.to_vec())) },
                ExecPort::Stderr => {
                    lock(&collected).extend_from_slice(data);
                    live(Live::Err(data.to_vec()));
                }
            }),
            pending: Vec::new(), taken: 0,
        }));
        let result = session.submit(&run.downstream(&PipeFs::name(stream_id)), call.cancel);
        self.fs.withdraw(stream_id);
        let sealed = result.map_err(|diag| diag.message)?.pop().ok_or("the pipeline produced nothing")?;

        let mut block = (*sealed).clone();
        match lock(&ending).clone() {
            Ending::Status(status) if block.status == 0 => block.status = status,
            Ending::Lost => {
                block.status = STATUS_UNKNOWN;
                block.err = "Unknown (VM disconnected)\n".into();
            }
            Ending::Refused(reason) => {
                block.status = 126;
                block.err = format!("{reason}\n");
            }
            Ending::Interrupted => {
                block.status = 130;
                block.err = "interrupted\n".into();
            }
            Ending::Status(_) | Ending::Open => {}
        }
        Ok(Outcome::Block { block: Arc::new(block), place: Some(cwd) })
    }
}

/// A path as typed, against the session's directory and home.
fn resolve(dir: &str, cwd: &Path, home: &Path) -> PathBuf {
    match dir.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => cwd.join(dir),
    }
}

/// A block the session knows nothing of, so it has no `$N` (serial 0).
fn block(status: i32, page: Option<MshValue>, err: String, view: View) -> Arc<Block> {
    Arc::new(Block {
        run: RunId { block: BlockId { session: 0, serial: 0 }, gen: 1 },
        status, sealed: true, no_match: false, pages: page.into_iter().collect(), err,
        receipts: Vec::new(), requests: Vec::new(), view, stats: StreamStats::default(),
    })
}

fn value(value: MshValue) -> Outcome {
    Outcome::Block { block: block(0, Some(value), String::new(), View::Auto), place: None }
}

fn table(batch: TableBatch) -> Outcome {
    Outcome::Block { block: block(0, Some(MshValue::Table(Arc::new(batch))), String::new(), View::Table), place: None }
}

fn failed(error: String, status: i32) -> Outcome {
    Outcome::Block { block: block(status, None, format!("vm: {error}\n"), View::Auto), place: None }
}

fn pairs(columns: [&str; 2], rows: impl Iterator<Item = (MshValue, MshValue)>) -> TableBatch {
    let origin = RunId { block: BlockId { session: 0, serial: 0 }, gen: 1 };
    TableBatch {
        columns: columns.map(str::to_owned).to_vec(),
        rows: rows.enumerate()
            .map(|(i, (a, b))| Row { id: RowId { origin, ordinal: i as u64 }, values: vec![a, b] })
            .collect(),
    }
}
