//! Missing part models: one pool job owns imports, file reads, hashes and mesh parsing.
//! The UI queues distinct numbers and drains results. The worker owns retries and library I/O.

use fab_elec_import::{
    cache::MeshCache,
    easyeda::Lcsc,
    library::{Entry, Fetch, ImportError, Library, Source},
};
use fab::model_sources::ModelSource;
use makepad_network::blocking_http::{request_no_redirect, CancelToken, Limits, Request, Response};
use makepad_widgets::jobs::{JobHandle, JobSpec};
use makepad_widgets::log;
use makepad_widgets::makepad_platform::thread::{Class, TaskPool, ToUIReceiver, ToUISender};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Only the two service URLs built from a validated part number or model uuid can be fetched.
/// Comparing the builder's bytes also excludes extra queries, fragments, ports and path segments.
pub fn allowed(url: &str) -> bool {
    if let Some(rest) = url.strip_prefix("https://easyeda.com/api/products/") {
        if let Some(number) = rest.strip_suffix("/components?version=6.4.19.5") {
            if let Some(digits) = number.strip_prefix('C') {
                return (1..=12).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
                    && url == Lcsc::component_url(number);
            }
        }
    }
    if let Some(uuid) = url.strip_prefix("https://modules.easyeda.com/3dmodel/") {
        return (1..=64).contains(&uuid.len()) && uuid.bytes().all(|b| b.is_ascii_hexdigit())
            && url == Lcsc::model_url(uuid);
    }
    false
}

type Get = Box<dyn FnMut(&str) -> Result<Response, String> + Send>;
pub type Fetcher = Arc<dyn Fn(CancelToken) -> Get + Send + Sync>;

fn part_request(cancel: &CancelToken, url: &str) -> Result<Response, String> {
    if !allowed(url) {
        return Err(format!("GET {url} is not an allowed part-service URL; check the part number"));
    }
    let limits = Limits { max_body_bytes: usize::MAX, ..Limits::default() };
    // blocking_http supplies the generic makepad-network/1.0 agent and reserves that header.
    let request = Request::get(url).limits(limits).cancel_token(cancel.clone());
    request_no_redirect(request).map_err(|e| e.to_string())
}

#[derive(Clone, Copy)]
struct Pause {
    until: u64,
    status: u16,
}

struct Net {
    request: Get,
    pause: Option<Pause>,
}

impl Fetch for Net {
    fn get(&mut self, url: &str) -> Result<(u16, Vec<u8>), String> {
        if let Some(pause) = self.pause {
            return Err(format!("the part service paused requests until {}", pause.until));
        }
        let response = (self.request)(url)?;
        if matches!(response.status, 429 | 503) {
            let seconds = response.header("retry-after").map(str::trim)
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .map_or(600, |s| s.parse::<u64>().unwrap_or(u64::MAX));
            self.pause = Some(Pause { until: unix_now().saturating_add(seconds), status: response.status });
        }
        Ok((response.status, response.body))
    }
}

fn file_error(number: &str, path: &Path, operation: &str, message: &str) -> String {
    format!("{number}: the part library at {} could not be {operation}: {message}; \
        check the folder's permissions and available space, then try again", path.display())
}

fn import_error(number: &str, error: ImportError) -> String {
    match error {
        ImportError::Number(_) => format!(
            "{number:?} is not a valid part number; use C followed by 1 to 12 digits, as listed by the part service"
        ),
        ImportError::Request { number, message, .. } => format!(
            "{number}: the part service did not answer ({message}); try again later"
        ),
        ImportError::Response { number, issue, .. } => format!(
            "{number}: the part service did not provide a usable part ({issue}); check the number"
        ),
        ImportError::Io { path, message } => file_error(number, &path, "read or written", &message),
    }
}

const DAY: u64 = 86_400;

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

struct Backoff {
    path: PathBuf,
    entries: BTreeMap<String, (u64, u32)>,
    logged_write_error: bool,
}

impl Backoff {
    fn load(root: &Path) -> Self {
        let path = root.join("backoff.tsv");
        let mut entries = BTreeMap::new();
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                for line in text.lines() {
                    let mut fields = line.split('\t');
                    if let (Some(number), Some(next), Some(count), None) =
                        (fields.next(), fields.next(), fields.next(), fields.next())
                    {
                        if let (Ok(next), Ok(count)) = (next.parse(), count.parse()) {
                            entries.insert(number.to_owned(), (next, count));
                        }
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log!("part models: could not read {}: {error}", path.display()),
        }
        Self { path, entries, logged_write_error: false }
    }

    fn record_import(&mut self, number: &str, failed: bool) {
        if failed {
            let (next, failures) = self.entries.entry(number.to_owned()).or_default();
            *failures = failures.saturating_add(1);
            let days = match *failures { 1 => 1, 2 => 7, _ => 30 };
            *next = unix_now().saturating_add(days * DAY);
        } else if self.entries.remove(number).is_none() {
            return;
        }
        let mut text = String::new();
        for (number, (next, count)) in &self.entries {
            writeln!(text, "{number}\t{next}\t{count}").expect("writing to a String");
        }
        if let Err(error) = fab_model::project::write_atomic(&self.path, text.as_bytes()) {
            if !self.logged_write_error {
                self.logged_write_error = true;
                log!("part models: could not write backoff: {error}");
            }
        }
    }
}

/// Canonical `parts/<source.folder()>/<N>.glb` paths, once each in path order.
/// Other paths are returned unchanged, in their original order.
pub fn fetchable(source: &dyn Source, missing: &[String]) -> (Vec<(String, String)>, Vec<String>) {
    let prefix = format!("parts/{}/", source.folder());
    let mut paths = BTreeMap::new();
    let mut other = Vec::new();
    for path in missing {
        let number = path.strip_prefix(&prefix).and_then(|p| p.strip_suffix(".glb"));
        match number {
            Some(number) if !number.contains('/')
                && source.number(number).is_ok_and(|canonical| canonical == number) => {
                paths.insert(path.clone(), number.to_string());
            }
            _ => other.push(path.clone()),
        }
    }
    (paths.into_iter().map(|(path, number)| (number, path)).collect(), other)
}

/// A library model ready for the design, already parsed into the shared mesh cache.
#[derive(Debug)]
pub struct Model {
    #[cfg(test)]
    pub number: String,
    /// The project path the design names (`parts/lcsc/C12624.glb`).
    pub path: String,
    /// The mesh file in the part library, the same key a freshly opened board uses.
    pub key: String,
    #[cfg(test)]
    pub origin: fab_elec_import::library::Origin,
}

/// How a run ended. Unattempted numbers after cancellation are not failures.
#[derive(Debug)]
pub struct Finished {
    pub models: Vec<Model>,
    /// Each failure names its number, the cause, and what to do next.
    pub failed: Vec<String>,
    pub cancelled: bool,
    /// Empty on success. Otherwise the failure, cancellation or service pause for the log.
    pub line: String,
}

fn model_of(source: &dyn Source, entry: Entry, path: String) -> Result<Model, String> {
    let number = &entry.number;
    if let Some(reason) = &entry.refused {
        return Err(format!(
            "{number}: this Fab cannot convert the part yet (converter {}, {reason}); its download is kept, \
             so use a newer Fab to convert it without downloading again", source.version()
        ));
    }
    let mesh = entry.mesh.as_ref().ok_or_else(|| format!(
        "{number}: has no 3D model in the part service; choose another part model or keep its plain body"
    ))?;
    let key = mesh.to_str().ok_or_else(|| format!("{number}: the model needs a part library path that is valid UTF-8"))?.to_owned();
    MeshCache::shared().get(mesh).map_err(|issue| format!(
        "{number}: the part library's 3D model could not be loaded ({issue}); use a newer Fab to convert its stored download"
    ))?;
    Ok(Model {
        path, key,
        #[cfg(test)]
        number: entry.number,
        #[cfg(test)]
        origin: entry.origin,
    })
}

enum Update {
    Starting { number: String, index: usize, in_library: bool },
    Model(Result<Model, String>),
    End { next: usize, cancelled: bool, pause: Option<Pause>, deadlines: Vec<(usize, u64)> },
}

struct Run {
    cancel: CancelToken,
    /// The originating board closed; only a subsequent board's wants remain pending.
    board_closed: bool,
    job: JobHandle,
    batch: Arc<Vec<(String, String)>>,
    models: Vec<Model>,
    failed: Vec<String>,
}

fn import_models(
    library: &Library, source: &dyn Source, mut net: Net, batch: &[(String, String)],
    cancel: &CancelToken, tx: &ToUISender<Update>,
) -> Update {
    let mut backoff = Backoff::load(library.root());
    let mut skipped = 0usize;
    let mut soonest = u64::MAX;
    let mut next = 0;
    while let Some((number, path)) = batch.get(next) {
        if cancel.is_cancelled() { break; }
        if let Some(&(until, _)) = backoff.entries.get(number) {
            if until > unix_now() {
                skipped += 1;
                soonest = soonest.min(until);
                next += 1;
                continue;
            }
        }
        let in_library = library.entry_dir(source, number).is_dir();
        let _ = tx.send(Update::Starting { number: number.clone(), index: next, in_library });
        if cancel.is_cancelled() { break; }
        let entry = library.import(source, number, &mut net);
        if net.pause.is_some() || cancel.is_cancelled() { break; }
        // A stored entry (including an unsupported conversion) already has its download.
        if !matches!(entry, Err(ImportError::Number(_))) {
            backoff.record_import(number, entry.is_err());
        }
        let result = entry.map_err(|error| import_error(number, error))
            .and_then(|entry| model_of(source, entry, path.clone()));
        if cancel.is_cancelled() { break; }
        let _ = tx.send(Update::Model(result));
        next += 1;
    }
    if skipped > 0 {
        log!("part models: skipped {skipped} in backoff; soonest next try {soonest}");
    }
    let deadlines = batch[..next].iter().enumerate().filter_map(|(index, (number, _))| {
        backoff.entries.get(number).map(|&(until, _)| (index, until))
    }).collect();
    Update::End { next, cancelled: cancel.is_cancelled(), pause: net.pause, deadlines }
}

/// The enabled 3D model sources (`makepad_fab_shell::model_sources::ModelSources::bits`), for the
/// readers off the UI thread: the design's evaluation lists library models only of sources that are
/// on. The app sets it at start and on every change. Before that: the defaults (KiCad on, EasyEDA
/// off), so nothing reaches EasyEDA before the person's choice is read. The model board keeps the
/// one copy, which the part cards and the actions read too.
pub fn set_sources(bits: u8) {
    fab_elec_parts::model_board::set_sources(bits);
}

/// Whether `source` is on. One atomic load.
pub fn source_on(source: ModelSource) -> bool {
    fab_elec_parts::model_board::sources() & source.bit() != 0
}

/// Where an EasyEDA model in the part library came from, for its part's card and
/// `elec.part.model`: `path` is its project path (`parts/lcsc/C2040.glb`).
pub fn easyeda_note(path: &str) -> fab_elec_parts::model_board::ModelNote {
    let number = path.rsplit('/').next().and_then(|name| name.strip_suffix(".glb")).unwrap_or(path);
    fab_elec_parts::model_board::ModelNote {
        path: path.to_string(), family: fab_elec_parts::model_board::Family::EasyEda,
        line: "EasyEDA part service".into(), detail: format!("part {number}, in your part library"), here: true,
    }
}

/// The note for parts whose models come only from EasyEDA while it is off: they keep their plain
/// bodies, and where to turn it on. None when no such part is open.
pub fn easyeda_off_note(missing: &[String]) -> Option<String> {
    let (lcsc, _) = fetchable(&Lcsc, missing);
    (!lcsc.is_empty()).then(|| format!(
        "3D models: {} part model{} come from EasyEDA, which is off; those parts keep their plain bodies (Edit > 3D Model Sources…)",
        lcsc.len(), if lcsc.len() == 1 { "" } else { "s" }))
}

/// The person's part library, below their home: where the queue keeps models, and where
/// a plate's electronics build reads the models the plate names but holds no file of (plate file,
/// then this library, then the placeholder). A unit test's build reads none: a test that wants
/// one names its own folder where it builds. No I/O.
pub fn library() -> Option<PathBuf> {
    (!cfg!(test)).then(|| makepad_fab_settings::home::user_home().join(".makepad/fab/parts"))
}

/// The UI's completion queue and run state. All library work belongs to the pool job.
pub struct PartModels {
    library: Arc<Library>,
    source: Arc<dyn Source + Send + Sync>,
    fetcher: Fetcher,
    rx: ToUIReceiver<Update>,
    pending: Vec<(String, String)>,
    // All queued, running or finished numbers. A deadline admits a later want once the
    // library's backoff expires, including failures recorded during this session.
    known: HashMap<String, Option<u64>>,
    resume_at: Option<u64>,
    run: Option<Run>,
}

impl PartModels {
    /// Prepare the person's library path and guarded fetcher, without doing any I/O.
    pub fn new() -> Self {
        Self::with(
            makepad_fab_settings::home::user_home().join(".makepad/fab/parts"),
            Arc::new(Lcsc),
            Arc::new(|cancel| Box::new(move |url: &str| part_request(&cancel, url))),
        )
    }

    pub fn with(root: impl Into<PathBuf>, source: Arc<dyn Source + Send + Sync>, fetcher: Fetcher) -> Self {
        Self {
            library: Arc::new(Library::new(root)), source, fetcher,
            rx: ToUIReceiver::default(), pending: Vec::new(), known: HashMap::new(),
            resume_at: None, run: None,
        }
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    #[cfg(test)]
    fn job(&self) -> Option<makepad_widgets::jobs::JobId> {
        self.run.as_ref().map(|run| run.job.id())
    }

    /// Queue new numbers in order, including while another batch is running or paused.
    pub fn want(&mut self, pool: &TaskPool, models: Vec<(String, String)>) {
        let now = unix_now();
        for (number, path) in models {
            match self.known.get(&number) {
                Some(None) => continue,
                Some(Some(until)) if *until > now => continue,
                _ => {}
            }
            self.known.insert(number.clone(), None);
            self.pending.push((number, path));
        }
        self.resume(pool);
    }

    /// The service's Unix-seconds deadline, available once poll delivers the paused run.
    pub fn resume_at(&self) -> Option<u64> {
        self.resume_at
    }

    /// Stop asking for parts of the previous board. The running worker still drains through
    /// poll, so new wants stay serial and a service pause applies across the switch.
    pub fn close_board(&mut self) {
        self.cancel();
        for (number, _) in self.pending.drain(..) {
            self.known.remove(&number);
        }
        if let Some(run) = &mut self.run {
            run.board_closed = true;
            for (number, _) in run.batch.iter() {
                self.known.remove(number);
            }
        }
    }

    /// Start the pending batch when idle and the service's pause (if any) has elapsed.
    pub fn resume(&mut self, pool: &TaskPool) {
        if self.running() { return; }
        if self.resume_at().is_some_and(|until| unix_now() < until) { return; }
        let was_paused = self.resume_at.take().is_some();
        if self.pending.is_empty() { return; }
        let batch = Arc::new(std::mem::take(&mut self.pending));
        let cancel = CancelToken::new();
        let hook = cancel.clone();
        let job = JobSpec::new("Getting 3D models").stage("starting")
            .on_cancel(move || hook.cancel()).start();
        let (library, source, fetcher) = (self.library.clone(), self.source.clone(), self.fetcher.clone());
        let (tx, worker_cancel, inputs) = (self.rx.sender(), cancel.clone(), batch.clone());
        match pool.submit_named(Class::Background, "part models", move || {
            let net = Net { request: fetcher(worker_cancel.clone()), pause: None };
            let end = import_models(&library, source.as_ref(), net, &inputs, &worker_cancel, &tx);
            drop(inputs);
            let _ = tx.send(end);
        }) {
            Ok(task) => {
                task.detach();
                self.run = Some(Run { cancel, board_closed: false, job, batch, models: Vec::new(), failed: Vec::new() });
                if was_paused { log!("part models: resuming requests to the part service"); }
            }
            Err(error) => {
                self.pending = Arc::unwrap_or_clone(batch);
                let message = format!("3D models could not start ({error}); try again when Fab is ready");
                log!("part models: {message}");
                job.fail(message, true);
            }
        }
    }

    /// Drain queued progress and results without waiting. Completion is returned only once.
    pub fn poll(&mut self, pool: &TaskPool) -> Option<Finished> {
        while let Ok(update) = self.rx.try_recv() {
            let run = self.run.as_mut()?;
            match update {
                Update::Starting { number, index, in_library } => {
                    let from = if in_library { "your part library" } else { "the part service" };
                    let total = run.batch.len();
                    run.job.stage(format!("{number} from {from}"),
                        Some(((index + 1) as u32, total as u32)),
                        Some(index as f32 / total as f32));
                }
                Update::Model(Ok(model)) => run.models.push(model),
                Update::Model(Err(error)) => run.failed.push(error),
                Update::End { next, cancelled, pause, deadlines } => {
                    let run = self.run.take()?;
                    if !run.board_closed {
                        for (index, until) in deadlines {
                            if let Some(deadline) = self.known.get_mut(&run.batch[index].0) {
                                *deadline = Some(until);
                            }
                        }
                    }
                    let mut notices = Vec::new();
                    if cancelled {
                        notices.push(format!("cancelled after {next} of {} parts", run.batch.len()));
                    }
                    if let Some(pause) = pause {
                        self.resume_at = Some(pause.until);
                        let reason = format!("the part service paused requests until {} (HTTP {})", pause.until, pause.status);
                        log!("part models: {reason}");
                        notices.push(reason);
                        if !run.board_closed {
                            let mut pending = Arc::unwrap_or_clone(run.batch).split_off(next);
                            pending.append(&mut self.pending);
                            self.pending = pending;
                        }
                    } else if !run.board_closed {
                        // Cancelled, unattempted numbers may be wanted again.
                        for (number, _) in &run.batch[next..] { self.known.remove(number); }
                    }
                    if !run.failed.is_empty() {
                        notices.push(format!("{} failed ({})", run.failed.len(), run.failed.join("; ")));
                    }
                    let line = if notices.is_empty() { String::new() } else { format!("3D models: {}", notices.join("; ")) };
                    // A part without a model keeps its box and is logged by the app; the run itself
                    // did its work, so the jobs board shows no failure for it.
                    if cancelled {
                        run.job.cancelled();
                    } else {
                        run.job.done();
                    }
                    if pause.is_none() { self.resume(pool); }
                    return Some(Finished { models: run.models, failed: run.failed, cancelled, line });
                }
            }
        }
        None
    }

    /// Signal cancellation without joining the worker or discarding results already queued.
    pub fn cancel(&mut self) {
        if let Some(run) = &self.run {
            run.cancel.cancel();
            if !makepad_widgets::jobs::board().cancel(run.job.id()) {
                run.job.cancel_flag().store(true, std::sync::atomic::Ordering::Release);
            }
        }
    }
}

impl Drop for PartModels {
    fn drop(&mut self) {
        self.cancel();
    }
}


#[cfg(test)]
#[path = "part_models_tests.rs"]
mod tests;
