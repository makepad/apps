//! A model-worker notification owns the bytes read on open. The first producer publishes
//! them before its own record. An idle demo never claims a directory in the plate store.
use super::*;
use fab_elec_design::By;
use fab_elec_host::{JournalStep, JournalEvent, Ticket};
use makepad_widgets::makepad_platform::thread::{ThreadOptions, ThreadSpawner};
use std::sync::{OnceLock, Weak};

struct Pipe {
    journal: Journal,
    writer: Mutex<Option<Writer>>,
    started: std::sync::atomic::AtomicBool,
    dir: PathBuf,
}

fn pipes() -> &'static Mutex<BTreeMap<PathBuf, Weak<Pipe>>> {
    static PIPES: OnceLock<Mutex<BTreeMap<PathBuf, Weak<Pipe>>>> = OnceLock::new();
    PIPES.get_or_init(Default::default)
}

/// Observe an existing writer without starting one or touching the filesystem.
pub fn writer_progress(dir: &Path) -> Option<Arc<Progress>> {
    pipes().lock().unwrap().get(dir)?.upgrade().map(|pipe| pipe.journal.progress.clone())
}

/// Use a published sync boundary or a stationary prefix left by a previous writer.
/// A length sampled during repair can include its separator but only half its marker.
pub(super) fn durable_end(dir: &Path, file: &File) -> io::Result<u64> {
    loop {
        let observed = file.metadata()?.len();
        if let Some(progress) = writer_progress(dir) {
            let end = progress.durable_end.load(Ordering::Acquire);
            if end != u64::MAX { return Ok(if end <= observed { end } else { end.min(file.metadata()?.len()) }) }
        }
        if let Some(repair) = Repair::pending(dir)? { return Ok(observed.min(repair.end)) }
        if observed == file.metadata()?.len() { return Ok(observed) }
    }
}

impl Pipe {
    /// All openings of the same directory share its writer, even if a previously
    /// unnamed plate was adopted while an old engine still had a commit in flight.
    fn open(dir: PathBuf) -> Arc<Self> {
        let mut entries = pipes().lock().unwrap();
        if let Some(pipe) = entries.get(&dir).and_then(Weak::upgrade) { return pipe }
        let (journal, writer) = Journal::channel(dir.clone(), Arc::default(), 1,
            Arc::new(|n| makepad_widgets::log!("journal: {} records queued", n)));
        let pipe = Arc::new(Self { journal, writer: Mutex::new(Some(writer)), started: Default::default(), dir: dir.clone() });
        entries.insert(dir, Arc::downgrade(&pipe));
        pipe
    }

    fn start(self: &Arc<Self>, spawner: &ThreadSpawner) {
        if self.started.swap(true, Ordering::AcqRel) { return }
        let owner = self.clone();
        match spawner.spawn_worker(ThreadOptions { name: Some("Fab plate journal".into()), ..Default::default() }, move || {
            let writer = owner.writer.lock().unwrap().take().unwrap();
            loop {
                match writer.rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(first) => writer.batch(first),
                    Err(_) => {
                        let mut entries = pipes().lock().unwrap();
                        if Arc::strong_count(&owner) == 1 {
                            entries.remove(&owner.dir);
                            break;
                        }
                    }
                }
            }
        }) {
            Ok(task) => task.detach(),
            Err(_) => { self.started.store(false, Ordering::Release); }
        }
    }
}

#[derive(Default)]
struct Disk {
    docs: fab_model::Docs,
    assets: fab_model::ElecAssets,
}

struct Opening {
    dir: Option<PathBuf>,
    pipe: OnceLock<Arc<Pipe>>,
    spawner: OnceLock<ThreadSpawner>,
    checkpoint: Mutex<Option<Arc<Files>>>,
    checkpoint_order: OnceLock<u64>,
    prefix: String,
    /// Electronics files at the last publication. Only the strand compares contents.
    disk: Mutex<Disk>,
    mechanical: Mutex<super::mechanical::Saved>,
}

#[derive(Clone)]
pub(crate) struct Plate {
    opening: Arc<Opening>,
    store: fab_ai::plates::PlateStore,
    identity: Arc<fab_ai::WorkingId>,
}

impl std::fmt::Debug for Plate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Journal plate") }
}

impl Plate {
    pub(crate) fn opened(session: &mut fab_ai::Session) -> Option<Self> {
        type Beds = Vec<(Weak<fab_ai::WorkingId>, Arc<Opening>)>;
        static BEDS: OnceLock<Mutex<Beds>> = OnceLock::new();
        let loaded = session.model.opened_files.take();
        let store = session.store.clone()?;
        let identity = session.working_id.clone();
        let key = Arc::downgrade(&identity);
        let beds = BEDS.get_or_init(Default::default);
        {
            let mut beds = beds.lock().unwrap();
            beds.retain(|(k, _)| k.strong_count() != 0);
            if let Some((_, opening)) = beds.iter().find(|(k, _)| k.ptr_eq(&key)) {
                return Some(Self { opening: opening.clone(), store, identity })
            }
        }
        let loaded = loaded.unwrap_or_default();
        let manifest = if loaded.manifest.is_empty() { "model.fab.splash" } else { &loaded.manifest };
        let prefix = fab_model::project::elec_dir(Path::new(manifest)).to_string_lossy().into_owned();
        let dir = session.plate.as_ref().map(|id| store.dir(id).join("journal"));
        let mechanical = super::mechanical::Saved::opened(manifest, &loaded.files, session.model.state());
        let opening = Arc::new(Opening { mechanical: Mutex::new(mechanical), dir, pipe: OnceLock::new(), spawner: OnceLock::new(), checkpoint_order: OnceLock::new(), checkpoint: Mutex::new(Some(Arc::new(loaded.files))), prefix,
            disk: Mutex::new(Disk { docs: crate::elec_host::electronics(session.model.docs()), assets: (**session.model.elec_assets()).clone() }) });
        beds.lock().unwrap().push((key, opening.clone()));
        Some(Self { opening, store, identity })
    }

    pub(crate) fn attach(&self, spawner: &ThreadSpawner) {
        self.opening.spawner.get_or_init(|| spawner.clone());
        self.retry_worker();
    }

    fn pipe(&self) -> &Arc<Pipe> {
        self.opening.pipe.get_or_init(|| Pipe::open(self.opening.dir.clone().unwrap_or_else(|| self.store.dir(self.identity.id()).join("journal"))))
    }

    pub(crate) fn retry_worker(&self) {
        if let (Some(pipe), Some(spawner)) = (self.opening.pipe.get(), self.opening.spawner.get()) {
            if !pipe.started.load(Ordering::Acquire) && pipe.journal.progress.pending.load(Ordering::Acquire) != 0 {
                pipe.start(spawner);
            }
        }
    }

    pub(crate) fn checkpoint(&self) -> u64 {
        let pipe = self.pipe();
        let order = *self.opening.checkpoint_order.get_or_init(|| {
            let files = self.opening.checkpoint.lock().unwrap().take().expect("first record of this opening");
            pipe.journal.send(Record::Checkpoint(files))
        });
        self.retry_worker();
        order
    }

    fn reserve(&self) -> u64 {
        self.checkpoint();
        self.pipe().journal.reserve()
    }

    fn publish(&self, order: u64, record: Record) {
        let checkpoint = self.opening.checkpoint_order.get().copied();
        self.pipe().journal.sender.push(Ordered { order, checkpoint, record });
    }

    pub(super) fn send(&self, record: Record) -> u64 {
        let order = self.reserve();
        self.publish(order, record);
        order
    }

    pub(super) fn mechanical_changes(&self, old: &fab_model::State, model: &fab_model::FabModel) -> Vec<Change> {
        self.opening.mechanical.lock().unwrap().changes(old, model)
    }

    /// The store and folder the reader may watch. Reserving a working id is memory-only.
    pub(crate) fn reader_location(&self) -> (&Path, &str) {
        let folder = self.opening.dir.as_deref().and_then(Path::parent).and_then(Path::file_name)
            .and_then(|name| name.to_str()).unwrap_or_else(|| self.identity.id());
        (&self.store.root, folder)
    }

    pub(super) fn folder(&self) -> String {
        // Production directories are always <plate id>/journal.
        self.pipe().dir.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
    }

    pub(super) fn effect(&self, call: Option<&Call>, seq: u64, by: By, label: &str, changes: Vec<Change>) {
        let mut local = None;
        let mut foreign = None;
        let mut action = None;
        if let Some(call) = call {
            let mut state = call.state.lock().unwrap();
            let seqs = if Arc::ptr_eq(self.pipe(), call.plate.pipe()) {
                local = Some(call.id);
                action = Some(call.action.clone());
                &mut state.seqs
            } else {
                foreign = Some((call.reference.clone(), call.plate.folder()));
                state.elsewhere.entry(self.folder()).or_default()
            };
            if seqs.last() != Some(&seq) { seqs.push(seq); }
        }
        self.send(Record::Effect { call: local, foreign, seq, actor: actor(by), label: label.into(), action, changes });
    }

    fn name(&self, name: &str) -> String { format!("{}/{name}", self.opening.prefix) }
}

fn actor(by: By) -> Value {
    match by {
        By::Person => obj(vec![("kind", s("person"))]),
        By::Ai { turn, call } => obj(vec![("kind", s("ai")), ("turn", number(turn)), ("call", number(call))]),
        By::Agent { call } => obj(vec![("kind", s("agent")), ("call", number(call))]),
        By::Disk => obj(vec![("kind", s("disk"))]),
    }
}

pub(crate) fn arguments(args: &[(String, String)]) -> Value {
    Value::Arr(args.iter().map(|(k,v)| obj(vec![("name", s(k)), ("value", s(v))])).collect())
}

#[cfg(test)]
pub(crate) fn text_args(ask: &crate::elec_host::TextAsk) -> Value {
    use fab_elec_host::doc_actions::TextChange;
    let mut fields = vec![("doc", s(&ask.doc)), ("rev", number(ask.rev))];
    fields.push(match &ask.change {
        TextChange::Whole(text) => ("text", s(text)),
        TextChange::Replace(pairs) => ("replace", Value::Arr(pairs.iter().map(|(old,new)| obj(vec![("old",s(old)),("new",s(new))])).collect())),
    });
    obj(fields)
}

pub(crate) struct Call {
    plate: Plate,
    id: u64,
    reference: String,
    action: Value,
    state: Mutex<CallState>,
}

/// Holds completion until submitted work (including a job cancelled in flight) settles.
pub(crate) struct Binding(pub(crate) Arc<Call>);

impl Binding {
    pub(crate) fn new(call: Arc<Call>) -> Arc<Self> {
        call.state.lock().unwrap().tickets += 1;
        Arc::new(Self(call))
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().tickets -= 1;
        self.0.publish_done();
    }
}

#[derive(Clone)]
pub(crate) struct Work {
    pub(crate) by: By,
    pub(crate) person: Option<Arc<PersonReply>>,
    pub(crate) journal: Option<Arc<Binding>>,
}

impl Work {
    pub(crate) fn new(by: By, call: Option<&Arc<Call>>) -> Self {
        Self { by, person: None, journal: call.cloned().map(Binding::new) }
    }
}

#[derive(Default)]
struct CallState {
    tickets: usize,
    seqs: Vec<u64>,
    elsewhere: BTreeMap<String, Vec<u64>>,
    finished: bool,
    /// Reset can deliver the original refusal while the old strand finishes a commit.
    /// Reserve the completion at delivery, publish once its final effects are known.
    done: Option<(u64, &'static str, String)>,
}

impl Call {
    pub(crate) fn refused(plate: &Plate, by: By, name: &str, wire_id: &str, raw: &str, reason: &str) {
        let mut who = actor(by);
        if let Value::Obj(fields) = &mut who { fields.push(("wire_id".into(), s(wire_id))); }
        Self::begin_as(plate, who, name, s(raw)).done("refused", reason.into());
    }

    pub(crate) fn begin(plate: &Plate, by: By, name: &str, args: Value) -> Arc<Self> {
        Self::begin_as(plate, actor(by), name, args)
    }

    fn begin_as(plate: &Plate, actor: Value, name: &str, args: Value) -> Arc<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let reference = format!("call-{nanos:x}-{:x}-{:x}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed));
        let id = plate.send(Record::Call { reference: reference.clone(), time: time_ms(), actor, action: name.to_owned(), args: args.clone() });
        Arc::new(Self { plate: plate.clone(), id, reference, action: obj(vec![("name", s(name)), ("args", args)]), state: Default::default() })
    }

    pub(crate) fn done(&self, outcome: &'static str, reply: String) {
        let mut state = self.state.lock().unwrap();
        if state.finished { return }
        state.finished = true;
        state.done = Some((self.plate.reserve(), outcome, reply));
        drop(state);
        self.publish_done();
    }

    fn publish_done(&self) {
        let mut state = self.state.lock().unwrap();
        if state.tickets != 0 { return }
        if let Some((order, outcome, reply)) = state.done.take() {
            let seqs = std::mem::take(&mut state.seqs);
            let elsewhere = std::mem::take(&mut state.elsewhere);
            drop(state);
            self.plate.publish(order, Record::Done { call: self.id, outcome, reply, seqs, elsewhere });
        }
    }
}

#[derive(Clone)]
pub(crate) struct Electronics {
    plate: Plate,
    tickets: Arc<Mutex<std::collections::HashMap<Ticket, Arc<Call>>>>,
}

impl Electronics {
    pub(crate) fn new(plate: Plate) -> Self { Self { plate, tickets: Default::default() } }
    pub(crate) fn plate(&self) -> &Plate { &self.plate }
    pub(crate) fn bind(&self, ticket: Ticket, call: &Arc<Call>) {
        call.state.lock().unwrap().tickets += 1;
        self.tickets.lock().unwrap().insert(ticket, call.clone());
    }
    pub(crate) fn unbind(&self, ticket: Ticket) {
        if let Some(call) = self.tickets.lock().unwrap().remove(&ticket) {
            call.state.lock().unwrap().tickets -= 1;
            call.publish_done();
        }
    }

    /// On the engine strand, after the previous engine's last commit, before taking
    /// commands on the new one. A publication of the engine's own files has no delta.
    pub(crate) fn loaded(&self, docs: &fab_model::Docs, assets: &fab_model::ElecAssets) -> bool {
        let mut disk = self.plate.opening.disk.lock().unwrap();
        let next = crate::elec_host::electronics(docs);
        let mut changes = Vec::new();
        for (name, old) in &disk.docs {
            if !next.contains_key(name) { changes.push(Change::whole(self.plate.name(name), Some(old.as_bytes()), None)); }
        }
        for (name, text) in &next {
            let old = disk.docs.get(name);
            if old != Some(text) {
                changes.push(Change::whole(self.plate.name(name), old.map(|t| t.as_bytes()), Some(Arc::from(text.as_bytes()))));
            }
        }
        for (name, old) in &disk.assets {
            if !assets.contains_key(name) { changes.push(Change::whole(self.plate.name(name), Some(old), None)); }
        }
        Self::added(&self.plate, &mut disk, assets, &mut changes);
        disk.docs = next;
        disk.assets.clone_from(assets);
        if changes.is_empty() { return false }
        self.plate.send(Record::Reload(changes));
        true
    }

    fn added(plate: &Plate, disk: &mut Disk, added: &fab_model::ElecAssets, changes: &mut Vec<Change>) {
        for (name, bytes) in added {
            let old = disk.assets.get(name);
            if old != Some(bytes) {
                changes.push(Change::whole(plate.name(name), old.map(|b| &b[..]), Some(bytes.clone())));
                disk.assets.insert(name.clone(), bytes.clone());
            }
        }
    }

    pub(crate) fn assets_added(&self, assets: fab_model::ElecAssets) {
        let mut disk = self.plate.opening.disk.lock().unwrap();
        let mut changes = Vec::new();
        Self::added(&self.plate, &mut disk, &assets, &mut changes);
        if !changes.is_empty() { self.plate.send(Record::Reload(changes)); }
    }

    /// Merged typing and placement can extend an earlier undo step. Diff against
    /// the immediately preceding publication, including any outside reload.
    fn changes(&self, step: JournalStep<'_>) -> Vec<Change> {
        let mut disk = self.plate.opening.disk.lock().unwrap();
        let mut changes = Vec::new();
        for (name, after) in step.texts() {
            let before = disk.docs.get(name);
            if before == after { continue }
            let path = self.plate.name(name);
            changes.push(match (before, after) {
                (Some(before), Some(after)) => Change::text(path, before, after),
                _ => Change::whole(path, before.map(|t| t.as_bytes()), after.map(|t| Arc::from(t.as_bytes()))),
            });
            if let Some(after) = after { disk.docs.insert(name.to_owned(), after.clone()); } else { disk.docs.remove(name); }
        }
        for asset in step.assets() {
            let after = asset.available.then(|| asset.bytes.0.clone());
            let before = disk.assets.get(&asset.name);
            if before == after.as_ref() { continue }
            changes.push(Change::whole(self.plate.name(&asset.name), before.map(|b| &b[..]), after.clone()));
            if let Some(after) = after { disk.assets.insert(asset.name.clone(), after); } else { disk.assets.remove(&asset.name); }
        }
        changes
    }

}

impl fab_elec_host::JournalSink for Electronics {
    fn receive(&self, event: JournalEvent<'_>) {
        let record = match event {
            JournalEvent::Effect { ticket, seq, by, label, changes: rows } => {
                let call = ticket.and_then(|t| self.tickets.lock().unwrap().get(&t).cloned());
                return self.plate.effect(call.as_deref(), seq, by, label, self.changes(rows));
            }
            JournalEvent::History { undo, before, after, changes: rows } => Record::History { undo, before, after, changes: self.changes(rows) },
        };
        self.plate.send(record);
    }
}

/// The window keeps servicing events while either the model save or a writer is busy.
/// Only a second request can abandon a writer reporting an actual I/O failure.
#[derive(Default)]
pub(crate) struct Quit {
    repeated: bool,
    pub(crate) saved: bool,
    exited: bool,
}

impl Quit {
    pub(crate) fn repeat(&mut self) { self.repeated = true; }

    pub(crate) fn ready(&mut self) -> bool {
        let writers: Vec<_> = pipes().lock().unwrap().iter().filter_map(|(path, weak)| {
            weak.upgrade().map(|pipe| (path.clone(), pipe))
        }).collect();
        self.poll(writers.iter().map(|(p, pipe)| (p.as_path(), &*pipe.journal.progress)), |msg| makepad_widgets::log!("{}", msg))
    }

    fn poll<'a>(&mut self, writers: impl Iterator<Item=(&'a Path, &'a Progress)>, log: impl FnOnce(String)) -> bool {
        if self.exited { return false }
        let mut failed = Vec::new();
        for (dir, progress) in writers {
            let pending = progress.pending.load(Ordering::Acquire);
            if pending == 0 { continue }
            if !self.repeated || !progress.write_error.load(Ordering::Acquire) { return false }
            failed.push(format!("{} in {}", pending, dir.display()));
        }
        if !failed.is_empty() {
            log(format!("journal: unwritten records: {}", failed.join(", ")));
        } else if !self.saved { return false }
        self.exited = true;
        true
    }
}

#[cfg(test)]
impl Plate {
    pub(crate) fn testing(dir: &Path, manifest: &str, docs: &fab_model::Docs) -> Self {
        let prefix = fab_model::project::elec_dir(Path::new(manifest)).to_str().unwrap().to_owned();
        let mut files: Files = docs.iter().map(|(name, text)| (format!("{prefix}/{name}"), Arc::from(text.as_bytes()))).collect();
        files.insert(manifest.into(), Arc::from(b"// fixture\nuse mod.fab.*\n".as_slice()));
        let opening = Opening { mechanical: Default::default(), dir: Some(dir.to_owned()), pipe: OnceLock::new(), spawner: OnceLock::new(), checkpoint_order: OnceLock::new(), checkpoint: Mutex::new(Some(Arc::new(files))), prefix,
            disk: Mutex::new(Disk { docs: docs.clone(), assets: Default::default() }) };
        Self { opening: Arc::new(opening), store: fab_ai::plates::PlateStore::under(dir, dir), identity: Default::default() }
    }

    pub(super) fn take_writer(&self) -> Writer {
        let pipe = self.pipe();
        assert!(!pipe.started.swap(true, Ordering::AcqRel));
        pipe.writer.lock().unwrap().take().unwrap()
    }

    pub(crate) fn pending(&self) -> u64 { self.pipe().journal.progress.pending.load(Ordering::Acquire) }
}

#[cfg(test)]
pub(super) fn quit_for(quit: &mut Quit, plate: &Plate, log: impl FnOnce(String)) -> bool {
    let pipe = plate.pipe();
    quit.poll(std::iter::once((pipe.dir.as_path(), &*pipe.journal.progress)), log)
}

#[cfg(test)]
impl Plate {
    /// Hold the writer off the producer's clock, then measure its real durable writes
    /// against exactly the same trace. The checkpoint and content blobs count too.
    pub(crate) fn measured_writer(&self) -> impl FnOnce() -> (u64, Duration) {
        let writer = self.take_writer();
        move || {
            let n = writer.progress.pending.load(Ordering::Acquire);
            let now = std::time::Instant::now();
            while writer.progress.pending.load(Ordering::Acquire) != 0 { writer.batch(writer.rx.recv().unwrap()); }
            (n, now.elapsed())
        }
    }
}
