//! The private plate journal. Producers number records; only the writer appends them.
//! A full mailbox retains its overflow until another send or a writer drain.
use makepad_core_util::sha256::sha256_hex;
use makepad_strict_json::{obj, s, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, AtomicBool, Ordering}, mpsc::{self, Receiver, SyncSender, TrySendError}, Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod live;
pub(crate) use live::{arguments, Binding, Call, Electronics, Plate, Quit, Work};
#[cfg(test)]
pub(crate) use live::text_args;
mod mechanical;
pub(crate) use mechanical::{ModelJournal, PersonReply};
mod rebuild;
pub use rebuild::rebuild;
pub mod reader;

type Files = BTreeMap<String, Arc<[u8]>>;
type Count = Arc<dyn Fn(usize) + Send + Sync>;
const LOG: &str = "records.jsonl";

fn invalid() -> io::Error { io::Error::from(io::ErrorKind::InvalidData) }
fn number(n: u64) -> Value { Value::Int(i64::try_from(n).expect("journal order fits in JSON")) }
fn time_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }

pub(crate) enum Record {
    Checkpoint(Arc<Files>),
    Call { reference: String, time: u64, actor: Value, action: String, args: Value },
    Done { call: u64, outcome: &'static str, reply: String, seqs: Vec<u64>, elsewhere: BTreeMap<String, Vec<u64>> },
    Effect { call: Option<u64>, foreign: Option<(String, String)>, seq: u64, actor: Value, label: String, action: Option<Value>, changes: Vec<Change> },
    History { undo: bool, before: Option<u64>, after: Option<u64>, changes: Vec<Change> },
    Reload(Vec<Change>),
}

/// UTF-8 edits replace byte ranges in the document *before* this record. A whole new or
/// reloaded file uses its content blob. A missing after-hash removes a file.
pub(crate) struct Change {
    name: String,
    before: Option<String>,
    after: Option<String>,
    edits: Vec<(usize, usize, String)>,
    blob: Option<Arc<[u8]>>,
}

impl Change {
    fn text(name: String, old: &str, new: &str) -> Self {
        let patch = fab_elec_design::TextEdit::trimmed(fab_elec_core::DocId(0), old, new);
        Self { name, before: Some(sha256_hex(old.as_bytes())), after: Some(sha256_hex(new.as_bytes())),
            edits: vec![(patch.span.start as usize, patch.span.end as usize, patch.text)], blob: None }
    }

    fn whole(name: String, before: Option<&[u8]>, after: Option<Arc<[u8]>>) -> Self {
        Self { name, before: before.map(sha256_hex), after: after.as_deref().map(sha256_hex), edits: vec![], blob: after }
    }
    fn json(&self, dir: &Path) -> io::Result<Value> {
        if let (Some(hash), Some(bytes)) = (&self.after, &self.blob) { put_blob(dir, hash, bytes)?; }
        Ok(obj(vec![("name", s(&self.name)), ("before", self.before.as_ref().map_or(Value::Null, s)),
            ("after", self.after.as_ref().map_or(Value::Null, s)), ("blob", Value::Bool(self.blob.is_some())),
            ("edits", Value::Arr(self.edits.iter().map(|(start, end, text)| {
                obj(vec![("start", number(*start as u64)), ("end", number(*end as u64)), ("text", s(text))])
            }).collect()))]))
    }
}

struct Ordered { order: u64, checkpoint: Option<u64>, record: Record }

impl Ordered {
    fn json(&self, dir: &Path, prefix: u64) -> io::Result<Value> {
        let changes = |items: &[Change]| -> io::Result<Value> {
            Ok(Value::Arr(items.iter().map(|item| item.json(dir)).collect::<io::Result<_>>()?))
        };
        let (kind, mut fields) = match &self.record {
            Record::Checkpoint(files) => {
                let mut names = Vec::with_capacity(files.len());
                for (name, bytes) in files.iter() {
                    let hash = sha256_hex(bytes);
                    put_blob(dir, &hash, bytes)?;
                    names.push(obj(vec![("name", s(name)), ("hash", s(hash))]));
                }
                ("checkpoint", vec![("files", Value::Arr(names))])
            }
            Record::Call { reference, time, actor, action, args } => ("call", vec![("id", number(prefix + self.order)), ("ref", s(reference)), ("time_ms", number(*time)),
                ("actor", actor.clone()), ("action", s(action)), ("args", args.clone())]),
            Record::Done { call, outcome, reply, seqs, .. } => ("done", vec![("id", number(prefix + *call)), ("outcome", s(*outcome)),
                ("reply", s(reply)), ("seqs", Value::Arr(seqs.iter().copied().map(number).collect()))]),
            Record::Effect { call, seq, actor, label, action, changes: docs, .. } => ("effect", vec![("call", call.map_or(Value::Null, |id| number(prefix + id))), ("seq", number(*seq)),
                ("actor", actor.clone()), ("label", s(label)), ("action", action.clone().unwrap_or(Value::Null)), ("changes", changes(docs)?)]),
            Record::History { undo, before, after, changes: docs } => ("history", vec![("direction", s(if *undo { "undo" } else { "redo" })),
                ("before", before.map_or(Value::Null, number)), ("after", after.map_or(Value::Null, number)), ("changes", changes(docs)?)]),
            Record::Reload(docs) => ("reload", vec![("changes", changes(docs)?)]),
        };
        match &self.record {
            Record::Effect { foreign: Some((reference, journal)), .. } => {
                fields.push(("call_ref", s(reference)));
                fields.push(("call_journal", s(journal)));
            }
            Record::Done { elsewhere, .. } if !elsewhere.is_empty() => {
                fields.push(("elsewhere", Value::Arr(elsewhere.iter().map(|(journal, seqs)| obj(vec![
                    ("journal", s(journal)), ("seqs", Value::Arr(seqs.iter().copied().map(number).collect())),
                ])).collect())));
            }
            _ => {}
        }
        if let Some(checkpoint) = self.checkpoint { fields.push(("checkpoint", number(prefix + checkpoint))); }
        fields.push(("kind", s(kind)));
        fields.push(("order", number(prefix + self.order)));
        Ok(obj(fields))
    }
}

fn put_blob(dir: &Path, hash: &str, bytes: &[u8]) -> io::Result<()> {
    let path = dir.join("blobs").join(hash);
    if path.try_exists()? { return Ok(()); }
    let tmp = path.with_extension("tmp");
    let mut file = File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_data()?;
    fs::rename(tmp, path)
}

pub(crate) fn read_rows(dir: &Path) -> io::Result<Vec<Value>> {
    let mut rows = Vec::new();
    for line in BufReader::new(File::open(dir.join(LOG))?).lines() {
        rows.push(makepad_strict_json::parse(line?.as_bytes()).map_err(|_| invalid())?);
    }
    Ok(rows)
}

struct Backlog {
    records: VecDeque<Ordered>,
    reported: bool,
}

struct Sender {
    tx: SyncSender<Ordered>,
    backlog: Arc<Mutex<Backlog>>,
    count: Count,
}

impl Sender {
    fn push(&self, record: Ordered) {
        let mut backlog = self.backlog.lock().unwrap();
        backlog.records.push_back(record);
        let mut report = None;
        while let Some(row) = backlog.records.pop_front() {
            if let Err(TrySendError::Full(row) | TrySendError::Disconnected(row)) = self.tx.try_send(row) {
                backlog.records.push_front(row);
                if !backlog.reported {
                    backlog.reported = true;
                    report = Some(backlog.records.len());
                }
                break;
            }
        }
        drop(backlog);
        if let Some(n) = report { (self.count)(n); }
    }
}

#[derive(Clone)]
pub(crate) struct Journal {
    progress: Arc<Progress>,
    counter: Arc<AtomicU64>,
    sender: Arc<Sender>,
}

struct Progress {
    pending: AtomicU64,
    write_error: AtomicBool,
    // Before startup's prefix scan, every byte already on disk belongs to a previous writer.
    durable_end: AtomicU64,
}

struct Writer {
    progress: Arc<Progress>,
    /// The order at creation is the ordinal in this writer's suffix. On surviving a
    /// restart, the old prefix length in order numbers is added to records and links alike.
    prefix: u64,
    dir: PathBuf,
    rx: Receiver<Ordered>,
    backlog: Arc<Mutex<Backlog>>,
}

impl Journal {
    fn last_order(dir: &Path) -> io::Result<u64> {
        let file = match File::open(dir.join(LOG)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut last = 0;
        for line in BufReader::new(file).lines() {
            let row = makepad_strict_json::parse(line?.as_bytes()).map_err(|_| invalid())?;
            last = last.max(row.get("order").and_then(Value::as_u64).ok_or_else(invalid)?);
        }
        Ok(last)
    }

    fn channel(dir: PathBuf, counter: Arc<AtomicU64>, capacity: usize, count: Count) -> (Self, Writer) {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let backlog = Arc::new(Mutex::new(Backlog { records: VecDeque::new(), reported: false }));
        let progress = Arc::new(Progress { pending: 0.into(), write_error: false.into(), durable_end: u64::MAX.into() });
        (Self { counter, progress: progress.clone(), sender: Arc::new(Sender { tx, backlog: backlog.clone(), count }) }, Writer { dir, rx, backlog, progress, prefix: 0 })
    }

    fn reserve(&self) -> u64 {
        self.progress.pending.fetch_add(1, Ordering::AcqRel);
        self.counter.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn send(&self, record: Record) -> u64 {
        let order = self.reserve();
        self.sender.push(Ordered { order, checkpoint: None, record });
        order
    }
}

impl Writer {
    fn write_error(&self) {
        if !self.progress.write_error.swap(true, Ordering::AcqRel) {
            makepad_widgets::log!("journal: {} records waiting for disk", self.progress.pending.load(Ordering::Acquire));
        }
    }

    fn append(&self, row: &Ordered) -> io::Result<()> {
        fs::create_dir_all(self.dir.join("blobs"))?;
        let mut bytes = row.json(&self.dir, self.prefix)?.to_json().into_bytes();
        bytes.push(b'\n');
        let mut file = OpenOptions::new().create(true).append(true).open(self.dir.join(LOG))?;
        let at = file.metadata()?.len();
        if self.progress.durable_end.load(Ordering::Relaxed) == u64::MAX {
            self.progress.durable_end.store(at, Ordering::Release);
        }
        if let Err(e) = file.write_all(&bytes).and_then(|()| file.sync_data()) {
            file.set_len(at)?;
            return Err(e);
        }
        self.progress.durable_end.store(at + bytes.len() as u64, Ordering::Release);
        Ok(())
    }
    #[cfg(test)]
    fn run(self) {
        while let Ok(first) = self.rx.recv() { self.batch(first); }
    }
    fn batch(&self, first: Ordered) {
        // Take ownership in constant time. A producer never waits for a backlog
        // to be copied, freed, serialized or written under its queue lock.
        let backlog = std::mem::take(&mut self.backlog.lock().unwrap().records);
        for row in std::iter::once(first).chain(backlog) {
            while self.append(&row).is_err() {
                self.write_error();
                std::thread::sleep(Duration::from_secs(1));
            }
            self.progress.write_error.store(false, Ordering::Release);
            self.progress.pending.fetch_sub(1, Ordering::AcqRel);
        }
        let mut backlog = self.backlog.lock().unwrap();
        if backlog.records.is_empty() { backlog.reported = false; }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::temp as test_dir;
