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
fn apply(dir: &Path, files: &mut BTreeMap<String, Vec<u8>>, change: &Value) -> io::Result<()> {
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

pub fn rebuild(journal_dir: &Path, upto: Option<u64>, into: &Path) -> io::Result<()> {
    let mut ordered = BTreeMap::new();
    for row in read_rows(journal_dir)? {
        let order = field(&row, "order")?.as_u64().ok_or_else(invalid)?;
        if upto.is_none_or(|end| order <= end) && ordered.insert(order, row).is_some() { return Err(invalid()); }
    }
    let start = ordered.iter().rev().find(|(_, row)| row.get("kind").and_then(Value::as_str) == Some("checkpoint"))
        .map(|(&order, _)| order).ok_or_else(invalid)?;
    let mut files = BTreeMap::new();
    for (_, row) in ordered.range(start..) {
        match string(row, "kind")? {
            "checkpoint" => for file in array(row, "files")? {
                let name = file_name(file)?;
                let bytes = blob(journal_dir, digest(file, "hash")?.ok_or_else(invalid)?)?;
                if files.insert(name.to_owned(), bytes).is_some() { return Err(invalid()) }
            },
            "effect" | "history" | "reload" => {
                // A command already on the retired strand may finish after the next
                // opening. Its effect belongs to that opening's checkpoint and call.
                if row.get("checkpoint").and_then(Value::as_u64).is_none_or(|cp| cp == start) {
                    for change in array(row, "changes")? { apply(journal_dir, &mut files, change)?; }
                }
            }
            "call" | "done" => {}
            _ => return Err(invalid()),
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
