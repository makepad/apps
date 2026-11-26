//! Verified replay of a single opening of a plate journal.
use super::*;
use std::path::Component;

fn field<'a>(row: &'a Value, key: &str) -> io::Result<&'a Value> { row.get(key).ok_or_else(invalid) }
fn string<'a>(row: &'a Value, key: &str) -> io::Result<&'a str> { field(row, key)?.as_str().ok_or_else(invalid) }
fn array<'a>(row: &'a Value, key: &str) -> io::Result<&'a [Value]> { field(row, key)?.as_arr().ok_or_else(invalid) }
fn digest<'a>(row: &'a Value, key: &str) -> io::Result<Option<&'a str>> {
    let v = field(row, key)?;
    if v.is_null() { return Ok(None) }
    let hex = v.as_str().ok_or_else(invalid)?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return Err(invalid()) }
    Ok(Some(hex))
}
fn file_name(row: &Value) -> io::Result<&str> {
    let name = string(row, "name")?;
    if name.contains(['\\', ':']) || name.split('/').any(|s| matches!(s, "" | "." | ".."))
        || !Path::new(name).components().all(|c| matches!(c, Component::Normal(_))) { return Err(invalid()) }
    Ok(name)
}
fn blob(dir: &Path, hash: &str) -> io::Result<Vec<u8>> {
    let bytes = fs::read(dir.join("blobs").join(hash))?;
    if sha256_hex(&bytes) != hash { return Err(invalid()) }
    Ok(bytes)
}
/// One recorded change, verified against the bytes before it and the hash after it.
/// Copy as script applies the same change over owned bytes.
pub(super) fn apply<B: AsRef<[u8]> + From<Vec<u8>>>(dir: &Path, files: &mut BTreeMap<String, B>, change: &Value) -> io::Result<()> {
    let name = file_name(change)?;
    let mut old = files.remove(name);
    if digest(change, "before")? != old.as_ref().map(|b| sha256_hex(b.as_ref())).as_deref() { return Err(invalid()) }
    let Some(hash) = digest(change, "after")? else { return Ok(()) };
    let contents = if field(change, "blob")?.as_bool() == Some(true) {
        blob(dir, hash)?
    } else {
        let mut bytes = old.take().ok_or_else(invalid)?.as_ref().to_vec();
        let mut limit = bytes.len();
        for edit in array(change, "edits")?.iter().rev() {
            let index = |key| field(edit, key)?.as_u64().and_then(|x| usize::try_from(x).ok()).ok_or_else(invalid);
            let start = index("start")?;
            let end = index("end")?;
            if end > limit || start > end { return Err(invalid()); }
            bytes.splice(start..end, string(edit, "text")?.bytes());
            limit = start;
        }
        if sha256_hex(&bytes) != hash { return Err(invalid()) }
        bytes
    };
    files.insert(name.into(), contents.into());
    Ok(())
}

fn apply_record(dir: &Path, files: &mut Files, row: &Value, only: Option<&str>) -> io::Result<()> {
    match string(row, "kind")? {
        "checkpoint" => for file in array(row, "files")? {
            let name = file_name(file)?;
            if only.is_some_and(|wanted| wanted != name) { continue }
            let bytes = blob(dir, digest(file, "hash")?.ok_or_else(invalid)?)?;
            if files.insert(name.to_owned(), bytes.into()).is_some() { return Err(invalid()) }
        },
        "effect" | "history" | "reload" => {
            for change in array(row, "changes")? {
                let name = file_name(change)?;
                if only.is_none_or(|wanted| wanted == name) { apply(dir, files, change)?; }
            }
        }
        "call" | "done" | "lost" => {}
        _ => return Err(invalid()),
    }
    Ok(())
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { State, Calls }

pub struct Request<'a> {
    pub journal: &'a Path,
    pub upto: Option<u64>,
    pub into: &'a Path,
    pub mode: Mode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind { Checkpoint, Call, Effect, History, Reload, Lost }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    Matched,
    Mismatch { reason: String },
    Gap { reason: String },
    NotReplayable { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub order: u64,
    pub kind: StepKind,
    pub action: Option<String>,
    pub outcome: Outcome,
}

pub struct Report {
    pub steps: usize,
    pub stopped: Option<Step>,
    pub manifest: Option<String>,
    pub into: PathBuf,
}

fn gap(order: u64, at: u64) -> Step {
    Step { order, kind: StepKind::Lost, action: None, outcome: Outcome::Gap {
        reason: format!("the journal has damage at byte {at} between the checkpoint and the requested record"),
    } }
}

struct Walk {
    start: u64,
    records: BTreeMap<u64, (u64, Value)>,
    gap: Option<Step>,
}

impl Walk {
    fn read(dir: &Path, upto: Option<u64>) -> io::Result<Self> {
        let mut ordered = BTreeMap::new();
        let mut damage = Vec::new();
        let mut unwritten = Vec::new();
        let mut highest = 0;
        let file = File::open(dir.join(LOG))?;
        let durable = live::durable_end(dir, &file)?;
        let tail = scan(file.take(durable), reader::parse, |at, row| {
            if let Some((order, row)) = row.and_then(|r| Some((r.get("order")?.as_u64()?, r))) {
                highest = highest.max(order);
                if row.get("count").and_then(Value::as_u64) != Some(0) {
                    if let Some((from, to)) = loss::file_range(&row) { unwritten.push((at, from, to)); }
                }
                if upto.is_none_or(|end| order <= end) { ordered.insert(order, (at, row)); }
            } else { damage.push(at); }
        })?;
        if let Some((at, _)) = tail { damage.push(at); }
        let Some((&start, &(checkpoint_at, _))) = ordered.iter().rev().find(|(_, (_, r))|
            r.get("kind").and_then(Value::as_str) == Some("checkpoint")) else {
            let order = ordered.keys().next().copied().unwrap_or(0);
            return Ok(Self { start: order, records: Default::default(), gap: Some(Step {
                order, kind: StepKind::Lost, action: None, outcome: Outcome::Gap { reason: "no checkpoint in the requested range".into() },
            }) })
        };
        let recovered = ordered.range(..start).filter_map(|(_, (at, row))| torn_at(row, *at).map(|_| *at)).max();
        let records = ordered.split_off(&start);
        let end = upto.unwrap_or(highest);
        let mut first_gap = None;
        let mut mark = |order, at| {
            if first_gap.as_ref().is_none_or(|old: &Step| order < old.order) { first_gap = Some(gap(order, at)); }
        };
        // A late marker may describe an unwritten low order inside an earlier selection.
        for (at, from, to) in unwritten {
            let first = from.max(start);
            let last = to.min(end);
            if first > last { continue }
            let mut want = first;
            for (&order, _) in records.range(first..=last) {
                if order != want { break }
                want = order + 1;
            }
            if want <= last { mark(want, at); }
        }
        let mut through = checkpoint_at;
        let mut expected = start;
        let mut missing = None;
        for (&order, (at, row)) in &records {
            if row.get("kind").and_then(Value::as_str) == Some("lost") && loss::file_range(row).is_none() {
                mark(order, row.get("at").and_then(Value::as_u64).unwrap_or(*at));
            }
            through = through.max(*at);
            if order != expected { missing.get_or_insert(expected); }
            expected = order + 1;
        }
        if expected <= end.min(highest) { missing.get_or_insert(expected); }
        // Damage has no reliable order. Prefer the first missing order, otherwise the first
        // selected record after those bytes. A later checkpoint supersedes a repaired tail.
        if let Some(&at) = damage.iter().find(|&&at| recovered.is_none_or(|last| at > last)
            && (missing.is_some() || (at > checkpoint_at && (upto.is_none_or(|u| u > highest) || at <= through)))) {
            let first = missing.or_else(|| records.iter().find(|(_, (pos, _))| *pos >= at).map(|(&order, _)| order));
            mark(first.unwrap_or(expected), at);
        }
        Ok(Self { start, records, gap: first_gap })
    }
}

// Only the paths claimed by this replay are cleaned up. In particular a conflicting
// file in an initially empty destination belongs to whoever created it first.
struct Copy<'a> {
    root: &'a Path,
    dirs: BTreeSet<PathBuf>,
    files: BTreeSet<PathBuf>,
    keep: bool,
}

impl<'a> Copy<'a> {
    fn claim(root: &'a Path) -> io::Result<Self> {
        let mut dirs = BTreeSet::new();
        match fs::symlink_metadata(root) {
            Ok(m) if m.is_dir() && fs::read_dir(root)?.next().is_none() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => { fs::create_dir(root)?; dirs.insert(root.to_owned()); }
            _ => return Err(io::ErrorKind::AlreadyExists.into()),
        }
        Ok(Self { root, dirs, files: BTreeSet::new(), keep: false })
    }

    fn write(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.root.join(name);
        let mut parent = self.root.to_owned();
        for part in Path::new(name).parent().ok_or_else(invalid)?.components() {
            parent.push(part);
            if !self.dirs.contains(&parent) {
                fs::create_dir(&parent)?;
                self.dirs.insert(parent.clone());
            }
        }
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
        self.files.insert(path);
        file.write_all(bytes)?;
        file.sync_data()
    }
}

impl Drop for Copy<'_> {
    fn drop(&mut self) {
        if !self.keep {
            for file in &self.files { let _ = fs::remove_file(file); }
            for dir in self.dirs.iter().rev() { let _ = fs::remove_dir(dir); }
        }
    }
}

fn manifest(row: &Value, files: &Files) -> Option<String> {
    if let Some(v) = row.get("manifest") {
        let name = v.as_str()?;
        if !fab_model::project::is_project(Path::new(name)) || !files.contains_key(name) { return None }
        return Some(name.into())
    }
    let mut names = files.keys().filter(|name| fab_model::project::is_project(Path::new(name)));
    let first = names.next()?;
    names.next().is_none().then(|| first.clone())
}

impl Walk {
    /// Reconstruct all files, or a single file for a diff, using exactly the same
    /// record ordering, damage boundaries and byte-range checks.
    fn visit(&self, dir: &Path, only: Option<&str>, files: &mut Files, mut visit: impl FnMut(Step, &Value, &Files))
        -> io::Result<Option<Step>>
    {
        for (&order, (at, row)) in &self.records {
            if self.gap.as_ref().is_some_and(|gap| gap.order <= order) { break }
            if row.get("checkpoint").and_then(Value::as_u64).is_some_and(|cp| cp != self.start) { continue }
            let kind = match row.get("kind").and_then(Value::as_str) {
                Some("checkpoint") => StepKind::Checkpoint,
                Some("call") => StepKind::Call,
                Some("done") => continue, // the answer belongs to its Call step
                Some("effect") => StepKind::Effect,
                Some("history") => StepKind::History,
                Some("reload") => StepKind::Reload,
                Some("lost") => StepKind::Lost,
                _ => return Ok(Some(gap(order, *at))),
            };
            if let Err(error) = apply_record(dir, files, row, only) {
                return match error.kind() {
                    io::ErrorKind::InvalidData | io::ErrorKind::NotFound => Ok(Some(gap(order, *at))),
                    _ => Err(error),
                }
            }
            let action = row.get("action").and_then(|action| action.as_str().or_else(|| action.get("name")?.as_str())).map(str::to_owned);
            visit(Step { order, kind, action, outcome: Outcome::Applied }, row, files);
        }
        Ok(self.gap.clone())
    }
}

pub(super) fn state(journal: &Path, upto: Option<u64>, into: &Path, progress: &mut dyn FnMut(&Step)) -> io::Result<Report> {
    let walk = Walk::read(journal, upto)?;
    let mut files = Files::new();
    let mut steps = 0;
    let mut plate = None;
    let stopped = walk.visit(journal, None, &mut files, |step, row, files| {
        if step.kind == StepKind::Checkpoint { plate = manifest(row, files); }
        steps += 1;
        progress(&step);
    })?;
    if let Some(stop) = &stopped {
        steps += 1;
        progress(stop);
    } else {
        let mut copy = Copy::claim(into)?;
        for (name, bytes) in files { copy.write(&name, &bytes)?; }
        copy.keep = true;
    }
    Ok(Report { steps, stopped, manifest: plate, into: into.to_owned() })
}
