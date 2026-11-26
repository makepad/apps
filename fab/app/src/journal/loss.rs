//! A forced quit records only the outstanding order range. The plate's next
//! writer consumes the note before assigning a prefix to any new reservations.
use super::*;
use std::sync::atomic::AtomicU8;

const FALLBACK: &str = "journal-loss";
const NAME: &str = "loss-";

#[derive(Clone, Copy)]
struct Range {
    count: u64,
    from: u64,
    to: u64,
    local: bool,
}

pub(super) struct Note {
    id: String,
    plate: Option<String>,
    time: u64,
    range: Range,
}

impl Note {
    // A local range has no disk identity. Once reported, keep those rows
    // queued until exit. A writer with a known prefix can still drain.
    pub(super) fn cut(dir: &Path, orders: &mut Orders) -> Option<Self> {
        let plate = dir.parent().and_then(plate_id).map(str::to_owned);
        let from = *orders.outstanding.first()?;
        let to = *orders.outstanding.last()?;
        orders.cut_without_prefix = orders.prefix.is_none();
        let prefix = orders.prefix.unwrap_or(0);
        let range = Range { from: from + prefix, to: to + prefix, count: orders.outstanding.len() as u64, local: orders.prefix.is_none() };
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let id = format!("{:x}-{:x}-{:x}", now.as_nanos(), std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed));
        Some(Self { id, plate, time: now.as_millis() as u64, range })
    }

    fn fields(&self, range: Range) -> Vec<(&'static str, Value)> {
        let mut fields = vec![("note", s(&self.id)), ("time_ms", number(self.time)), ("count", number(range.count)),
            ("from", number(range.from)), ("to", number(range.to))];
        if range.local { fields.push(("prefix", s("unknown"))); }
        fields
    }

    fn file(&self) -> String { format!("{NAME}{}.json", self.id) }

    fn write(&self, dir: &Path) -> io::Result<()> {
        if let Some(parent) = dir.parent() { ensure_dir(parent)?; }
        ensure_dir(dir)?;
        let path = dir.join(self.file());
        let tmp = path.with_extension("tmp");
        let mut fields = self.fields(self.range);
        fields.push(("plate", s(self.plate.as_deref().ok_or_else(invalid)?)));
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let result = (|| {
            file.write_all(obj(fields).to_json().as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, path)?;
            sync_dir(dir)
        })();
        if result.is_err() { let _ = fs::remove_file(tmp); }
        result
    }

    fn read(path: &Path, plate: &str) -> io::Result<Self> {
        let row = reader::parse(&fs::read(path)?)?;
        let n = |k| row.get(k).and_then(Value::as_u64).ok_or_else(invalid);
        let id = row.get("note").and_then(Value::as_str).ok_or_else(invalid)?;
        let local = match row.get("prefix") {
            None => false, Some(v) if v.as_str() == Some("unknown") => true, _ => return Err(invalid()),
        };
        let range = Range { count: n("count")?, from: n("from")?, to: n("to")?, local };
        let note = Self { range, plate: Some(plate.into()), id: id.into(), time: n("time_ms")? };
        if range.from == 0 || range.count == 0 || range.to < range.from || range.count > range.to - range.from + 1
            || row.get("plate").and_then(Value::as_str) != Some(plate) || path.file_name().and_then(|n| n.to_str()) != Some(&note.file()) {
            return Err(invalid())
        }
        Ok(note)
    }
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

// Make each missing directory entry durable as well, including a working
// plate's very first store folder. A non-directory at the destination fails.
fn ensure_dir(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() { return Ok(()) }
    match fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let parent = dir.parent().ok_or_else(invalid)?;
            ensure_dir(parent)?;
            match fs::create_dir(dir) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(dir)?.is_dir() => (),
                Err(e) => return Err(e),
            }
            sync_dir(parent)
        }
        Err(e) => Err(e),
    }
}

pub(super) struct Attempt {
    note: Note,
    dirs: Vec<PathBuf>,
    tried: AtomicU8,
}

impl Attempt {
    pub(super) fn new(note: Note, journal: &Path, settings: Option<&Path>) -> Self {
        let dirs = match (journal.parent(), note.plate.as_deref()) {
            (Some(plate), Some(id)) => locations(plate, id, settings).collect(),
            _ => Vec::new(),
        };
        Self { note, dirs, tried: 0.into() }
    }

    pub(super) fn write(&self) {
        for (i, dir) in self.dirs.iter().enumerate() {
            self.tried.store(i as u8 + 1, Ordering::Release);
            if self.note.write(dir).is_ok() { break }
        }
    }

    pub(super) fn count(&self) -> u64 { self.note.range.count }

    pub(super) fn summary(&self) -> String {
        let paths: Vec<_> = self.dirs[..self.tried.load(Ordering::Acquire) as usize].iter()
            .map(|dir| dir.join(self.note.file()).display().to_string().escape_debug().to_string()).collect();
        format!("{} for {} (paths tried: {})", self.note.range.count, self.note.plate.as_deref().unwrap_or("unknown plate").escape_debug(),
            if paths.is_empty() { "none".into() } else { paths.join(", ") })
    }
}

fn entries(dir: &Path) -> io::Result<Option<fs::ReadDir>> {
    match fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() => fs::read_dir(dir).map(Some),
        Ok(_) => Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn plate_id(plate: &Path) -> Option<&str> {
    plate.file_name()?.to_str().filter(|id| reader::literal(id))
}

fn locations(plate: &Path, id: &str, settings: Option<&Path>) -> impl Iterator<Item = PathBuf> {
    std::iter::once(plate.to_owned()).chain(settings.map(|root| root.join(FALLBACK).join(id)))
}

fn is_note(entry: &fs::DirEntry) -> bool {
    entry.file_name().to_str().is_some_and(|s| s.starts_with(NAME) && s.ends_with(".json"))
}

// Discovery and a later producer can open separate generations of the same
// writer. A note left for inspection gets one diagnostic per process.
fn skipped(path: &Path, log: &mut impl FnMut(String)) {
    static WARNED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    let first = WARNED.lock().unwrap().insert(path.to_owned());
    if first { log(format!("journal: skipping loss note at {path:?}")); }
}

/// Examine literal store entries, including working ids with no saved-plate
/// metadata and fallback-only ids whose plate folder has never existed.
pub(super) fn discover(store: &fab_ai::plates::PlateStore, settings: Option<&Path>, mut wake: impl FnMut(PathBuf)) {
    let mut plates = BTreeSet::new();
    let fallback = settings.map(|root| root.join(FALLBACK));
    for root in std::iter::once(&store.root).chain(fallback.as_ref()) {
        let Ok(Some(children)) = entries(root) else { continue };
        for entry in children.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) { continue }
            let name = entry.file_name();
            let Some(id) = name.to_str().filter(|id| reader::literal(id)) else { continue };
            if entries(&entry.path()).ok().flatten().is_some_and(|files| files.flatten().any(|f| is_note(&f))) {
                plates.insert(store.dir(id).join("journal"));
            }
        }
    }
    for dir in plates { wake(dir); }
}

#[derive(Default)]
pub(super) struct Recovery {
    notes: Vec<(PathBuf, Note)>,
    seen: BTreeSet<String>,
    // Kept only on a recovery scan with absolute ranges. A sync already in
    // flight, or a failed writer's retry, may have landed before exit.
    survived: BTreeSet<u64>,
    known: Option<(u64, u64)>,
}

impl Recovery {
    pub(super) fn load(journal: &Path, settings: Option<&Path>, log: &mut impl FnMut(String)) -> Self {
        let mut recovery = Self::default();
        let Some(plate) = journal.parent() else { return recovery };
        let Some(id) = plate_id(plate) else { return recovery };
        for dir in locations(plate, id, settings) {
            if let Err(e) = recovery.collect(&dir, id, log) {
                if e.kind() != io::ErrorKind::NotFound { skipped(&dir, log); }
            }
        }
        if !recovery.is_empty() {
            // No note authorizes an append through a symlink. A regular
            // producer can still prepare its journal independently.
            let safe = |path: &Path, directory: bool| match fs::symlink_metadata(path) {
                Ok(m) => if directory { m.is_dir() } else { m.is_file() },
                Err(e) => e.kind() == io::ErrorKind::NotFound,
            };
            if !plate.parent().is_some_and(|p| p.as_os_str().is_empty() || safe(p, true)) || !safe(plate, true)
                || !safe(journal, true) || !safe(&journal.join(LOG), false) {
                recovery.warn_all(log);
                return Self::default()
            }
            recovery.notes.sort_by(|(_, a), (_, b)| (a.time, &a.id).cmp(&(b.time, &b.id)));
        }
        recovery
    }

    fn collect(&mut self, dir: &Path, id: &str, log: &mut impl FnMut(String)) -> io::Result<()> {
        let parent = dir.parent().ok_or_else(invalid)?;
        if !parent.as_os_str().is_empty() && !fs::symlink_metadata(parent)?.is_dir() { return Err(invalid()) }
        for file in entries(dir)?.into_iter().flatten() {
            let Ok(file) = file else { skipped(dir, log); continue };
            if !is_note(&file) { continue }
            let path = file.path();
            let result = file.file_type().and_then(|t| {
                if t.is_file() { Note::read(&path, id) } else { Err(invalid()) }
            });
            let Ok(note) = result else { skipped(&path, log); continue };
            if !note.range.local {
                let (first, last) = self.known.get_or_insert((note.range.from, note.range.to));
                *first = (*first).min(note.range.from);
                *last = (*last).max(note.range.to);
            }
            self.notes.push((path, note));
        }
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool { self.notes.is_empty() }

    pub(super) fn warn_all(&self, log: &mut impl FnMut(String)) {
        for (path, _) in &self.notes { skipped(path, log); }
    }

    pub(super) fn observe(&mut self, order: u64, row: &Value) {
        if self.notes.is_empty() { return }
        if row.get("kind").and_then(Value::as_str) == Some("lost") {
            if row.get("cause").and_then(Value::as_str) == Some("unwritten") {
                if let Some(id) = row.get("note").and_then(Value::as_str) { self.seen.insert(id.to_owned()); }
            }
        } else if self.known.is_some_and(|(first, last)| first <= order && order <= last) {
            self.survived.insert(order);
        }
    }

    pub(super) fn finish(mut self, writer: &Writer, mut highest: u64, log: &mut impl FnMut(String)) -> u64 {
        for (path, note) in self.notes {
            if note.apply(writer, &mut highest, &mut self.seen, &self.survived, &path).is_err() {
                skipped(&path, log);
            }
        }
        highest
    }
}

impl Note {
    fn apply(self, writer: &Writer, highest: &mut u64, seen: &mut BTreeSet<String>,
        survived: &BTreeSet<u64>, path: &Path) -> io::Result<()> {
        if !seen.contains(&self.id) {
            let range = self.range;
            let prefix = if range.local { *highest } else { (*highest).max(range.to) };
            // Both the marker and the next real record need a representable order.
            let order = prefix.checked_add(1).filter(|n| *n < i64::MAX as u64).ok_or_else(invalid)?;
            // Even if this marker cannot be written, new calls must not reuse
            // the note's absolute orders and look like successful old retries.
            *highest = prefix;
            ensure_dir(&writer.dir)?;
            let lost = if range.local { range } else { range.missing(survived) };
            let mut fields = self.fields(lost);
            fields.extend([("kind", s("lost")), ("cause", s("unwritten")), ("order", number(order))]);
            let mut bytes = obj(fields).to_json().into_bytes();
            bytes.push(b'\n');
            writer.append_bytes(&bytes)?;
            *highest = order;
            seen.insert(self.id);
        }
        // After a crash, confirm the marker and its directory before unlink.
        OpenOptions::new().write(true).open(writer.dir.join(LOG))?.sync_all()?;
        sync_dir(&writer.dir)?;
        fs::remove_file(path)?;
        sync_dir(path.parent().ok_or_else(invalid)?)
    }
}

impl Range {
    /// Find holes between durable orders without enumerating an ordinal range.
    fn missing(self, survived: &BTreeSet<u64>) -> Self {
        let mut next = self.from;
        let (mut first, mut last, mut count) = (None, 0, 0);
        for &order in survived.range(self.from..=self.to) {
            if next < order {
                first.get_or_insert(next);
                last = order - 1;
                count += order - next;
            }
            next = order + 1;
        }
        if next <= self.to {
            first.get_or_insert(next);
            last = self.to;
            count += last - next + 1;
        }
        // Further independent disk damage cannot increase the loss recorded at quit.
        if count > self.count { return self }
        // If all retries landed, retain the range inspected at quit and acknowledge
        // its note with a zero-count marker. There is no rebuild gap in that range.
        match first {
            Some(from) => Self { from, to: last, count, local: false },
            None => Self { count: 0, ..self },
        }
    }
}

pub(super) fn file_range(row: &Value) -> Option<(u64, u64)> {
    if row.get("kind")?.as_str()? != "lost" || row.get("cause")?.as_str()? != "unwritten" || row.get("prefix").is_some() {
        return None
    }
    let (from, to) = (row.get("from")?.as_u64()?, row.get("to")?.as_u64()?);
    (from > 0 && from <= to).then_some((from, to))
}
