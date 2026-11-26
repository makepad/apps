//! A verified copy of a journal prefix, or an I/O error: the replay core in State mode.
use super::{replay::{state, Outcome}, *};
use std::path::Component;

pub fn rebuild(journal_dir: &Path, upto: Option<u64>, into: &Path) -> io::Result<()> {
    let report = state(journal_dir, upto, into, &mut |_| {})?;
    match report.stopped.map(|step| step.outcome) {
        Some(Outcome::Gap { reason }) => Err(io::Error::new(io::ErrorKind::InvalidData, reason)),
        _ => Ok(()),
    }
}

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
