//! Rebuild checks the complete prefix before claiming any output. Every change addresses the
//! bytes left by the previous record, including intermediate revisions of one typing step.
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
pub(super) fn apply(dir: &Path, files: &mut BTreeMap<String, Vec<u8>>, change: &Value) -> io::Result<()> {
    let name = file_name(change)?;
    let mut old = files.remove(name);
    if digest(change, "before")? != old.as_deref().map(sha256_hex).as_deref() { return Err(invalid()) }
    let Some(hash) = digest(change, "after")? else { return Ok(()) };
    let contents = if field(change, "blob")?.as_bool() == Some(true) {
        blob(dir, hash)?
    } else {
        let mut bytes = old.take().ok_or_else(invalid)?;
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
    files.insert(name.into(), contents);
    Ok(())
}

fn apply_record(dir: &Path, files: &mut BTreeMap<String, Vec<u8>>, row: &Value, start: u64) -> io::Result<()> {
    match string(row, "kind")? {
        "checkpoint" => for file in array(row, "files")? {
            let name = file_name(file)?;
            let bytes = blob(dir, digest(file, "hash")?.ok_or_else(invalid)?)?;
            if files.insert(name.to_owned(), bytes).is_some() { return Err(invalid()) }
        },
        "effect" | "history" | "reload" => {
            // A command on a retired strand can finish after the next opening.
            if row.get("checkpoint").and_then(Value::as_u64).is_none_or(|cp| cp == start) {
                for change in array(row, "changes")? { apply(dir, files, change)?; }
            }
        }
        "call" | "done" | "lost" => {}
        _ => return Err(invalid()),
    }
    Ok(())
}

pub fn rebuild(journal_dir: &Path, upto: Option<u64>, into: &Path) -> io::Result<()> {
    let mut ordered = BTreeMap::new();
    let mut gaps = Vec::new();
    let mut unwritten = Vec::new();
    let mut highest = 0;
    let file = File::open(journal_dir.join(LOG))?;
    let durable = live::durable_end(journal_dir, &file)?;
    let tail = scan(file.take(durable), reader::parse, |at, row| {
        if let Some((order, row)) = row.and_then(|r| Some((r.get("order")?.as_u64()?, r))) {
            highest = highest.max(order);
            if let Some((from, to)) = loss::file_range(&row) { unwritten.push((at, from, to)); }
            if upto.is_none_or(|end| order <= end) { ordered.insert(order, (at, row)); }
        } else { gaps.push(at); }
    })?;
    if let Some((at, _)) = tail { gaps.push(at); }
    let gap = |at| io::Error::new(io::ErrorKind::InvalidData,
        format!("the journal has damage at byte {at} between the checkpoint and the requested record"));
    let start = ordered.iter().rev().find(|(_, (_, row))| row.get("kind").and_then(Value::as_str) == Some("checkpoint"))
        .map(|(&order, _)| order).ok_or_else(invalid)?;
    let checkpoint_at = ordered[&start].0;
    // A delayed low order may be lost before an already-durable requested row.
    // Look at its marker even when the marker's own order is outside the request.
    for (at, from, to) in unwritten {
        let first = from.max(start);
        let last = to.min(upto.unwrap_or(highest));
        if first <= last && (ordered.range(first..=last).count() as u64) < last - first + 1 {
            return Err(gap(at))
        }
    }
    // A torn marker was emitted at restart. Its entire disk prefix predates any
    // later checkpoint, even if a record in the current session is still outstanding.
    let recovered = ordered.range(..start).filter_map(|(_, (at, row))| torn_at(row, *at).map(|_| *at)).max();
    let mut through = checkpoint_at;
    let mut expected = start;
    let mut missing = false;
    for (&order, (at, row)) in ordered.range(start..) {
        if row.get("kind").and_then(Value::as_str) == Some("lost") && loss::file_range(row).is_none() {
            return Err(gap(row.get("at").and_then(Value::as_u64).unwrap_or(*at)))
        }
        through = through.max(*at);
        missing |= expected != order;
        expected = order + 1;
    }
    // An undecodable line has no order. A late write after the selected row could
    // fill a hole in the requested orders. Refuse that uncertain revision as well.
    missing |= upto.is_some_and(|end| expected <= end.min(highest));
    let through_end = upto.is_none_or(|end| end > highest);
    if let Some(&at) = gaps.iter().find(|&&at| recovered.is_none_or(|end| at > end)
        && (missing || (at > checkpoint_at && (through_end || at <= through)))) {
        return Err(gap(at))
    }
    let mut files = BTreeMap::new();
    for (_, (at, row)) in ordered.range(start..) {
        if let Err(e) = apply_record(journal_dir, &mut files, row, start) {
            return Err(if e.kind() == io::ErrorKind::InvalidData { gap(*at) } else { e })
        }
    }
    let mut dirs = Vec::new();
    let mut claimed = Vec::new();
    match fs::symlink_metadata(into) {
        Ok(m) if m.is_dir() && fs::read_dir(into)?.next().is_none() => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => { fs::create_dir(into)?; dirs.push(into.to_owned()); }
        _ => return Err(io::Error::from(io::ErrorKind::AlreadyExists)),
    }
    let result = (|| {
        let mut created = std::collections::BTreeSet::new();
        for (name, bytes) in files {
            let mut parent = into.to_owned();
            let path = Path::new(&name);
            for part in path.parent().unwrap().components() {
                parent.push(part);
                if created.insert(parent.clone()) { fs::create_dir(&parent)?; dirs.push(parent.clone()); }
            }
            let path = into.join(path);
            let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
            claimed.push(path);
            file.write_all(&bytes)?;
            file.sync_data()?;
        }
        Ok(())
    })();
    if result.is_err() {
        for file in claimed.into_iter().rev() { let _ = fs::remove_file(file); }
        for dir in dirs.into_iter().rev() { let _ = fs::remove_dir(dir); }
    }
    result
}
