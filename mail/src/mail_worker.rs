//! Parallel decode/token preparation, one durable writer, bounded UI messages.
use crate::{
    apple_mail::AppleMailSource,
    gmail::{client::GmailClient, imap_source::ImapSource, smtp, source::GmailSource, Transport},
    mail_index::{CachePartition, MailIndex, MessageSummary, PreparedMessage, RichBody, SearchPage},
    contacts::ContactObservation,
    source::*,
};
use makepad_network::blocking_http::CancelToken;
use makepad_widgets::makepad_platform::thread::{
    Class, TaskHandle, TaskPool, ThreadOptions,
};
use makepad_widgets::*;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
        Arc,
    },
    time::{Duration, Instant},
};

pub enum Request {
    /// Saved Gmail accounts other than the one with the live sync cursor.
    IncludeCaches(Vec<(std::path::PathBuf, String)>),
    Search {
        generation: u64,
        text: String,
        limit: usize,
    },
    Read(u64),
    FindMessage(String),
    /// Extract one attachment of a message to a file the system can open.
    Attachment {
        id: u64,
        index: usize,
    },
    Refresh,
    /// Change a message on the server. The list shows the change at once
    /// and takes it back if the server refuses.
    Modify {
        id: u64,
        op: MailMutation,
    },
    /// Send a message. `draft_id` names the local draft it was written
    /// in, and comes back with the answer.
    Send {
        draft_id: Option<String>,
        message: Box<OutgoingMessage>,
    },
    /// The UI can interrupt requests even while the command queue is full.
    LoadAllOlder(CancelToken),
    StopLoadOlder,
}
pub enum Reply {
    FoundMessage(Arc<MessageSummary>),
    Status(String),
    ScanDone(String),
    Error(String),
    Attachment {
        id: u64,
        index: usize,
        path: std::path::PathBuf,
    },
    AttachmentError {
        id: u64,
        index: usize,
        message: String,
    },
    QueryError {
        generation: u64,
        message: String,
    },
    Results {
        generation: u64,
        page: Arc<SearchPage>,
    },
    Body {
        id: u64,
        text: Arc<String>,
    },
    /// An HTML message as sent, for the reader's static HTML view; follows its `Body`.
    RichBody {
        id: u64,
        rich: Arc<RichBody>,
    },
    /// The account needs a new sign-in; syncing has stopped.
    AuthRequired(String),
    /// A cached message changed: its flags, its place or its full text.
    MessageUpdated(Arc<MessageSummary>),
    /// The server confirmed a `Modify`.
    ActionOk,
    /// The server refused a `Modify`; the list shows the message as it was.
    ActionError(String),
    Delivery {
        draft_id: Option<String>,
        outcome: SendOutcome,
    },
    /// A `Send` failed. Its own reply, so that no other refusal is taken
    /// for it while a message is on its way.
    SendError {
        draft_id: Option<String>,
        message: String,
    },
    /// The addresses of cached and newly synced messages, for the contact
    /// index of a mailbox that can send. Each message is reported at least
    /// once per run; the index counts it once.
    ContactsObserved(Vec<ContactObservation>),
    /// Whether the server holds older messages than were listed so far.
    OlderAvailable(bool),
}
pub struct MailWorker {
    tx: SyncSender<Request>,
    pub rx: Receiver<Reply>,
    pub generation: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    /// Set once the index thread has returned and released the cache database.
    finished: Arc<AtomicBool>,
    /// Stops the source's requests in flight when the worker goes.
    cancel: Option<CancelToken>,
}
impl MailWorker {
    /// Gmail through the shared index and worker pool.
    pub fn spawn_gmail(cx: &mut Cx, client: Arc<GmailClient>, accounts: &crate::credentials::AccountConfigStore, transport: Transport) -> Result<Self, String> {
        let cancel = client.cancel_token().clone();
        let email = client.tokens().email();
        let cache = transport.cache_path(accounts.cache_path_for(email));
        let mut worker = match transport {
            Transport::GmailRest => Self::spawn_source(cx, Box::new(GmailSource::new(client)), cache)?,
            Transport::GmailSmtpImap => {
                let mode = match std::env::var("MAKEPAD_GMAIL_SMTP_PORT").as_deref() {
                    Ok("587") => smtp::Mode::StartTls,
                    Ok("465") | Err(_) => smtp::Mode::Implicit,
                    _ => return Err("Choose SMTP port 465 or 587".into()),
                };
                let attachments = crate::attachment_cache::AttachmentCache::for_account(accounts, email);
                Self::spawn_source(cx, Box::new(ImapSource::for_account(client, mode, Some(attachments))), cache)?
            }
        };
        worker.cancel = Some(cancel);
        Ok(worker)
    }
    pub fn spawn(cx: &mut Cx, config: LocalConfig) -> Result<Self, String> {
        Self::spawn_source(
            cx,
            Box::new(AppleMailSource::new(config.root)),
            config.cache,
        )
    }
    /// Providers own discovery and decoding; the index, worker pool and UI are shared.
    pub fn spawn_source(
        cx: &mut Cx,
        source: Box<dyn MailSource>,
        cache: std::path::PathBuf,
    ) -> Result<Self, String> {
        let (tx, requests) = mpsc::sync_channel(4);
        let (out, rx) = mpsc::sync_channel(8);
        let stop = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        let finished = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker_generation = generation.clone();
        let worker_finished = finished.clone();
        let spawner = cx.thread_spawner();
        let pool = cx.task_pool();
        spawner
            .spawn_worker(
                ThreadOptions {
                    name: Some("mail-index".into()),
                    priority: CxThreadPriority::UserInitiated,
                    ..Default::default()
                },
                move || {
                    let publish = |reply| {
                        if out.send(reply).is_ok() {
                            SignalToUI::set_ui_signal();
                        }
                    };
                    if let Err(error) = run(
                        source,
                        &cache,
                        pool,
                        requests,
                        &out,
                        &worker_stop,
                        &worker_generation,
                    ) {
                        if !worker_stop.load(Ordering::Relaxed) {
                            publish(Reply::Error(error));
                        }
                    }
                    // `run` has dropped the index and its pool by now; a
                    // successor may reopen or remove the cache file.
                    worker_finished.store(true, Ordering::Release);
                },
            )
            .map_err(|e| e.to_string())?
            .detach();
        Ok(Self {
            tx,
            rx,
            generation,
            stop,
            finished,
            cancel: None,
        })
    }
    pub fn send(&self, request: Request) -> Result<(), Request> {
        self.tx.try_send(request).map_err(|e| match e {
            TrySendError::Full(r) | TrySendError::Disconnected(r) => r,
        })
    }
    /// Ask the thread to stop and hand back the flag it raises once it has
    /// let go of the cache. Spawning a successor before that flag is set
    /// races the old writer for the same database file.
    pub fn retire(self) -> Arc<AtomicBool> {
        self.finished.clone()
    }
}
impl Drop for MailWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}
/// How many messages one `Reply::ContactsObserved` reports.
const CONTACT_CHUNK: usize = 250;
/// A reply the UI has to see. False once the UI is gone.
fn deliver(out: &SyncSender<Reply>, reply: Reply) -> bool {
    let sent = out.send(reply).is_ok();
    if sent {
        SignalToUI::set_ui_signal();
    }
    sent
}
fn emit(out: &SyncSender<Reply>, reply: Reply) {
    if out.try_send(reply).is_ok() {
        SignalToUI::set_ui_signal();
    }
}
/// Gmail cache paths are account-specific and live in Mail's private data directory.
pub(crate) fn attachment_dir(cache: &std::path::Path) -> std::path::PathBuf {
    cache.with_extension("attachments")
}

pub(crate) fn may_open_attachment(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "pdf" | "txt" | "csv" | "rtf" | "doc" | "docx" | "xls" | "xlsx" |
        "ppt" | "pptx" | "odt" | "ods" | "odp" | "jpg" | "jpeg" | "png" | "gif" | "webp" |
        "tif" | "tiff" | "bmp" | "heic" | "mp3" | "wav" | "m4a" | "mp4" | "mov" | "webm")
}

#[cfg(target_os = "macos")]
fn quarantine(path: &std::path::Path) -> std::io::Result<()> {
    use std::{ffi::{c_char, c_void, CString}, os::unix::ffi::OsStrExt};
    extern "C" {
        fn setxattr(path: *const c_char, name: *const c_char, value: *const c_void,
                    size: usize, position: u32, options: i32) -> i32;
    }
    let path = CString::new(path.as_os_str().as_bytes())?;
    let timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let value = format!("0083;{timestamp:x};Makepad Mail;");
    // Both strings are NUL-terminated and the value buffer lives through the call.
    let rc = unsafe { setxattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), value.as_ptr().cast(), value.len(), 0, 0) };
    if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(windows)]
fn quarantine(path: &std::path::Path) -> std::io::Result<()> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::write(stream, b"[ZoneTransfer]\r\nZoneId=3\r\n")
}

fn save_attachment(root: &std::path::Path, id: u64, attachment: &MailAttachment) -> Result<std::path::PathBuf, String> {
    use std::{fs, io::Write};
    let name: String = attachment.name.chars()
        .map(|c| if c.is_control() || r#"/\:<>"|?*"#.contains(c) { '_' } else { c })
        .collect();
    let name = name.trim().trim_matches('.');
    let name = if name.is_empty() { "attachment" } else { name };
    // Windows resolves device names even when they have a document extension.
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n));
    let mut name = if device { format!("_{name}") } else { name.to_owned() };
    // Fit a filesystem component without truncating an unsafe suffix into a safe one.
    if name.len() > 255 {
        name = match name.rsplit_once('.') {
            Some((_, ext)) if ext.len() <= 244 => format!("attachment.{ext}"),
            _ => "attachment".to_owned(),
        };
    }
    crate::credentials::private_dir(root)?;
    let parent = root.join(id.to_string());
    crate::credentials::private_dir(&parent)?;
    // Each extraction owns its file, including simultaneous clicks on like-named parts.
    let mut random = [0; 16];
    makepad_network::os_random(&mut random).map_err(|e| e.to_string())?;
    let dir = parent.join(crate::gmail::encoding::base64url_encode_nopad(&random));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(name);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let saved = (|| {
        let mut file = options.open(&path)?;
        #[cfg(any(target_os = "macos", windows))]
        quarantine(&path)?;
        file.write_all(&attachment.bytes)?;
        std::path::absolute(&path)
    })();
    if saved.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    saved.map_err(|e: std::io::Error| e.to_string())
}
type DecodeJob = (SourceEntry, TaskHandle<(Duration, Result<PreparedMessage, String>)>);
type Task<T> = TaskHandle<Result<T, String>>;

struct BodyRead {
    id: u64,
    interactive: bool,
    cancel: CancelToken,
    /// A read again of a message cached before rich bodies were kept: the cached text shows
    /// meanwhile, and a failure leaves it so without a word.
    quiet: bool,
    job: Task<PreparedMessage>,
}

impl BodyRead {
    fn start(pool: &TaskPool, reader: Arc<dyn MailReader>, id: u64, key: String, class: Class) -> Result<Self, String> {
        let entry = SourceEntry { key, revision: String::new() };
        let interactive = class == Class::Interactive;
        let cancel = CancelToken::new();
        let request = cancel.clone();
        let job = pool.submit_named(class, "mail-read-full", move || {
            let message = if interactive {
                reader.fetch_interactive(&entry, request)
            } else {
                reader.fetch_full(&entry)
            }?;
            Ok(PreparedMessage::new(message))
        }).map_err(|error| error.to_string())?;
        Ok(Self { id, interactive, cancel, quiet: false, job })
    }

    fn cancel(&mut self) {
        self.interactive = false;
        self.cancel.cancel();
        self.job.cancel();
    }
}

// Yield to commands between writes even if a click arrives mid-transaction.
const WRITE_BATCH_MESSAGES: usize = 16;
const WRITE_BATCH_BYTES: usize = 4 * 1024 * 1024;

// Keep at most one background fetch on the wire. Space requests even on
// fast connections and yield a longer interval after each small batch.
const BODY_INTERVAL: Duration = Duration::from_millis(100);
const BODY_BATCH: usize = 8;
struct BodyBackfill {
    before: Option<(i64, u64)>,
    next: Instant,
    batch: usize,
    failed: usize,
}

/// Retiring the index worker must also retire every file writer before the
/// account directory can be removed. This guard only joins on that worker.
#[derive(Default)]
struct Downloads {
    jobs: Vec<(u64, usize, Task<std::path::PathBuf>)>,
    bodies: Vec<BodyRead>,
}
impl Drop for Downloads {
    fn drop(&mut self) {
        for read in &mut self.bodies { read.cancel(); }
        for (_, _, task) in self.jobs.drain(..) {
            if !task.is_finished() { let _ = task.join(); }
        }
        for read in self.bodies.drain(..) {
            if !read.job.is_finished() { let _ = read.job.join(); }
        }
    }
}

/// The fresh listing after a history gap. Only cached entries need label
/// reads. Missing entries are candidates only within the dates we covered.
#[derive(Default)]
pub(crate) struct ResyncWindow {
    listed: HashSet<String>,
    cached: Vec<String>,
    end: Option<ResyncPage>,
}

impl ResyncWindow {
    pub(crate) fn page(&mut self, index: &MailIndex, entries: &[SourceEntry], page: ResyncPage) {
        for entry in entries {
            if self.listed.insert(entry.key.clone()) && index.keys.contains_key(&entry.key) {
                self.cached.push(entry.key.clone());
            }
        }
        if page != ResyncPage::More { self.end = Some(page); }
    }

    pub(crate) fn probes(self, index: &MailIndex) -> VecDeque<String> {
        let oldest = if self.end == Some(ResyncPage::Exhausted) {
            i64::MIN
        } else {
            self.listed.iter().filter_map(|key| index.keys.get(key))
                .filter_map(|(id, _)| index.records.get(id)).map(|row| row.date).min().unwrap_or(i64::MAX)
        };
        let mut keys = VecDeque::from(self.cached);
        keys.extend(index.keys.iter().filter_map(|(key, (id, _))| {
            let row = index.records.get(id)?;
            (row.date >= oldest && !self.listed.contains(key)
                && !row.label_ids.iter().any(|id| matches!(id.as_str(), "TRASH" | "SPAM")))
                .then(|| key.clone())
        }));
        keys
    }
}

#[derive(Default)]
struct Modifications {
    queue: VecDeque<MailMutation>,
    active: Option<(LabelDelta, Task<()>)>,
}

#[derive(Default)]
struct ScanTiming {
    discovery: Duration,
    store: Duration,
    search: Duration,
    decode: Duration,
    decode_max: Duration,
    batches: usize,
    peak_jobs: usize,
}

// Cancellation belongs to this startup pass. On an error or shutdown, queued
// and running tasks stop too, without suppressing the error sent to the UI.
struct CacheLoadCancel(Arc<AtomicBool>);
impl Drop for CacheLoadCancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
fn load_cache(
    index: &mut MailIndex,
    cache: &std::path::Path,
    source: &str,
    pool: &TaskPool,
    out: &SyncSender<Reply>,
    stop: &Arc<AtomicBool>,
) -> Result<bool, String> {
    let mut pending: VecDeque<_> = index.cache_ranges(pool.worker_count()).into_iter().enumerate().collect();
    let partitions = pending.len();
    let cancel = CacheLoadCancel(Arc::new(AtomicBool::new(false)));
    let progress = Arc::new(AtomicU64::new(0));
    let mut jobs: Vec<(usize, TaskHandle<Result<CachePartition, String>>)> = Vec::new();
    let began = Instant::now();
    let mut status_at = began;
    let mut log_at = began;
    let mut reads = Duration::ZERO;
    let mut builds = Duration::ZERO;
    let mut merge = Duration::ZERO;
    eprintln!("mail-index: cache workers · {partitions} independent partitions");
    while !pending.is_empty() || !jobs.is_empty() {
        if stop.load(Ordering::Relaxed) { return Ok(false); }
        while let Some(&(partition, range)) = pending.front() {
            pending.pop_front();
            let path = cache.to_path_buf();
            let source = source.to_owned();
            let progress = progress.clone();
            let stopped = stop.clone();
            let cancelled = cancel.0.clone();
            jobs.push((partition, pool.submit_named(Class::Visible, "mail-cache-load", move || {
                CachePartition::load(&path, &source, range, &progress, || {
                    stopped.load(Ordering::Relaxed) || cancelled.load(Ordering::Relaxed)
                })
            }).map_err(|error| error.to_string())?));
        }
        for i in (0..jobs.len()).rev() {
            if let Some(result) = jobs[i].1.try_take() {
                let (partition, _) = jobs.swap_remove(i);
                let loaded = result.map_err(|e| format!("Cache worker failed: {e:?}"))??;
                reads += loaded.read_time;
                builds += loaded.build_time;
                let began = Instant::now();
                // No term remapping, trigram rebuild or posting-list merge:
                // retain each finished partition and route future edits to it.
                index.install_partition(partition, loaded);
                merge += began.elapsed();
            }
        }
        let loaded = progress.load(Ordering::Relaxed);
        if status_at.elapsed() >= Duration::from_millis(100) {
            emit(out, Reply::Status(format!("Opening search cache · {loaded} messages · {partitions} workers")));
            status_at = Instant::now();
        }
        if log_at.elapsed() >= Duration::from_secs(1) {
            eprintln!("mail-index: cache loading · {loaded} messages · {:.2}s", began.elapsed().as_secs_f64());
            log_at = Instant::now();
        }
        if !jobs.is_empty() { std::thread::sleep(Duration::from_millis(1)); }
    }
    eprintln!("mail-index: cache phases · {partitions} workers · {:.3}s wall · {:.3}s combined reads · {:.3}s combined builds · {:.3}s install", began.elapsed().as_secs_f64(), reads.as_secs_f64(), builds.as_secs_f64(), merge.as_secs_f64());
    Ok(true)
}

fn run(
    mut source: Box<dyn MailSource>,
    cache: &std::path::Path,
    pool: TaskPool,
    requests: Receiver<Request>,
    out: &SyncSender<Reply>,
    stop: &Arc<AtomicBool>,
    generation: &Arc<AtomicU64>,
) -> Result<(), String> {
    let began = Instant::now();
    // Check access before exposing cached data for this source.
    source.begin_sync(None)?;
    let mut reader = source.reader();
    let workers = pool.worker_count();
    source.configure_workers(pool.clone());
    emit(out, Reply::Status("Opening search cache…".into()));
    let mut index = MailIndex::open(cache, source.id())?;
    let opened = Instant::now();
    eprintln!("mail-index: cache opened in {:.3}s", began.elapsed().as_secs_f64());
    if !load_cache(&mut index, cache, source.id(), &pool, out, stop)? {
        return Ok(());
    }
    eprintln!("mail-index: cache ready · {} messages · {:.3}s load · {:.3}s total", index.records.len(), opened.elapsed().as_secs_f64(), began.elapsed().as_secs_f64());
    let mut others = Vec::new();
    let mut scan_began = Instant::now();
    let mut timing = ScanTiming::default();
    let mut benchmark_at = Instant::now();
    let mut jobs: Vec<DecodeJob> = Vec::new();
    let mut pending = VecDeque::<SourceEntry>::new();
    let mut completed = Vec::<(SourceEntry, PreparedMessage)>::new();
    let mut removed_in_scan = HashSet::new();
    let mut removals = VecDeque::<String>::new();
    let mut updates = VecDeque::<LabelDelta>::new();
    let mut window = ResyncWindow::default();
    let mut probe_keys = VecDeque::<String>::new();
    let mut probes: Vec<(String, Task<Option<LabelDelta>>)> = Vec::new();
    // Upgrade old snippet-only rows once without fetching or replacing full bodies.
    if let Some(revision) = source.metadata_revision() {
        pending.extend(index.keys.iter().filter(|(_, (id, rev))| rev != revision && !index.is_body_fetched(*id))
            .map(|(key, _)| SourceEntry { key: key.clone(), revision: revision.to_owned() }));
    }
    let mut commit_page = !pending.is_empty();
    let mut completed_bytes = 0usize;
    let mut commit_at = Instant::now();
    let mut seen = HashSet::new();
    let mut discovery_done = false;
    let mut scan_active = true;
    let mut failed = 0;
    let mut unreadable = 0;
    let mut full_inventory = true;
    let mut processed = 0;
    let mut reused = 0;
    let mut query = (0u64, String::new(), 200usize);
    let mut query_dirty = true;
    let mut query_at = Instant::now();
    let mut last_results = Instant::now() - Duration::from_secs(2);
    let mut status_at = Instant::now() - Duration::from_secs(2);
    let mut refresh_at = Instant::now();
    let mut refresh_now = false;
    let mut prepared_dirty = false;
    let poll = source.poll_interval();
    let read_lanes = source.max_concurrent_reads(workers).max(1);
    let mutator = source.mutator();
    // Sync continues from the last committed page or history position.
    let mut cursor = index.load_cursor()?;
    if cursor.is_some() {
        source.begin_sync(cursor.as_deref())?;
    }
    let mut pending_cursor: Option<String> = None;
    let mut sync_notice: Option<String> = None;
    let mut auth_reported = false;
    let mut older_reported = false;
    let mut queued_older: Option<CancelToken> = None;
    let mut loading_older: Option<CancelToken> = None;
    // Network work asked for by the person. Each runs on the pool, so
    // searches stay live while a server is slow.
    let mut backfill: Option<BodyBackfill> = None;
    let mut downloads = Downloads::default();
    let mut modifications = HashMap::<String, Modifications>::new();
    let mut send_jobs: Vec<(Option<String>, TaskHandle<SendOutcome>)> = Vec::new();
    // Messages whose addresses the contact index has yet to hear of: the
    // whole cache at the start, then what each sync brings in.
    let mut contact_pending: VecDeque<String> =
        if mutator.is_some() { index.keys.keys().cloned().collect() } else { VecDeque::new() };
    let mut contact_chunk: Option<Reply> = None;
    macro_rules! reply {
        ($reply:expr) => {
            if !deliver(out, $reply) {
                return Ok(());
            }
        };
    }
    let submit_error = |error: makepad_widgets::makepad_platform::thread::SubmitError| error.to_string();
    let mut received = None;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let mut selected = None;
        for request in received.take().into_iter().chain(requests.try_iter()) {
            if let Some(pass) = &mut backfill {
                pass.next = pass.next.max(Instant::now() + BODY_INTERVAL);
            }
            match request {
                Request::IncludeCaches(caches) => {
                    others.clear();
                    for (path, id) in caches {
                        if !path.is_file() || path == cache { continue; }
                        let opened = MailIndex::open(&path, &id).and_then(|mut saved| {
                            load_cache(&mut saved, &path, &id, &pool, out, stop).map(|ok| ok.then_some(saved))
                        });
                        match opened {
                            Ok(Some(saved)) => others.push(saved),
                            Ok(None) => return Ok(()),
                            Err(error) => reply!(Reply::ActionError(format!("An account cache could not be searched. {error}"))),
                        }
                    }
                    query_dirty = true;
                }
                Request::Search {
                    generation,
                    text,
                    limit,
                } => {
                    query = (generation, text, limit);
                    query_dirty = true;
                    query_at = Instant::now();
                }
                Request::FindMessage(key) => {
                    match index.keys.get(&key).and_then(|(id, _)| index.records.get(id)) {
                        Some(row) => reply!(Reply::FoundMessage(row.clone())),
                        None => reply!(Reply::ActionError("Message is not in the local index".into())),
                    }
                }
                Request::Read(id) => selected = Some(id),
                Request::Attachment { id, index: which } => {
                    let by_ref = index.records.get(&id).and_then(|row| row.attachment_refs.get(which).cloned());
                    match index.item_key(id) {
                        Ok(key) => {
                            let reader = reader.clone();
                            let root = if mutator.is_some() {
                                Some(attachment_dir(cache))
                            } else {
                                makepad_widgets::makepad_platform::home::app_data_dir("mail")
                                    .map(|dir| dir.join("attachments"))
                            };
                            let task = pool
                                .submit_named(Class::Interactive, "mail-attachment", move || {
                                    let entry = SourceEntry { key, revision: String::new() };
                                    let root = root.ok_or("No private mail folder is available")?;
                                    let attachment = match &by_ref {
                                        Some(att) => reader.attachment_by_ref(&entry, att, which),
                                        None => reader.attachment(&entry, which),
                                    }?;
                                    save_attachment(&root, id, &attachment)
                                })
                                .map_err(submit_error)?;
                            downloads.jobs.push((id, which, task));
                        }
                        Err(message) => reply!(Reply::AttachmentError { id, index: which, message }),
                    }
                }
                Request::Refresh => refresh_now |= !scan_active,
                Request::Modify { id, op } => {
                    if let (Some(_), Ok(key)) = (&mutator, index.item_key(id)) {
                        modifications.entry(key).or_default().queue.push_back(op);
                    } else {
                        reply!(Reply::ActionError("This message cannot be changed here".into()));
                    }
                }
                Request::Send { draft_id, message } => {
                    let Some(mutator) = mutator.clone() else {
                        reply!(Reply::SendError { draft_id, message: "This mailbox cannot send mail".into() });
                        continue;
                    };
                    let task = pool
                        .submit_named(Class::Interactive, "mail-send", move || mutator.send(&message))
                        .map_err(submit_error)?;
                    send_jobs.push((draft_id, task));
                }
                Request::LoadAllOlder(cancel) => {
                    if !auth_reported && !cancel.is_cancelled() {
                        queued_older = Some(cancel);
                    }
                }
                Request::StopLoadOlder => {
                    queued_older = None;
                    if let Some(cancel) = &loading_older { cancel.cancel(); }
                }
            }
        }
        if let Some(id) = selected {
            // Only the latest selection needs a reader. Keep cancelled jobs
            // until they return so retirement still joins every file writer.
            for read in &mut downloads.bodies {
                if read.interactive && read.id != id { read.cancel(); }
            }
            if let Ok(text) = index.body(id) {
                reply!(Reply::Body { id, text: Arc::new(crate::presentation::preview(&text)) });
                let fetched = index.is_body_fetched(id);
                let rich = if fetched { index.rich_body(id).ok().flatten() } else { None };
                if let Some(rich) = rich {
                    if !rich.html.is_empty() {
                        reply!(Reply::RichBody { id, rich: Arc::new(rich) });
                    }
                } else if let Some(read) = downloads.bodies.iter_mut().find(|read| read.id == id && !read.cancel.is_cancelled()) {
                    read.interactive = true;
                    read.job.raise(Class::Interactive);
                } else if let Ok(key) = index.item_key(id) {
                    let mut read = BodyRead::start(&pool, reader.clone(), id, key, Class::Interactive)?;
                    read.quiet = fetched;
                    downloads.bodies.push(read);
                }
            }
        }
        if !auth_reported {
            if let Some(reason) = source.is_auth_required() {
                auth_reported = true;
                queued_older = None;
                if let Some(cancel) = &loading_older { cancel.cancel(); }
                reply!(Reply::AuthRequired(reason));
            }
        }
        let reading = downloads.bodies.iter().any(|read| read.interactive);
        for i in (0..downloads.bodies.len()).rev() {
            let read = &mut downloads.bodies[i];
            if reading && !read.interactive && !read.cancel.is_cancelled() { continue; }
            let Some(result) = read.job.try_take() else { continue };
            let BodyRead { id, interactive, quiet, cancel, .. } = downloads.bodies.swap_remove(i);
            // A new inventory may already have retired this UID namespace.
            if cancel.is_cancelled() || !index.records.contains_key(&id) { continue; }
            match result.unwrap_or_else(|_| Err("The read stopped".into())) {
                Ok(message) => {
                    if interactive {
                        let (text, rich) = message.reader_body();
                        reply!(Reply::Body { id, text: Arc::new(text) });
                        if let Some(rich) = rich {
                            reply!(Reply::RichBody { id, rich });
                        }
                    }
                    match index.store_body(id, message) {
                        Ok(row) => {
                            prepared_dirty = true;
                            if interactive { reply!(Reply::MessageUpdated(row)); }
                        }
                        Err(error) if interactive => reply!(Reply::ActionError(format!("Could not cache this message. {error}"))),
                        Err(error) => return Err(error),
                    }
                }
                Err(error) if error == READ_GONE => {
                    if let Ok(key) = index.item_key(id) {
                        index.remove(&key)?;
                        prepared_dirty = true;
                    }
                }
                Err(error) if quiet => log!("mail: a cached message could not be read again: {error}"),
                Err(error) if interactive => reply!(Reply::ActionError(format!("The whole message could not be loaded. {error}"))),
                Err(_) => {
                    if let Some(pass) = &mut backfill {
                        pass.failed += 1;
                        pass.next = Instant::now() + Duration::from_secs(2);
                    }
                }
            }
        }
        for i in (0..downloads.jobs.len()).rev() {
            let Some(result) = downloads.jobs[i].2.try_take() else { continue };
            let (id, which, _) = downloads.jobs.swap_remove(i);
            reply!(match result.unwrap_or_else(|_| Err("The download stopped".into())) {
                Ok(path) => Reply::Attachment { id, index: which, path },
                Err(message) => Reply::AttachmentError { id, index: which, message },
            });
        }
        for (key, changes) in &mut modifications {
            if let Some((undo, task)) = &mut changes.active {
                let Some(result) = task.try_take() else { continue };
                match result.unwrap_or_else(|_| Err("The change stopped".into())) {
                    Ok(()) => reply!(Reply::ActionOk),
                    Err(error) => {
                        index.update_labels(undo)?;
                        prepared_dirty = true;
                        if let Some(row) = index.keys.get(key).and_then(|entry| index.records.get(&entry.0)) {
                            reply!(Reply::MessageUpdated(row.clone()));
                        }
                        reply!(Reply::ActionError(error));
                    }
                }
                changes.active = None;
            }
            if let Some(op) = changes.queue.pop_front() {
                let Some(undo) = index.update_labels(&op.delta(key))? else {
                    reply!(Reply::ActionError(READ_GONE.into()));
                    continue;
                };
                reply!(Reply::MessageUpdated(index.records[&index.keys[key].0].clone()));
                prepared_dirty = true;
                let sender = mutator.as_ref().unwrap().clone();
                let key = key.clone();
                let task = pool.submit_named(Class::Interactive, "mail-modify", move || sender.modify(&key, op))
                    .map_err(submit_error)?;
                changes.active = Some((undo, task));
            }
        }
        modifications.retain(|_, changes| changes.active.is_some() || !changes.queue.is_empty());
        for i in (0..send_jobs.len()).rev() {
            let Some(result) = send_jobs[i].1.try_take() else { continue };
            let (draft_id, _) = send_jobs.swap_remove(i);
            let outcome = result.unwrap_or_else(|_| SendOutcome::Uncertain("The send worker stopped".into()));
            if matches!(outcome, SendOutcome::Accepted { .. }) {
                refresh_now = true;
            }
            reply!(Reply::Delivery { draft_id, outcome });
        }
        let search_due = query_dirty && query_at.elapsed() > Duration::from_millis(90);
        let background = !reading && !search_due;
        // One chunk of addresses a turn, and only when the UI has room for
        // it: this never holds up a search or an answer.
        if background && contact_chunk.is_none() {
            let mut observed = Vec::new();
            while observed.len() < CONTACT_CHUNK {
                let Some(key) = contact_pending.pop_front() else { break };
                let Some(row) = index.keys.get(&key).and_then(|entry| index.records.get(&entry.0)) else { continue };
                observed.push(ContactObservation {
                    is_sent: row.label_ids.iter().any(|label| label == "SENT"),
                    date_unix: row.date,
                    from: row.from.clone(),
                    reply_to: row.reply_to.clone(),
                    to: row.to.clone(),
                    cc: row.cc.clone(),
                    msg_key: key,
                });
            }
            if !observed.is_empty() {
                contact_chunk = Some(Reply::ContactsObserved(observed));
            }
        }
        if let Some(chunk) = contact_chunk.take() {
            match out.try_send(chunk) {
                Ok(()) => SignalToUI::set_ui_signal(),
                Err(TrySendError::Full(chunk)) => contact_chunk = Some(chunk),
                Err(TrySendError::Disconnected(_)) => return Ok(()),
            }
        }
        if background && !scan_active && !auth_reported {
            if let Some(cancel) = queued_older.take().filter(|cancel| !cancel.is_cancelled()) {
                if let Some(mutator) = mutator.as_ref().filter(|_| older_reported) {
                    mutator.load_all_older(cancel.clone());
                    loading_older = Some(cancel);
                } else {
                    cancel.cancel();
                    reply!(Reply::OlderAvailable(false));
                }
            }
        }
        if background && !scan_active && !auth_reported && (loading_older.is_some() || refresh_now || refresh_at.elapsed() >= poll) {
            backfill = None;
            refresh_now = false;
            pending_cursor = None;
            sync_notice = None;
            source.begin_sync(cursor.as_deref())?;
            reader = source.reader();
            scan_active = true;
            discovery_done = false;
            seen.clear();
            removed_in_scan.clear();
            window = ResyncWindow::default();
            failed = 0;
            unreadable = 0;
            processed = 0;
            reused = 0;
            scan_began = Instant::now();
            timing = ScanTiming::default();
        }
        // Probes share the four reader lanes. The baseline's history is applied
        // after their results, so an older snapshot cannot undo a later event.
        for i in (0..probes.len()).rev() {
            if !background { break; }
            let Some(result) = probes[i].1.try_take() else { continue };
            let (key, _) = probes.swap_remove(i);
            match result {
                Ok(Ok(Some(delta))) => { index.update_labels(&delta)?; }
                Ok(Ok(None)) => { index.remove(&key)?; }
                _ => failed += 1,
            }
            prepared_dirty = true;
        }
        while background && probes.len() + jobs.len() < read_lanes {
            let Some(key) = probe_keys.pop_front() else { break };
            let reader = reader.clone();
            let id = key.clone();
            let task = pool.submit_named(Class::Visible, "mail-labels", move || reader.read_labels(&id))
                .map_err(submit_error)?;
            probes.push((key, task));
        }
        // The configured Gmail and IMAP adapters submit discovery on the
        // pool. Don't ask for another page while a read needs the wire.
        if background && scan_active && !discovery_done && !commit_page && probes.is_empty() && probe_keys.is_empty()
            && removals.is_empty() && updates.is_empty()
            && pending.len() < read_lanes {
            let phase = Instant::now();
            let mut batch = source.next_batch(workers * 16)?;
            timing.discovery += phase.elapsed();
            if let Some(page) = batch.resync_page {
                window.page(&index, &batch.entries, page);
            }
            commit_page = batch.commit_page;
            discovery_done = batch.complete;
            unreadable = batch.unreadable;
            full_inventory = batch.full_inventory;
            if batch.cursor.is_some() {
                pending_cursor = batch.cursor;
            }
            if let Some(notice) = batch.notice {
                emit(out, Reply::Status(notice.clone()));
                sync_notice = Some(notice);
            }
            // Skip unchanged snapshots before opening a write transaction or
            // dirtying a search. New messages supply their own labels on read.
            batch.label_updates.retain(|delta| {
                let Some(ids) = &delta.current_ids else { return true };
                let Some(row) = index.keys.get(&delta.key).and_then(|(id, _)| index.records.get(id)) else { return false };
                row.label_ids != *ids || row.mailboxes != delta.resolved_mailboxes || row.labels != delta.resolved_labels
                    || delta.unread != Some(row.unread) || delta.starred != Some(row.starred)
            });
            if !batch.removed.is_empty() {
                removed_in_scan.extend(batch.removed.iter().cloned());
                pending.retain(|entry| !removed_in_scan.contains(&entry.key));
                completed.retain(|(entry, _)| !removed_in_scan.contains(&entry.key));
                completed_bytes = completed.iter().map(|(_, msg)| msg.staging_bytes()).sum();
            }
            removals = batch.removed.into();
            updates = batch.label_updates.into();
            for entry in batch.entries {
                if removed_in_scan.contains(&entry.key) { continue; }
                if loading_older.is_none() { seen.insert(entry.key.clone()); }
                if index
                    .keys
                    .get(&entry.key)
                    .is_some_and(|(id, revision)| *revision == entry.revision ||
                        (source.metadata_revision() == Some(entry.revision.as_str()) && index.is_body_fetched(*id)))
                {
                    reused += 1;
                } else {
                    pending.push_back(entry);
                }
            }
        }

        // History can contain many pages of changes. Finish them before
        // applying reads or advancing the cursor, yielding between writes.
        let changing = !removals.is_empty() || !updates.is_empty();
        if background && changing {
            let removed = removals.len().min(WRITE_BATCH_MESSAGES);
            let changed = updates.len().min(WRITE_BATCH_MESSAGES - removed);
            index.begin()?;
            for key in removals.drain(..removed) { index.remove(&key)?; }
            for delta in updates.drain(..changed) { index.update_labels(&delta)?; }
            index.commit()?;
            prepared_dirty = true;
        }
        let background = background && !changing;
        for i in (0..jobs.len()).rev() {
            if !background || completed.len() >= WRITE_BATCH_MESSAGES || completed_bytes >= WRITE_BATCH_BYTES { break; }
            if let Some(result) = jobs[i].1.try_take() {
                let (entry, _) = jobs.swap_remove(i);
                if removed_in_scan.contains(&entry.key) { continue; }
                match result {
                    Ok((duration, result)) => {
                        timing.decode += duration;
                        timing.decode_max = timing.decode_max.max(duration);
                        match result {
                            Ok(message) => {
                                completed_bytes = completed_bytes.saturating_add(message.staging_bytes());
                                completed.push((entry, message));
                            }
                            // Deleted between its listing and this read.
                            Err(error) if error == READ_GONE => {
                                index.remove(&entry.key)?;
                                prepared_dirty = true;
                            }
                            Err(error) => {
                                if loading_older.as_ref().is_some_and(|cancel| !cancel.is_cancelled()) {
                                    sync_notice.get_or_insert(error);
                                }
                                failed += 1;
                            }
                        }
                    }
                    _ => failed += 1,
                }
            }
        }
        if let Some(cancel) = &loading_older {
            if failed != 0 || cancel.is_cancelled() {
                // Drain successful reads, but never checkpoint a partial page.
                cancel.cancel();
                failed += pending.len();
                pending.clear();
                discovery_done = true;
            }
        }
        // Refill the decoder lanes before writing, so preparation overlaps
        // the durable writer instead of stopping between every tiny batch.
        while background && jobs.len() < read_lanes {
            let Some(entry) = pending.pop_front() else {
                break;
            };
            let reader = reader.clone();
            let task_entry = entry.clone();
            let stopped = stop.clone();
            match pool.submit_named(Class::Visible, "mail-decode-index", move || {
                let phase = Instant::now();
                let result = if stopped.load(Ordering::Relaxed) {
                    Err("Stopped".into())
                } else {
                    reader.read(&task_entry).map(PreparedMessage::new)
                };
                (phase.elapsed(), result)
            }) {
                Ok(handle) => jobs.push((entry, handle)),
                Err(error) => return Err(error.to_string()),
            }
        }
        timing.peak_jobs = timing.peak_jobs.max(jobs.len());
        let drained = background && scan_active && (discovery_done || commit_page) && pending.is_empty() && jobs.is_empty();
        // Bound staging by count, approximate bytes, and latency. Never open
        // a transaction while waiting for a decoder or a user command.
        if background && !completed.is_empty() && (completed.len() >= WRITE_BATCH_MESSAGES
            || completed_bytes >= WRITE_BATCH_BYTES
            || commit_at.elapsed() >= Duration::from_millis(100) || drained) {
            let phase = Instant::now();
            index.begin()?;
            for (entry, mut message) in completed.drain(..) {
                if source.metadata_revision().is_some() {
                    if let Some(old) = index.keys.get(&entry.key).and_then(|(id, _)| index.records.get(id)) {
                        // A read or label change may have overtaken the metadata upgrade.
                        if old.body_fetched { continue; }
                        message.keep_labels(old);
                    }
                }
                index.upsert(&entry.key, &entry.revision, message)?;
                if mutator.is_some() {
                    contact_pending.push_back(entry.key);
                }
                processed += 1;
            }
            index.commit()?;
            timing.store += phase.elapsed();
            timing.batches += 1;
            completed_bytes = 0;
            commit_at = Instant::now();
            prepared_dirty = true;
        }
        // Prune once, after all upserts, through the same bounded writes.
        // The inventory is complete only after these deletions commit.
        if drained && discovery_done && full_inventory && unreadable == 0 && failed == 0 {
            full_inventory = false;
            removals.extend(index.keys.keys().filter(|key| !seen.contains(*key)).cloned());
        }
        let drained = drained && removals.is_empty();
        let page_done = drained && commit_page;
        if drained {
            commit_page = false;
            if window.end.is_some() {
                probe_keys = std::mem::take(&mut window).probes(&index);
            }
            // The last upsert has committed. A failed page ends discovery
            // here so a later success can never skip over a missing read.
            if let Some(next) = pending_cursor.take() {
                if failed == 0 && unreadable == 0 {
                    index.save_cursor(&next)?;
                    cursor = Some(next);
                } else {
                    discovery_done = true;
                }
            }
        }
        if drained && discovery_done {
            scan_active = false;
            refresh_at = Instant::now();
            if sync_notice.is_none() && source.backfill_bodies() && index.next_missing_body(None).is_some() {
                backfill = Some(BodyBackfill {
                    before: None, next: refresh_at + BODY_INTERVAL, batch: 0, failed: 0,
                });
            }
            prepared_dirty = true;
            let summary = format!("{} indexed · {processed} updated · {reused} cached · {} unreadable · {workers} workers · {:.2}s", index.records.len(), failed + unreadable, began.elapsed().as_secs_f64());
            eprintln!("mail-index: {summary}");
            eprintln!("mail-index: scan timing · {:.3}s wall · {:.3}s discovery · {:.3}s database/index · {:.3}s searches · {:.3}s combined decoder time · {:.1}ms slowest decode · {} batches · {} peak jobs", scan_began.elapsed().as_secs_f64(), timing.discovery.as_secs_f64(), timing.store.as_secs_f64(), timing.search.as_secs_f64(), timing.decode.as_secs_f64(), timing.decode_max.as_secs_f64()*1000.0, timing.batches, timing.peak_jobs);
            let older = source.has_more_older(cursor.as_deref());
            let finished_older = loading_older.take();
            if let Some(cancel) = &finished_older {
                cancel.cancel();
                let state = if older { "Loading paused" } else { "All mail loaded" };
                sync_notice.get_or_insert_with(|| format!("{state} · {} indexed", index.records.len()));
            }
            reply!(Reply::ScanDone(sync_notice.take().unwrap_or(summary)));
            if older != older_reported || finished_older.is_some() {
                older_reported = older;
                reply!(Reply::OlderAvailable(older));
            }
        }
        if scan_active && benchmark_at.elapsed() > Duration::from_secs(2) {
            eprintln!("mail-index: progress · {processed} updated · {reused} reused · {} discovered · {} in flight · {:.1}s wall · {:.1}s store · {:.1}s decode", seen.len(), jobs.len(), scan_began.elapsed().as_secs_f64(), timing.store.as_secs_f64(), timing.decode.as_secs_f64());
            benchmark_at = Instant::now();
        }
        if scan_active && (status_at.elapsed() > Duration::from_millis(250) || page_done) {
            status_at = Instant::now();
            if let Some(cancel) = &loading_older {
                if !cancel.is_cancelled() {
                    emit(out, Reply::Status(format!("Loading older · {} indexed", index.records.len())));
                }
            } else {
                emit(out, Reply::Status(format!("Indexing · {} discovered · {processed} updated · {reused} cached · {} unreadable · {workers} workers", seen.len(), failed + unreadable)));
            }
        }
        let due = search_due
            || background && prepared_dirty && !query_dirty && (page_done || last_results.elapsed() > Duration::from_secs(1));
        if due {
            let expected = query.0;
            let phase = Instant::now();
            let result = index.search_accounts(&mut others, &query.1, query.2, || {
                stop.load(Ordering::Relaxed) || generation.load(Ordering::Relaxed) != expected
            });
            timing.search += phase.elapsed();
            if generation.load(Ordering::Relaxed) == expected {
                match result {
                    Ok(page) => {
                        if out
                            .send(Reply::Results {
                                generation: expected,
                                page: Arc::new(page),
                            })
                            .is_err()
                        {
                            return Ok(());
                        }
                        SignalToUI::set_ui_signal();
                    }
                    Err(message) => {
                        if out
                            .send(Reply::QueryError {
                                generation: expected,
                                message,
                            })
                            .is_err()
                        {
                            return Ok(());
                        }
                        SignalToUI::set_ui_signal();
                    }
                }
            }
            query_dirty = false;
            prepared_dirty = false;
            last_results = Instant::now();
        }
        if let Some(pass) = &mut backfill {
            let idle = background && !auth_reported && !scan_active && !refresh_now && !query_dirty
                && downloads.bodies.is_empty() && downloads.jobs.is_empty()
                && send_jobs.is_empty() && modifications.is_empty();
            if idle && source.backfill_bodies() {
                let next = index.next_missing_body(pass.before);
                if next.is_none() || pass.batch == BODY_BATCH {
                    let suffix = if pass.failed == 0 { String::new() } else { format!(" · {} awaiting retry", pass.failed) };
                    emit(out, Reply::Status(format!("Cached {} / {} messages for offline search{suffix}", index.cached_body_count(), index.records.len())));
                    pass.batch = 0;
                    pass.next = pass.next.max(Instant::now() + Duration::from_millis(500));
                }
                if let Some((date, id)) = next {
                    if Instant::now() >= pass.next {
                        let key = index.item_key(id)?;
                        downloads.bodies.push(BodyRead::start(&pool, reader.clone(), id, key, Class::Background)?);
                        pass.before = Some((date, id));
                        pass.batch += 1;
                        pass.next = Instant::now() + BODY_INTERVAL;
                    }
                } else {
                    backfill = None;
                }
            }
        }
        // Commands wake the coordinator immediately. Check in-flight body
        // tasks just as often when discovery has gone idle.
        let wait = if scan_active || reading { 1 } else { 20 };
        received = match requests.recv_timeout(Duration::from_millis(wait)) {
            Ok(request) => Some(request),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gmail::{
        client::tests::{test_client, API},
        source::{tests::{mailbox_with, results, send, wait_for}, SyncCursor},
        testutil::{MockResponse, MockServer, TempDir},
    };

    fn start(cx: &mut Cx, server: &MockServer, cache: &std::path::Path) -> MailWorker {
        let source = GmailSource::with_backfill_cap(test_client(&server.url, "a"), 1);
        let worker = MailWorker::spawn_source(cx, Box::new(source), cache.to_owned()).unwrap();
        wait_for(&worker, "older pages", |reply| matches!(reply, Reply::OlderAvailable(true)).then_some(()));
        worker
    }

    fn saved(cache: &std::path::Path) -> SyncCursor {
        let mut index = MailIndex::open(cache, "gmail:user@gmail.com").unwrap();
        SyncCursor::from_json(&index.load_cursor().unwrap().unwrap()).unwrap()
    }

    #[test]
    fn newest_body_reaches_reader_and_cache_during_older_listing() {
        let (entered, waiting) = mpsc::channel();
        let block = move || {
            let (release, blocked) = mpsc::channel();
            entered.send(release).unwrap();
            blocked.recv_timeout(Duration::from_secs(5)).unwrap();
        };
        let html = |words| format!("<p>zeppelin {}</p>", "mail ".repeat(words));
        let reads = AtomicU64::new(0);
        let (_, server) = mailbox_with(8, 4, move |request| {
            if request.path().ends_with("/messages") && request.field("pageToken").is_some() {
                block();
            }
            if request.field("format").as_deref() != Some("full") || request.field("fields").is_some() {
                return None;
            }
            let turn = reads.fetch_add(1, Ordering::Relaxed);
            if turn == 2 { block(); }
            let id = request.path().rsplit('/').next().unwrap();
            let body = html(if turn < 2 { 375 } else { 440 });
            let data = crate::gmail::encoding::base64url_encode_nopad(body.as_bytes());
            Some(MockResponse::json(200, &format!(
                r#"{{"id":"{id}","labelIds":["INBOX"],"payload":{{"mimeType":"text/html","body":{{"size":{},"data":"{data}"}}}}}}"#,
                body.len()
            )))
        });
        let dir = TempDir::new("older-read");
        let cache = dir.path().join("mail.sqlite3");
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let worker = start(&mut cx, &server, &cache);
        let mut ids: Vec<_> = results(&worker, 1, "").hits.iter().map(|row| row.id).collect();
        ids.sort_unstable();
        assert_eq!(ids.len(), 4);
        // Two 1.9 kB rich rows on one page. Inserting 2.2 kB between
        // them requires three leaves, regardless of metadata arrival order.
        for id in [ids[0], ids[2]] {
            send(&worker, Request::Read(id));
            wait_for(&worker, "cached neighbor", |reply|
                matches!(reply, Reply::MessageUpdated(row) if row.id == id && row.body_fetched).then_some(()));
        }
        send(&worker, Request::LoadAllOlder(CancelToken::new()));
        let listing = waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        send(&worker, Request::Read(ids[3]));
        let stale = waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let selected = ids[1];
        send(&worker, Request::Read(selected));
        let mut plain = false;
        let mut rich = false;
        wait_for(&worker, "latest body before either blocked request returns", |reply| {
            match reply {
                Reply::Body { id, text } if id == selected && text.contains("zeppelin") => plain = true,
                Reply::RichBody { id, rich: body } if id == selected => {
                    assert!(plain);
                    assert_eq!(body.html, html(440));
                    rich = true;
                }
                Reply::MessageUpdated(row) => {
                    assert_eq!(row.id, selected);
                    assert!(rich && row.body_fetched);
                    return Some(());
                }
                Reply::ActionError(message) => panic!("{message}"),
                _ => {}
            }
            None
        });
        let mut stored = MailIndex::open(&cache, "gmail:user@gmail.com").unwrap();
        assert_eq!(stored.rich_body(selected).unwrap().unwrap().html, html(440));
        assert!(stored.body(selected).unwrap().contains("zeppelin"));
        assert_eq!(saved(&cache).backfill_fetched, 4);
        stale.send(()).unwrap();
        listing.send(()).unwrap();
        wait_for(&worker, "resumed listing", |reply| matches!(reply, Reply::OlderAvailable(false)).then_some(()));
        assert_eq!(saved(&cache).backfill_fetched, 8);
        assert!(stored.rich_body(ids[3]).unwrap().is_none());
    }

    #[test]
    fn body_survives_failed_cache_write_and_can_be_retried() {
        let (_, server) = mailbox_with(2, 1, |_| None);
        let dir = TempDir::new("body-retry");
        let cache = dir.path().join("mail.sqlite3");
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let worker = start(&mut cx, &server, &cache);
        let id = results(&worker, 1, "").hits[0].id;
        // Force the last write of the three to fail after the first two
        // succeeded. Reopening the cache recreates the missing table.
        makepad_sqlite::Connection::open(&cache, Duration::from_millis(500)).unwrap()
            .execute("DROP TABLE mail_rich_v1", &[]).unwrap();
        send(&worker, Request::Read(id));
        let mut shown = false;
        wait_for(&worker, "cache error", |reply| {
            match reply {
                Reply::Body { text, .. } if text.contains("zeppelin") => shown = true,
                Reply::ActionError(message) if message.contains("Could not cache") => return Some(()),
                Reply::MessageUpdated(_) => panic!("a failed write must not mark the message as cached"),
                _ => {}
            }
            None
        });
        assert!(shown);
        let mut stored = MailIndex::open(&cache, "gmail:user@gmail.com").unwrap();
        assert!(stored.body(id).unwrap().contains("Snippet"));
        assert_eq!(results(&worker, 2, "zeppelin").total, 0);
        send(&worker, Request::Read(id));
        wait_for(&worker, "committed retry", |reply|
            matches!(reply, Reply::MessageUpdated(row) if row.id == id && row.body_fetched).then_some(()));
        assert!(stored.body(id).unwrap().contains("zeppelin"));
        assert_eq!(results(&worker, 3, "zeppelin").total, 1);
    }

    #[test]
    fn scan_finishes_after_all_label_changes_removals_and_pruning() {
        const COUNT: usize = WRITE_BATCH_MESSAGES + 1;
        struct Inventory;
        impl MailReader for Inventory {
            fn read(&self, _: &SourceEntry) -> Result<MailMessage, String> {
                panic!("unchanged messages are reused")
            }
        }
        impl MailSource for Inventory {
            fn id(&self) -> &str { "inventory" }
            fn reader(&self) -> Arc<dyn MailReader> { Arc::new(Inventory) }
            fn begin_sync(&mut self, _: Option<&str>) -> Result<(), String> { Ok(()) }
            fn next_batch(&mut self, _: usize) -> Result<SourceBatch, String> {
                Ok(SourceBatch {
                    entries: (0..COUNT).map(|id| SourceEntry { key: id.to_string(), revision: "1".into() }).collect(),
                    label_updates: (0..COUNT).map(|id| MailMutation::SetStarred(true).delta(&id.to_string())).collect(),
                    removed: (COUNT..2 * COUNT).map(|id| id.to_string()).collect(),
                    complete: true, full_inventory: true, cursor: Some("done".into()), ..Default::default()
                })
            }
        }
        let dir = TempDir::new("batch-changes");
        let cache = dir.path().join("mail.sqlite3");
        let mut stored = MailIndex::open(&cache, Inventory.id()).unwrap();
        stored.begin().unwrap();
        for id in 0..3 * COUNT {
            stored.upsert(&id.to_string(), "1", PreparedMessage::new(MailMessage::default())).unwrap();
        }
        stored.commit().unwrap();
        drop(stored);
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let worker = MailWorker::spawn_source(&mut cx, Box::new(Inventory), cache.clone()).unwrap();
        wait_for(&worker, "completed inventory", |reply| matches!(reply, Reply::ScanDone(_)).then_some(()));
        let mut stored = MailIndex::open(&cache, Inventory.id()).unwrap();
        assert_eq!(stored.load_cursor().unwrap().as_deref(), Some("done"));
        let range = stored.cache_ranges(1)[0];
        let loaded = CachePartition::load(&cache, Inventory.id(), range, &AtomicU64::new(0), || false).unwrap();
        stored.install_partition(0, loaded);
        assert_eq!(stored.records.len(), COUNT);
        assert!(stored.records.values().all(|row| row.starred));
    }

    #[test]
    fn older_pages_are_searchable_before_stop_and_resume_after_restart() {
        let (entered, waiting) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let gate = std::sync::Mutex::new(Some(blocked));
        let (_, server) = mailbox_with(5, 1, move |request| {
            if request.path().ends_with("/messages/m004") {
                if let Some(blocked) = gate.lock().unwrap().take() {
                    entered.send(()).unwrap();
                    blocked.recv_timeout(Duration::from_secs(5)).unwrap();
                }
            }
            None
        });
        let dir = TempDir::new("older-restart");
        let cache = dir.path().join("mail.sqlite3");
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let worker = start(&mut cx, &server, &cache);
        assert_eq!(results(&worker, 1, "subject:m002").total, 0);
        let cancel = CancelToken::new();
        send(&worker, Request::LoadAllOlder(cancel.clone()));
        wait_for(&worker, "live search hit", |reply| match reply {
            Reply::Results { generation: 1, page } if page.indexed == 2 => {
                assert_eq!(page.hits[0].subject, "Subject m002");
                Some(())
            }
            _ => None,
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let checkpoint = saved(&cache);
        assert!(checkpoint.backfill_done && !cancel.is_cancelled());
        assert_eq!((checkpoint.backfill_fetched, checkpoint.backfill_page_token.as_deref()), (3, Some("3")));
        send(&worker, Request::StopLoadOlder);
        wait_for(&worker, "pause", |reply| matches!(reply, Reply::ScanDone(s) if s.starts_with("Loading paused")).then_some(()));
        wait_for(&worker, "resume offered", |reply| matches!(reply, Reply::OlderAvailable(true)).then_some(()));
        assert!(cancel.is_cancelled());
        release.send(()).unwrap();
        assert_eq!(saved(&cache), checkpoint);
        assert_eq!(server.count("GET", &format!("{API}/messages?")), 4);
        worker.stop.store(true, Ordering::Release);
        // Disconnection follows the writer dropping its SQLite connection.
        while worker.rx.recv_timeout(Duration::from_secs(5)).is_ok() {}
        assert!(worker.finished.load(Ordering::Acquire));
        drop(worker);

        let worker = start(&mut cx, &server, &cache);
        assert_eq!(results(&worker, 1, "").total, 3);
        let resume = CancelToken::new();
        send(&worker, Request::LoadAllOlder(resume.clone()));
        wait_for(&worker, "completion", |reply| matches!(reply, Reply::ScanDone(s) if s.starts_with("All mail loaded")).then_some(()));
        wait_for(&worker, "exhaustion", |reply| matches!(reply, Reply::OlderAvailable(false)).then_some(()));
        assert!(resume.is_cancelled());
        assert_eq!(results(&worker, 2, "").total, 5);
        let done = saved(&cache);
        assert_eq!((done.backfill_fetched, done.backfill_page_token), (5, None));
        let tokens: Vec<_> = server.requests().iter().filter(|r| r.path().ends_with("/messages"))
            .filter_map(|r| r.field("pageToken")).collect();
        assert_eq!(tokens, ["1", "2", "3", "3", "4"], "only the interrupted page repeats");
    }

    #[test]
    fn failed_last_page_keeps_the_committed_token() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        for code in [200, 403, 401] {
            let malformed = AtomicBool::new(true);
            let (_, server) = mailbox_with(3, 1, move |request| {
                if !request.path().ends_with("/messages/m003") { return None; }
                if code == 200 && !malformed.swap(false, Ordering::Relaxed) { return None; }
                Some(MockResponse::json(code, match code {
                    403 => r#"{"error":{"errors":[{"reason":"dailyLimitExceeded"}]}}"#,
                    401 => r#"{"error":{"code":401}}"#,
                    _ => "invalid metadata",
                }))
            });
            let dir = TempDir::new("older-failed");
            let cache = dir.path().join("mail.sqlite3");
            let worker = start(&mut cx, &server, &cache);
            let cancel = CancelToken::new();
            send(&worker, Request::LoadAllOlder(cancel.clone()));
            let mut auth = false;
            let mut paused = false;
            wait_for(&worker, "failed page", |reply| {
                match reply {
                    Reply::OlderAvailable(available) => { assert!(available); paused = true; }
                    Reply::AuthRequired(_) => auth = true,
                    Reply::ScanDone(status) if code == 403 => assert!(status.contains("quota"), "{status}"),
                    _ => {}
                }
                (paused && auth == (code == 401)).then_some(())
            });
            assert!(cancel.is_cancelled());
            let cursor = saved(&cache);
            assert!(cursor.backfill_done);
            assert_eq!((cursor.backfill_fetched, cursor.backfill_page_token.as_deref()), (2, Some("2")));
            assert_eq!((cursor.history_id.as_str(), cursor.baseline_history_id.as_str()), ("100", "100"));
            if code == 200 {
                send(&worker, Request::LoadAllOlder(CancelToken::new()));
                wait_for(&worker, "retry", |reply| matches!(reply, Reply::OlderAvailable(false)).then_some(()));
                assert_eq!(saved(&cache).backfill_fetched, 3);
                assert_eq!(server.count("GET", &format!("{API}/messages/m002?")), 1);
                assert_eq!(server.count("GET", &format!("{API}/messages/m003?")), 2);
            }
        }
    }
}
