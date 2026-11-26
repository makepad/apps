//! Read-only plate journal browsing. File offsets follow durable appends; page keys follow
//! creation order. All file access, indexing and JSON decoding belong to the reader worker.
use super::{invalid, live, obj, s, torn_at, Value, LOG, RECORD_DEPTH};
use makepad_widgets::makepad_platform::thread::{SpawnError, ThreadOptions, ThreadSpawner};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    num::NonZeroU64,
    path::{Component, Path, PathBuf},
    sync::{atomic::{AtomicU64, Ordering}, mpsc, Arc},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Call, Done, Effect, History, Reload, Checkpoint, Lost, Other, Diagnostic }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor { Person, Ai, Agent, Disk }

#[derive(Clone, Copy, Default)]
pub struct Filter {
    pub actor: Option<Actor>,
    pub kind: Option<Kind>,
}

/// Diagnostics have no creation order. They have their own stable keys and appear
/// first, most recent file offset first, without displacing a valid record's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Position { Order(u64), Diagnostic(u64) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key { pub folder: Arc<str>, pub position: Position }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target { pub folder: Arc<str>, pub generation: u64 }

pub enum Request {
    /// Start at anchor (inclusive), or at the newest matching record.
    Page { filter: Filter, anchor: Option<Key>, size: usize },
    Count(Filter),
    Detail(Key),
}

pub struct Row {
    pub key: Key,
    pub kind: Kind,
    pub actor: Option<Actor>,
    pub call_time_ms: Option<u64>,
    pub label: String,
}

pub enum Partner { None, NotFound, Found { key: Key, record: Value } }

pub enum Answer {
    /// The watched folder has been scanned, or its set of complete lines changed.
    Changed,
    Page { rows: Vec<Row>, next: Option<Key> },
    Count(usize),
    Detail { record: Value, partner: Partner },
    NotFound,
    Error(io::ErrorKind),
}

pub struct Reply { pub target: Target, pub answer: Answer }

pub(super) fn literal(folder: &str) -> bool {
    !folder.contains(['/', '\\', ':', '\0']) &&
        matches!(Path::new(folder).components().next(), Some(Component::Normal(_)))
}

fn missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// The root comes from the plate store. Only literal directory entries and regular
/// files under that root can supply a journal (including for foreign call lookups).
fn log_file(root: &Path, folder: &str) -> io::Result<Option<File>> {
    if !literal(folder) { return Ok(None) }
    let plate = root.join(folder);
    let journal = plate.join("journal");
    for path in [&plate, &journal] {
        if !missing(fs::symlink_metadata(path))?.is_some_and(|m| m.is_dir()) { return Ok(None) }
    }
    let path = journal.join(LOG);
    if !missing(fs::symlink_metadata(&path))?.is_some_and(|m| m.is_file()) { return Ok(None) }
    missing(File::open(path))
}

pub(super) fn parse(bytes: &[u8]) -> io::Result<Value> {
    // Tool arguments can use the full tool nesting allowance inside the journal envelope.
    makepad_strict_json::parse_depth(bytes, RECORD_DEPTH).map_err(|_| invalid())
}

struct Entry {
    offset: u64,
    kind: Kind,
    own_actor: Option<Actor>,
    call: Option<NonZeroU64>,
}

/// The folder is shared by every entry in one index. Keep the joins sparse, so
/// standalone typing and drag effects pay for neither strings nor a call timestamp.
#[derive(Default)]
pub(super) struct Index {
    entries: BTreeMap<Position, Entry>,
    calls: HashMap<u64, (Position, Option<u64>)>,
    dones: HashMap<u64, Position>,
    references: HashMap<Box<str>, Position>,
    foreign: HashMap<Position, (Box<str>, Box<str>)>,
    scanned: u64,
    partial: Vec<u8>,
    last_order: Option<Position>,
}

pub(super) fn header(line: &[u8]) -> io::Result<Value> {
    use makepad_strict_json::{parse_picked, Pick, Step};
    parse_picked(line, RECORD_DEPTH, false, &|path| match path {
        [] | [Step::Key("actor")] => Pick::Open,
        [Step::Key("order" | "kind" | "id" | "time_ms" | "ref" | "call" | "call_ref" | "call_journal" | "cause" | "at" | "bytes" | "note")]
            | [Step::Key("actor"), Step::Key("kind")] => Pick::Keep,
        _ => Pick::Skip,
    }).map_err(|_| invalid())
}

impl Index {
    fn insert(&mut self, offset: u64, line: &[u8]) {
        let previous = self.last_order.take();
        if let Ok(row) = header(line) {
            if row.get("order").and_then(Value::as_u64).is_some() {
                if let (Some(pos), Some(at)) = (previous, torn_at(&row, offset)) {
                    self.disown_torn(pos, at);
                }
            }
            if self.index_header(offset, &row) {
                self.last_order = row.get("order").and_then(Value::as_u64).map(Position::Order);
                return
            }
        }
        self.diagnostic(offset);
    }

    fn diagnostic(&mut self, offset: u64) {
        self.entries.insert(Position::Diagnostic(offset), Entry { offset, kind: Kind::Diagnostic, own_actor: None, call: None });
    }

    // A write may have lost only its newline. Undo that provisional header and all its joins
    // before indexing the loss marker, which can legitimately reuse the torn row's order.
    fn disown_torn(&mut self, pos: Position, at: u64) {
        if self.entries.get(&pos).is_none_or(|entry| entry.offset != at) { return }
        let Some(entry) = self.entries.remove(&pos) else { return };
        match (entry.kind, entry.call) {
            (Kind::Call, Some(id)) => {
                self.calls.remove(&id.get());
                self.references.retain(|_, p| *p != pos);
            }
            (Kind::Done, Some(id)) => { self.dones.remove(&id.get()); }
            _ => { self.foreign.remove(&pos); }
        }
        self.diagnostic(at);
    }

    pub(super) fn index_header(&mut self, offset: u64, row: &Value) -> bool {
        let uint = |key| row.get(key).and_then(Value::as_u64);
        let string = |key| row.get(key).and_then(Value::as_str);
        let (Some(order), Some(kind)) = (uint("order"), string("kind")) else { return false };
        let pos = Position::Order(order);
        if self.entries.contains_key(&pos) { return false }
        let kind = match kind {
            "call" => Kind::Call, "done" => Kind::Done, "effect" => Kind::Effect, "history" => Kind::History,
            "reload" => Kind::Reload, "checkpoint" => Kind::Checkpoint, "lost" => Kind::Lost, _ => Kind::Other,
        };
        let id = match kind {
            Kind::Call | Kind::Done => {
                let Some(id) = uint("id").and_then(NonZeroU64::new) else { return false };
                if kind == Kind::Call {
                    if self.calls.contains_key(&id.get()) || string("ref").is_some_and(|r| self.references.contains_key(r)) {
                        return false
                    }
                    self.calls.insert(id.get(), (pos, uint("time_ms")));
                    if let Some(reference) = string("ref") { self.references.insert(reference.into(), pos); }
                } else {
                    if self.dones.contains_key(&id.get()) { return false }
                    self.dones.insert(id.get(), pos);
                }
                Some(id)
            }
            Kind::Effect => {
                if row.get("call").is_some_and(Value::is_null) {
                    if let (Some(folder), Some(reference)) = (string("call_journal"), string("call_ref")) {
                        self.foreign.insert(pos, (folder.into(), reference.into()));
                    }
                }
                uint("call").and_then(NonZeroU64::new)
            }
            _ => None,
        };
        let own_actor = match (kind, row.get("actor").and_then(|a| a.get("kind")).and_then(Value::as_str)) {
            (Kind::Call | Kind::Effect, Some(name)) => match name {
                "person" => Some(Actor::Person), "ai" => Some(Actor::Ai),
                "agent" => Some(Actor::Agent), "disk" => Some(Actor::Disk), _ => None,
            },
            _ => None,
        };
        self.entries.insert(pos, Entry { offset, kind, own_actor, call: id });
        true
    }

    fn refresh(&mut self, root: &Path, folder: &str, current: &impl Fn() -> bool) -> io::Result<bool> {
        let Some(file) = log_file(root, folder)? else {
            let changed = !self.entries.is_empty();
            *self = Self::default();
            return Ok(changed)
        };
        let end = live::durable_end(&root.join(folder).join("journal"), &file)?;
        let reset = end < self.scanned;
        if reset { *self = Self::default(); }
        let old_count = self.entries.len();
        if end > self.scanned {
            let mut file = file;
            file.seek(SeekFrom::Start(self.scanned))?;
            let mut input = BufReader::new(file.take(end - self.scanned));
            let mut line = std::mem::take(&mut self.partial);
            while self.scanned < end && current() {
                let start = self.scanned - line.len() as u64;
                let before = line.len();
                let read = match input.read_until(b'\n', &mut line) {
                    Ok(n) => n,
                    Err(error) => {
                        line.truncate(before);
                        self.partial = line;
                        return Err(error)
                    }
                };
                self.scanned += read as u64;
                if read == 0 || line.last() != Some(&b'\n') { break }
                self.insert(start, &line);
                line.clear();
            }
            if !line.is_empty() { self.partial = line; }
        }
        Ok(reset || self.entries.len() != old_count)
    }

    fn actor(&self, entry: &Entry) -> Option<Actor> {
        if entry.kind == Kind::Done {
            return self.entries.get(&self.calls.get(&entry.call?.get())?.0)?.own_actor
        }
        entry.own_actor
    }

    fn matches(&self, entry: &Entry, filter: Filter) -> bool {
        filter.kind.is_none_or(|k| k == entry.kind) && filter.actor.is_none_or(|a| Some(a) == self.actor(entry))
    }

    fn record(&self, input: &mut BufReader<File>, pos: Position) -> io::Result<Value> {
        if let Position::Diagnostic(offset) = pos {
            return Ok(obj(vec![("kind", s("diagnostic")), ("offset", super::number(offset)), ("reason", s("Damaged journal record"))]))
        }
        let entry = self.entries.get(&pos).ok_or_else(invalid)?;
        input.seek(SeekFrom::Start(entry.offset))?;
        let mut line = Vec::new();
        input.read_until(b'\n', &mut line)?;
        parse(&line)
    }

    fn page(&self, root: &Path, target: &Target, filter: Filter, anchor: Option<Key>, size: usize,
        current: &impl Fn() -> bool) -> io::Result<Answer> {
        use std::ops::Bound::{Included, Unbounded};
        if anchor.as_ref().is_some_and(|k| k.folder != target.folder) { return Ok(Answer::NotFound) }
        let upper = anchor.map_or(Unbounded, |k| Included(k.position));
        let mut matching = self.entries.range((Unbounded, upper)).rev()
            .take_while(|_| current()).filter(|(_, entry)| self.matches(entry, filter));
        let mut rows = Vec::new();
        let mut file = None;
        let key = |position| Key { folder: target.folder.clone(), position };
        for (&pos, entry) in matching.by_ref().take(size) {
            if file.is_none() { file = log_file(root, &target.folder)?.map(BufReader::new); }
            let Some(input) = &mut file else { return Ok(Answer::NotFound) };
            let record = self.record(input, pos)?;
            let title = match entry.kind {
                Kind::Call => "action", Kind::Effect => "label", Kind::History => "direction",
                Kind::Done => "outcome", Kind::Diagnostic => "reason", _ => "kind",
            };
            let call_time_ms = entry.call.and_then(|id| self.calls.get(&id.get())?.1);
            rows.push(Row { key: key(pos), kind: entry.kind, actor: self.actor(entry), call_time_ms,
                label: record.get(title).and_then(Value::as_str).unwrap_or_default().to_owned() });
        }
        Ok(Answer::Page { rows, next: matching.next().map(|(&pos, _)| key(pos)) })
    }
}

#[derive(Default)]
struct Store {
    folders: HashMap<Arc<str>, Index>,
}

impl Store {
    fn refresh(&mut self, root: &Path, target: &Target, current: &impl Fn() -> bool) -> io::Result<bool> {
        self.folders.entry(target.folder.clone()).or_default().refresh(root, &target.folder, current)
    }

    fn detail(&mut self, root: &Path, target: &Target, key: Key, current: &impl Fn() -> bool) -> io::Result<Answer> {
        let Some(index) = self.folders.get(&target.folder) else { return Ok(Answer::NotFound) };
        if key.folder != target.folder { return Ok(Answer::NotFound) }
        let Some(entry) = index.entries.get(&key.position) else { return Ok(Answer::NotFound) };
        let Some(file) = log_file(root, &key.folder)? else { return Ok(Answer::NotFound) };
        let mut input = BufReader::new(file);
        let record = index.record(&mut input, key.position)?;
        let mut partner = Partner::None;
        if let Some(id) = entry.call {
            let pos = if entry.kind == Kind::Call { index.dones.get(&id.get()).copied() }
                else { index.calls.get(&id.get()).map(|c| c.0) };
            partner = match pos {
                Some(position) => Partner::Found { key: Key { folder: key.folder, position }, record: index.record(&mut input, position)? },
                None => Partner::NotFound,
            }
        } else if let Some((folder, reference)) = index.foreign.get(&key.position).cloned() {
            partner = Partner::NotFound;
            // Match the literal directory entry as well as checking its type. This matters on a
            // case-insensitive filesystem: a differently spelled ref must never bind to a plate.
            if literal(&folder) && fs::read_dir(root)?.filter_map(Result::ok).any(|e| e.file_name() == std::ffi::OsStr::new(folder.as_ref())) {
                let folder = Arc::<str>::from(folder);
                let foreign = self.folders.entry(folder.clone()).or_default();
                foreign.refresh(root, &folder, current)?;
                if let Some(&position) = foreign.references.get(reference.as_ref()) {
                    if let Some(file) = log_file(root, &folder)? {
                        partner = Partner::Found { key: Key { folder, position }, record: foreign.record(&mut BufReader::new(file), position)? };
                    }
                }
            }
        }
        Ok(Answer::Detail { record, partner })
    }
}

struct Watch {
    target: Target,
    replies: mpsc::Sender<Reply>,
}

impl Watch {
    fn reply(&self, answer: Answer) {
        let _ = self.replies.send(Reply { target: self.target.clone(), answer });
    }
}

struct Command { watch: Watch, request: Option<Request> }

struct Worker {
    root: PathBuf,
    commands: mpsc::Receiver<Command>,
    generation: Arc<AtomicU64>,
}

impl Worker {
    fn run(self) {
        self.serve(|generation| self.generation.load(Ordering::Acquire) == generation)
    }

    fn serve(&self, scan_current: impl Fn(u64) -> bool) {
        let mut store = Store::default();
        let mut watching: Option<Watch> = None;
        let mut last_error = None;
        loop {
            // Notifications coalesce durable appends. A request always refreshes immediately.
            let command = match self.commands.recv_timeout(Duration::from_millis(250)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => None,
            };
            let mut request = None;
            let mut opened = false;
            if let Some(command) = command {
                if self.generation.load(Ordering::Acquire) != command.watch.target.generation { continue }
                opened = command.request.is_none();
                watching = Some(command.watch);
                request = command.request;
            }
            let Some(watch) = &watching else { continue };
            let active = || self.generation.load(Ordering::Acquire) == watch.target.generation;
            if !active() { continue }
            let requested = request.is_some();
            let result = store.refresh(&self.root, &watch.target, &|| scan_current(watch.target.generation)).and_then(|changed| {
                if !active() { return Ok(None) }
                if changed || opened || last_error.is_some() { watch.reply(Answer::Changed); }
                let Some(index) = store.folders.get(&watch.target.folder) else { return Ok(Some(Answer::NotFound)) };
                let answer = match request {
                    None => return Ok(None),
                    Some(Request::Count(Filter { actor: None, kind: None })) => Answer::Count(index.entries.len()),
                    Some(Request::Count(filter)) => Answer::Count(index.entries.values().take_while(|_| active())
                        .filter(|entry| index.matches(entry, filter)).count()),
                    Some(Request::Page { filter, anchor, size }) => index.page(&self.root, &watch.target, filter, anchor, size, &active)?,
                    Some(Request::Detail(key)) => store.detail(&self.root, &watch.target, key, &active)?,
                };
                Ok(Some(answer))
            });
            if !active() { continue }
            match result {
                Ok(answer) => { last_error = None; if let Some(a) = answer { watch.reply(a); } }
                Err(e) => {
                    if opened || requested || last_error != Some(e.kind()) { watch.reply(Answer::Error(e.kind())); }
                    last_error = Some(e.kind());
                }
            }
        }
    }
}

/// One long-lived worker. Selecting a plate (or changing the filter generation) replaces
/// the reply channel, so even an already delivered old page cannot enter the new view.
pub struct Reader {
    commands: mpsc::SyncSender<Command>,
    waiting: VecDeque<Command>,
    reported: bool,
    generation: Arc<AtomicU64>,
    watch: Option<Watch>,
    replies: mpsc::Receiver<Reply>,
}

impl Reader {
    fn channel(root: PathBuf) -> (Self, Worker) {
        let (commands, inbox) = mpsc::sync_channel(1);
        let generation = Arc::new(AtomicU64::new(0));
        let (_, replies) = mpsc::channel();
        (Self { commands, generation: generation.clone(), waiting: VecDeque::new(), reported: false, watch: None, replies },
            Worker { root, commands: inbox, generation })
    }

    pub fn start(spawner: &ThreadSpawner, plates_root: PathBuf) -> Result<Self, SpawnError> {
        let (reader, worker) = Self::channel(plates_root);
        spawner.spawn_worker(ThreadOptions { name: Some("Fab journal reader".into()), ..Default::default() }, move || worker.run())?.detach();
        Ok(reader)
    }

    pub fn select(&mut self, folder: &str) -> io::Result<Target> {
        if !literal(folder) { return Err(invalid()) }
        let target = Target { folder: Arc::from(folder), generation: self.generation.fetch_add(1, Ordering::AcqRel) + 1 };
        let (tx, rx) = mpsc::channel();
        self.replies = rx;
        self.waiting.clear();
        self.reported = false;
        self.watch = Some(Watch { target: target.clone(), replies: tx });
        self.enqueue(None)?;
        Ok(target)
    }

    pub fn request(&mut self, request: Request) -> io::Result<()> { self.enqueue(Some(request)) }

    fn enqueue(&mut self, request: Option<Request>) -> io::Result<()> {
        let Some(watch) = &self.watch else { return Err(invalid()) };
        self.waiting.push_back(Command { watch: Watch { target: watch.target.clone(), replies: watch.replies.clone() }, request });
        self.flush()
    }

    fn flush(&mut self) -> io::Result<()> {
        while let Some(command) = self.waiting.pop_front() {
            match self.commands.try_send(command) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(c)) => {
                    self.waiting.push_front(c);
                    if !self.reported {
                        self.reported = true;
                        makepad_widgets::log!("journal reader: {} requests waiting", self.waiting.len());
                    }
                    return Ok(())
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return Err(io::ErrorKind::BrokenPipe.into()),
            }
        }
        self.reported = false;
        Ok(())
    }

    pub fn try_recv(&mut self) -> io::Result<Option<Reply>> {
        self.flush()?;
        Ok(self.replies.try_recv().ok())
    }
}

impl Drop for Reader {
    fn drop(&mut self) { self.generation.fetch_add(1, Ordering::Release); }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
pub(super) mod tests;
