//! The private plate journal. Producers number records; only the writer appends them.
//! A full mailbox retains its overflow until another send or a writer drain.
use makepad_core_util::sha256::sha256_hex;
use makepad_strict_json::{obj, s, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, AtomicBool, Ordering}, mpsc::{self, Receiver, SyncSender, TrySendError}, Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod loss;
mod live;
pub(crate) use live::recover_loss_notes;
pub(crate) use live::{arguments, Binding, Call, Electronics, Plate, Quit, Work};
pub use live::writer_progress;
pub(crate) use live::{watch_settlement, SettleNotice};
#[cfg(test)]
pub(crate) use live::text_args;
mod mechanical;
pub(crate) use mechanical::{ModelJournal, PersonReply};
pub mod replay;
mod rebuild;
pub use rebuild::rebuild;
pub mod reader;

type Files = BTreeMap<String, Arc<[u8]>>;
type Count = Arc<dyn Fn(usize) + Send + Sync>;
const LOG: &str = "records.jsonl";
const REPAIR: &str = "torn.pending";
const RECORD_DEPTH: u32 = makepad_strict_json::TOOL_JSON_DEPTH + 4;

fn invalid() -> io::Error { io::Error::from(io::ErrorKind::InvalidData) }
/// Opens a regular file for reading without following a symlink at its final component.
pub(super) fn open_regular(path: &Path) -> io::Result<Option<File>> {
    let before = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let opened = file.metadata()?;
    if !opened.is_file() { return Err(invalid()) }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (before.dev(), before.ino()) != (opened.dev(), opened.ino()) { return Err(invalid()) }
    }
    #[cfg(not(unix))]
    let _ = before;
    Ok(Some(file))
}

fn number(n: u64) -> Value { Value::Int(i64::try_from(n).expect("journal order fits in JSON")) }
fn time_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }

pub(crate) enum Record {
    Checkpoint { manifest: Option<String>, files: Arc<Files> },
    Call { reference: String, actor: Value, action: String, args: Value },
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

#[derive(Clone, Copy)]
struct Reservation { order: u64, time_ms: u64 }

struct Ordered { reservation: Reservation, checkpoint: Option<u64>, record: Record }

impl Ordered {
    fn json(&self, dir: &Path, prefix: u64) -> io::Result<Value> {
        let absolute = |n| prefix.checked_add(n).and_then(|v| i64::try_from(v).ok()).map(Value::Int).ok_or_else(invalid);
        let changes = |items: &[Change]| -> io::Result<Value> {
            Ok(Value::Arr(items.iter().map(|item| item.json(dir)).collect::<io::Result<_>>()?))
        };
        let (kind, mut fields) = match &self.record {
            Record::Checkpoint { manifest, files } => {
                let mut names = Vec::with_capacity(files.len());
                for (name, bytes) in files.iter() {
                    let hash = sha256_hex(bytes);
                    put_blob(dir, &hash, bytes)?;
                    names.push(obj(vec![("name", s(name)), ("hash", s(hash))]));
                }
                let mut fields = vec![("files", Value::Arr(names))];
                if let Some(name) = manifest { fields.push(("manifest", s(name))); }
                ("checkpoint", fields)
            }
            Record::Call { reference, actor, action, args } => ("call", vec![("id", absolute(self.reservation.order)?), ("ref", s(reference)),
                ("actor", actor.clone()), ("action", s(action)), ("args", args.clone())]),
            Record::Done { call, outcome, reply, seqs, .. } => ("done", vec![("id", absolute(*call)?), ("outcome", s(*outcome)),
                ("reply", s(reply)), ("seqs", Value::Arr(seqs.iter().copied().map(number).collect()))]),
            Record::Effect { call, seq, actor, label, action, changes: docs, .. } => ("effect", vec![("call", call.map(absolute).transpose()?.unwrap_or(Value::Null)), ("seq", number(*seq)),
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
        if let Some(checkpoint) = self.checkpoint { fields.push(("checkpoint", absolute(checkpoint)?)); }
        fields.push(("time_ms", number(self.reservation.time_ms)));
        fields.push(("kind", s(kind)));
        fields.push(("order", absolute(self.reservation.order)?));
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

#[cfg(test)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health { Ok, Failing(io::ErrorKind) }

#[derive(Default)]
struct Orders {
    outstanding: BTreeSet<u64>,
    waiters: Vec<live::SettleWaiter>,
    // The maximum file order from restart, added to each session-local reservation.
    prefix: Option<u64>,
    cut_without_prefix: bool,
}

pub struct Progress {
    // No I/O under this lock. Reservations, durable acknowledgements and the
    // forced-quit cut share one ordering, even when records arrive out of order.
    orders: Mutex<Orders>,
    pending: AtomicU64,
    write_error: AtomicBool,
    health: Mutex<Health>,
    // Before startup's prefix scan, every byte already on disk belongs to a previous writer.
    durable_end: AtomicU64,
}

impl Progress {
    pub fn pending(&self) -> u64 { self.pending.load(Ordering::Acquire) }
    pub fn write_error(&self) -> bool { self.write_error.load(Ordering::Acquire) }
    pub fn health(&self) -> Health {
        *self.health.lock().unwrap()
    }
}

struct Writer {
    progress: Arc<Progress>,
    // The configured settings root for fallback loss notes on a store-backed writer.
    settings: Option<PathBuf>,
    dir: PathBuf,
    rx: Receiver<Ordered>,
    backlog: Arc<Mutex<Backlog>>,
}

/// Original byte range of a torn line, including one that lost only its newline.
fn torn_range(row: &Value) -> Option<std::ops::Range<u64>> {
    if row.get("kind")?.as_str()? != "lost" || row.get("cause")?.as_str()? != "torn" { return None }
    let at = row.get("at")?.as_u64()?;
    let bytes = row.get("bytes")?.as_u64()?;
    Some(at..at.checked_add(bytes)?)
}

fn torn_at(row: &Value, offset: u64) -> Option<u64> {
    let range = torn_range(row)?;
    (range.end.checked_add(1)? == offset).then_some(range.start)
}

/// Stage the marker before terminating the original tail. If the process exits after only
/// the separator (or part of the marker), a restart can finish precisely that append.
struct Repair { end: u64, marker: Vec<u8> }

impl Repair {
    fn pending(dir: &Path) -> io::Result<Option<Self>> {
        let path = dir.join(REPAIR);
        let Some(mut file) = open_regular(&path)? else { return Ok(None) };
        let mut marker = Vec::new();
        file.read_to_end(&mut marker)?;
        let row = reader::parse(&marker)?;
        let range = torn_range(&row).ok_or_else(invalid)?;
        if row.get("order").and_then(Value::as_u64).is_none() || marker.contains(&b'\n') { return Err(invalid()) }
        Ok(Some(Self { end: range.end, marker }))
    }

    fn stage(&self, dir: &Path) -> io::Result<()> {
        let tmp = dir.join("torn.tmp");
        match fs::remove_file(&tmp) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        file.write_all(&self.marker)?;
        file.sync_all()?;
        drop(file);
        fs::rename(tmp, dir.join(REPAIR))
    }

    fn finish(&self, writer: &Writer) -> io::Result<()> {
        #[cfg(unix)]
        File::open(&writer.dir)?.sync_all()?;
        let mut file = OpenOptions::new().read(true).append(true).open(writer.dir.join(LOG))?;
        let suffix = [b"\n", self.marker.as_slice(), b"\n"].concat();
        let present = file.metadata()?.len().checked_sub(self.end).ok_or_else(invalid)?.min(suffix.len() as u64) as usize;
        writer.progress.durable_end.store(self.end, Ordering::Release);
        file.seek(SeekFrom::Start(self.end))?;
        let mut existing = vec![0; present];
        file.read_exact(&mut existing)?;
        if existing != suffix[..present] { return Err(invalid()) }
        file.write_all(&suffix[present..])?;
        file.sync_data()?;
        fs::remove_file(writer.dir.join(REPAIR))?;
        writer.progress.durable_end.store(file.metadata()?.len(), Ordering::Release);
        Ok(())
    }
}

/// Visit complete records in file order, retaining one line so a torn marker can disown it.
/// Unreadable records have an offset and no value. An unterminated tail is returned separately.
fn scan(input: impl Read, decode: fn(&[u8]) -> io::Result<Value>, mut visit: impl FnMut(u64, Option<Value>)) -> io::Result<Option<(u64, u64)>> {
    let mut input = BufReader::new(input);
    let mut index = reader::Index::default();
    let mut finish = |at, row: Option<Value>| visit(at, row.filter(|r| index.index_header(at, r)));
    let mut line = Vec::new();
    let mut at = 0;
    let mut previous = None;
    loop {
        line.clear();
        let n = input.read_until(b'\n', &mut line)? as u64;
        if line.last() != Some(&b'\n') {
            if let Some((offset, row)) = previous { finish(offset, row); }
            return Ok((n != 0).then_some((at, n)))
        }
        let row = decode(&line).ok().filter(|v|
            v.get("order").and_then(Value::as_u64).is_some() && v.get("kind").and_then(Value::as_str).is_some());
        if let Some((offset, value)) = previous {
            let torn = row.as_ref().and_then(|r| torn_at(r, at)) == Some(offset);
            finish(offset, if torn { None } else { value });
        }
        previous = Some((at, row));
        at += n;
    }
}

impl Journal {
    fn channel(dir: PathBuf, counter: Arc<AtomicU64>, capacity: usize, count: Count) -> (Self, Writer) {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let backlog = Arc::new(Mutex::new(Backlog { records: VecDeque::new(), reported: false }));
        let progress = Arc::new(Progress { orders: Mutex::default(), pending: 0.into(), write_error: false.into(), health: Mutex::new(Health::Ok), durable_end: u64::MAX.into() });
        (Self { counter, progress: progress.clone(), sender: Arc::new(Sender { tx, backlog: backlog.clone(), count }) }, Writer { dir, rx, backlog, progress, settings: None })
    }

    fn reserve(&self) -> Reservation {
        let mut orders = self.progress.orders.lock().unwrap();
        let order = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        orders.outstanding.insert(order);
        self.progress.pending.fetch_add(1, Ordering::Release);
        Reservation { order, time_ms: time_ms() }
    }

    fn send(&self, record: Record) -> u64 {
        let reservation = self.reserve();
        self.sender.push(Ordered { reservation, checkpoint: None, record });
        reservation.order
    }
}

impl Writer {
    fn try_write(&self, row: &Ordered, mut log: impl FnMut(String)) -> bool {
        if let Err(e) = self.append(row, &mut log) {
            let kind = e.kind();
            *self.progress.health.lock().unwrap() = Health::Failing(kind);
            if !self.progress.write_error.swap(true, Ordering::AcqRel) {
                log(format!("journal: {}: {kind:?}", self.dir.join(LOG).display()));
            }
            return false
        }
        let mut orders = self.progress.orders.lock().unwrap();
        if self.progress.write_error() {
            *self.progress.health.lock().unwrap() = Health::Ok;
            self.progress.write_error.store(false, Ordering::Release);
        }
        orders.outstanding.remove(&row.reservation.order);
        self.progress.pending.fetch_sub(1, Ordering::Release);
        let notices = live::settled(&mut orders, row.reservation.order);
        drop(orders);
        for (notify, remaining) in notices { notify(remaining); }
        true
    }

    fn restart(&self, recovery: &mut loss::Recovery) -> io::Result<u64> {
        if let Some(repair) = Repair::pending(&self.dir)? { repair.finish(self)?; }
        let file = match File::open(self.dir.join(LOG)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut highest = 0;
        let mut after = None;
        let tail = scan(file, reader::header, |_, row| {
            if let Some((order, row)) = row.and_then(|r| Some((r.get("order")?.as_u64()?, r))) {
                recovery.observe(order, &row);
                highest = highest.max(order);
                after = Some(order);
            }
        })?;
        if let Some((at, bytes)) = tail {
            highest += 1;
            let order = i64::try_from(highest).map_err(|_| invalid())?;
            let lost = obj(vec![("kind", s("lost")), ("cause", s("torn")), ("time_ms", number(time_ms())), ("at", number(at)), ("bytes", number(bytes)),
                ("after", after.map_or(Value::Null, number)), ("order", Value::Int(order))]);
            let repair = Repair { end: at + bytes, marker: lost.to_json().into_bytes() };
            repair.stage(&self.dir)?;
            repair.finish(self)?;
        }
        Ok(highest)
    }

    fn prepare(&self, log: &mut impl FnMut(String)) -> io::Result<u64> {
        {
            let orders = self.progress.orders.lock().unwrap();
            if let Some(prefix) = orders.prefix { return Ok(prefix) }
            if orders.cut_without_prefix { return Err(io::ErrorKind::Interrupted.into()) }
        }
        let recovery = loss::Recovery::load(&self.dir, self.settings.as_deref(), log);
        self.set_prefix(recovery, log)
    }

    // Discovery alone must not start a regular append or a torn-line repair
    // when all of its notes were skipped (e.g. an unsafe destination).
    fn recover_notes(&self, log: &mut impl FnMut(String)) -> io::Result<()> {
        let recovery = loss::Recovery::load(&self.dir, self.settings.as_deref(), log);
        if !recovery.is_empty() { self.set_prefix(recovery, log)?; }
        Ok(())
    }

    fn set_prefix(&self, mut recovery: loss::Recovery, log: &mut impl FnMut(String)) -> io::Result<u64> {
        // The forced quit may have published this writer's own note during the scan.
        if self.progress.orders.lock().unwrap().cut_without_prefix { return Err(io::ErrorKind::Interrupted.into()) }
        let highest = self.restart(&mut recovery).inspect_err(|_| recovery.warn_all(log))?;
        let prefix = recovery.finish(self, highest, log);
        let mut orders = self.progress.orders.lock().unwrap();
        if orders.cut_without_prefix { return Err(io::ErrorKind::Interrupted.into()) }
        orders.prefix = Some(prefix);
        Ok(prefix)
    }

    fn append(&self, row: &Ordered, log: &mut impl FnMut(String)) -> io::Result<()> {
        let prefix = self.prepare(log)?;
        fs::create_dir_all(self.dir.join("blobs"))?;
        let mut bytes = row.json(&self.dir, prefix)?.to_json().into_bytes();
        bytes.push(b'\n');
        self.append_bytes(&bytes)
    }

    fn append_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new().create(true).append(true).open(self.dir.join(LOG))?;
        let at = file.metadata()?.len();
        if self.progress.durable_end.load(Ordering::Relaxed) == u64::MAX {
            self.progress.durable_end.store(at, Ordering::Release);
        }
        if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_data()) {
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
            while !self.try_write(&row, |line| makepad_widgets::log!("{}", line)) {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        let mut backlog = self.backlog.lock().unwrap();
        if backlog.records.is_empty() { backlog.reported = false; }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::{calls_fixture, temp as test_dir};
